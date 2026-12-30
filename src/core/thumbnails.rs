use crate::core::emby::{
    build_emby_headers, extract_known_hosts, is_distinct_origin, normalize_base_url,
    redact_urls_and_sensitive, send_single_emby_request,
};
use crate::core::http_pool::{HttpPool, RedirectMode};
use crate::core::mpv_engine::{self, MpvEngine};
use crate::core::store::{ConfigStore, ServerProfile};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, CONTENT_LENGTH, CONTENT_RANGE, LOCATION, RANGE,
};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

const BIF_MAGIC: &[u8; 8] = b"\x89BIF\r\n\x1a\n";
const RAM_FRAME_CACHE_CAP: usize = 256;
const RAM_SPRITE_CACHE_CAP: usize = 32;
const MAX_PROBE_CACHE_ENTRIES: usize = 16;
const DISK_FRAME_CACHE_MAX_BYTES: u64 = 128 * 1024 * 1024; // 128 MB
const RANGE_HEAD_TAIL_CACHE_BYTES: usize = 512 * 1024; // 512 KiB
const RANGE_BLOCK_SIZE: u64 = 256 * 1024; // 256 KiB aligned block cache
const RANGE_BLOCK_CACHE_MAX: usize = 16; // 4 MiB bounded LRU
const RANGE_MAX_SLICE_BYTES: u64 = 1024 * 1024; // 1 MiB slice cap (<= 2 MiB)

#[derive(Debug, Clone)]
pub struct SeekFrameData {
    pub bytes: Vec<u8>,
    pub crop_uv: Option<[f32; 4]>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PrepareSeekPreviewRequest {
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub media_source_id: Option<String>,
    #[serde(default)]
    pub stream_url: Option<String>,
    #[serde(default)]
    pub duration_sec: Option<f64>,
    #[serde(default)]
    pub resolved_headers_stripped: Option<bool>,
    #[serde(default)]
    pub trickplay: Option<Value>,
    #[serde(default)]
    pub bluray_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekPreviewPlan {
    pub session_key: String,
    pub mode: String, // "trickplay" | "bif" | "range_keyframe" | "none"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tile_height: Option<u32>,
    pub thumb_width: u32,
    pub thumb_height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_count: Option<u32>,
    pub debounce_ms: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeekThumbnailFrame {
    pub ready: bool,
    pub mode: String, // "trickplay" | "bif" | "range_keyframe"
    pub url: String,
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_x: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crop_y: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet_width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet_height: Option<u32>,
    pub timestamp_sec: f64,
}

#[derive(Debug, Clone)]
pub struct TrickplaySpec {
    pub width_key: u32,
    pub thumb_width: u32,
    pub thumb_height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub thumbnail_count: u32,
    pub interval_ms: u32,
}

#[derive(Debug, Clone)]
pub struct BifEntry {
    pub ts_ms: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct BifIndex {
    pub entries: Vec<BifEntry>,
    pub raw: Arc<Vec<u8>>,
}

impl BifIndex {
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() < 64 || &bytes[0..8] != BIF_MAGIC {
            return None;
        }
        let count = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
        if count == 0 || count > 200_000 {
            return None;
        }
        let sep_raw = u32::from_le_bytes(bytes[16..20].try_into().ok()?);
        let sep_ms = if sep_raw == 0 { 1000 } else { sep_raw };

        let table_bytes = (count + 1).checked_mul(8)?;
        let table_end = 64usize.checked_add(table_bytes)?;
        if table_end > bytes.len() {
            return None;
        }

        let mut pairs: Vec<(u32, usize)> = Vec::with_capacity(count + 1);
        for i in 0..=count {
            let base = 64 + i * 8;
            let raw_ts = u32::from_le_bytes(bytes[base..base + 4].try_into().ok()?);
            let off = u32::from_le_bytes(bytes[base + 4..base + 8].try_into().ok()?) as usize;
            if off > bytes.len() {
                return None;
            }
            pairs.push((raw_ts, off));
        }

        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let (raw_ts, start) = pairs[i];
            let (_, end) = pairs[i + 1];
            if end < start || start < table_end {
                return None;
            }
            entries.push(BifEntry {
                ts_ms: raw_ts.saturating_mul(sep_ms),
                start,
                end,
            });
        }
        if entries.is_empty() {
            return None;
        }
        Some(Self {
            entries,
            raw: Arc::new(bytes),
        })
    }

    pub fn lookup_index(&self, timestamp_sec: f64) -> usize {
        let target_ms = (timestamp_sec.max(0.0) * 1000.0).round() as u64;
        let target_u32 = target_ms.min(u32::MAX as u64) as u32;
        let pos = self.entries.partition_point(|e| e.ts_ms <= target_u32);
        pos.saturating_sub(1)
    }

    pub fn slice(&self, idx: usize) -> Option<&[u8]> {
        let entry = self.entries.get(idx)?;
        self.raw.get(entry.start..entry.end)
    }
}

fn select_trickplay_spec(
    trickplay_val: &Value,
    media_source_id: Option<&str>,
) -> Option<TrickplaySpec> {
    let obj = trickplay_val.as_object()?;
    if obj.is_empty() {
        return None;
    }

    let res_map = if let Some(msid) = media_source_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(m) = obj.get(msid).and_then(|v| v.as_object()) {
            m
        } else if obj
            .values()
            .any(|v| v.get("TileWidth").is_some() || v.get("Width").is_some())
        {
            obj
        } else {
            obj.values().find_map(|v| v.as_object())?
        }
    } else if obj
        .values()
        .any(|v| v.get("TileWidth").is_some() || v.get("Width").is_some())
    {
        obj
    } else {
        obj.values().find_map(|v| v.as_object())?
    };

    let mut candidates: Vec<TrickplaySpec> = Vec::new();
    for (k, v) in res_map {
        let Some(entry) = v.as_object() else {
            continue;
        };
        let key_w = k.parse::<u32>().unwrap_or(0);
        let width = entry
            .get("Width")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .unwrap_or(key_w);
        let height = entry
            .get("Height")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .unwrap_or_else(|| ((width as f64) * 9.0 / 16.0).round() as u32);
        let tile_width = entry
            .get("TileWidth")
            .and_then(|x| x.as_u64())
            .map(|x| x.max(1) as u32)
            .unwrap_or(10);
        let tile_height = entry
            .get("TileHeight")
            .and_then(|x| x.as_u64())
            .map(|x| x.max(1) as u32)
            .unwrap_or(10);
        let thumbnail_count = entry
            .get("ThumbnailCount")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .unwrap_or(0);
        let interval_ms = entry
            .get("Interval")
            .and_then(|x| x.as_u64())
            .map(|x| x.max(100) as u32)
            .unwrap_or(10_000);
        if width > 0 && height > 0 {
            candidates.push(TrickplaySpec {
                width_key: if key_w > 0 { key_w } else { width },
                thumb_width: width,
                thumb_height: height,
                tile_width,
                tile_height,
                thumbnail_count,
                interval_ms,
            });
        }
    }

    candidates.into_iter().min_by_key(|c| {
        let diff = c.thumb_width.abs_diff(320);
        let penalty = if c.thumb_width > 480 { 1000 } else { 0 };
        diff + penalty
    })
}

pub fn compute_trickplay_coords(
    spec: &TrickplaySpec,
    timestamp_sec: f64,
) -> (u32, u32, u32, u32, u32) {
    let mut tile_idx =
        ((timestamp_sec.max(0.0) * 1000.0) / spec.interval_ms.max(1) as f64).floor() as u32;
    if spec.thumbnail_count > 0 && tile_idx >= spec.thumbnail_count {
        tile_idx = spec.thumbnail_count - 1;
    }
    let tiles_per_sheet = (spec.tile_width.max(1)) * (spec.tile_height.max(1));
    let sheet_idx = tile_idx / tiles_per_sheet;
    let local_idx = tile_idx % tiles_per_sheet;
    let col = local_idx % spec.tile_width.max(1);
    let row = local_idx / spec.tile_width.max(1);
    let crop_x = col * spec.thumb_width;
    let crop_y = row * spec.thumb_height;
    let sheet_width = spec.tile_width.max(1) * spec.thumb_width;
    let sheet_height = spec.tile_height.max(1) * spec.thumb_height;
    (sheet_idx, crop_x, crop_y, sheet_width, sheet_height)
}

#[derive(Default)]
struct RamLruBytes {
    max_entries: usize,
    order: VecDeque<String>,
    map: HashMap<String, Vec<u8>>,
}

impl RamLruBytes {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<Vec<u8>> {
        let bytes = self.map.get(key)?.clone();
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
        Some(bytes)
    }

    fn insert(&mut self, key: String, bytes: Vec<u8>) {
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        } else if self.order.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, bytes);
    }

    fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }
}

struct ProbeCache {
    max_entries: usize,
    order: VecDeque<String>,
    map: HashMap<String, CachedProbeOutcome>,
}

impl ProbeCache {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            order: VecDeque::new(),
            map: HashMap::new(),
        }
    }

    fn get(&mut self, key: &str) -> Option<CachedProbeOutcome> {
        let val = self.map.get(key)?.clone();
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
        Some(val)
    }

    fn insert(&mut self, key: String, outcome: CachedProbeOutcome) {
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        } else if self.order.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, outcome);
    }

    fn clear_server(&mut self, server_id: &str) {
        let prefix = format!("{server_id}|");
        self.map.retain(|k, _| !k.starts_with(&prefix));
        self.order.retain(|k| !k.starts_with(&prefix));
    }

    fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }
}

struct RangeSourceState {
    target_url: String,
    client: Client,
    emby_headers: Vec<(String, String)>,
    resolved_headers_stripped: bool,
    origin_server_url: Option<String>,
    known_hosts: Vec<String>,
    total_size: AsyncMutex<Option<u64>>,
    head_cache: Mutex<Option<Vec<u8>>>,
    tail_cache: Mutex<Option<(u64, Vec<u8>)>>,
    block_cache: Mutex<(VecDeque<u64>, BTreeMap<u64, Vec<u8>>)>,
    range_requests_count: AtomicU64,
    range_bytes_fetched: AtomicU64,
}

enum SessionEngine {
    Trickplay {
        profile: ServerProfile,
        item_id: String,
        media_source_id: String,
        spec: TrickplaySpec,
    },
    Bif {
        index: BifIndex,
    },
    RangeKeyframe {
        stream_url: String,
        is_http: bool,
        range_state: Option<Arc<RangeSourceState>>,
    },
    None,
}

struct PreviewSession {
    session_key: String,
    session_hash: String,
    server_id: Option<String>,
    engine: SessionEngine,
    active_seq: AtomicU64,
    active_cancel: Mutex<Option<CancellationToken>>,
}

#[derive(Clone)]
enum CachedProbeOutcome {
    Bif(BifIndex),
    None,
}

pub struct ThumbnailManager {
    thumb_token: String,
    port: Mutex<Option<u16>>,
    bind_lock: AsyncMutex<()>,
    sessions: Arc<Mutex<HashMap<String, Arc<PreviewSession>>>>,
    probe_cache: Mutex<ProbeCache>,
    sprite_cache: Arc<Mutex<RamLruBytes>>,
    frame_cache: Arc<Mutex<RamLruBytes>>,
    config_dir: Mutex<PathBuf>,
    shutdown_token: CancellationToken,
}

impl Default for ThumbnailManager {
    fn default() -> Self {
        Self::with_config_dir(ConfigStore::resolve_config_dir())
    }
}

impl Drop for ThumbnailManager {
    fn drop(&mut self) {
        self.shutdown_token.cancel();
        if let Ok(guard) = self.sessions.lock() {
            for s in guard.values() {
                if let Ok(mut c) = s.active_cancel.lock() {
                    if let Some(tok) = c.take() {
                        tok.cancel();
                    }
                }
            }
        }
    }
}

fn sha256_short(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    let digest = h.finalize();
    let mut out = String::with_capacity(24);
    for b in &digest[..12] {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn quantize_sec(sec: f64) -> u64 {
    ((sec.max(0.0) / 2.0).round() * 2.0).max(0.0) as u64
}

fn get_pooled_channel_client(
    proxy_url: &str,
    allow_invalid_certs: bool,
    user_agent: &str,
    known_hosts: &[String],
) -> Result<Client, String> {
    let host_refs: Vec<&str> = known_hosts.iter().map(String::as_str).collect();
    let ua = if user_agent.trim().is_empty() {
        "SenPlayer/5.5.0"
    } else {
        user_agent.trim()
    };
    HttpPool::global()
        .client_for_custom(
            "thumb_range_bridge",
            proxy_url,
            allow_invalid_certs,
            RedirectMode::None,
            ua,
        )
        .map_err(|e| redact_urls_and_sensitive(&e, &host_refs))
}

fn prune_seek_thumbs_disk_lru(root_dir: &Path, max_bytes: u64) {
    if !root_dir.is_dir() {
        return;
    }
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    if let Ok(session_dirs) = fs::read_dir(root_dir) {
        for sd in session_dirs.flatten() {
            let sp = sd.path();
            if !sp.is_dir() {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&sp) {
                for ent in entries.flatten() {
                    let fp = ent.path();
                    if fp.is_file() {
                        if let Ok(meta) = ent.metadata() {
                            let len = meta.len();
                            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                            total = total.saturating_add(len);
                            files.push((fp, len, mtime));
                        }
                    }
                }
            }
        }
    }
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(_, _, t)| *t);
    for (fp, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&fp).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

impl ThumbnailManager {
    pub fn with_config_dir(config_dir: PathBuf) -> Self {
        Self {
            thumb_token: Uuid::new_v4().simple().to_string(),
            port: Mutex::new(None),
            bind_lock: AsyncMutex::new(()),
            sessions: Arc::new(Mutex::new(HashMap::new())),
            probe_cache: Mutex::new(ProbeCache::new(MAX_PROBE_CACHE_ENTRIES)),
            sprite_cache: Arc::new(Mutex::new(RamLruBytes::new(RAM_SPRITE_CACHE_CAP))),
            frame_cache: Arc::new(Mutex::new(RamLruBytes::new(RAM_FRAME_CACHE_CAP))),
            config_dir: Mutex::new(config_dir),
            shutdown_token: CancellationToken::new(),
        }
    }

    pub fn set_config_dir(&self, dir: PathBuf) {
        if let Ok(mut g) = self.config_dir.lock() {
            *g = dir;
        }
    }

    fn get_config_dir(&self) -> PathBuf {
        self.config_dir
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| ConfigStore::resolve_config_dir())
    }

    pub fn thumb_token(&self) -> &str {
        &self.thumb_token
    }

    pub async fn ensure_started(&self) -> Result<u16, String> {
        {
            let guard = self.port.lock().map_err(|_| "缩略图端口锁异常".to_string())?;
            if let Some(p) = *guard {
                return Ok(p);
            }
        }
        let _bind_guard = self.bind_lock.lock().await;
        {
            let guard = self.port.lock().map_err(|_| "缩略图端口锁异常".to_string())?;
            if let Some(p) = *guard {
                return Ok(p);
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("绑定缩略图本地端口失败: {e}"))?;
        let local_port = listener
            .local_addr()
            .map_err(|e| format!("读取缩略图本地端口失败: {e}"))?
            .port();
        {
            let mut guard = self.port.lock().map_err(|_| "缩略图端口锁异常".to_string())?;
            *guard = Some(local_port);
        }

        let token = self.thumb_token.clone();
        let sessions = self.sessions.clone();
        let sprite_cache = self.sprite_cache.clone();
        let frame_cache = self.frame_cache.clone();
        let config_dir = self.get_config_dir();
        let shutdown = self.shutdown_token.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    res = listener.accept() => {
                        let Ok((sock, _)) = res else {
                            break;
                        };
                        let tok_c = token.clone();
                        let sess_c = sessions.clone();
                        let spr_c = sprite_cache.clone();
                        let frm_c = frame_cache.clone();
                        let cfg_c = config_dir.clone();
                        let sd_c = shutdown.clone();
                        tokio::spawn(async move {
                            let _ = handle_thumb_http(
                                sock,
                                tok_c,
                                sess_c,
                                spr_c,
                                frm_c,
                                cfg_c,
                                sd_c,
                            )
                            .await;
                        });
                    }
                }
            }
        });

        Ok(local_port)
    }

    pub fn cancel_session(&self, session_key: &str) {
        if let Ok(guard) = self.sessions.lock() {
            if let Some(sess) = guard.get(session_key) {
                sess.active_seq.fetch_add(1, Ordering::SeqCst);
                if let Ok(mut c) = sess.active_cancel.lock() {
                    if let Some(tok) = c.take() {
                        tok.cancel();
                    }
                }
            }
        }
    }

    pub fn clear_server_sessions(&self, server_id: &str) {
        if let Ok(mut pc) = self.probe_cache.lock() {
            pc.clear_server(server_id);
        }
        if let Ok(mut guard) = self.sessions.lock() {
            guard.retain(|_, sess| {
                let belongs = sess.server_id.as_deref() == Some(server_id)
                    || match &sess.engine {
                        SessionEngine::Trickplay { profile, .. } => profile.id == server_id,
                        _ => false,
                    };
                if belongs {
                    sess.active_seq.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut c) = sess.active_cancel.lock() {
                        if let Some(tok) = c.take() {
                            tok.cancel();
                        }
                    }
                }
                !belongs
            });
        }
    }

    pub fn clear_all(&self) {
        if let Ok(mut pc) = self.probe_cache.lock() {
            pc.clear();
        }
        if let Ok(mut sc) = self.sprite_cache.lock() {
            sc.clear();
        }
        if let Ok(mut fc) = self.frame_cache.lock() {
            fc.clear();
        }
        if let Ok(mut guard) = self.sessions.lock() {
            for sess in guard.values() {
                sess.active_seq.fetch_add(1, Ordering::SeqCst);
                if let Ok(mut c) = sess.active_cancel.lock() {
                    if let Some(tok) = c.take() {
                        tok.cancel();
                    }
                }
            }
            guard.clear();
        }
    }

    pub fn get_range_metrics(&self, session_key: &str) -> Option<(u64, u64)> {
        let guard = self.sessions.lock().ok()?;
        let sess = guard.get(session_key)?;
        match &sess.engine {
            SessionEngine::RangeKeyframe {
                range_state: Some(rs),
                ..
            } => Some((
                rs.range_requests_count.load(Ordering::SeqCst),
                rs.range_bytes_fetched.load(Ordering::SeqCst),
            )),
            _ => None,
        }
    }

    pub async fn prepare_seek_preview(
        &self,
        store: &ConfigStore,
        req: PrepareSeekPreviewRequest,
    ) -> Result<SeekPreviewPlan, String> {
        let _port = self.ensure_started().await?;
        let debounce_ms = store
            .inner
            .lock()
            .map(|c| c.player_settings.seek_preview_debounce_ms.clamp(150, 1000))
            .unwrap_or(300);

        let sid_opt = req
            .server_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let item_id = req
            .item_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let msid = req
            .media_source_id
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let stream_url = req
            .stream_url
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .to_string();

        let session_raw = format!(
            "{}|{}|{}|{}",
            sid_opt.as_deref().unwrap_or("local"),
            item_id,
            msid,
            stream_url
        );
        let session_key = sha256_short(&session_raw);

        if let Ok(guard) = self.sessions.lock() {
            for (k, s) in guard.iter() {
                if k != &session_key {
                    s.active_seq.fetch_add(1, Ordering::SeqCst);
                    if let Ok(mut c) = s.active_cancel.lock() {
                        if let Some(tok) = c.take() {
                            tok.cancel();
                        }
                    }
                }
            }
        }

        let profile_opt = sid_opt
            .as_deref()
            .and_then(|sid| store.get_server(sid).ok());

        // 1. Blu-ray disc mode -> none cleanly
        if req
            .bluray_device
            .as_deref()
            .map(|d| !d.trim().is_empty())
            .unwrap_or(false)
            || stream_url.to_ascii_lowercase().starts_with("bd://")
        {
            let sess = Arc::new(PreviewSession {
                session_key: session_key.clone(),
                session_hash: session_key.clone(),
                server_id: sid_opt.clone(),
                engine: SessionEngine::None,
                active_seq: AtomicU64::new(0),
                active_cancel: Mutex::new(None),
            });
            self.store_session(sess);
            return Ok(SeekPreviewPlan {
                session_key,
                mode: "none".to_string(),
                interval_ms: None,
                tile_width: None,
                tile_height: None,
                thumb_width: 320,
                thumb_height: 180,
                thumbnail_count: None,
                debounce_ms: 0,
            });
        }

        // 2. Channel A (Trickplay JSON)
        if let (Some(ref profile), Some(ref tp)) = (&profile_opt, &req.trickplay) {
            if !item_id.is_empty() {
                if let Some(spec) = select_trickplay_spec(tp, Some(&msid)) {
                    let plan = SeekPreviewPlan {
                        session_key: session_key.clone(),
                        mode: "trickplay".to_string(),
                        interval_ms: Some(spec.interval_ms),
                        tile_width: Some(spec.tile_width),
                        tile_height: Some(spec.tile_height),
                        thumb_width: spec.thumb_width,
                        thumb_height: spec.thumb_height,
                        thumbnail_count: if spec.thumbnail_count > 0 {
                            Some(spec.thumbnail_count)
                        } else {
                            None
                        },
                        debounce_ms: 0,
                    };
                    let sess = Arc::new(PreviewSession {
                        session_key: session_key.clone(),
                        session_hash: session_key.clone(),
                        server_id: sid_opt.clone(),
                        engine: SessionEngine::Trickplay {
                            profile: profile.clone(),
                            item_id: item_id.clone(),
                            media_source_id: msid.clone(),
                            spec,
                        },
                        active_seq: AtomicU64::new(0),
                        active_cancel: Mutex::new(None),
                    });
                    self.store_session(sess);
                    return Ok(plan);
                }
            }
        }

        // 3. Channel A (.bif / ThumbnailSet probe)
        if let Some(ref profile) = profile_opt {
            if !item_id.is_empty() {
                let probe_key = format!("{}|{}|{}", profile.id, item_id, msid);
                let cached_probe = self
                    .probe_cache
                    .lock()
                    .ok()
                    .and_then(|mut g| g.get(&probe_key));
                let outcome = match cached_probe {
                    Some(c) => c,
                    None => {
                        let probed = probe_emby_bif(profile, &item_id, &msid).await;
                        if let Ok(mut g) = self.probe_cache.lock() {
                            g.insert(probe_key, probed.clone());
                        }
                        probed
                    }
                };
                if let CachedProbeOutcome::Bif(bif_idx) = outcome {
                    let count = bif_idx.entries.len() as u32;
                    let sess = Arc::new(PreviewSession {
                        session_key: session_key.clone(),
                        session_hash: session_key.clone(),
                        server_id: sid_opt.clone(),
                        engine: SessionEngine::Bif { index: bif_idx },
                        active_seq: AtomicU64::new(0),
                        active_cancel: Mutex::new(None),
                    });
                    self.store_session(sess);
                    return Ok(SeekPreviewPlan {
                        session_key,
                        mode: "bif".to_string(),
                        interval_ms: None,
                        tile_width: None,
                        tile_height: None,
                        thumb_width: 320,
                        thumb_height: 180,
                        thumbnail_count: Some(count),
                        debounce_ms: 0,
                    });
                }
            }
        }

        // 4. Channel B (Range Keyframe Extractor Fallback) with Origin Anti-Ban Guard
        let lower_url = stream_url.to_ascii_lowercase();
        let is_http = lower_url.starts_with("http://") || lower_url.starts_with("https://");
        if stream_url.is_empty() {
            let sess = Arc::new(PreviewSession {
                session_key: session_key.clone(),
                session_hash: session_key.clone(),
                server_id: sid_opt.clone(),
                engine: SessionEngine::None,
                active_seq: AtomicU64::new(0),
                active_cancel: Mutex::new(None),
            });
            self.store_session(sess);
            return Ok(SeekPreviewPlan {
                session_key,
                mode: "none".to_string(),
                interval_ms: None,
                tile_width: None,
                tile_height: None,
                thumb_width: 320,
                thumb_height: 180,
                thumbnail_count: None,
                debounce_ms: 0,
            });
        }

        if is_http {
            let headers_stripped = req.resolved_headers_stripped.unwrap_or(false);
            let is_origin_direct = if let Some(ref profile) = profile_opt {
                !headers_stripped && !is_distinct_origin(&stream_url, &profile.url)
            } else {
                false
            };

            if is_origin_direct {
                let sess = Arc::new(PreviewSession {
                    session_key: session_key.clone(),
                    session_hash: session_key.clone(),
                    server_id: sid_opt.clone(),
                    engine: SessionEngine::None,
                    active_seq: AtomicU64::new(0),
                    active_cancel: Mutex::new(None),
                });
                self.store_session(sess);
                return Ok(SeekPreviewPlan {
                    session_key,
                    mode: "none".to_string(),
                    interval_ms: None,
                    tile_width: None,
                    tile_height: None,
                    thumb_width: 320,
                    thumb_height: 180,
                    thumbnail_count: None,
                    debounce_ms: 0,
                });
            }

            let known_hosts = profile_opt
                .as_ref()
                .map(extract_known_hosts)
                .unwrap_or_default();
            let proxy_url = profile_opt
                .as_ref()
                .map(|p| p.proxy_url.as_str())
                .unwrap_or("");
            let allow_invalid = profile_opt
                .as_ref()
                .map(|p| p.allow_invalid_certs)
                .unwrap_or(false);
            let ua = profile_opt
                .as_ref()
                .map(|p| p.user_agent.as_str())
                .unwrap_or("SenPlayer/5.5.0");
            let client =
                get_pooled_channel_client(proxy_url, allow_invalid, ua, &known_hosts)?;

            let emby_headers = if !headers_stripped {
                if let Some(ref p) = profile_opt {
                    build_emby_headers(p)
                        .map(|hm| {
                            hm.iter()
                                .filter_map(|(k, v)| {
                                    v.to_str()
                                        .ok()
                                        .map(|vs| (k.as_str().to_string(), vs.to_string()))
                                })
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };

            let rs = Arc::new(RangeSourceState {
                target_url: stream_url.clone(),
                client,
                emby_headers,
                resolved_headers_stripped: headers_stripped,
                origin_server_url: profile_opt.as_ref().map(|p| p.url.clone()),
                known_hosts,
                total_size: AsyncMutex::new(None),
                head_cache: Mutex::new(None),
                tail_cache: Mutex::new(None),
                block_cache: Mutex::new((VecDeque::new(), BTreeMap::new())),
                range_requests_count: AtomicU64::new(0),
                range_bytes_fetched: AtomicU64::new(0),
            });

            let sess = Arc::new(PreviewSession {
                session_key: session_key.clone(),
                session_hash: session_key.clone(),
                server_id: sid_opt.clone(),
                engine: SessionEngine::RangeKeyframe {
                    stream_url,
                    is_http: true,
                    range_state: Some(rs),
                },
                active_seq: AtomicU64::new(0),
                active_cancel: Mutex::new(None),
            });
            self.store_session(sess);
        } else {
            let sess = Arc::new(PreviewSession {
                session_key: session_key.clone(),
                session_hash: session_key.clone(),
                server_id: sid_opt.clone(),
                engine: SessionEngine::RangeKeyframe {
                    stream_url,
                    is_http: false,
                    range_state: None,
                },
                active_seq: AtomicU64::new(0),
                active_cancel: Mutex::new(None),
            });
            self.store_session(sess);
        }

        Ok(SeekPreviewPlan {
            session_key,
            mode: "range_keyframe".to_string(),
            interval_ms: None,
            tile_width: None,
            tile_height: None,
            thumb_width: 320,
            thumb_height: 180,
            thumbnail_count: None,
            debounce_ms,
        })
    }

    fn store_session(&self, sess: Arc<PreviewSession>) {
        if let Ok(mut guard) = self.sessions.lock() {
            if guard.len() > 16 {
                let key_keep = sess.session_key.clone();
                guard.retain(|k, _| k == &key_keep);
            }
            guard.insert(sess.session_key.clone(), sess);
        }
    }

    /// Direct in-process helper for egui `SeekPreviewPopover`: returns decoded image bytes
    /// (Trickplay sprite sheet with normalized `crop_uv`, BIF slice, or Range-extracted JPEG)
    /// without going through local HTTP loopback.
    pub async fn fetch_seek_frame_bytes(
        &self,
        session_key: &str,
        timestamp_sec: f64,
    ) -> Result<SeekFrameData, String> {
        let sess = {
            let guard = self
                .sessions
                .lock()
                .map_err(|_| "缩略图会话锁异常".to_string())?;
            guard
                .get(session_key)
                .cloned()
                .ok_or_else(|| "缩略图预览会话不存在".to_string())?
        };
        let sec = timestamp_sec.max(0.0);

        match &sess.engine {
            SessionEngine::None => Err("当前视频不支持进度条缩略图预览".to_string()),
            SessionEngine::Trickplay {
                profile,
                item_id,
                media_source_id,
                spec,
            } => {
                let (sheet_idx, crop_x, crop_y, sheet_width, sheet_height) =
                    compute_trickplay_coords(spec, sec);
                let cache_key = format!("{session_key}:{sheet_idx}");
                let cached = self
                    .sprite_cache
                    .lock()
                    .ok()
                    .and_then(|mut c| c.get(&cache_key));
                let bytes = match cached {
                    Some(b) => b,
                    None => {
                        let fetched = fetch_trickplay_sprite(
                            profile,
                            item_id,
                            media_source_id,
                            spec.width_key,
                            sheet_idx,
                        )
                        .await?;
                        if let Ok(mut c) = self.sprite_cache.lock() {
                            c.insert(cache_key, fetched.clone());
                        }
                        fetched
                    }
                };
                let sw = sheet_width.max(1) as f32;
                let sh = sheet_height.max(1) as f32;
                let crop_uv = Some([
                    crop_x as f32 / sw,
                    crop_y as f32 / sh,
                    (crop_x + spec.thumb_width) as f32 / sw,
                    (crop_y + spec.thumb_height) as f32 / sh,
                ]);
                Ok(SeekFrameData {
                    bytes,
                    crop_uv,
                    width: spec.thumb_width,
                    height: spec.thumb_height,
                })
            }
            SessionEngine::Bif { index } => {
                let idx = index.lookup_index(sec);
                let slice = index
                    .slice(idx)
                    .ok_or_else(|| "BIF 缩略图索引越界".to_string())?;
                Ok(SeekFrameData {
                    bytes: slice.to_vec(),
                    crop_uv: None,
                    width: 320,
                    height: 180,
                })
            }
            SessionEngine::RangeKeyframe { .. } => {
                let frame = self.get_seek_thumbnail(None, session_key, sec).await?;
                if !frame.ready {
                    return Err("缩略图抽帧尚未完成".to_string());
                }
                let q_sec = quantize_sec(sec);
                let cache_key = format!("{session_key}:{q_sec}");
                if let Some(bytes) = self.frame_cache.lock().ok().and_then(|mut c| c.get(&cache_key))
                {
                    return Ok(SeekFrameData {
                        bytes,
                        crop_uv: None,
                        width: frame.width,
                        height: frame.height,
                    });
                }
                let disk_file = self
                    .get_config_dir()
                    .join("seek_thumbs")
                    .join(&sess.session_hash)
                    .join(format!("{q_sec}.jpg"));
                let bytes = fs::read(&disk_file)
                    .map_err(|_| "缩略图缓存读取失败".to_string())?;
                Ok(SeekFrameData {
                    bytes,
                    crop_uv: None,
                    width: frame.width,
                    height: frame.height,
                })
            }
        }
    }

    pub async fn get_seek_thumbnail(
        &self,
        app_mpv_bin: Option<PathBuf>,
        session_key: &str,
        timestamp_sec: f64,
    ) -> Result<SeekThumbnailFrame, String> {
        let port = self.ensure_started().await?;
        let sess = {
            let guard = self.sessions.lock().map_err(|_| "缩略图会话锁异常".to_string())?;
            guard
                .get(session_key)
                .cloned()
                .ok_or_else(|| "缩略图预览会话不存在".to_string())?
        };

        let sec = timestamp_sec.max(0.0);

        match &sess.engine {
            SessionEngine::None => Ok(SeekThumbnailFrame {
                ready: false,
                mode: "range_keyframe".to_string(),
                url: String::new(),
                width: 320,
                height: 180,
                crop_x: None,
                crop_y: None,
                sheet_width: None,
                sheet_height: None,
                timestamp_sec: sec,
            }),
            SessionEngine::Trickplay {
                profile,
                item_id,
                media_source_id,
                spec,
            } => {
                let (sheet_idx, crop_x, crop_y, sheet_width, sheet_height) =
                    compute_trickplay_coords(spec, sec);
                let cache_key = format!("{session_key}:{sheet_idx}");
                let hit = self
                    .sprite_cache
                    .lock()
                    .ok()
                    .and_then(|mut c| c.get(&cache_key));
                if hit.is_none() {
                    let bytes = fetch_trickplay_sprite(
                        profile,
                        item_id,
                        media_source_id,
                        spec.width_key,
                        sheet_idx,
                    )
                    .await?;
                    if let Ok(mut c) = self.sprite_cache.lock() {
                        c.insert(cache_key, bytes);
                    }
                }
                Ok(SeekThumbnailFrame {
                    ready: true,
                    mode: "trickplay".to_string(),
                    url: format!(
                        "http://127.0.0.1:{port}/{}/sprite/{session_key}/{sheet_idx}",
                        self.thumb_token
                    ),
                    width: spec.thumb_width,
                    height: spec.thumb_height,
                    crop_x: Some(crop_x),
                    crop_y: Some(crop_y),
                    sheet_width: Some(sheet_width),
                    sheet_height: Some(sheet_height),
                    timestamp_sec: sec,
                })
            }
            SessionEngine::Bif { index } => {
                let idx = index.lookup_index(sec);
                Ok(SeekThumbnailFrame {
                    ready: true,
                    mode: "bif".to_string(),
                    url: format!(
                        "http://127.0.0.1:{port}/{}/bif/{session_key}/{idx}",
                        self.thumb_token
                    ),
                    width: 320,
                    height: 180,
                    crop_x: Some(0),
                    crop_y: Some(0),
                    sheet_width: None,
                    sheet_height: None,
                    timestamp_sec: sec,
                })
            }
            SessionEngine::RangeKeyframe {
                stream_url,
                is_http,
                ..
            } => {
                let q_sec = quantize_sec(sec);
                let cache_key = format!("{session_key}:{q_sec}");

                // Tier 1 RAM LRU check
                if let Ok(mut fc) = self.frame_cache.lock() {
                    if fc.get(&cache_key).is_some() {
                        return Ok(SeekThumbnailFrame {
                            ready: true,
                            mode: "range_keyframe".to_string(),
                            url: format!(
                                "http://127.0.0.1:{port}/{}/frame/{session_key}/{q_sec}",
                                self.thumb_token
                            ),
                            width: 320,
                            height: 180,
                            crop_x: None,
                            crop_y: None,
                            sheet_width: None,
                            sheet_height: None,
                            timestamp_sec: sec,
                        });
                    }
                }

                // Tier 2 Disk LRU check
                let config_dir = self.get_config_dir();
                let thumbs_root = config_dir.join("seek_thumbs");
                let session_dir = thumbs_root.join(&sess.session_hash);
                let disk_file = session_dir.join(format!("{q_sec}.jpg"));
                if let Ok(bytes) = fs::read(&disk_file) {
                    if !bytes.is_empty() {
                        if let Ok(mut fc) = self.frame_cache.lock() {
                            fc.insert(cache_key, bytes);
                        }
                        return Ok(SeekThumbnailFrame {
                            ready: true,
                            mode: "range_keyframe".to_string(),
                            url: format!(
                                "http://127.0.0.1:{port}/{}/frame/{session_key}/{q_sec}",
                                self.thumb_token
                            ),
                            width: 320,
                            height: 180,
                            crop_x: None,
                            crop_y: None,
                            sheet_width: None,
                            sheet_height: None,
                            timestamp_sec: sec,
                        });
                    }
                }

                // Cancel previous in-flight extraction on this session
                let my_seq = sess.active_seq.fetch_add(1, Ordering::SeqCst) + 1;
                let cancel_tok = self.shutdown_token.child_token();
                {
                    if let Ok(mut c) = sess.active_cancel.lock() {
                        if let Some(prev) = c.replace(cancel_tok.clone()) {
                            prev.cancel();
                        }
                    }
                }

                let mpv_bin = match app_mpv_bin {
                    Some(p) if p.is_file() => p,
                    _ => MpvEngine::find_mpv_binary()?,
                };

                let src_for_mpv = if *is_http {
                    let ext = Url::parse(stream_url)
                        .ok()
                        .and_then(|u| {
                            u.path_segments()
                                .and_then(|mut s| s.rfind(|p| !p.is_empty()))
                                .and_then(|last| {
                                    Path::new(last)
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .map(|e| e.to_ascii_lowercase())
                                })
                        })
                        .filter(|e| !e.is_empty() && e.len() <= 8)
                        .unwrap_or_else(|| "mkv".to_string());
                    format!(
                        "http://127.0.0.1:{port}/{}/range-src/{session_key}/media.{ext}",
                        self.thumb_token
                    )
                } else {
                    stream_url.clone()
                };

                let job_dir = thumbs_root.join(format!("tmp_{}", Uuid::new_v4().simple()));
                fs::create_dir_all(&job_dir)
                    .map_err(|e| format!("创建抽帧临时目录失败: {e}"))?;

                let extracted = run_mpv_keyframe_extract(
                    &mpv_bin,
                    &src_for_mpv,
                    &job_dir,
                    q_sec as f64,
                    &cancel_tok,
                )
                .await;

                let _ = fs::remove_dir_all(&job_dir);

                if cancel_tok.is_cancelled() || sess.active_seq.load(Ordering::SeqCst) != my_seq {
                    return Ok(SeekThumbnailFrame {
                        ready: false,
                        mode: "range_keyframe".to_string(),
                        url: String::new(),
                        width: 320,
                        height: 180,
                        crop_x: None,
                        crop_y: None,
                        sheet_width: None,
                        sheet_height: None,
                        timestamp_sec: sec,
                    });
                }

                match extracted {
                    Ok(Some(jpeg_bytes)) if !jpeg_bytes.is_empty() => {
                        if let Ok(mut fc) = self.frame_cache.lock() {
                            fc.insert(cache_key, jpeg_bytes.clone());
                        }
                        if fs::create_dir_all(&session_dir).is_ok() {
                            let tmp_disk =
                                session_dir.join(format!("{q_sec}.{}.tmp", Uuid::new_v4().simple()));
                            if fs::write(&tmp_disk, &jpeg_bytes).is_ok() {
                                if fs::rename(&tmp_disk, &disk_file).is_err() {
                                    let _ = fs::remove_file(&tmp_disk);
                                }
                            }
                            prune_seek_thumbs_disk_lru(&thumbs_root, DISK_FRAME_CACHE_MAX_BYTES);
                        }
                        Ok(SeekThumbnailFrame {
                            ready: true,
                            mode: "range_keyframe".to_string(),
                            url: format!(
                                "http://127.0.0.1:{port}/{}/frame/{session_key}/{q_sec}",
                                self.thumb_token
                            ),
                            width: 320,
                            height: 180,
                            crop_x: None,
                            crop_y: None,
                            sheet_width: None,
                            sheet_height: None,
                            timestamp_sec: sec,
                        })
                    }
                    _ => Ok(SeekThumbnailFrame {
                        ready: false,
                        mode: "range_keyframe".to_string(),
                        url: String::new(),
                        width: 320,
                        height: 180,
                        crop_x: None,
                        crop_y: None,
                        sheet_width: None,
                        sheet_height: None,
                        timestamp_sec: sec,
                    }),
                }
            }
        }
    }
}

async fn probe_emby_bif(profile: &ServerProfile, item_id: &str, msid: &str) -> CachedProbeOutcome {
    let Ok(client) = HttpPool::global().client_for_server(profile, RedirectMode::Default) else {
        return CachedProbeOutcome::None;
    };
    let Ok(headers) = build_emby_headers(profile) else {
        return CachedProbeOutcome::None;
    };
    let base_url = normalize_base_url(&profile.url);
    if base_url.is_empty() {
        return CachedProbeOutcome::None;
    }

    let iid_enc = urlencoding::encode(item_id);
    let msid_enc = urlencoding::encode(msid);
    let candidates = [
        format!("/Videos/{iid_enc}/index.bif?MediaSourceId={msid_enc}&width=320"),
        format!("/Items/{iid_enc}/ThumbnailSet?MediaSourceId={msid_enc}&Width=320"),
    ];

    for path in candidates {
        if let Ok(Ok(resp)) = tokio::time::timeout(
            Duration::from_secs(3),
            send_single_emby_request(&client, &headers, &base_url, Method::GET, &path, &None),
        )
        .await
        {
            if resp.status().is_success() {
                if let Ok(bytes) = resp.bytes().await {
                    let vec = bytes.to_vec();
                    if vec.starts_with(BIF_MAGIC) {
                        if let Some(parsed) = BifIndex::parse(vec) {
                            return CachedProbeOutcome::Bif(parsed);
                        }
                    }
                }
            }
        }
    }

    CachedProbeOutcome::None
}

async fn fetch_trickplay_sprite(
    profile: &ServerProfile,
    item_id: &str,
    msid: &str,
    width: u32,
    sheet_idx: u32,
) -> Result<Vec<u8>, String> {
    let known_hosts = extract_known_hosts(profile);
    let host_refs: Vec<&str> = known_hosts.iter().map(String::as_str).collect();
    let client = HttpPool::global().client_for_server(profile, RedirectMode::Default)?;
    let headers = build_emby_headers(profile)?;
    let base_url = normalize_base_url(&profile.url);
    if base_url.is_empty() {
        return Err("服务器地址不能为空".to_string());
    }
    let iid_enc = urlencoding::encode(item_id);
    let mut path = format!("/Videos/{iid_enc}/Trickplay/{width}/{sheet_idx}.jpg");
    if !msid.trim().is_empty() {
        path.push_str(&format!("?mediaSourceId={}", urlencoding::encode(msid)));
    }
    let resp = tokio::time::timeout(
        Duration::from_secs(8),
        send_single_emby_request(&client, &headers, &base_url, Method::GET, &path, &None),
    )
    .await
    .map_err(|_| "获取 Trickplay 雪碧图超时".to_string())?
    .map_err(|e| redact_urls_and_sensitive(&e, &host_refs))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND && !msid.trim().is_empty() {
        let fallback_path = format!("/Videos/{iid_enc}/Trickplay/{width}/{sheet_idx}.jpg");
        let resp2 = tokio::time::timeout(
            Duration::from_secs(8),
            send_single_emby_request(
                &client,
                &headers,
                &base_url,
                Method::GET,
                &fallback_path,
                &None,
            ),
        )
        .await
        .map_err(|_| "获取 Trickplay 雪碧图超时".to_string())?
        .map_err(|e| redact_urls_and_sensitive(&e, &host_refs))?;
        if !resp2.status().is_success() {
            return Err(format!(
                "获取 Trickplay 雪碧图失败: HTTP {}",
                resp2.status().as_u16()
            ));
        }
        return resp2
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| redact_urls_and_sensitive(&format!("读取雪碧图失败: {e}"), &host_refs));
    }
    if !resp.status().is_success() {
        return Err(format!(
            "获取 Trickplay 雪碧图失败: HTTP {}",
            resp.status().as_u16()
        ));
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| redact_urls_and_sensitive(&format!("读取雪碧图失败: {e}"), &host_refs))
}

async fn run_mpv_keyframe_extract(
    mpv_bin: &Path,
    source_url: &str,
    job_dir: &Path,
    start_sec: f64,
    cancel_tok: &CancellationToken,
) -> Result<Option<Vec<u8>>, String> {
    let out_dir_str = job_dir.to_string_lossy().replace('\\', "/");
    let args = vec![
        "--no-config".to_string(),
        "--vo=image".to_string(),
        "--vo-image-format=jpg".to_string(),
        "--vo-image-jpeg-quality=80".to_string(),
        format!("--vo-image-outdir={out_dir_str}"),
        "--frames=1".to_string(),
        "--hr-seek=no".to_string(),
        format!("--start={start_sec:.2}"),
        "--vf=scale=320:180:force_original_aspect_ratio=decrease,pad=320:180:(ow-iw)/2:(oh-ih)/2:black".to_string(),
        "--ao=null".to_string(),
        "--aid=no".to_string(),
        "--sid=no".to_string(),
        "--no-sub".to_string(),
        "--cache=no".to_string(),
        "--demuxer-max-bytes=4MiB".to_string(),
        "--demuxer-readahead-secs=1".to_string(),
        "--stream-lavf-o=reconnect=0".to_string(),
        source_url.to_string(),
    ];

    let mut cmd = Command::new(mpv_bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动缩略图抽帧 MPV 失败: {e}"))?;
    #[cfg(windows)]
    let job_handle = mpv_engine::attach_kill_on_close_job(&child);

    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if cancel_tok.is_cancelled() || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            #[cfg(windows)]
            mpv_engine::close_job_handle(job_handle);
            return Ok(None);
        }
        match child.try_wait() {
            Ok(Some(_status)) => break,
            Ok(None) => {
                tokio::select! {
                    _ = cancel_tok.cancelled() => {
                        let _ = child.kill();
                        let _ = child.wait();
                        #[cfg(windows)]
                        mpv_engine::close_job_handle(job_handle);
                        return Ok(None);
                    }
                    _ = tokio::time::sleep(Duration::from_millis(25)) => {}
                }
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                #[cfg(windows)]
                mpv_engine::close_job_handle(job_handle);
                return Ok(None);
            }
        }
    }
    #[cfg(windows)]
    mpv_engine::close_job_handle(job_handle);

    let preferred = job_dir.join("00000001.jpg");
    if preferred.is_file() {
        if let Ok(bytes) = fs::read(&preferred) {
            if !bytes.is_empty() {
                return Ok(Some(bytes));
            }
        }
    }
    if let Ok(entries) = fs::read_dir(job_dir) {
        for ent in entries.flatten() {
            let p = ent.path();
            if p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("jpg"))
                    .unwrap_or(false)
            {
                if let Ok(bytes) = fs::read(&p) {
                    if !bytes.is_empty() {
                        return Ok(Some(bytes));
                    }
                }
            }
        }
    }

    Ok(None)
}

async fn write_thumb_http_response(
    socket: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: public, max-age=3600\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(header.as_bytes()).await;
    if !body.is_empty() {
        let _ = socket.write_all(body).await;
    }
}

async fn handle_thumb_http(
    mut socket: TcpStream,
    expected_token: String,
    sessions: Arc<Mutex<HashMap<String, Arc<PreviewSession>>>>,
    sprite_cache: Arc<Mutex<RamLruBytes>>,
    frame_cache: Arc<Mutex<RamLruBytes>>,
    config_dir: PathBuf,
    shutdown: CancellationToken,
) -> Result<(), String> {
    let mut raw = Vec::with_capacity(2048);
    let mut tmp = [0u8; 4096];
    loop {
        let n = tokio::select! {
            _ = shutdown.cancelled() => return Ok(()),
            res = socket.read(&mut tmp) => res.map_err(|e| e.to_string())?,
        };
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&tmp[..n]);
        if raw.windows(4).any(|w| w == b"\r\n\r\n") || raw.len() >= 32 * 1024 {
            break;
        }
    }

    let req_text = String::from_utf8_lossy(&raw);
    let mut lines = req_text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let path_only = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");

    let mut range_hdr: Option<String> = None;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_hdr = Some(v.trim().to_string());
            }
        }
    }

    let segs: Vec<&str> = path_only.trim_start_matches('/').split('/').collect();
    if segs.is_empty() || segs[0] != expected_token {
        write_thumb_http_response(&mut socket, 403, "Forbidden", "text/plain", b"Forbidden").await;
        return Ok(());
    }
    if segs.len() < 4 {
        write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Not Found").await;
        return Ok(());
    }

    let kind = segs[1];
    let session_key = segs[2];
    let item_arg = segs[3];

    let sess = {
        let guard = sessions.lock().map_err(|_| "会话锁异常".to_string())?;
        guard.get(session_key).cloned()
    };
    let Some(sess) = sess else {
        write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Session not found")
            .await;
        return Ok(());
    };

    match kind {
        "sprite" => {
            let sheet_idx = item_arg
                .split('.')
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let cache_key = format!("{session_key}:{sheet_idx}");
            let bytes = sprite_cache.lock().ok().and_then(|mut c| c.get(&cache_key));
            if let Some(b) = bytes {
                write_thumb_http_response(&mut socket, 200, "OK", "image/jpeg", &b).await;
            } else {
                write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Missing")
                    .await;
            }
        }
        "bif" => {
            let idx = item_arg
                .split('.')
                .next()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            if let SessionEngine::Bif { ref index } = sess.engine {
                if let Some(slice) = index.slice(idx) {
                    write_thumb_http_response(&mut socket, 200, "OK", "image/jpeg", slice).await;
                    return Ok(());
                }
            }
            write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Missing").await;
        }
        "frame" => {
            let q_sec = item_arg
                .split('.')
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let cache_key = format!("{session_key}:{q_sec}");
            if let Some(b) = frame_cache.lock().ok().and_then(|mut c| c.get(&cache_key)) {
                write_thumb_http_response(&mut socket, 200, "OK", "image/jpeg", &b).await;
                return Ok(());
            }
            let disk_file = config_dir
                .join("seek_thumbs")
                .join(&sess.session_hash)
                .join(format!("{q_sec}.jpg"));
            if let Ok(b) = fs::read(&disk_file) {
                if let Ok(mut fc) = frame_cache.lock() {
                    fc.insert(cache_key, b.clone());
                }
                write_thumb_http_response(&mut socket, 200, "OK", "image/jpeg", &b).await;
                return Ok(());
            }
            write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Missing").await;
        }
        "range-src" => {
            let SessionEngine::RangeKeyframe {
                range_state: Some(ref rs),
                ..
            } = sess.engine
            else {
                write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Not Found")
                    .await;
                return Ok(());
            };
            let cancel_tok = sess
                .active_cancel
                .lock()
                .ok()
                .and_then(|g| g.clone())
                .unwrap_or_else(|| shutdown.child_token());
            handle_range_bridge(
                &mut socket,
                rs,
                &method,
                range_hdr.as_deref(),
                &cancel_tok,
            )
            .await?;
        }
        _ => {
            write_thumb_http_response(&mut socket, 404, "Not Found", "text/plain", b"Not Found").await;
        }
    }

    Ok(())
}

fn build_bridge_headers(rs: &RangeSourceState, url: &str) -> HeaderMap {
    let mut map = HeaderMap::new();
    if rs.resolved_headers_stripped {
        return map;
    }
    let same_origin = rs
        .origin_server_url
        .as_deref()
        .map(|o| !is_distinct_origin(url, o))
        .unwrap_or(true);
    if !same_origin {
        return map;
    }
    for (k, v) in &rs.emby_headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(hn, hv);
        }
    }
    map
}

async fn bridge_upstream_request(
    rs: &RangeSourceState,
    method: Method,
    range_header: Option<&str>,
    cancel_tok: &CancellationToken,
) -> Result<reqwest::Response, String> {
    let host_refs: Vec<&str> = rs.known_hosts.iter().map(String::as_str).collect();
    let mut current_url = rs.target_url.clone();
    let mut stripped = rs.resolved_headers_stripped;
    let origin_ref = rs.origin_server_url.as_deref().unwrap_or(&rs.target_url);

    for hop in 0..5 {
        let headers = if stripped || (hop > 0 && is_distinct_origin(&current_url, origin_ref)) {
            stripped = true;
            HeaderMap::new()
        } else {
            build_bridge_headers(rs, &current_url)
        };
        let mut req = rs
            .client
            .request(method.clone(), &current_url)
            .timeout(Duration::from_secs(8))
            .headers(headers);
        if let Some(rng) = range_header {
            req = req.header(RANGE, rng);
        }
        rs.range_requests_count.fetch_add(1, Ordering::SeqCst);
        let resp = tokio::select! {
            _ = cancel_tok.cancelled() => return Err("cancelled".to_string()),
            r = req.send() => r.map_err(|e| redact_urls_and_sensitive(&format!("Range 桥请求失败: {e}"), &host_refs))?,
        };
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string());
            drop(resp);
            if let Some(loc_s) = loc {
                if let Ok(base_u) = Url::parse(&current_url) {
                    if let Ok(next_u) = base_u.join(&loc_s) {
                        let next_str = next_u.to_string();
                        if is_distinct_origin(&next_str, origin_ref) {
                            stripped = true;
                        }
                        current_url = next_str;
                        continue;
                    }
                }
            }
            return Err("Range 桥重定向无效".to_string());
        }
        return Ok(resp);
    }
    Err("Range 桥重定向次数过多".to_string())
}

async fn ensure_bridge_total_size(
    rs: &RangeSourceState,
    cancel_tok: &CancellationToken,
) -> Result<u64, String> {
    let mut guard = rs.total_size.lock().await;
    if let Some(sz) = *guard {
        return Ok(sz);
    }
    let mut total: Option<u64> = None;
    if let Ok(resp) = bridge_upstream_request(rs, Method::HEAD, None, cancel_tok).await {
        if resp.status().is_success() {
            total = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
        }
    }
    if total.unwrap_or(0) == 0 {
        let resp =
            bridge_upstream_request(rs, Method::GET, Some("bytes=0-0"), cancel_tok).await?;
        if let Some(cr) = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(slash) = cr.rfind('/') {
                total = cr[slash + 1..].trim().parse::<u64>().ok();
            }
        }
        if total.unwrap_or(0) == 0 {
            total = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
        }
        drop(resp);
    }
    let sz = total
        .filter(|&s| s > 0)
        .ok_or_else(|| "无法获取视频总大小".to_string())?;
    *guard = Some(sz);
    Ok(sz)
}

async fn fetch_upstream_range_bytes(
    rs: &RangeSourceState,
    start: u64,
    end: u64,
    cancel_tok: &CancellationToken,
) -> Result<Vec<u8>, String> {
    let rng = format!("bytes={start}-{end}");
    let mut resp = bridge_upstream_request(rs, Method::GET, Some(&rng), cancel_tok).await?;
    let status = resp.status();
    if status != reqwest::StatusCode::PARTIAL_CONTENT && !status.is_success() {
        return Err(format!("Range 桥上游返回 HTTP {}", status.as_u16()));
    }
    let expected = (end - start + 1) as usize;
    let mut buf = Vec::with_capacity(expected.min(RANGE_MAX_SLICE_BYTES as usize));
    loop {
        let chunk_res = tokio::select! {
            _ = cancel_tok.cancelled() => return Err("cancelled".to_string()),
            r = resp.chunk() => r,
        };
        match chunk_res {
            Ok(Some(bytes)) => {
                rs.range_bytes_fetched
                    .fetch_add(bytes.len() as u64, Ordering::SeqCst);
                buf.extend_from_slice(&bytes);
                if buf.len() >= expected {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                let host_refs: Vec<&str> = rs.known_hosts.iter().map(String::as_str).collect();
                return Err(redact_urls_and_sensitive(
                    &format!("Range 桥读取分片失败: {e}"),
                    &host_refs,
                ));
            }
        }
    }
    if buf.len() > expected {
        buf.truncate(expected);
    }
    Ok(buf)
}

fn record_streamed_blocks(rs: &RangeSourceState, stream_start: u64, captured: &[u8]) {
    if captured.is_empty() {
        return;
    }
    if stream_start == 0 {
        let head_len = captured.len().min(RANGE_HEAD_TAIL_CACHE_BYTES);
        if let Ok(mut g) = rs.head_cache.lock() {
            if g.as_ref().map(|v| v.len()).unwrap_or(0) < head_len {
                *g = Some(captured[..head_len].to_vec());
            }
        }
    }
    let stream_end = stream_start + captured.len() as u64;
    let first_block = stream_start.div_ceil(RANGE_BLOCK_SIZE);
    let last_block = stream_end / RANGE_BLOCK_SIZE;
    if last_block <= first_block {
        return;
    }
    if let Ok(mut bc) = rs.block_cache.lock() {
        for b_idx in first_block..last_block {
            let b_start = b_idx * RANGE_BLOCK_SIZE;
            let b_end = b_start + RANGE_BLOCK_SIZE;
            let off_s = (b_start - stream_start) as usize;
            let off_e = (b_end - stream_start) as usize;
            if off_e <= captured.len() {
                if bc.1.contains_key(&b_idx) {
                    bc.0.retain(|k| *k != b_idx);
                } else if bc.0.len() >= RANGE_BLOCK_CACHE_MAX {
                    if let Some(old) = bc.0.pop_front() {
                        bc.1.remove(&old);
                    }
                }
                bc.0.push_back(b_idx);
                bc.1.insert(b_idx, captured[off_s..off_e].to_vec());
            }
        }
    }
}

async fn stream_upstream_range_to_socket(
    socket: &mut TcpStream,
    rs: &RangeSourceState,
    start: u64,
    end: u64,
    cancel_tok: &CancellationToken,
) -> Result<(), String> {
    let rng = format!("bytes={start}-{end}");
    let mut resp = bridge_upstream_request(rs, Method::GET, Some(&rng), cancel_tok).await?;
    let status = resp.status();
    if status != reqwest::StatusCode::PARTIAL_CONTENT && !status.is_success() {
        return Err(format!("Range 桥上游返回 HTTP {}", status.as_u16()));
    }
    let expected = (end - start + 1) as usize;
    let mut sent = 0usize;
    let mut captured = Vec::with_capacity(expected.min(RANGE_MAX_SLICE_BYTES as usize));

    loop {
        let chunk_res = tokio::select! {
            _ = cancel_tok.cancelled() => return Err("cancelled".to_string()),
            r = resp.chunk() => r,
        };
        match chunk_res {
            Ok(Some(bytes)) => {
                rs.range_bytes_fetched
                    .fetch_add(bytes.len() as u64, Ordering::SeqCst);
                let remaining = expected.saturating_sub(sent);
                if remaining == 0 {
                    break;
                }
                let slice = if bytes.len() > remaining {
                    &bytes[..remaining]
                } else {
                    bytes.as_ref()
                };
                if captured.len() < RANGE_MAX_SLICE_BYTES as usize {
                    captured.extend_from_slice(slice);
                }
                if socket.write_all(slice).await.is_err() {
                    record_streamed_blocks(rs, start, &captured);
                    return Ok(());
                }
                sent += slice.len();
                if sent >= expected {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                record_streamed_blocks(rs, start, &captured);
                let host_refs: Vec<&str> = rs.known_hosts.iter().map(String::as_str).collect();
                return Err(redact_urls_and_sensitive(
                    &format!("Range 桥读取分片失败: {e}"),
                    &host_refs,
                ));
            }
        }
    }

    record_streamed_blocks(rs, start, &captured);
    Ok(())
}

async fn handle_range_bridge(
    socket: &mut TcpStream,
    rs: &RangeSourceState,
    method: &str,
    range_hdr: Option<&str>,
    cancel_tok: &CancellationToken,
) -> Result<(), String> {
    let total_size = match ensure_bridge_total_size(rs, cancel_tok).await {
        Ok(s) => s,
        Err(_) => {
            write_thumb_http_response(socket, 502, "Bad Gateway", "text/plain", b"Size unknown")
                .await;
            return Ok(());
        }
    };

    if method == "HEAD" {
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {total_size}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
        );
        let _ = socket.write_all(hdr.as_bytes()).await;
        return Ok(());
    }

    let (req_start, mut req_end) = if let Some(h) = range_hdr {
        let lower = h.trim().to_ascii_lowercase();
        if let Some(spec) = lower.strip_prefix("bytes=") {
            let first = spec.split(',').next().unwrap_or("").trim();
            if let Some((s_str, e_str)) = first.split_once('-') {
                if s_str.is_empty() {
                    let suf = e_str.trim().parse::<u64>().unwrap_or(524_288);
                    (total_size.saturating_sub(suf), total_size - 1)
                } else {
                    let s = s_str.trim().parse::<u64>().unwrap_or(0);
                    let e = if e_str.trim().is_empty() {
                        (s + RANGE_MAX_SLICE_BYTES - 1).min(total_size - 1)
                    } else {
                        e_str.trim().parse::<u64>().unwrap_or(total_size - 1)
                    };
                    (s, e.min(total_size - 1))
                }
            } else {
                (0, (RANGE_MAX_SLICE_BYTES - 1).min(total_size - 1))
            }
        } else {
            (0, (RANGE_MAX_SLICE_BYTES - 1).min(total_size - 1))
        }
    } else {
        (0, (RANGE_MAX_SLICE_BYTES - 1).min(total_size - 1))
    };

    if req_start >= total_size || req_end < req_start {
        let hdr = format!(
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_size}\r\nConnection: close\r\n\r\n"
        );
        let _ = socket.write_all(hdr.as_bytes()).await;
        return Ok(());
    }
    if req_end - req_start + 1 > RANGE_MAX_SLICE_BYTES {
        req_end = req_start + RANGE_MAX_SLICE_BYTES - 1;
    }

    let tail_window_start = total_size.saturating_sub(RANGE_HEAD_TAIL_CACHE_BYTES as u64);
    if req_start >= tail_window_start {
        let cached_slice = rs.tail_cache.lock().ok().and_then(|g| {
            g.as_ref().and_then(|(t_start, buf)| {
                if req_start >= *t_start {
                    let s = (req_start - *t_start) as usize;
                    let e = (req_end - *t_start) as usize;
                    if e < buf.len() {
                        return Some(buf[s..=e].to_vec());
                    }
                }
                None
            })
        });
        if let Some(slice) = cached_slice {
            let hdr = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {req_start}-{req_end}/{total_size}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                slice.len()
            );
            let _ = socket.write_all(hdr.as_bytes()).await;
            let _ = socket.write_all(&slice).await;
            return Ok(());
        }
        let tail_buf =
            fetch_upstream_range_bytes(rs, tail_window_start, total_size - 1, cancel_tok).await?;
        let s = (req_start - tail_window_start) as usize;
        let e = ((req_end - tail_window_start) as usize).min(tail_buf.len().saturating_sub(1));
        let slice = if s <= e && e < tail_buf.len() {
            tail_buf[s..=e].to_vec()
        } else {
            Vec::new()
        };
        if let Ok(mut tc) = rs.tail_cache.lock() {
            *tc = Some((tail_window_start, tail_buf));
        }
        let actual_end = req_start + (slice.len() as u64).saturating_sub(1);
        let hdr = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {req_start}-{actual_end}/{total_size}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            slice.len()
        );
        let _ = socket.write_all(hdr.as_bytes()).await;
        let _ = socket.write_all(&slice).await;
        return Ok(());
    }

    let resp_len = req_end - req_start + 1;
    let hdr = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nContent-Range: bytes {req_start}-{req_end}/{total_size}\r\nContent-Length: {resp_len}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
    );
    if socket.write_all(hdr.as_bytes()).await.is_err() {
        return Ok(());
    }

    let mut cur_start = req_start;
    let cached_head_prefix = rs.head_cache.lock().ok().and_then(|g| {
        g.as_ref().and_then(|buf| {
            let s = cur_start as usize;
            if s < buf.len() {
                let e = (req_end as usize).min(buf.len() - 1);
                Some(buf[s..=e].to_vec())
            } else {
                None
            }
        })
    });

    if let Some(prefix) = cached_head_prefix {
        if socket.write_all(&prefix).await.is_err() {
            return Ok(());
        }
        cur_start += prefix.len() as u64;
        if cur_start > req_end {
            return Ok(());
        }
    }

    while cur_start <= req_end {
        let b_idx = cur_start / RANGE_BLOCK_SIZE;
        let b_off = (cur_start % RANGE_BLOCK_SIZE) as usize;
        let cached_block_slice = rs.block_cache.lock().ok().and_then(|mut bc| {
            let slice = bc.1.get(&b_idx).and_then(|buf| {
                if b_off < buf.len() {
                    let take = ((req_end - cur_start + 1) as usize).min(buf.len() - b_off);
                    Some(buf[b_off..b_off + take].to_vec())
                } else {
                    None
                }
            });
            if slice.is_some() {
                bc.0.retain(|k| *k != b_idx);
                bc.0.push_back(b_idx);
            }
            slice
        });
        let Some(slice) = cached_block_slice else {
            break;
        };
        if socket.write_all(&slice).await.is_err() {
            return Ok(());
        }
        cur_start += slice.len() as u64;
    }

    if cur_start > req_end {
        return Ok(());
    }

    stream_upstream_range_to_socket(socket, rs, cur_start, req_end, cancel_tok).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build_synthetic_bif(frames: &[(u32, &[u8])], sep_ms: u32) -> Vec<u8> {
        let count = frames.len();
        let header_and_table = 64 + (count + 1) * 8;
        let mut out = vec![0u8; header_and_table];
        out[0..8].copy_from_slice(BIF_MAGIC);
        out[8..12].copy_from_slice(&0u32.to_le_bytes());
        out[12..16].copy_from_slice(&(count as u32).to_le_bytes());
        out[16..20].copy_from_slice(&sep_ms.to_le_bytes());

        let mut cursor = header_and_table;
        for (i, (ts, img)) in frames.iter().enumerate() {
            let off_pos = 64 + i * 8;
            out[off_pos..off_pos + 4].copy_from_slice(&ts.to_le_bytes());
            out[off_pos + 4..off_pos + 8].copy_from_slice(&(cursor as u32).to_le_bytes());
            out.extend_from_slice(img);
            cursor += img.len();
        }
        let end_pos = 64 + count * 8;
        out[end_pos..end_pos + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        out[end_pos + 4..end_pos + 8].copy_from_slice(&(cursor as u32).to_le_bytes());
        out
    }

    #[test]
    fn bif_binary_parser_and_trickplay_coords_math() {
        let bif_bytes = build_synthetic_bif(
            &[(0, b"JPG0"), (1, b"JPG1"), (2, b"JPG2"), (5, b"JPG5")],
            10_000,
        );
        let parsed = BifIndex::parse(bif_bytes).expect("parse valid bif");
        assert_eq!(parsed.entries.len(), 4);
        assert_eq!(parsed.lookup_index(0.0), 0);
        assert_eq!(parsed.lookup_index(9.9), 0);
        assert_eq!(parsed.lookup_index(10.0), 1);
        assert_eq!(parsed.lookup_index(25.0), 2);
        assert_eq!(parsed.lookup_index(50.0), 3);
        assert_eq!(parsed.slice(2).unwrap(), b"JPG2");

        assert!(BifIndex::parse(b"NOT_A_BIF".to_vec()).is_none());

        let tp = json!({
            "ms-1": {
                "160": { "Width": 160, "Height": 90, "TileWidth": 10, "TileHeight": 10, "ThumbnailCount": 150, "Interval": 10000 },
                "320": { "Width": 320, "Height": 180, "TileWidth": 5, "TileHeight": 4, "ThumbnailCount": 45, "Interval": 10000 }
            }
        });
        let spec = select_trickplay_spec(&tp, Some("ms-1")).expect("select 320 trickplay");
        assert_eq!(spec.thumb_width, 320);
        assert_eq!(spec.thumb_height, 180);
        assert_eq!(spec.tile_width, 5);
        assert_eq!(spec.tile_height, 4);

        let (sheet, cx, cy, sw, sh) = compute_trickplay_coords(&spec, 215.0);
        assert_eq!(sheet, 1);
        assert_eq!(cx, 320);
        assert_eq!(cy, 0);
        assert_eq!(sw, 1600);
        assert_eq!(sh, 720);
    }

    #[tokio::test]
    async fn origin_anti_ban_guard_disables_channel_b_when_no_trickplay_or_bif() {
        let dir =
            std::env::temp_dir().join(format!("nerv_thumb_guard_{}", Uuid::new_v4().simple()));
        let _ = fs::remove_dir_all(&dir);
        let store = ConfigStore::load_from_dir(dir.clone());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv_handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock
                        .write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                });
            }
        });

        let origin_url = format!("http://127.0.0.1:{port}");
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers.push(ServerProfile {
                id: "srv1".into(),
                name: "Origin".into(),
                url: origin_url.clone(),
                backup_urls: vec![],
                username: "u".into(),
                user_id: "u1".into(),
                access_token: "tok".into(),
                device_id: "dev".into(),
                client_preset: "senplayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Win".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            });
            store.save_locked(&cfg).unwrap();
        }

        let mgr = ThumbnailManager::with_config_dir(dir.clone());
        let plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    server_id: Some("srv1".into()),
                    item_id: Some("item-1".into()),
                    media_source_id: Some("ms-1".into()),
                    stream_url: Some(format!("{origin_url}/emby/Videos/item-1/stream.mkv")),
                    resolved_headers_stripped: Some(false),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            plan.mode, "none",
            "origin direct must not open Channel B connection"
        );

        let bd_plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    server_id: None,
                    stream_url: Some("bd://".into()),
                    bluray_device: Some(r"D:\Movies\BDISO.iso".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(bd_plan.mode, "none");

        srv_handle.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn channel_b_range_extracts_320x180_jpeg_from_mkv_and_caches_with_zero_http_on_hit() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let fixture_path = manifest_dir
            .join("tests")
            .join("mock-emby")
            .join("fixtures")
            .join("anime_ep01.mkv");
        let mkv_bytes =
            Arc::new(fs::read(&fixture_path).expect("anime_ep01.mkv fixture must exist"));
        let file_size = mkv_bytes.len() as u64;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let saw_auth = Arc::new(Mutex::new(false));
        let saw_auth_c = saw_auth.clone();
        let mkv_c = mkv_bytes.clone();

        let srv_handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let data = mkv_c.clone();
                let auth_flag = saw_auth_c.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let method = first.split_whitespace().next().unwrap_or("GET");
                    let mut range_hdr: Option<String> = None;
                    for l in req.lines().skip(1) {
                        if let Some((k, v)) = l.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            if kl == "x-emby-token" || kl == "x-emby-authorization" {
                                *auth_flag.lock().unwrap() = true;
                            }
                            if kl == "range" {
                                range_hdr = Some(v.trim().to_string());
                            }
                        }
                    }
                    let total = data.len() as u64;
                    if method == "HEAD" {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    } else if let Some(rh) = range_hdr {
                        let spec = rh.trim().to_ascii_lowercase();
                        let spec = spec.strip_prefix("bytes=").unwrap_or("0-");
                        let (s_str, e_str) = spec.split_once('-').unwrap_or(("0", ""));
                        let s = s_str.trim().parse::<u64>().unwrap_or(0);
                        let e = if e_str.trim().is_empty() {
                            total - 1
                        } else {
                            e_str.trim().parse::<u64>().unwrap_or(total - 1).min(total - 1)
                        };
                        let slice = &data[s as usize..=e as usize];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {s}-{e}/{total}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        for piece in slice.chunks(32768) {
                            if sock.write_all(piece).await.is_err() {
                                break;
                            }
                            tokio::task::yield_now().await;
                        }
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    }
                });
            }
        });

        let dir =
            std::env::temp_dir().join(format!("nerv_thumb_mkv_{}", Uuid::new_v4().simple()));
        let _ = fs::remove_dir_all(&dir);
        let store = ConfigStore::load_from_dir(dir.clone());
        let mgr = ThumbnailManager::with_config_dir(dir.clone());

        let plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    server_id: Some("srv-cdn".into()),
                    item_id: Some("ep01".into()),
                    media_source_id: Some("ms01".into()),
                    stream_url: Some(format!("http://127.0.0.1:{port}/cdn/anime_ep01.mkv")),
                    resolved_headers_stripped: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(plan.mode, "range_keyframe");
        assert_eq!(plan.debounce_ms, 300);

        let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
        let frame1 = mgr
            .get_seek_thumbnail(Some(mpv_bin.clone()), &plan.session_key, 2.0)
            .await
            .unwrap();
        assert!(frame1.ready, "expected ready thumbnail frame");
        assert_eq!(frame1.mode, "range_keyframe");
        assert_eq!(frame1.width, 320);
        assert_eq!(frame1.height, 180);
        assert!(frame1.url.contains(mgr.thumb_token()));

        // Verify in-process helper returns identical JPEG bytes
        let direct = mgr
            .fetch_seek_frame_bytes(&plan.session_key, 2.0)
            .await
            .expect("fetch_seek_frame_bytes hit");
        assert!(direct.bytes.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(direct.crop_uv.is_none());

        let client = Client::new();
        let img_bytes = client.get(&frame1.url).send().await.unwrap().bytes().await.unwrap();
        assert!(img_bytes.starts_with(&[0xFF, 0xD8, 0xFF]), "output must be JPEG");
        assert_eq!(img_bytes.as_ref(), direct.bytes.as_slice());

        let bad_url = frame1.url.replace(mgr.thumb_token(), "wrongtoken");
        let bad_status = client.get(&bad_url).send().await.unwrap().status();
        assert_eq!(bad_status, reqwest::StatusCode::FORBIDDEN);

        let (req_count_1, bytes_1) = mgr.get_range_metrics(&plan.session_key).unwrap();
        assert!(req_count_1 > 0);
        assert!(
            bytes_1 < file_size,
            "expected partial Range fetch ({bytes_1}) < full file ({file_size})"
        );
        assert!(!*saw_auth.lock().unwrap(), "must never leak Emby auth headers");

        let frame2 = mgr
            .get_seek_thumbnail(Some(mpv_bin.clone()), &plan.session_key, 2.1)
            .await
            .unwrap();
        assert!(frame2.ready);
        let (req_count_2, bytes_2) = mgr.get_range_metrics(&plan.session_key).unwrap();
        assert_eq!(
            req_count_2, req_count_1,
            "cache hit must issue 0 Range requests"
        );
        assert_eq!(bytes_2, bytes_1);

        let eof_frame = mgr
            .get_seek_thumbnail(Some(mpv_bin.clone()), &plan.session_key, 9999.0)
            .await
            .expect("near-EOF seek must never error");
        assert_eq!(eof_frame.mode, "range_keyframe");

        let empty_file = dir.join("not_a_video.mkv");
        fs::write(&empty_file, b"INVALID_EMPTY_MEDIA").unwrap();
        let bad_plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    stream_url: Some(empty_file.to_string_lossy().to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let bad_frame = mgr
            .get_seek_thumbnail(Some(mpv_bin), &bad_plan.session_key, 4.0)
            .await
            .expect("zero-frame decode must return Ok(ready:false)");
        assert!(!bad_frame.ready);
        assert!(bad_frame.url.is_empty());

        // Verify clear_server_sessions removes RangeKeyframe sessions by server_id UUID
        assert!(mgr.get_range_metrics(&plan.session_key).is_some());
        mgr.clear_server_sessions("srv-other");
        assert!(mgr.get_range_metrics(&plan.session_key).is_some());
        mgr.clear_server_sessions("srv-cdn");
        assert!(mgr.get_range_metrics(&plan.session_key).is_none());

        srv_handle.abort();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn channel_a_trickplay_and_bif_http_serve_coords_and_debounce_zero() {
        let bif_payload = Arc::new(build_synthetic_bif(
            &[(0, b"BIF_JPG_0"), (1, b"BIF_JPG_1")],
            5_000,
        ));
        let sprite_payload = Arc::new(b"FAKE_SPRITE_JPEG_BYTES".to_vec());

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bif_c = bif_payload.clone();
        let spr_c = sprite_payload.clone();

        let srv_handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let bif = bif_c.clone();
                let spr = spr_c.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    if path.contains("index.bif") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bif.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&bif).await;
                    } else if path.contains("/Trickplay/320/0.jpg") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            spr.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&spr).await;
                    } else {
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                    }
                });
            }
        });

        let dir =
            std::env::temp_dir().join(format!("nerv_thumb_cha_{}", Uuid::new_v4().simple()));
        let _ = fs::remove_dir_all(&dir);
        let store = ConfigStore::load_from_dir(dir.clone());
        let base_url = format!("http://127.0.0.1:{port}");
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers.push(ServerProfile {
                id: "srv1".into(),
                name: "Emby".into(),
                url: base_url.clone(),
                backup_urls: vec![],
                username: "u".into(),
                user_id: "u1".into(),
                access_token: "tok".into(),
                device_id: "dev".into(),
                client_preset: "senplayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Win".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            });
            store.save_locked(&cfg).unwrap();
        }

        let mgr = ThumbnailManager::with_config_dir(dir.clone());
        let client = Client::new();

        let tp_plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    server_id: Some("srv1".into()),
                    item_id: Some("tp-item".into()),
                    media_source_id: Some("ms-tp".into()),
                    stream_url: Some(format!("{base_url}/emby/Videos/tp-item/stream.mkv")),
                    trickplay: Some(json!({
                        "ms-tp": {
                            "320": { "Width": 320, "Height": 180, "TileWidth": 5, "TileHeight": 4, "ThumbnailCount": 20, "Interval": 10000 }
                        }
                    })),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(tp_plan.mode, "trickplay");
        assert_eq!(tp_plan.debounce_ms, 0);

        let tp_frame = mgr
            .get_seek_thumbnail(None, &tp_plan.session_key, 15.0)
            .await
            .unwrap();
        assert!(tp_frame.ready);
        assert_eq!(tp_frame.mode, "trickplay");
        assert_eq!(tp_frame.crop_x, Some(320));
        assert_eq!(tp_frame.crop_y, Some(0));
        assert_eq!(tp_frame.sheet_width, Some(1600));
        assert_eq!(tp_frame.sheet_height, Some(720));
        let spr_bytes = client
            .get(&tp_frame.url)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(spr_bytes.as_ref(), sprite_payload.as_slice());

        // In-process helper for Trickplay returns sprite bytes + normalized UV crop
        let tp_direct = mgr
            .fetch_seek_frame_bytes(&tp_plan.session_key, 15.0)
            .await
            .unwrap();
        assert_eq!(tp_direct.bytes, sprite_payload.as_slice());
        assert_eq!(tp_direct.crop_uv, Some([0.2, 0.0, 0.4, 0.25]));

        let bif_plan = mgr
            .prepare_seek_preview(
                &store,
                PrepareSeekPreviewRequest {
                    server_id: Some("srv1".into()),
                    item_id: Some("bif-item".into()),
                    media_source_id: Some("ms-bif".into()),
                    stream_url: Some(format!("{base_url}/emby/Videos/bif-item/stream.mkv")),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(bif_plan.mode, "bif");
        assert_eq!(bif_plan.debounce_ms, 0);

        let bif_frame = mgr
            .get_seek_thumbnail(None, &bif_plan.session_key, 6.0)
            .await
            .unwrap();
        assert!(bif_frame.ready);
        assert_eq!(bif_frame.mode, "bif");
        let bif_slice = client
            .get(&bif_frame.url)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(bif_slice.as_ref(), b"BIF_JPG_1");

        let bif_direct = mgr
            .fetch_seek_frame_bytes(&bif_plan.session_key, 6.0)
            .await
            .unwrap();
        assert_eq!(bif_direct.bytes, b"BIF_JPG_1");
        assert!(bif_direct.crop_uv.is_none());

        srv_handle.abort();
        let _ = fs::remove_dir_all(&dir);
    }
}
