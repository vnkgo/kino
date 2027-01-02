use crate::core::db::CatalogDb;
use crate::core::emby::{fetch_cached_image_with_db, SharedImageCache};
use crate::core::event_bus::{CoreEvent, CoreEventBus};
use crate::core::http_pool::{HttpPool, RedirectMode};
use crate::core::store::ConfigStore;
use crate::core::thumbnails::ThumbnailManager;
use egui::{Color32, ColorImage, Context, Rect, TextureHandle, TextureId, TextureOptions, pos2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_TEXTURE_BYTES: usize = 256 * 1024 * 1024; // 256 MiB
pub const DEFAULT_MAX_TEXTURE_HANDLES: usize = 450;
pub const DEFAULT_MAX_UPLOADS_PER_FRAME: usize = 12;
const FAILED_COOLDOWN: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TexturePriority {
    Immediate,
    Visible,
    Prefetch,
}

#[derive(Debug, Clone)]
pub struct PendingTextureUpload {
    pub key: String,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub byte_size: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TextureCacheStats {
    pub handle_count: usize,
    pub total_bytes: usize,
    pub pending_requests: usize,
    pub failed_cooldown_count: usize,
}

struct TextureEntry {
    handle: TextureHandle,
    size: [u32; 2],
    byte_size: usize,
    last_used_frame: u64,
    dominant_color: Option<Color32>,
    avg_luma: f32,
    avg_sat: f32,
}

pub struct TextureCache {
    entries: HashMap<String, TextureEntry>,
    pending: HashSet<String>,
    failed_until: HashMap<String, Instant>,
    seek_crop_uvs: Arc<Mutex<HashMap<String, [f32; 4]>>>,
    total_bytes: usize,
    max_bytes: usize,
    max_handles: usize,
    current_frame: u64,
}

impl Default for TextureCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TEXTURE_BYTES, DEFAULT_MAX_TEXTURE_HANDLES)
    }
}

impl TextureCache {
    pub fn new(max_bytes: usize, max_handles: usize) -> Self {
        Self {
            entries: HashMap::new(),
            pending: HashSet::new(),
            failed_until: HashMap::new(),
            seek_crop_uvs: Arc::new(Mutex::new(HashMap::new())),
            total_bytes: 0,
            max_bytes: max_bytes.max(16 * 1024 * 1024),
            max_handles: max_handles.max(32),
            current_frame: 1,
        }
    }

    pub fn begin_frame(&mut self) {
        self.current_frame = self.current_frame.saturating_add(1);
    }

    pub fn current_frame(&self) -> u64 {
        self.current_frame
    }

    pub fn stats(&self) -> TextureCacheStats {
        TextureCacheStats {
            handle_count: self.entries.len(),
            total_bytes: self.total_bytes,
            pending_requests: self.pending.len(),
            failed_cooldown_count: self.failed_until.len(),
        }
    }

    pub fn get(&mut self, key: &str) -> Option<TextureId> {
        let entry = self.entries.get_mut(key)?;
        entry.last_used_frame = self.current_frame;
        Some(entry.handle.id())
    }

    pub fn get_with_size(&mut self, key: &str) -> Option<(TextureId, [u32; 2])> {
        let entry = self.entries.get_mut(key)?;
        entry.last_used_frame = self.current_frame;
        Some((entry.handle.id(), entry.size))
    }

    pub fn get_with_logo_metrics(&self, key: &str) -> Option<(egui::TextureId, [u32; 2], f32, f32)> {
        let entry = self.entries.get(key)?;
        Some((entry.handle.id(), entry.size, entry.avg_luma, entry.avg_sat))
    }

    pub fn get_crop_uv(&self, key: &str) -> Option<Rect> {
        let guard = self.seek_crop_uvs.lock().ok()?;
        guard.get(key).copied().map(crop_uv_rect)
    }

    pub fn get_dominant_color(&self, key: &str) -> Option<Color32> {
        self.entries.get(key).and_then(|e| e.dominant_color)
    }

    pub fn get_dominant_color_by_id(&self, id: TextureId) -> Option<Color32> {
        self.entries
            .values()
            .find(|entry| entry.handle.id() == id)
            .and_then(|entry| entry.dominant_color)
    }

    pub fn get_dominant_color_for_item(
        &self,
        server_id: &str,
        item_id: &str,
        series_id: Option<&str>,
    ) -> Option<Color32> {
        let sid = server_id.trim();
        let iid = item_id.trim();
        if sid.is_empty() {
            return None;
        }
        let find_prefix = |prefix: &str| -> Option<Color32> {
            self.entries
                .iter()
                .filter(|(k, e)| k.starts_with(prefix) && e.dominant_color.is_some())
                .max_by_key(|(_, e)| (e.last_used_frame, e.size[0] as u64 * e.size[1] as u64))
                .and_then(|(_, e)| e.dominant_color)
        };

        if !iid.is_empty() {
            if let Some(c) = find_prefix(&format!("{sid}:{iid}:Backdrop:")) {
                return Some(c);
            }
            if let Some(c) = find_prefix(&format!("{sid}:{iid}:Primary:")) {
                return Some(c);
            }
        }

        if let Some(series) = series_id.map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(c) = find_prefix(&format!("{sid}:{series}:Backdrop:")) {
                return Some(c);
            }
            if let Some(c) = find_prefix(&format!("{sid}:{series}:Primary:")) {
                return Some(c);
            }
        }

        None
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.pending.contains(key)
    }

    fn can_request(&mut self, key: &str) -> bool {
        if self.entries.contains_key(key) || self.pending.contains(key) {
            return false;
        }
        if let Some(&until) = self.failed_until.get(key) {
            if Instant::now() < until {
                return false;
            }
            self.failed_until.remove(key);
        }
        true
    }

    pub fn mark_failed(&mut self, key: &str) {
        self.pending.remove(key);
        self.failed_until
            .insert(key.to_string(), Instant::now() + FAILED_COOLDOWN);
    }

    pub fn emby_image_key(server_id: &str, item_id: &str, image_type: &str, query: &str) -> String {
        let qs = if query.trim().is_empty() {
            "quality=88"
        } else {
            query.trim()
        };
        format!("{server_id}:{item_id}:{image_type}:{qs}")
    }

    pub fn url_image_key(url: &str) -> String {
        format!("url:{url}")
    }

    pub fn seek_frame_key(session_key: &str, timestamp_sec: f64) -> String {
        let deciseconds = (timestamp_sec.max(0.0) * 10.0).round() as u64;
        format!("seek:{session_key}:{deciseconds}")
    }

    /// Request an Emby poster/backdrop/avatar without blocking the UI thread.
    /// Returns `Some((TextureId, [w, h]))` on cache hit, or dispatches async load on miss.
    pub fn request_emby_image(
        &mut self,
        rt: &tokio::runtime::Handle,
        bus: &CoreEventBus,
        store: &Arc<ConfigStore>,
        image_cache: &SharedImageCache,
        catalog_db: Option<&Arc<CatalogDb>>,
        server_id: &str,
        item_id: &str,
        image_type: &str,
        query: &str,
        _priority: TexturePriority,
    ) -> Option<(TextureId, [u32; 2])> {
        let key = Self::emby_image_key(server_id, item_id, image_type, query);
        if let Some(hit) = self.get_with_size(&key) {
            return Some(hit);
        }
        if server_id.trim().is_empty() || item_id.trim().is_empty() || !self.can_request(&key) {
            return None;
        }
        self.pending.insert(key.clone());

        let bus = bus.clone();
        let store = store.clone();
        let image_cache = image_cache.clone();
        let db = catalog_db.cloned();
        let sid = server_id.to_string();
        let iid = item_id.to_string();
        let itype = image_type.to_string();
        let qs = if query.trim().is_empty() {
            "quality=88".to_string()
        } else {
            query.trim().to_string()
        };

        rt.spawn(async move {
            let fetched = fetch_cached_image_with_db(
                &store,
                &image_cache,
                db.as_deref(),
                &sid,
                &iid,
                &itype,
                &qs,
            )
            .await;

            match fetched {
                Ok((_ctype, bytes)) => {
                    decode_and_emit(key, bytes, bus).await;
                }
                Err(_) => {
                    emit_decode_failure(key, bus);
                }
            }
        });

        None
    }

    /// Request an arbitrary HTTP/HTTPS image URL (e.g., episode thumb or external cover) asynchronously.
    pub fn request_url_image(
        &mut self,
        rt: &tokio::runtime::Handle,
        bus: &CoreEventBus,
        url: &str,
        proxy_url: Option<&str>,
        allow_invalid_certs: bool,
        user_agent: Option<&str>,
        _priority: TexturePriority,
    ) -> Option<(TextureId, [u32; 2])> {
        let key = Self::url_image_key(url);
        if let Some(hit) = self.get_with_size(&key) {
            return Some(hit);
        }
        if url.trim().is_empty() || !self.can_request(&key) {
            return None;
        }
        self.pending.insert(key.clone());

        let bus = bus.clone();
        let url_owned = url.trim().to_string();
        let proxy_owned = proxy_url.unwrap_or("").trim().to_string();
        let ua_owned = user_agent.unwrap_or("Kino/1.0").trim().to_string();

        rt.spawn(async move {
            let client = match HttpPool::global().client_for_custom(
                "ui_image",
                &proxy_owned,
                allow_invalid_certs,
                RedirectMode::Default,
                &ua_owned,
            ) {
                Ok(c) => c,
                Err(_) => {
                    emit_decode_failure(key, bus);
                    return;
                }
            };

            let resp = match client
                .get(&url_owned)
                .timeout(Duration::from_secs(15))
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r,
                _ => {
                    emit_decode_failure(key, bus);
                    return;
                }
            };

            match resp.bytes().await {
                Ok(b) => decode_and_emit(key, b.to_vec(), bus).await,
                Err(_) => emit_decode_failure(key, bus),
            }
        });

        None
    }

    /// Request a seek thumbnail frame (Trickplay sprite sheet with crop UV, BIF slice, or Range frame).
    pub fn request_seek_frame(
        &mut self,
        rt: &tokio::runtime::Handle,
        bus: &CoreEventBus,
        thumbnails: &Arc<ThumbnailManager>,
        session_key: &str,
        timestamp_sec: f64,
    ) -> Option<(TextureId, [u32; 2], Option<Rect>)> {
        let key = Self::seek_frame_key(session_key, timestamp_sec);
        if let Some((tid, size)) = self.get_with_size(&key) {
            let crop = self.get_crop_uv(&key);
            return Some((tid, size, crop));
        }
        if session_key.trim().is_empty() || !self.can_request(&key) {
            return None;
        }
        self.pending.insert(key.clone());

        let bus = bus.clone();
        let thumbs = thumbnails.clone();
        let skey = session_key.to_string();
        let crop_map = self.seek_crop_uvs.clone();

        rt.spawn(async move {
            match thumbs.fetch_seek_frame_bytes(&skey, timestamp_sec).await {
                Ok(frame) => {
                    if let Some(uv) = frame.crop_uv {
                        if let Ok(mut guard) = crop_map.lock() {
                            if guard.len() > 256 {
                                guard.clear();
                            }
                            guard.insert(key.clone(), uv);
                        }
                    }
                    decode_and_emit(key, frame.bytes, bus).await;
                }
                Err(_) => {
                    emit_decode_failure(key, bus);
                }
            }
        });

        None
    }

    /// Upload a single decoded RGBA texture to GPU (or mark failure when width/height == 0).
    pub fn on_texture_decoded(
        &mut self,
        ctx: &Context,
        key: String,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
        byte_size: usize,
    ) {
        self.pending.remove(&key);
        if width == 0 || height == 0 || rgba.len() != width * height * 4 {
            self.mark_failed(&key);
            return;
        }

        let color_image = ColorImage::from_rgba_unmultiplied([width, height], &rgba);
        let tex_options = TextureOptions {
            magnification: egui::TextureFilter::Linear,
            minification: egui::TextureFilter::Linear,
            wrap_mode: egui::TextureWrapMode::ClampToEdge,
            mipmap_mode: Some(egui::TextureFilter::Linear),
        };
        let handle = ctx.load_texture(key.clone(), color_image, tex_options);
        let effective_bytes = byte_size.max(width * height * 4);
        let dominant_color = Some(extract_ambient_color(width, height, &rgba));
        let (avg_luma, avg_sat) = extract_opaque_logo_metrics(width, height, &rgba);

        if let Some(old) = self.entries.insert(
            key,
            TextureEntry {
                handle,
                size: [width as u32, height as u32],
                byte_size: effective_bytes,
                last_used_frame: self.current_frame,
                dominant_color,
                avg_luma,
                avg_sat,
            },
        ) {
            self.total_bytes = self.total_bytes.saturating_sub(old.byte_size);
        }
        self.total_bytes = self.total_bytes.saturating_add(effective_bytes);
        self.evict_lru_if_needed();
    }

    /// Drain up to `max_per_frame` decoded textures onto GPU to preserve 120Hz frame budget.
    pub fn drain_uploads(
        &mut self,
        ctx: &Context,
        pending_uploads: &mut VecDeque<PendingTextureUpload>,
        max_per_frame: usize,
    ) -> usize {
        let limit = max_per_frame.max(1);
        let mut uploaded = 0usize;
        while uploaded < limit {
            let Some(item) = pending_uploads.pop_front() else {
                break;
            };
            self.on_texture_decoded(
                ctx,
                item.key,
                item.width,
                item.height,
                item.rgba,
                item.byte_size,
            );
            uploaded += 1;
        }
        if !pending_uploads.is_empty() {
            ctx.request_repaint();
        }
        uploaded
    }

    pub fn evict_lru_if_needed(&mut self) {
        if self.total_bytes <= self.max_bytes && self.entries.len() <= self.max_handles {
            return;
        }
        let protected_floor = self.current_frame.saturating_sub(2);
        let mut candidates: Vec<(String, u64, usize)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.last_used_frame < protected_floor)
            .map(|(k, entry)| (k.clone(), entry.last_used_frame, entry.byte_size))
            .collect();

        candidates.sort_by_key(|(_, frame, _)| *frame);

        for (key, _, bytes) in candidates {
            if self.total_bytes <= self.max_bytes && self.entries.len() <= self.max_handles {
                break;
            }
            if self.entries.remove(&key).is_some() {
                self.total_bytes = self.total_bytes.saturating_sub(bytes);
                if let Ok(mut guard) = self.seek_crop_uvs.lock() {
                    guard.remove(&key);
                }
            }
        }
    }

    pub fn clear_server(&mut self, server_id: &str) {
        let prefix = format!("{server_id}:");
        let mut removed_bytes = 0usize;
        self.entries.retain(|k, entry| {
            let drop_it = k.starts_with(&prefix);
            if drop_it {
                removed_bytes = removed_bytes.saturating_add(entry.byte_size);
            }
            !drop_it
        });
        self.total_bytes = self.total_bytes.saturating_sub(removed_bytes);
        self.pending.retain(|k| !k.starts_with(&prefix));
        self.failed_until.retain(|k, _| !k.starts_with(&prefix));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.pending.clear();
        self.failed_until.clear();
        if let Ok(mut guard) = self.seek_crop_uvs.lock() {
            guard.clear();
        }
        self.total_bytes = 0;
    }
}

/// Sample up to a `16x16` grid across an RGBA buffer and return a desaturated,
/// luminance-clamped ambient tint (`55%` extracted color + `45%` neutral `#808088`, `[48, 220]`).
pub fn extract_ambient_color(width: usize, height: usize, rgba: &[u8]) -> Color32 {
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return Color32::from_rgb(128, 128, 136);
    }

    let grid_x = width.min(16);
    let grid_y = height.min(16);

    let mut sum_r = 0.0_f32;
    let mut sum_g = 0.0_f32;
    let mut sum_b = 0.0_f32;
    let mut weight_sum = 0.0_f32;

    let mut fb_r = 0.0_f32;
    let mut fb_g = 0.0_f32;
    let mut fb_b = 0.0_f32;
    let mut fb_count = 0.0_f32;

    for gy in 0..grid_y {
        let py = ((gy * 2 + 1) * height) / (grid_y * 2);
        let y = py.min(height - 1);
        for gx in 0..grid_x {
            let px = ((gx * 2 + 1) * width) / (grid_x * 2);
            let x = px.min(width - 1);
            let idx = (y * width + x) * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            let a = rgba[idx + 3];

            if a < 32 {
                continue;
            }

            fb_r += r as f32;
            fb_g += g as f32;
            fb_b += b as f32;
            fb_count += 1.0;

            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            if max_c < 28 || min_c > 235 {
                continue;
            }

            let sat = (max_c - min_c) as f32 / (max_c.max(1) as f32);
            let w = 1.0 + sat * 1.5;
            sum_r += r as f32 * w;
            sum_g += g as f32 * w;
            sum_b += b as f32 * w;
            weight_sum += w;
        }
    }

    let (base_r, base_g, base_b) = if weight_sum > 0.0 {
        (
            sum_r / weight_sum,
            sum_g / weight_sum,
            sum_b / weight_sum,
        )
    } else if fb_count > 0.0 {
        (fb_r / fb_count, fb_g / fb_count, fb_b / fb_count)
    } else {
        (128.0, 128.0, 136.0)
    };

    let blend = |v: f32, neutral: f32| -> u8 {
        (v * 0.55 + neutral * 0.45)
            .round()
            .clamp(48.0, 220.0) as u8
    };

    Color32::from_rgb(
        blend(base_r, 128.0),
        blend(base_g, 128.0),
        blend(base_b, 136.0),
    )
}

/// Compute average Rec.709 relative luminance and average HSV saturation over opaque pixels (`alpha >= 64`).
/// Returns `(0.0, 0.0)` when the buffer has no opaque pixels.
pub fn extract_opaque_logo_metrics(width: usize, height: usize, rgba: &[u8]) -> (f32, f32) {
    let total_pixels = width.saturating_mul(height);
    if total_pixels == 0 || rgba.len() < total_pixels * 4 {
        return (0.0, 0.0);
    }

    let step = if total_pixels > 262_144 {
        (total_pixels / 65_536).max(1)
    } else {
        1
    };

    let mut luma_sum = 0.0_f64;
    let mut sat_sum = 0.0_f64;
    let mut count = 0_u64;

    let mut idx = 0usize;
    while idx < total_pixels {
        let base = idx * 4;
        let a = rgba[base + 3];
        if a >= 64 {
            let r = rgba[base] as f64 / 255.0;
            let g = rgba[base + 1] as f64 / 255.0;
            let b = rgba[base + 2] as f64 / 255.0;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let sat = if max_c > 1e-6 {
                (max_c - min_c) / max_c
            } else {
                0.0
            };
            luma_sum += luma;
            sat_sum += sat;
            count += 1;
        }
        idx += step;
    }

    if count == 0 {
        (0.0, 0.0)
    } else {
        ((luma_sum / count as f64) as f32, (sat_sum / count as f64) as f32)
    }
}

/// Convert `[u0, v0, u1, v1]` normalized crop coordinates (e.g., from `SeekFrameData::crop_uv`)
/// into an `egui::Rect` suitable for `egui::Image::uv(...)`.
#[inline]
pub fn crop_uv_rect(uv: [f32; 4]) -> Rect {
    Rect::from_min_max(
        pos2(uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)),
        pos2(uv[2].clamp(0.0, 1.0), uv[3].clamp(0.0, 1.0)),
    )
}

/// Compute center-crop ("object-cover") UV rect when fitting a texture of `tex_size`
/// inside a target rectangle of `target_size`.
pub fn cover_uv_rect(tex_size: [u32; 2], target_size: egui::Vec2) -> Rect {
    if tex_size[0] == 0 || tex_size[1] == 0 || target_size.x <= 0.0 || target_size.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let tex_aspect = tex_size[0] as f32 / tex_size[1] as f32;
    let dst_aspect = target_size.x / target_size.y;
    if (tex_aspect - dst_aspect).abs() < 0.01 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    if tex_aspect > dst_aspect {
        let visible_w = dst_aspect / tex_aspect;
        let pad_u = (1.0 - visible_w) * 0.5;
        Rect::from_min_max(pos2(pad_u, 0.0), pos2(1.0 - pad_u, 1.0))
    } else {
        let visible_h = tex_aspect / dst_aspect;
        let pad_v = (1.0 - visible_h) * 0.5;
        Rect::from_min_max(pos2(0.0, pad_v), pos2(1.0, 1.0 - pad_v))
    }
}

/// Clean transparent `:Logo:` RGBA buffers in premultiplied space:
/// 1. Zeroes RGB on `alpha == 0` texels so straight-alpha transparent white `[255,255,255,0]`
///    never bleeds bright fringes during resampling;
/// 2. Pre-downsamples oversized logos (`> 800x320`) in true premultiplied-alpha Gaussian space
///    (non-negative kernel weights = zero ringing halos on high-contrast calligraphy strokes).
pub fn prepare_logo_rgba(width: u32, height: u32, mut raw: Vec<u8>) -> (usize, usize, Vec<u8>) {
    if width == 0 || height == 0 || raw.len() != (width as usize) * (height as usize) * 4 {
        return (width as usize, height as usize, raw);
    }

    for px in raw.chunks_exact_mut(4) {
        if px[3] == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        }
    }

    const MAX_LOGO_W: u32 = 800;
    const MAX_LOGO_H: u32 = 320;
    if width <= MAX_LOGO_W && height <= MAX_LOGO_H {
        return (width as usize, height as usize, raw);
    }

    // Convert to premultiplied RGBA8 before Gaussian downsampling so semi-transparent edges
    // never blend with transparent background RGB values.
    for px in raw.chunks_exact_mut(4) {
        let a = px[3] as u32;
        px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
        px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
        px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
    }

    let Some(premult_img) = image::RgbaImage::from_raw(width, height, raw) else {
        return (0, 0, Vec::new());
    };
    let scale = (MAX_LOGO_W as f32 / width as f32).min(MAX_LOGO_H as f32 / height as f32);
    let dst_w = ((width as f32 * scale).round() as u32).max(1);
    let dst_h = ((height as f32 * scale).round() as u32).max(1);
    let resized = image::imageops::resize(
        &premult_img,
        dst_w,
        dst_h,
        image::imageops::FilterType::Gaussian,
    );

    // Un-premultiply back for `ColorImage::from_rgba_unmultiplied` (which premultiplies once on upload).
    let mut out = resized.into_raw();
    for px in out.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            px[0] = ((px[0] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a / 2) / a).min(255) as u8;
        }
    }
    (dst_w as usize, dst_h as usize, out)
}

async fn decode_and_emit(key: String, bytes: Vec<u8>, bus: CoreEventBus) {
    let is_logo = key.contains(":Logo:");
    let decoded = tokio::task::spawn_blocking(move || {
        let img = image::load_from_memory(&bytes).ok()?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let raw = rgba.into_raw();
        let (final_w, final_h, final_raw) = if is_logo {
            prepare_logo_rgba(w, h, raw)
        } else {
            (w as usize, h as usize, raw)
        };
        if final_w == 0 || final_h == 0 {
            return None;
        }
        let byte_size = final_raw.len();
        Some((final_w, final_h, final_raw, byte_size))
    })
    .await
    .ok()
    .flatten();

    match decoded {
        Some((width, height, rgba, byte_size)) => {
            bus.emit(CoreEvent::TextureDecoded {
                key,
                width,
                height,
                rgba,
                byte_size,
            });
        }
        None => emit_decode_failure(key, bus),
    }
}

fn emit_decode_failure(key: String, bus: CoreEventBus) {
    bus.emit(CoreEvent::TextureDecoded {
        key,
        width: 0,
        height: 0,
        rgba: Vec::new(),
        byte_size: 0,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_eviction_never_evicts_recent_three_frames() {
        let ctx = Context::default();
        let mut cache = TextureCache::new(16 * 1024 * 1024, 3);
        cache.max_handles = 2;

        // Frame 10: insert 2 textures
        for _ in 0..9 {
            cache.begin_frame();
        }
        cache.on_texture_decoded(&ctx, "old".into(), 2, 2, vec![255; 16], 16);

        // Advance to frame 15 -> "old" is outside [13..=15]
        for _ in 0..5 {
            cache.begin_frame();
        }
        cache.on_texture_decoded(&ctx, "recent1".into(), 2, 2, vec![255; 16], 16);
        cache.begin_frame();
        cache.on_texture_decoded(&ctx, "recent2".into(), 2, 2, vec![255; 16], 16);

        // Verify "old" (outside frame - 2..=frame) was evicted while recent1/recent2 stayed.
        assert!(cache.entries.contains_key("recent1"));
        assert!(cache.entries.contains_key("recent2"));
        assert!(!cache.entries.contains_key("old"));

        // Now test protection: when all entries are within frame - 2..=frame, none are evicted.
        cache.begin_frame();
        cache.on_texture_decoded(&ctx, "recent3".into(), 2, 2, vec![255; 16], 16);
        assert!(cache.entries.contains_key("recent1"));
        assert!(cache.entries.contains_key("recent2"));
        assert!(cache.entries.contains_key("recent3"));
    }

    #[test]
    fn cover_uv_crops_wider_and_taller_aspects() {
        let wide = cover_uv_rect([1920, 1080], egui::vec2(200.0, 300.0));
        assert!(wide.min.x > 0.25 && wide.max.x < 0.75);
        assert_eq!(wide.min.y, 0.0);

        let tall = cover_uv_rect([400, 600], egui::vec2(320.0, 180.0));
        assert_eq!(tall.min.x, 0.0);
        assert!(tall.min.y > 0.25 && tall.max.y < 0.75);
    }

    #[test]
    fn extract_ambient_color_desaturates_and_clamps_and_handles_monochrome() {
        // Pure neon red (255, 0, 0) -> 0.55 * 255 + 0.45 * 128 = 197.85 -> 198,
        // G: 0.55 * 0 + 0.45 * 128 = 57.6 -> 58, B: 0.55 * 0 + 0.45 * 136 = 61.2 -> 61
        let neon_red = vec![255, 0, 0, 255].repeat(16 * 16);
        let c = extract_ambient_color(16, 16, &neon_red);
        assert_eq!(c, Color32::from_rgb(198, 58, 61));
        assert!(c.r() <= 220 && c.g() >= 48 && c.b() >= 48);

        // Pure black fallback -> 0.55 * 0 + 0.45 * 128 = 57.6 -> 58
        let all_black = vec![0, 0, 0, 255].repeat(8 * 8);
        let c_black = extract_ambient_color(8, 8, &all_black);
        assert!(c_black.r() >= 48 && c_black.g() >= 48 && c_black.b() >= 48);

        // Pure white fallback -> 0.55 * 255 + 0.45 * 136 = 201
        let all_white = vec![255, 255, 255, 255].repeat(8 * 8);
        let c_white = extract_ambient_color(8, 8, &all_white);
        assert!(c_white.r() <= 220 && c_white.g() <= 220 && c_white.b() <= 220);
    }

    #[test]
    fn get_dominant_color_for_item_prefers_backdrop_and_falls_back_to_series() {
        let ctx = Context::default();
        let mut cache = TextureCache::default();

        let series_backdrop_key =
            TextureCache::emby_image_key("srv1", "series-10", "Backdrop", "maxWidth=1280&tag=a");
        let ep_primary_key =
            TextureCache::emby_image_key("srv1", "ep-20", "Primary", "maxWidth=400&tag=b");
        let ep_backdrop_key =
            TextureCache::emby_image_key("srv1", "ep-20", "Backdrop", "maxWidth=1280&tag=c");

        let blue_rgba = vec![40, 120, 220, 255].repeat(4 * 4);
        let green_rgba = vec![40, 200, 90, 255].repeat(4 * 4);
        let amber_rgba = vec![220, 140, 40, 255].repeat(4 * 4);

        cache.on_texture_decoded(&ctx, series_backdrop_key.clone(), 4, 4, blue_rgba, 64);
        cache.on_texture_decoded(&ctx, ep_primary_key.clone(), 4, 4, green_rgba, 64);

        let series_col = cache.get_dominant_color(&series_backdrop_key).unwrap();
        let ep_primary_col = cache.get_dominant_color(&ep_primary_key).unwrap();
        let ep_primary_id = cache.get(&ep_primary_key).unwrap();
        assert_eq!(cache.get_dominant_color_by_id(ep_primary_id), Some(ep_primary_col));

        // Episode without Backdrop uses Episode Primary before Series Backdrop
        assert_eq!(
            cache.get_dominant_color_for_item("srv1", "ep-20", Some("series-10")),
            Some(ep_primary_col)
        );
        // Episode without any own images falls back to Series Backdrop
        assert_eq!(
            cache.get_dominant_color_for_item("srv1", "ep-99", Some("series-10")),
            Some(series_col)
        );

        // Adding Episode Backdrop takes priority over Episode Primary
        cache.on_texture_decoded(&ctx, ep_backdrop_key.clone(), 4, 4, amber_rgba, 64);
        let ep_backdrop_col = cache.get_dominant_color(&ep_backdrop_key).unwrap();
        assert_eq!(
            cache.get_dominant_color_for_item("srv1", "ep-20", Some("series-10")),
            Some(ep_backdrop_col)
        );
    }

    #[test]
    fn get_with_logo_metrics_distinguishes_white_and_colored_logos_on_transparent_bg() {
        let ctx = Context::default();
        let mut cache = TextureCache::default();

        // 8x8 white logo on transparent background (mostly alpha=0, a quarter pure white alpha=255)
        let mut white_logo = vec![0u8; 8 * 8 * 4];
        for i in 0..16 {
            let off = i * 4;
            white_logo[off] = 248;
            white_logo[off + 1] = 248;
            white_logo[off + 2] = 250;
            white_logo[off + 3] = 255;
        }
        // Add low-alpha fringes (a < 64) in bright red that must be ignored
        for i in 16..24 {
            let off = i * 4;
            white_logo[off] = 255;
            white_logo[off + 1] = 0;
            white_logo[off + 2] = 0;
            white_logo[off + 3] = 30;
        }
        let white_key = TextureCache::emby_image_key("srv1", "ser-eva", "Logo", "tag=w&format=Png");
        cache.on_texture_decoded(&ctx, white_key.clone(), 8, 8, white_logo, 256);

        let (_id_w, size_w, luma_w, sat_w) = cache.get_with_logo_metrics(&white_key).unwrap();
        assert_eq!(size_w, [8, 8]);
        assert!(luma_w > 0.90, "expected high luma for white logo, got {luma_w}");
        assert!(sat_w < 0.05, "expected low saturation for white logo, got {sat_w}");

        // 8x8 bright gold/orange colored logo on transparent background
        let mut colored_logo = vec![0u8; 8 * 8 * 4];
        for i in 0..16 {
            let off = i * 4;
            colored_logo[off] = 250;
            colored_logo[off + 1] = 200;
            colored_logo[off + 2] = 50;
            colored_logo[off + 3] = 220;
        }
        let color_key = TextureCache::emby_image_key("srv1", "mov-gold", "Logo", "tag=c&format=Png");
        cache.on_texture_decoded(&ctx, color_key.clone(), 8, 8, colored_logo, 256);

        let (_id_c, size_c, luma_c, sat_c) = cache.get_with_logo_metrics(&color_key).unwrap();
        assert_eq!(size_c, [8, 8]);
        assert!(luma_c > 0.62, "expected high luma for bright colored logo, got {luma_c}");
        assert!(sat_c > 0.70, "expected high saturation for colored logo, got {sat_c}");

        // Fully transparent image yields (0.0, 0.0)
        let empty_rgba = vec![0u8; 4 * 4 * 4];
        assert_eq!(extract_opaque_logo_metrics(4, 4, &empty_rgba), (0.0, 0.0));
        assert!(cache.get_with_logo_metrics("missing").is_none());
    }
}
