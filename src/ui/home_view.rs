use crate::core::db::{CachedHomePayload, CatalogDb, CatalogSyncStatus};
use crate::core::emby::SharedImageCache;
use crate::core::event_bus::CoreEventBus;
use crate::core::store::ConfigStore;
use crate::ui::i18n::{common, format_relative_watched_compact, tr, UiLang};
use crate::ui::poster_card::{
    card_height_for, render_poster_card, PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{cover_uv_rect, TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, empty_state, five_star_rating_row, frosted_glass_circle_button,
    glass_card_frame, loading_spinner, paint_brand_leaf_mark, paint_icon, pill_button,
    primary_cta_button, render_horizontal_strip,
};
use egui::epaint::{CornerRadius, Mesh, Shape, Stroke, StrokeKind};
use egui::{
    Align, Color32, CursorIcon, Frame, IdSalt, Image, Label, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::{fill, regular};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub type CatalogSyncProgressPayload = CatalogSyncStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HomePosterWallFilter {
    #[default]
    All,
    Movies,
    Series,
    Uhd4k,
}

impl HomePosterWallFilter {
    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::All => common::all(lang),
            Self::Movies => tr(lang, "电影", "Movies"),
            Self::Series => tr(lang, "剧集", "Series"),
            Self::Uhd4k => tr(lang, "4K 原盘", "4K UHD"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct HomeViewState {
    pub hero_index: usize,
    pub hero_last_advance_sec: f64,
    pub hero_paused: bool,
    pub scrolled: bool,
    pub pending_scroll_y: Option<f32>,
    /// Real active Emby server username (never hardcoded; greeting pill omitted when None/empty).
    pub active_username: Option<String>,
    /// Set when the user clicks "查看全部 >" on the Continue Watching shelf (consumed by `app.rs`).
    pub pending_open_continue_watching: bool,
    /// Set when the user clicks "查看全部 >" on the Poster Wall shelf (consumed by `app.rs`).
    pub pending_open_all_recent: bool,
    /// Active filter tab for Shelf 3 Poster Wall.
    pub poster_wall_filter: HomePosterWallFilter,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HomeAction {
    None,
    OpenDetail {
        server_id: String,
        item_id: String,
        item: Option<Value>,
    },
    PlayItem {
        server_id: String,
        item_id: String,
    },
    OpenLibrary {
        server_id: String,
        library_id: String,
        library_name: String,
    },
    OpenAddServer,
    OpenLocalMedia,
    RefreshHome,
    SyncWatchNow,
}

#[inline]
pub fn poster_wall_columns_for_width(avail_w: f32) -> usize {
    if avail_w < 560.0 {
        2
    } else if avail_w < 760.0 {
        3
    } else if avail_w < 1000.0 {
        4
    } else if avail_w < 1240.0 {
        5
    } else {
        6
    }
}

#[inline]
pub fn continue_watching_columns_for_width(avail_w: f32) -> usize {
    if avail_w >= 1100.0 {
        4
    } else if avail_w >= 760.0 {
        3
    } else {
        2
    }
}

#[inline]
pub fn library_tile_columns_for_width(avail_w: f32) -> usize {
    if avail_w >= 1180.0 {
        5
    } else if avail_w >= 880.0 {
        3
    } else {
        2
    }
}

fn item_str<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn paint_vertical_gradient(ui: &Ui, rect: Rect, top_color: Color32, bottom_color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_color);
    mesh.colored_vertex(rect.right_top(), top_color);
    mesh.colored_vertex(rect.right_bottom(), bottom_color);
    mesh.colored_vertex(rect.left_bottom(), bottom_color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

fn build_image_query(tag: Option<&str>, max_width: u32) -> String {
    match tag {
        Some(t) if !t.trim().is_empty() => {
            format!("tag={}&maxWidth={max_width}&quality=88", t.trim())
        }
        _ => format!("maxWidth={max_width}&quality=88"),
    }
}

fn request_landscape_artwork(
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    item: &Value,
    max_width: u32,
    priority: TexturePriority,
) -> Option<(egui::TextureId, [u32; 2])> {
    let item_id = item_str(item, "Id");
    if item_id.is_empty() {
        return None;
    }

    if let Some(tag) = item
        .get("BackdropImageTags")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
    {
        let qs = build_image_query(Some(tag), max_width);
        return textures.request_emby_image(
            rt, bus, store, image_cache, db, server_id, item_id, "Backdrop", &qs, priority,
        );
    }

    if let Some(tag) = item
        .get("ImageTags")
        .and_then(|v| v.get("Thumb"))
        .and_then(|v| v.as_str())
    {
        let qs = build_image_query(Some(tag), max_width);
        return textures.request_emby_image(
            rt, bus, store, image_cache, db, server_id, item_id, "Thumb", &qs, priority,
        );
    }

    let parent_backdrop_id = item_str(item, "ParentBackdropItemId");
    if !parent_backdrop_id.is_empty() {
        let tag = item
            .get("ParentBackdropImageTags")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first())
            .and_then(|v| v.as_str());
        let qs = build_image_query(tag, max_width);
        return textures.request_emby_image(
            rt,
            bus,
            store,
            image_cache,
            db,
            server_id,
            parent_backdrop_id,
            "Backdrop",
            &qs,
            priority,
        );
    }

    let primary_tag = item
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str());
    let qs = build_image_query(primary_tag, max_width);
    textures.request_emby_image(
        rt, bus, store, image_cache, db, server_id, item_id, "Primary", &qs, priority,
    )
}

fn request_poster_artwork(
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    item: &Value,
    max_width: u32,
    priority: TexturePriority,
) -> Option<(egui::TextureId, [u32; 2])> {
    let item_id = item_str(item, "Id");
    if item_id.is_empty() {
        return None;
    }
    let primary_tag = item
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str());
    let qs = build_image_query(primary_tag, max_width);
    textures.request_emby_image(
        rt, bus, store, image_cache, db, server_id, item_id, "Primary", &qs, priority,
    )
}

#[cfg_attr(not(test), allow(dead_code))]
fn extract_hero_badges(item: &Value) -> Vec<&'static str> {
    let mut out = Vec::new();
    let streams = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .or_else(|| {
            item.get("MediaSources")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|s| s.get("MediaStreams"))
                .and_then(|v| v.as_array())
        });
    let source_name = item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("Name").or_else(|| s.get("Path")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_remux = source_name.contains("remux")
        || item_str(item, "Path").to_ascii_lowercase().contains("remux");

    let mut has_4k = false;
    let mut has_dv = false;
    let mut has_hdr = false;
    let mut has_hevc = false;
    let mut has_atmos = false;

    if let Some(list) = streams {
        for st in list {
            let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or("");
            let codec = st
                .get("Codec")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let title = st
                .get("DisplayTitle")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if st_type.eq_ignore_ascii_case("Video") {
                let w = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
                if w >= 3500 {
                    has_4k = true;
                }
                if codec.contains("hevc") || codec.contains("h265") {
                    has_hevc = true;
                }
                let rt = st
                    .get("VideoRangeType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let vr = st
                    .get("VideoRange")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if rt.contains("dovi") || vr.contains("dolby") {
                    has_dv = true;
                } else if rt.contains("hdr")
                    || vr.contains("hdr")
                    || rt.contains("hlg")
                    || rt.contains("pq")
                {
                    has_hdr = true;
                }
            } else if st_type.eq_ignore_ascii_case("Audio") && title.contains("atmos") {
                has_atmos = true;
            }
        }
    }

    if has_4k && is_remux {
        out.push("4K REMUX");
    } else if has_4k {
        out.push("4K UHD");
    } else if is_remux {
        out.push("REMUX");
    }
    if has_dv {
        out.push("DOLBY VISION");
    } else if has_hdr {
        out.push("HDR10");
    }
    if has_atmos {
        out.push("ATMOS");
    } else if has_hevc && out.len() < 3 {
        out.push("HEVC");
    }
    out.truncate(3);
    out
}

#[cfg_attr(not(test), allow(dead_code))]
fn format_hero_meta_line(item: &Value, lang: UiLang) -> String {
    let mut parts = Vec::with_capacity(3);
    if let Some(year) = item.get("ProductionYear").and_then(|v| v.as_u64()) {
        if year > 0 {
            parts.push(year.to_string());
        }
    }
    if let Some(genres) = item.get("Genres").and_then(|v| v.as_array()) {
        let g_txt: Vec<&str> = genres
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .take(2)
            .collect();
        if !g_txt.is_empty() {
            parts.push(g_txt.join(" / "));
        }
    }
    if let Some(ticks) = item.get("RunTimeTicks").and_then(|v| v.as_f64()) {
        if ticks >= 600_000_000.0 {
            let mins = (ticks / 600_000_000.0).round() as u64;
            if mins > 0 {
                let dur = match lang {
                    UiLang::Zh => format!("{mins} 分钟"),
                    UiLang::En => format!("{mins} min"),
                };
                parts.push(dur);
            }
        }
    }
    parts.join(" · ")
}

fn item_matches_uhd4k(item: &Value) -> bool {
    let source_name = item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|s| s.get("Name").or_else(|| s.get("Path")))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let path_lower = item_str(item, "Path").to_ascii_lowercase();
    if source_name.contains("remux")
        || path_lower.contains("remux")
        || source_name.contains("2160p")
        || path_lower.contains("2160p")
        || source_name.contains("4k")
    {
        return true;
    }

    let streams = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .or_else(|| {
            item.get("MediaSources")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|s| s.get("MediaStreams"))
                .and_then(|v| v.as_array())
        });
    let Some(streams) = streams else {
        return false;
    };
    streams.iter().any(|st| {
        if !st
            .get("Type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .eq_ignore_ascii_case("Video")
        {
            return false;
        }
        let w = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
        let rt = st
            .get("VideoRangeType")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let vr = st
            .get("VideoRange")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        w >= 3500 || rt.contains("dovi") || rt.contains("hdr") || vr.contains("dolby") || vr.contains("hdr")
    })
}

pub fn filter_poster_wall_items<'a>(
    items: &'a [Value],
    filter: HomePosterWallFilter,
) -> Vec<&'a Value> {
    items
        .iter()
        .filter(|it| match filter {
            HomePosterWallFilter::All => true,
            HomePosterWallFilter::Movies => item_str(it, "Type").eq_ignore_ascii_case("Movie"),
            HomePosterWallFilter::Series => {
                let t = item_str(it, "Type");
                t.eq_ignore_ascii_case("Series") || t.eq_ignore_ascii_case("Episode")
            }
            HomePosterWallFilter::Uhd4k => item_matches_uhd4k(it),
        })
        .collect()
}

pub fn extract_library_child_count(view: &Value) -> Option<u64> {
    view.get("ChildCount")
        .and_then(|v| v.as_u64())
        .filter(|&c| c > 0)
}

fn category_tile_tint(tokens: &ThemeTokens, view: &Value, index: usize) -> Color32 {
    let ctype = item_str(view, "CollectionType").to_ascii_lowercase();
    let name = item_str(view, "Name").to_ascii_lowercase();
    if name.contains("4k") || name.contains("hdr") || name.contains("uhd") {
        return tokens.well;
    }
    if name.contains("anime") || name.contains("番") || name.contains("动画") {
        return tokens.rail_bg;
    }
    if ctype == "movies" {
        return tokens.surface;
    }
    if ctype == "tvshows" {
        return tokens.surface_high;
    }
    if ctype == "boxsets" || ctype == "collections" {
        return tokens.surface_bright;
    }
    match index % 5 {
        0 => tokens.surface,
        1 => tokens.surface_high,
        2 => tokens.rail_bg,
        3 => tokens.well,
        _ => tokens.surface_bright,
    }
}

pub fn render_onboarding_welcome(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
) -> HomeAction {
    let mut action = HomeAction::None;
    let avail = ui.available_size();

    ui.allocate_ui_with_layout(
        avail,
        Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            let card_w = (avail.x - 48.0).clamp(320.0, 620.0);
            glass_card_frame(tokens, radii::XL).show(ui, |ui| {
                Frame::new().inner_margin(Margin::same(28)).show(ui, |ui| {
                    ui.set_width(card_w);
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 14.0;

                        // Kino Brand Header Pill
                        Frame::new()
                            .fill(tokens.primary.gamma_multiply(0.14))
                            .stroke(Stroke::new(1.0, tokens.primary.gamma_multiply(0.35)))
                            .corner_radius(CornerRadius::same(radii::LG as u8))
                            .inner_margin(Margin::symmetric(14, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    let (mark_r, _) =
                                        ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                                    paint_brand_leaf_mark(ui, mark_r, tokens.primary);
                                    ui.label(
                                        RichText::new("Kino · MPV 4K HDR")
                                            .font(typography::label_sm_font())
                                            .strong()
                                            .color(tokens.primary),
                                    );
                                });
                            });

                        ui.label(typography::headline_lg(
                            tr(lang, "欢迎使用 Kino 影院", "Welcome to Kino"),
                            tokens.text,
                        ));

                        ui.label(
                            RichText::new(tr(
                                lang,
                                "纯原生 Rust GPU 桌面影院 · 直连 Emby 原画直出、4K Dolby Vision、双字幕与 120Hz 弹幕",
                                "Pure Rust GPU Emby desktop cinema with direct play, 4K Dolby Vision, dual subtitles & 120Hz danmaku",
                            ))
                            .size(13.5)
                            .color(tokens.muted),
                        );

                        ui.add_space(4.0);

                        // 3 Feature Highlights on #20222B surface cards
                        let features = [
                            (
                                regular::GLOBE,
                                tr(lang, "客户端白名单与多线路", "Client Whitelist & Multi-Route"),
                                tr(
                                    lang,
                                    "内置 SenPlayer / Yamby / Hills / Infuse 预设与备份线路毫秒切换",
                                    "SenPlayer / Yamby / Hills / Infuse presets & instant failover",
                                ),
                            ),
                            (
                                regular::SPARKLE,
                                tr(lang, "4K HDR 与 Anime4K", "4K HDR & Anime4K"),
                                tr(
                                    lang,
                                    "内嵌 D3D11 MPV、16 个 Anime4K v4 着色器、ASS 特效与双字幕",
                                    "Embedded D3D11 MPV, 16 Anime4K v4 shaders, ASS & dual subtitles",
                                ),
                            ),
                            (
                                regular::INFINITY,
                                tr(lang, "跨服聚合与本地原盘", "Federated & Blu-ray Disc"),
                                tr(
                                    lang,
                                    "多服并发聚合片单、SMB/BDMV 蓝光原盘播放与 SQLite 秒开缓存",
                                    "Multi-server federation, SMB/BDMV Blu-ray playback & 0ms SQLite cache",
                                ),
                            ),
                        ];

                        for (glyph, title, desc) in features {
                            Frame::new()
                                .fill(tokens.surface)
                                .stroke(Stroke::new(1.0, tokens.border))
                                .corner_radius(CornerRadius::same(radii::MD as u8))
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.set_width((card_w - 32.0).max(240.0));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        ui.label(
                                            RichText::new(glyph).size(18.0).color(tokens.primary),
                                        );
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = 2.0;
                                            ui.label(typography::title_md(title, tokens.text));
                                            ui.label(typography::body_sm(desc, tokens.muted));
                                        });
                                    });
                                });
                        }

                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            if primary_cta_button(
                                ui,
                                tokens,
                                Some(regular::PLUS),
                                tr(lang, "添加第一个 Emby 服务器", "Add First Emby Server"),
                            )
                            .clicked()
                            {
                                action = HomeAction::OpenAddServer;
                            }

                            if pill_button(
                                ui,
                                tokens,
                                Some(regular::HARD_DRIVE),
                                tr(lang, "播放本地 / 蓝光原盘", "Play Local / Blu-ray"),
                                false,
                            )
                            .clicked()
                            {
                                action = HomeAction::OpenLocalMedia;
                            }
                        });
                    });
                });
            });
        },
    );

    action
}

fn render_library_category_tile(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    view: &Value,
    index: usize,
    tile_w: f32,
    texture: Option<(egui::TextureId, [u32; 2])>,
) -> bool {
    let tile_h = 96.0_f32;
    let rounding: u8 = radii::MD as u8; // 12px
    let name = {
        let n = item_str(view, "Name");
        if n.is_empty() {
            tr(lang, "媒体库", "Library")
        } else {
            n
        }
    };
    let ctype = item_str(view, "CollectionType");
    let tint_bg = category_tile_tint(tokens, view, index);
    let child_count = extract_library_child_count(view);

    let (rect, resp) = ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered() || resp.has_focus();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("cat_tile_hover"),
        hovered,
        0.14,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();

        // 1. Monochrome tonal elevation base
        p.rect_filled(rect, CornerRadius::same(rounding), tint_bg);

        // 2. 40% opacity cover artwork overlay with subtle 0.14s hover zoom
        if let Some((tex_id, tex_size)) = texture {
            let base_uv = cover_uv_rect(tex_size, vec2(tile_w, tile_h));
            let zoom = 1.0 + 0.03 * hover_t;
            let uv = if zoom > 1.0001 {
                let c = base_uv.center();
                let half = base_uv.size() * (0.5 / zoom);
                Rect::from_center_size(c, half * 2.0)
            } else {
                base_uv
            };
            Image::from_texture((tex_id, vec2(tile_w, tile_h)))
                .uv(uv)
                .tint(Color32::from_rgba_unmultiplied(255, 255, 255, 102)) // 40%
                .corner_radius(CornerRadius::same(rounding))
                .paint_at(ui, rect);
        } else {
            let glyph = if ctype == "tvshows" {
                regular::TELEVISION
            } else if ctype == "movies" {
                regular::FILM_STRIP
            } else if ctype == "boxsets" {
                regular::STACK
            } else {
                regular::FOLDER_OPEN
            };
            paint_icon(
                ui,
                pos2(rect.max.x - 32.0, rect.min.y + 30.0),
                glyph,
                28.0,
                Color32::from_rgba_unmultiplied(255, 255, 255, 84),
            );
        }

        // 3. Bottom neutral obsidian gradient for crisp white legibility
        let grad_rect = Rect::from_min_max(
            pos2(rect.min.x, rect.min.y + tile_h * 0.2),
            rect.max,
        );
        paint_vertical_gradient(
            ui,
            grad_rect,
            Color32::from_rgba_unmultiplied(10, 10, 12, 40),
            Color32::from_rgba_unmultiplied(10, 10, 12, 228),
        );

        // 4. Borderless at rest (`slothUI` aesthetic), 1.5px tokens.primary ring on smooth hover
        if hover_t > 0.001 {
            let border_w = egui::lerp(0.6..=1.5, hover_t);
            let border_col = tokens.primary.gamma_multiply(hover_t);
            p.rect_stroke(
                rect,
                CornerRadius::same(rounding),
                Stroke::new(border_w, border_col),
                StrokeKind::Inside,
            );
        }

        // 5. Title (left, 15px semibold #F5F5F7) & optional tabular ChildCount (right, 12px monospace #F5F5F7)
        let pad = 14.0;
        let text_y = rect.max.y - 16.0;
        let tile_fg = Color32::from_rgb(245, 245, 247);
        let right_reserved = if let Some(count) = child_count {
            let count_str = count.to_string();
            let count_galley = p.layout_no_wrap(
                count_str,
                typography::label_sm_font(),
                tile_fg,
            );
            let cw = count_galley.size().x;
            p.galley(
                pos2(rect.max.x - pad - cw, text_y - count_galley.size().y),
                count_galley,
                tile_fg,
            );
            cw + 10.0
        } else {
            0.0
        };

        let max_title_w = (tile_w - pad * 2.0 - right_reserved).max(32.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            name.to_string(),
            typography::title_md_font(),
            tile_fg,
        );
        title_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_title_w);
        let title_galley = p.layout_job(title_job);
        p.galley(
            pos2(rect.min.x + pad, text_y - title_galley.size().y),
            title_galley,
            tile_fg,
        );
    }

    resp.clicked()
}

fn render_see_all_link(ui: &mut Ui, tokens: &ThemeTokens, lang: UiLang) -> bool {
    let text = format!("{}  {}", tr(lang, "查看全部", "See All"), regular::CARET_RIGHT);
    let btn = egui::Button::new(
        RichText::new(text)
            .size(13.0)
            .strong()
            .color(tokens.muted),
    )
    .fill(Color32::TRANSPARENT)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(12));
    ui.add(btn)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

pub fn render_home_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut HomeViewState,
    bundle: Option<&CachedHomePayload>,
    loading: bool,
    offline: bool,
    server_id: &str,
    active_server_name: &str,
    _sync_progress: Option<&CatalogSyncStatus>,
    _watch_sync_count: usize,
    topbar_collapsed: bool,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
) -> HomeAction {
    let mut action = HomeAction::None;

    if bundle.is_none() && loading {
        ui.vertical_centered(|ui| {
            ui.add_space(120.0);
            loading_spinner(
                ui,
                tokens,
                Some(tr(lang, "正在加载首页片库…", "Loading home catalog…")),
            );
        });
        return action;
    }

    let Some(payload) = bundle else {
        empty_state(
            ui,
            tokens,
            regular::FILM_SLATE,
            tr(lang, "暂无首页媒体内容", "No Home Media Yet"),
            tr(
                lang,
                "未获取到当前服务器的首页片单，请尝试刷新或检查线路。",
                "Could not load home catalog for the active server.",
            ),
        );
        ui.vertical_centered(|ui| {
            if primary_cta_button(
                ui,
                tokens,
                Some(regular::ARROWS_CLOCKWISE),
                common::refresh(lang),
            )
            .clicked()
            {
                action = HomeAction::RefreshHome;
            }
        });
        return action;
    };

    let root = &payload.bundle;
    let views = root
        .get("views")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let resume = root
        .get("resume")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let next_up = root
        .get("nextUp")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let featured_all = root
        .get("featured")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let latest_by_library = root
        .get("latestByLibrary")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);

    let hero_items: Vec<&Value> = featured_all
        .iter()
        .filter(|it| {
            let has_bd = it
                .get("BackdropImageTags")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false);
            let has_pri = it
                .get("ImageTags")
                .and_then(|v| v.get("Primary"))
                .and_then(|v| v.as_str())
                .map(|s| !s.is_empty())
                .unwrap_or(false);
            has_bd || has_pri
        })
        .take(6)
        .collect();

    let mut scroll_area = ScrollArea::vertical()
        .id_salt(("home_scroll", server_id))
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let scroll_out = scroll_area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        // 1. Full-Bleed y=0 Hero Carousel (480–520px desktop, clamped on shorter viewports)
        if !hero_items.is_empty() {
            if state.hero_index >= hero_items.len() {
                state.hero_index = 0;
            }
            let hero_w = ui.available_width();
            let avail_h = ui.available_height();
            let narrow = hero_w < 900.0;
            let max_hero_h = if topbar_collapsed { 496.0 } else { 512.0 };
            let hero_h = (avail_h * 0.62).clamp(360.0, max_hero_h);
            let (hero_rect, hero_resp) =
                ui.allocate_exact_size(vec2(hero_w, hero_h), Sense::hover());

            let hero_hovered = hero_resp.hovered() || ui.rect_contains_pointer(hero_rect);
            let now_sec = ui.input(|i| i.time);
            if state.hero_last_advance_sec <= 0.0 {
                state.hero_last_advance_sec = now_sec;
            }
            if hero_items.len() > 1 && !state.hero_paused && !hero_hovered {
                let elapsed = now_sec - state.hero_last_advance_sec;
                if elapsed >= 7.0 {
                    state.hero_index = (state.hero_index + 1) % hero_items.len();
                    state.hero_last_advance_sec = now_sec;
                } else {
                    ui.ctx()
                        .request_repaint_after(Duration::from_secs_f64((7.0 - elapsed).max(0.25)));
                }
            }

            let active_hero = hero_items[state.hero_index];
            let hero_id = item_str(active_hero, "Id");
            let hero_type = item_str(active_hero, "Type");
            let hero_name = item_str(active_hero, "Name");
            let hero_overview = item_str(active_hero, "Overview");

            let bg_tex = request_landscape_artwork(
                textures,
                rt,
                bus,
                store,
                image_cache,
                db,
                server_id,
                active_hero,
                1600,
                TexturePriority::Immediate,
            );

            let logo_tex = crate::core::emby::resolve_item_logo_spec(active_hero, None).and_then(
                |(logo_item_id, logo_query)| {
                    let _ = textures.request_emby_image(
                        rt,
                        bus,
                        store,
                        image_cache,
                        db,
                        server_id,
                        &logo_item_id,
                        "Logo",
                        &logo_query,
                        TexturePriority::Immediate,
                    );
                    let cache_key = TextureCache::emby_image_key(
                        server_id,
                        &logo_item_id,
                        "Logo",
                        &logo_query,
                    );
                    textures.get_with_logo_metrics(&cache_key)
                },
            );

            if ui.is_rect_visible(hero_rect) {
                if let Some((tex_id, tex_size)) = bg_tex {
                    let uv = cover_uv_rect(tex_size, hero_rect.size());
                    Image::from_texture((tex_id, hero_rect.size()))
                        .uv(uv)
                        .paint_at(ui, hero_rect);
                } else {
                    paint_vertical_gradient(
                        ui,
                        hero_rect,
                        tokens.poster_placeholder_top,
                        tokens.canvas,
                    );
                }

                // Theme-aware Hero vignette scrims (Dark Obsidian vs Light Apple Silver-White)
                // keeping right-side artwork clean and unobstructed.
                tokens.paint_hero_vignette_scrim(ui.painter(), hero_rect, 0.58);
                tokens.paint_hero_topbar_scrim(ui.painter(), hero_rect);

                // Seamless 28px bottom dissolve into tokens.canvas
                let dissolve_h = 28.0_f32.min(hero_rect.height());
                let dissolve_rect = Rect::from_min_max(
                    pos2(hero_rect.min.x, hero_rect.max.y - dissolve_h),
                    hero_rect.max,
                );
                paint_vertical_gradient(ui, dissolve_rect, Color32::TRANSPARENT, tokens.canvas);
            }

            let top_pad = if topbar_collapsed { 18.0 } else { 58.0 };
            let margin_x = if narrow { 24.0 } else { spacing::PAGE_MARGIN };

            let stack_top = (hero_rect.max.y - 256.0).max(hero_rect.min.y + top_pad + 8.0);
            let content_rect = Rect::from_min_max(
                pos2(hero_rect.min.x + margin_x, stack_top),
                pos2(hero_rect.max.x - margin_x, hero_rect.max.y - 20.0),
            );
            let total_cw = content_rect.width();
            let right_col_w = if narrow { 100.0 } else { 180.0 };
            let max_lockup_w = if narrow { 420.0 } else { 520.0 };
            let left_w = (total_cw - right_col_w - 16.0).clamp(240.0, max_lockup_w);

            let left_rect = Rect::from_min_max(
                content_rect.min,
                pos2(
                    (content_rect.min.x + left_w).min(content_rect.max.x),
                    content_rect.max.y,
                ),
            );
            let mut left_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(left_rect)
                    .id_salt(IdSalt::new(("hero_left_overlay", state.hero_index)))
                    .layout(Layout::top_down(Align::Min)),
            );
            left_ui.set_clip_rect(left_rect);

            // Bottom-left Lockup: Title Art (/Images/Logo or display_lg fallback), Metadata + 5-star, Overview, Circular Glass Play + Info
            left_ui.vertical(|ui| {
                ui.set_max_width(left_w);
                ui.spacing_mut().item_spacing.y = 8.0;

                // Title Art: Emby /Images/Logo or graceful large-title fallback
                if let Some((tex_id, tex_size, avg_luma, avg_sat)) = logo_tex {
                    let max_logo_w = left_w.min(360.0);
                    let max_logo_h = if hero_h < 420.0 { 68.0 } else { 84.0 };
                    let raw_w = (tex_size[0].max(1)) as f32;
                    let raw_h = (tex_size[1].max(1)) as f32;
                    let scale = (max_logo_w / raw_w).min(max_logo_h / raw_h);
                    let ppp = ui.painter().pixels_per_point().max(1.0);
                    let snap_len = |v: f32| (v * ppp).round() / ppp;
                    let snap_pos =
                        |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
                    let draw_size = vec2(
                        snap_len((raw_w * scale).max(1.0)),
                        snap_len((raw_h * scale).max(1.0)),
                    );

                    if !tokens.mode.is_dark() && avg_luma > 0.62 && avg_sat < 0.18 {
                        let (alloc_rect, _) = ui.allocate_exact_size(draw_size, Sense::hover());
                        let logo_rect = Rect::from_min_size(snap_pos(alloc_rect.min), draw_size);
                        Image::from_texture((tex_id, draw_size))
                            .tint(Color32::from_rgb(29, 29, 31))
                            .paint_at(ui, logo_rect);
                    } else if !tokens.mode.is_dark() && avg_luma > 0.62 && avg_sat >= 0.18 {
                        let pad = 8.0;
                        let (cap_rect, _) = ui.allocate_exact_size(
                            draw_size + vec2(pad * 2.0, pad * 2.0),
                            Sense::hover(),
                        );
                        ui.painter().rect_filled(
                            cap_rect,
                            CornerRadius::same(12),
                            Color32::from_rgba_unmultiplied(20, 20, 24, 175),
                        );
                        let inner_rect = Rect::from_min_size(
                            snap_pos(cap_rect.min + vec2(pad, pad)),
                            draw_size,
                        );
                        Image::from_texture((tex_id, draw_size)).paint_at(ui, inner_rect);
                    } else {
                        let (alloc_rect, _) = ui.allocate_exact_size(draw_size, Sense::hover());
                        let logo_rect = Rect::from_min_size(snap_pos(alloc_rect.min), draw_size);
                        Image::from_texture((tex_id, draw_size)).paint_at(ui, logo_rect);
                    }
                } else {
                    ui.add(
                        Label::new(
                            typography::display_lg(hero_name, narrow, tokens.hero_fg_primary)
                                .strong(),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }

                // Compact Metadata Row: Year · [Genre] · Runtime/Server · ★★★★★ Rating
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                    let mut has_prev = false;

                    if let Some(year) = active_hero.get("ProductionYear").and_then(|v| v.as_u64()) {
                        if year > 0 {
                            ui.label(
                                RichText::new(year.to_string())
                                    .font(typography::label_lg_font())
                                    .color(tokens.hero_fg_primary),
                            );
                            has_prev = true;
                        }
                    }

                    if let Some(genres) = active_hero.get("Genres").and_then(|v| v.as_array()) {
                        let first_genre = genres
                            .iter()
                            .filter_map(|v| v.as_str())
                            .map(str::trim)
                            .find(|s| !s.is_empty());
                        if let Some(genre) = first_genre {
                            if has_prev {
                                ui.label(
                                    RichText::new("·")
                                        .size(13.0)
                                        .color(tokens.hero_fg_muted),
                                );
                            }
                            Frame::new()
                                .fill(tokens.hero_genre_fill)
                                .stroke(Stroke::new(1.0, tokens.hero_genre_border))
                                .corner_radius(CornerRadius::same(radii::SM as u8))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(genre)
                                            .font(typography::body_sm_font())
                                            .color(tokens.hero_fg_primary),
                                    );
                                });
                            has_prev = true;
                        }
                    }

                    if let Some(ticks) = active_hero.get("RunTimeTicks").and_then(|v| v.as_f64()) {
                        if ticks >= 600_000_000.0 {
                            let mins = (ticks / 600_000_000.0).round() as u64;
                            if mins > 0 {
                                if has_prev {
                                    ui.label(
                                        RichText::new("·")
                                            .size(13.0)
                                            .color(tokens.hero_fg_muted),
                                    );
                                }
                                let dur = match lang {
                                    UiLang::Zh => format!("{mins} 分钟"),
                                    UiLang::En => format!("{mins} min"),
                                };
                                ui.label(
                                    RichText::new(dur)
                                        .size(12.5)
                                        .color(tokens.hero_fg_muted),
                                );
                                has_prev = true;
                            }
                        }
                    }

                    if !active_server_name.is_empty() {
                        if has_prev {
                            ui.label(
                                RichText::new("·")
                                    .size(13.0)
                                    .color(tokens.hero_fg_muted),
                            );
                        }
                        Frame::new()
                            .fill(tokens.hero_genre_fill)
                            .stroke(Stroke::new(1.0, tokens.hero_genre_border))
                            .corner_radius(CornerRadius::same(radii::SM as u8))
                            .inner_margin(Margin::symmetric(7, 2))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(active_server_name)
                                        .font(typography::label_sm_font())
                                        .color(tokens.hero_fg_muted),
                                );
                            });
                        has_prev = true;
                    }

                    if let Some(rating) =
                        active_hero.get("CommunityRating").and_then(|v| v.as_f64())
                    {
                        if rating > 0.0 {
                            if has_prev {
                                ui.label(
                                    RichText::new("·")
                                        .size(13.0)
                                        .color(tokens.hero_fg_muted),
                                );
                            }
                            five_star_rating_row(
                                ui,
                                tokens,
                                rating as f32,
                                10.0,
                                tokens.hero_fg_primary,
                            );
                        }
                    }
                });

                // 2-line Overview
                if !hero_overview.is_empty() {
                    let max_chars = if narrow { 72 } else { 112 };
                    let summary: String = hero_overview.chars().take(max_chars).collect();
                    let ellipsis = if hero_overview.chars().count() > max_chars {
                        "…"
                    } else {
                        ""
                    };
                    ui.add(
                        Label::new(
                            RichText::new(format!("{summary}{ellipsis}"))
                                .size(13.5)
                                .color(tokens.hero_fg_muted),
                        )
                        .wrap()
                        .selectable(false),
                    );
                }

                ui.add_space(4.0);

                // Primary Action Row: Large 54x54 Frosted-Glass Circular Play + Label + 40x40 Info Glass Circle
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let is_direct_playable =
                        matches!(hero_type, "Movie" | "Video" | "Episode");
                    let cta_label = if is_direct_playable {
                        tr(lang, "立即播放", "Play Now")
                    } else {
                        tr(lang, "查看剧集", "Watch Series")
                    };
                    let play_circle_resp = frosted_glass_circle_button(
                        ui,
                        tokens,
                        54.0,
                        fill::PLAY,
                        false,
                        Some(cta_label),
                    );
                    let play_label_resp = ui
                        .add(
                            egui::Button::new(
                                RichText::new(cta_label)
                                    .font(crate::ui::fonts::medium_font(15.0))
                                    .strong()
                                    .color(tokens.hero_fg_primary),
                            )
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(0.0, 36.0)),
                        )
                        .on_hover_cursor(CursorIcon::PointingHand);

                    if play_circle_resp.clicked() || play_label_resp.clicked() {
                        if is_direct_playable {
                            action = HomeAction::PlayItem {
                                server_id: server_id.to_string(),
                                item_id: hero_id.to_string(),
                            };
                        } else {
                            action = HomeAction::OpenDetail {
                                server_id: server_id.to_string(),
                                item_id: hero_id.to_string(),
                                item: Some(active_hero.clone()),
                            };
                        }
                    }

                    ui.add_space(4.0);

                    if frosted_glass_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::INFO,
                        false,
                        Some(tr(lang, "影片详情", "Details")),
                    )
                    .clicked()
                    {
                        action = HomeAction::OpenDetail {
                            server_id: server_id.to_string(),
                            item_id: hero_id.to_string(),
                            item: Some(active_hero.clone()),
                        };
                    }
                });
            });

            // Bottom-right Carousel Pill Dots (unobstructed right-side artwork)
            if hero_items.len() > 1 {
                let right_rect = Rect::from_min_max(
                    pos2(
                        (content_rect.max.x - right_col_w).max(left_rect.max.x + 8.0),
                        content_rect.min.y,
                    ),
                    content_rect.max,
                );
                let mut right_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(right_rect)
                        .id_salt(IdSalt::new(("hero_right_overlay", state.hero_index)))
                        .layout(Layout::top_down(Align::Max)),
                );
                right_ui.set_clip_rect(right_rect);
                let pad_top = (right_rect.height() - 10.0).max(0.0);
                if pad_top > 0.0 {
                    right_ui.add_space(pad_top);
                }

                right_ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (i, _) in hero_items.iter().enumerate() {
                        let selected = i == state.hero_index;
                        let dot_w = if selected { 24.0 } else { 8.0 };
                        let (dr, dresp) =
                            ui.allocate_exact_size(vec2(dot_w, 6.0), Sense::click());
                        let fill = if selected {
                            tokens.hero_fg_primary
                        } else if dresp.hovered() {
                            tokens.hero_fg_muted
                        } else {
                            tokens.hero_fg_muted.gamma_multiply(0.45)
                        };
                        ui.painter().rect_filled(dr, CornerRadius::same(3), fill);
                        if dresp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            state.hero_index = i;
                            state.hero_last_advance_sec = now_sec;
                        }
                    }
                });
            }

            // Hover Prev / Next Circular Glass Chevrons
            if hero_items.len() > 1 && hero_hovered {
                let arrow_y = hero_rect.min.y + hero_h * 0.44;
                let prev_rect = Rect::from_center_size(
                    pos2(hero_rect.min.x + 26.0, arrow_y),
                    vec2(38.0, 38.0),
                );
                let next_rect = Rect::from_center_size(
                    pos2(hero_rect.max.x - 26.0, arrow_y),
                    vec2(38.0, 38.0),
                );
                for (idx_dir, r, glyph) in [
                    (-1isize, prev_rect, regular::CARET_LEFT),
                    (1isize, next_rect, regular::CARET_RIGHT),
                ] {
                    let mut nav_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(r)
                            .id_salt(IdSalt::new(("hero_nav", idx_dir))),
                    );
                    if frosted_glass_circle_button(&mut nav_ui, tokens, 38.0, glyph, false, None)
                        .clicked()
                    {
                        let len = hero_items.len();
                        state.hero_index = if idx_dir < 0 {
                            (state.hero_index + len - 1) % len
                        } else {
                            (state.hero_index + 1) % len
                        };
                        state.hero_last_advance_sec = now_sec;
                    }
                }
            }
        }

        // Content body wrapper with CinePulse 28px page margin & 32px section rhythm
        let pad_x = if ui.available_width() < 900.0 {
            20
        } else {
            spacing::PAGE_MARGIN as i8
        };
        Frame::new()
            .inner_margin(Margin {
                left: pad_x,
                right: pad_x,
                top: if hero_items.is_empty() {
                    if topbar_collapsed {
                        18
                    } else {
                        62
                    }
                } else {
                    12
                },
                bottom: 32,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing::SECTION;

                // 2. Offline Mode Banner
                if offline {
                    Frame::new()
                        .fill(tokens.warn.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, tokens.warn.gamma_multiply(0.45)))
                        .corner_radius(CornerRadius::same(radii::LG as u8))
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(regular::WIFI_SLASH)
                                        .size(16.0)
                                        .color(tokens.warn),
                                );
                                let cached_hint = if payload.updated_at_ms > 0 {
                                    let rel = format_relative_watched_compact(
                                        payload.updated_at_ms.max(0) as u64,
                                        lang,
                                    );
                                    format!(
                                        "{} · {} {}",
                                        tr(
                                            lang,
                                            "当前处于离线模式，正在展示本地缓存片库首页。",
                                            "Offline mode: displaying locally cached home catalog.",
                                        ),
                                        tr(lang, "缓存于", "Cached"),
                                        rel
                                    )
                                } else {
                                    tr(
                                        lang,
                                        "当前处于离线模式，正在展示本地缓存片库首页。",
                                        "Offline mode: displaying locally cached home catalog.",
                                    )
                                    .to_string()
                                };
                                ui.label(
                                    RichText::new(cached_hint).size(12.5).color(tokens.text),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if pill_button(
                                        ui,
                                        tokens,
                                        Some(regular::ARROWS_CLOCKWISE),
                                        tr(lang, "重试连接", "Retry"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        action = HomeAction::RefreshHome;
                                    }
                                });
                            });
                        });
                }

                // 3. Shelf 1: 继续观看 (Continue Watching — 16:9 landscape cards)
                if !resume.is_empty() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.horizontal(|ui| {
                            ui.label(typography::headline_md(
                                tr(lang, "继续观看", "Continue Watching"),
                                tokens.text,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if render_see_all_link(ui, tokens, lang) {
                                    state.pending_open_continue_watching = true;
                                }
                            });
                        });

                        let avail_w = ui.available_width();
                        let cols = continue_watching_columns_for_width(avail_w);
                        let gap = spacing::GUTTER_MD;
                        let cw = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                            .max(150.0);
                        let ch = card_height_for(cw, PosterAspect::Landscape16x9);

                        render_horizontal_strip(
                            ui,
                            ("home_resume", server_id),
                            resume.len(),
                            cw,
                            ch,
                            gap,
                            |ui, idx| {
                                let item = &resume[idx];
                                let tex = request_landscape_artwork(
                                    textures,
                                    rt,
                                    bus,
                                    store,
                                    image_cache,
                                    db,
                                    server_id,
                                    item,
                                    560,
                                    TexturePriority::Visible,
                                );
                                let cfg = PosterCardConfig {
                                    borderless: true,
                                    ..PosterCardConfig::new(
                                        server_id,
                                        item,
                                        cw,
                                        PosterAspect::Landscape16x9,
                                    )
                                };
                                match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                    PosterCardAction::OpenDetail
                                    | PosterCardAction::OpenPerson => {
                                        action = HomeAction::OpenDetail {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                            item: Some(item.clone()),
                                        };
                                    }
                                    PosterCardAction::PlayNow => {
                                        action = HomeAction::PlayItem {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                        };
                                    }
                                    PosterCardAction::None => {}
                                }
                            },
                        );
                    });
                }

                // 4. Shelf 2: 媒体库分类 (Library Categories — 96px monochrome 12px-rounded tiles)
                if !views.is_empty() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.horizontal(|ui| {
                            ui.label(typography::headline_md(
                                common::libraries(lang),
                                tokens.text,
                            ));
                        });

                        let avail_w = ui.available_width();
                        let cols = library_tile_columns_for_width(avail_w);
                        let gap = spacing::GUTTER_MD;
                        let tile_w = ((avail_w - gap * (cols.saturating_sub(1) as f32))
                            / cols as f32)
                            .max(150.0);

                        if views.len() <= cols {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for (idx, view) in views.iter().enumerate() {
                                    let vid = item_str(view, "Id");
                                    let vname = item_str(view, "Name");
                                    let tex = request_poster_artwork(
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        server_id,
                                        view,
                                        640,
                                        TexturePriority::Visible,
                                    );
                                    if render_library_category_tile(
                                        ui, tokens, lang, view, idx, tile_w, tex,
                                    ) && !vid.is_empty()
                                    {
                                        action = HomeAction::OpenLibrary {
                                            server_id: server_id.to_string(),
                                            library_id: vid.to_string(),
                                            library_name: vname.to_string(),
                                        };
                                    }
                                }
                            });
                        } else {
                            render_horizontal_strip(
                                ui,
                                ("home_views", server_id),
                                views.len(),
                                tile_w,
                                96.0,
                                gap,
                                |ui, idx| {
                                    let view = &views[idx];
                                    let vid = item_str(view, "Id");
                                    let vname = item_str(view, "Name");
                                    let tex = request_poster_artwork(
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        server_id,
                                        view,
                                        640,
                                        TexturePriority::Visible,
                                    );
                                    if render_library_category_tile(
                                        ui, tokens, lang, view, idx, tile_w, tex,
                                    ) && !vid.is_empty()
                                    {
                                        action = HomeAction::OpenLibrary {
                                            server_id: server_id.to_string(),
                                            library_id: vid.to_string(),
                                            library_name: vname.to_string(),
                                        };
                                    }
                                },
                            );
                        }
                    });
                }

                // 5. Shelf 3: 海报墙 · 最近添加 (Filter pills + 6-col responsive 2:3 poster wall)
                let fallback_wall_items: Vec<Value> = if featured_all.is_empty() {
                    latest_by_library
                        .iter()
                        .filter_map(|row| row.get("items").and_then(|v| v.as_array()))
                        .flat_map(|arr| arr.iter().take(4).cloned())
                        .take(18)
                        .collect()
                } else {
                    Vec::new()
                };
                let wall_source = if featured_all.is_empty() {
                    fallback_wall_items.as_slice()
                } else {
                    featured_all
                };

                if !wall_source.is_empty() {
                    let filtered_wall = filter_poster_wall_items(wall_source, state.poster_wall_filter);
                    let visible_wall: Vec<&Value> = filtered_wall.iter().copied().take(12).collect();

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                            ui.label(typography::headline_md(
                                tr(lang, "海报墙 · 最近添加", "Poster Wall · Recently Added"),
                                tokens.text,
                            ));

                            let filters = [
                                HomePosterWallFilter::All,
                                HomePosterWallFilter::Movies,
                                HomePosterWallFilter::Series,
                                HomePosterWallFilter::Uhd4k,
                            ];
                            for f in filters {
                                let active = state.poster_wall_filter == f;
                                let label = if f == HomePosterWallFilter::All {
                                    format!("{} {}", f.label(lang), visible_wall.len())
                                } else {
                                    f.label(lang).to_string()
                                };
                                if pill_button(ui, tokens, None, &label, active).clicked() {
                                    state.poster_wall_filter = f;
                                }
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if render_see_all_link(ui, tokens, lang) {
                                    state.pending_open_all_recent = true;
                                }
                            });
                        });

                        if visible_wall.is_empty() {
                            Frame::new()
                                .fill(tokens.rail_bg)
                                .stroke(Stroke::new(1.0, tokens.border))
                                .corner_radius(CornerRadius::same(radii::LG as u8))
                                .inner_margin(Margin::symmetric(20, 18))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(typography::body_md(
                                            tr(
                                                lang,
                                                "当前筛选条件下暂无影片，点击重置筛选。",
                                                "No titles match this filter.",
                                            ),
                                            tokens.muted,
                                        ));
                                        if pill_button(
                                            ui,
                                            tokens,
                                            Some(regular::ARROW_COUNTER_CLOCKWISE),
                                            tr(lang, "显示全部", "Show All"),
                                            false,
                                        )
                                        .clicked()
                                        {
                                            state.poster_wall_filter = HomePosterWallFilter::All;
                                        }
                                    });
                                });
                        } else {
                            let avail_w = ui.available_width();
                            let cols = poster_wall_columns_for_width(avail_w);
                            let col_gap = spacing::GUTTER_MD;
                            let row_gap = spacing::GUTTER_LG;
                            let card_w = ((avail_w - col_gap * (cols.saturating_sub(1) as f32))
                                / cols as f32)
                                .max(110.0);

                            let rows = visible_wall.chunks(cols);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = row_gap;
                                for row_items in rows {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = col_gap;
                                        for item in row_items {
                                            let tex = request_poster_artwork(
                                                textures,
                                                rt,
                                                bus,
                                                store,
                                                image_cache,
                                                db,
                                                server_id,
                                                item,
                                                360,
                                                TexturePriority::Visible,
                                            );
                                            let cfg = PosterCardConfig {
                                                borderless: true,
                                                ..PosterCardConfig::new(
                                                    server_id,
                                                    item,
                                                    card_w,
                                                    PosterAspect::Portrait2x3,
                                                )
                                            };
                                            match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                                PosterCardAction::OpenDetail
                                                | PosterCardAction::OpenPerson => {
                                                    action = HomeAction::OpenDetail {
                                                        server_id: server_id.to_string(),
                                                        item_id: item_str(item, "Id").to_string(),
                                                        item: Some((*item).clone()),
                                                    };
                                                }
                                                PosterCardAction::PlayNow => {
                                                    action = HomeAction::PlayItem {
                                                        server_id: server_id.to_string(),
                                                        item_id: item_str(item, "Id").to_string(),
                                                    };
                                                }
                                                PosterCardAction::None => {}
                                            }
                                        }
                                    });
                                }
                            });
                        }
                    });
                }

                // 6. 追番待看 (Next Up 16:9)
                if !next_up.is_empty() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.horizontal(|ui| {
                            ui.label(typography::headline_md(
                                tr(lang, "追番待看", "Next Up"),
                                tokens.text,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(
                                    RichText::new(next_up.len().to_string())
                                        .font(typography::label_sm_font())
                                        .color(tokens.muted),
                                );
                            });
                        });

                        let avail_w = ui.available_width();
                        let cols = continue_watching_columns_for_width(avail_w);
                        let gap = spacing::GUTTER_MD;
                        let nw = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32)
                            .max(150.0);
                        let nh = card_height_for(nw, PosterAspect::Landscape16x9);
                        render_horizontal_strip(
                            ui,
                            ("home_next_up", server_id),
                            next_up.len(),
                            nw,
                            nh,
                            gap,
                            |ui, idx| {
                                let item = &next_up[idx];
                                let tex = request_landscape_artwork(
                                    textures,
                                    rt,
                                    bus,
                                    store,
                                    image_cache,
                                    db,
                                    server_id,
                                    item,
                                    560,
                                    TexturePriority::Visible,
                                );
                                let cfg = PosterCardConfig {
                                    borderless: true,
                                    ..PosterCardConfig::new(
                                        server_id,
                                        item,
                                        nw,
                                        PosterAspect::Landscape16x9,
                                    )
                                };
                                match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                    PosterCardAction::OpenDetail
                                    | PosterCardAction::OpenPerson => {
                                        action = HomeAction::OpenDetail {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                            item: Some(item.clone()),
                                        };
                                    }
                                    PosterCardAction::PlayNow => {
                                        action = HomeAction::PlayItem {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                        };
                                    }
                                    PosterCardAction::None => {}
                                }
                            },
                        );
                    });
                }

                // 7. Latest By Library (18+ libraries viewport-lazy strips!)
                let poster_w = 158.0;
                let poster_h = card_height_for(poster_w, PosterAspect::Portrait2x3);
                let row_height = 42.0 + poster_h + 10.0;

                for (lib_idx, row) in latest_by_library.iter().enumerate() {
                    let lib_id = item_str(row, "libraryId");
                    let lib_name = {
                        let n = item_str(row, "libraryName");
                        if n.is_empty() {
                            common::libraries(lang)
                        } else {
                            n
                        }
                    };
                    let lib_items = row
                        .get("items")
                        .and_then(|v| v.as_array())
                        .map(|a| a.as_slice())
                        .unwrap_or(&[]);
                    if lib_items.is_empty() {
                        continue;
                    }

                    let avail_w = ui.available_width();
                    let (row_rect, _) =
                        ui.allocate_exact_size(vec2(avail_w, row_height), Sense::hover());

                    // Viewport-lazy check BEFORE rendering horizontal ScrollArea or requesting textures
                    if !ui.is_rect_visible(row_rect.expand(row_height)) {
                        continue;
                    }

                    let mut row_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .id_salt(IdSalt::new(("home_lib_row", server_id, lib_id, lib_idx)))
                            .layout(Layout::top_down(Align::Min)),
                    );

                    row_ui.vertical(|ui| {
                        ui.set_width(avail_w);
                        ui.spacing_mut().item_spacing.y = 10.0;

                        ui.horizontal(|ui| {
                            ui.label(typography::headline_md(lib_name, tokens.text));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if render_see_all_link(ui, tokens, lang) && !lib_id.is_empty() {
                                    action = HomeAction::OpenLibrary {
                                        server_id: server_id.to_string(),
                                        library_id: lib_id.to_string(),
                                        library_name: lib_name.to_string(),
                                    };
                                }
                            });
                        });

                        render_horizontal_strip(
                            ui,
                            ("home_lib_strip", server_id, lib_id, lib_idx),
                            lib_items.len(),
                            poster_w,
                            poster_h,
                            spacing::GUTTER_MD,
                            |ui, idx| {
                                let item = &lib_items[idx];
                                let tex = request_poster_artwork(
                                    textures,
                                    rt,
                                    bus,
                                    store,
                                    image_cache,
                                    db,
                                    server_id,
                                    item,
                                    360,
                                    TexturePriority::Visible,
                                );
                                let cfg = PosterCardConfig {
                                    borderless: true,
                                    ..PosterCardConfig::new(
                                        server_id,
                                        item,
                                        poster_w,
                                        PosterAspect::Portrait2x3,
                                    )
                                };
                                match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                    PosterCardAction::OpenDetail
                                    | PosterCardAction::OpenPerson => {
                                        action = HomeAction::OpenDetail {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                            item: Some(item.clone()),
                                        };
                                    }
                                    PosterCardAction::PlayNow => {
                                        action = HomeAction::PlayItem {
                                            server_id: server_id.to_string(),
                                            item_id: item_str(item, "Id").to_string(),
                                        };
                                    }
                                    PosterCardAction::None => {}
                                }
                            },
                        );
                    });
                }
            });
    });

    state.scrolled = scroll_out.state.clamped_offset().y > 16.0;
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::emby::ImageCache;
    use crate::core::event_bus::CoreEvent;
    use crate::ui::theme::{ThemeMode, ThemeTokens};
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use tokio::sync::mpsc::UnboundedReceiver;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String)>) {
            match shape {
                Shape::Text(ts) => {
                    out.push((ts.visual_bounding_rect(), ts.galley.text().to_string()));
                }
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    fn make_test_deps() -> (
        tokio::runtime::Runtime,
        CoreEventBus,
        UnboundedReceiver<CoreEvent>,
        Arc<ConfigStore>,
        SharedImageCache,
        TextureCache,
        PathBuf,
    ) {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (bus, rx) = CoreEventBus::new();
        let tmp_dir = std::env::temp_dir().join(format!(
            "nerv_test_home_view_{}",
            std::process::id()
        ));
        let store = Arc::new(ConfigStore::load_from_dir(tmp_dir.clone()));
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::default()));
        let textures = TextureCache::default();
        (rt, bus, rx, store, image_cache, textures, tmp_dir)
    }

    #[test]
    fn responsive_columns_and_hero_badges_match_spec() {
        assert_eq!(poster_wall_columns_for_width(1300.0), 6);
        assert_eq!(poster_wall_columns_for_width(1100.0), 5);
        assert_eq!(poster_wall_columns_for_width(820.0), 4);
        assert_eq!(poster_wall_columns_for_width(600.0), 3);
        assert_eq!(poster_wall_columns_for_width(480.0), 2);

        assert_eq!(continue_watching_columns_for_width(1200.0), 4);
        assert_eq!(continue_watching_columns_for_width(880.0), 3);
        assert_eq!(continue_watching_columns_for_width(640.0), 2);

        let hero = json!({
            "ProductionYear": 2014,
            "Genres": ["科幻", "冒险", "剧情"],
            "RunTimeTicks": 101_400_000_000_u64, // 169 min
            "MediaSources": [{ "Name": "Interstellar.2014.2160p.REMUX.mkv" }],
            "MediaStreams": [
                { "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" },
                { "Type": "Audio", "DisplayTitle": "TrueHD Atmos 7.1" }
            ]
        });
        assert_eq!(
            extract_hero_badges(&hero),
            vec!["4K REMUX", "DOLBY VISION", "ATMOS"]
        );
        assert_eq!(
            format_hero_meta_line(&hero, UiLang::Zh),
            "2014 · 科幻 / 冒险 · 169 分钟"
        );
    }

    #[test]
    fn library_category_tile_omits_missing_or_zero_child_count() {
        let with_count = json!({ "Id": "lib-1", "Name": "电影片库", "CollectionType": "movies", "ChildCount": 842 });
        let missing_count = json!({ "Id": "lib-2", "Name": "热门剧集", "CollectionType": "tvshows" });
        let zero_count = json!({ "Id": "lib-3", "Name": "动画番剧", "CollectionType": "tvshows", "ChildCount": 0 });

        assert_eq!(extract_library_child_count(&with_count), Some(842));
        assert_eq!(extract_library_child_count(&missing_count), None);
        assert_eq!(extract_library_child_count(&zero_count), None);

        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                ..Default::default()
            },
            |ui| {
                ui.horizontal(|ui| {
                    let _ = render_library_category_tile(ui, &tokens, UiLang::Zh, &with_count, 0, 220.0, None);
                    let _ = render_library_category_tile(ui, &tokens, UiLang::Zh, &missing_count, 1, 220.0, None);
                    let _ = render_library_category_tile(ui, &tokens, UiLang::Zh, &zero_count, 2, 220.0, None);
                });
            },
        );
        out.textures_delta.clear();

        let texts = collect_text_shapes(&out.shapes);
        assert!(texts.iter().any(|(_, t)| t == "842"));
        assert!(!texts.iter().any(|(_, t)| t == "0"), "must never render 0 for missing/zero ChildCount");
        assert!(texts.iter().any(|(_, t)| t == "电影片库"));
        assert!(texts.iter().any(|(_, t)| t == "热门剧集"));
        assert!(texts.iter().any(|(_, t)| t == "动画番剧"));
    }

    #[test]
    fn poster_wall_filter_pills_filter_movies_series_and_4k() {
        let items = vec![
            json!({
                "Id": "m-4k",
                "Name": "沙丘 2",
                "Type": "Movie",
                "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
            }),
            json!({
                "Id": "m-hd",
                "Name": "寄生虫",
                "Type": "Movie",
                "MediaStreams": [{ "Type": "Video", "Width": 1920 }]
            }),
            json!({
                "Id": "s-1",
                "Name": "葬送的芙莉莲",
                "Type": "Series"
            }),
        ];

        assert_eq!(filter_poster_wall_items(&items, HomePosterWallFilter::All).len(), 3);
        let movies = filter_poster_wall_items(&items, HomePosterWallFilter::Movies);
        assert_eq!(movies.len(), 2);
        let series = filter_poster_wall_items(&items, HomePosterWallFilter::Series);
        assert_eq!(series.len(), 1);
        assert_eq!(item_str(series[0], "Id"), "s-1");
        let uhd = filter_poster_wall_items(&items, HomePosterWallFilter::Uhd4k);
        assert_eq!(uhd.len(), 1);
        assert_eq!(item_str(uhd[0], "Id"), "m-4k");
    }

    #[test]
    fn home_view_renders_shelves_without_hardcoded_alex_and_wires_see_all() {
        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = HomeViewState::default();

        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [
                    { "Id": "v-1", "Name": "电影片库", "CollectionType": "movies", "ChildCount": 842 },
                    { "Id": "v-2", "Name": "热门剧集", "CollectionType": "tvshows" }
                ],
                "resume": [
                    {
                        "Id": "r-1",
                        "Name": "沙丘 2",
                        "Type": "Movie",
                        "ProductionYear": 2024,
                        "RunTimeTicks": 100_000_000_000_u64,
                        "UserData": { "PlaybackPositionTicks": 50_000_000_000_u64, "PlayedPercentage": 50.0 }
                    }
                ],
                "featured": [
                    {
                        "Id": "f-1",
                        "Name": "星际穿越",
                        "Type": "Movie",
                        "Overview": "穿越虫洞寻找家园",
                        "ProductionYear": 2014,
                        "CommunityRating": 9.4,
                        "RunTimeTicks": 101_400_000_000_u64,
                        "Genres": ["科幻", "冒险"],
                        "BackdropImageTags": ["bd-1"],
                        "MediaSources": [{ "Name": "Interstellar.REMUX.mkv" }],
                        "MediaStreams": [
                            { "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" },
                            { "Type": "Audio", "DisplayTitle": "Atmos" }
                        ]
                    }
                ],
                "nextUp": [],
                "latestByLibrary": []
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        let sync_status = CatalogSyncStatus {
            server_id: "srv-1".into(),
            scope_key: "all".into(),
            running: true,
            synced_count: 8650,
            total_count: 30084,
            throttled_ms: 0,
            rate_limited: false,
            last_sync_ms: 0,
            error: None,
        };
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1400.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    Some(&sync_status),
                    20,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out.textures_delta.clear();

        let texts = collect_text_shapes(&out.shapes);
        assert!(
            !texts.iter().any(|(_, t)| t.contains("Alex")),
            "home_view must never hardcode 'Alex' when active_username is None"
        );
        assert!(
            !texts.iter().any(|(_, t)| t.contains("增量同步")),
            "home_view shelf headers must not display inline '增量同步' badge"
        );
        assert!(
            !texts.iter().any(|(_, t)| t.contains("跨端已同步")),
            "home_view shelf headers must not display inline '跨端已同步' badge"
        );
        assert!(texts.iter().any(|(_, t)| t == "星际穿越"));
        assert!(texts.iter().any(|(_, t)| t.contains("立即播放")));
        assert!(texts.iter().any(|(_, t)| t == "9.4"));
        assert!(texts.iter().any(|(_, t)| t == "科幻"));
        assert!(texts.iter().any(|(_, t)| t == "继续观看"));
        assert!(texts.iter().any(|(_, t)| t == "媒体库"));
        assert!(texts.iter().any(|(_, t)| t == "海报墙 · 最近添加"));
        assert!(texts.iter().any(|(_, t)| t == "4K 原盘"));
        assert!(texts.iter().any(|(_, t)| t == "842"));
        assert!(!texts.iter().any(|(_, t)| t == "0"));

        // Verify 54x54 circular frosted-glass play button (r=27) & 40x40 info glass button (r=20)
        let has_play_circle = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Circle(c) if (c.radius - 27.0).abs() <= 1.0 && c.fill == tokens.hero_circle_glass_fill
            )
        });
        assert!(has_play_circle, "Home Hero must render 54x54 frosted-glass circular play button");
        let has_info_circle = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Circle(c) if (c.radius - 20.0).abs() <= 1.0 && c.fill == tokens.hero_circle_glass_fill
            )
        });
        assert!(has_info_circle, "Home Hero must render 40x40 circular glass info button");

        // Verify Home shelves use borderless resting cards (`12px` rounded rects without `1px tokens.border` stroke)
        let has_bordered_card_at_rest = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(
            !has_bordered_card_at_rest,
            "Home shelves & category tiles must be borderless at rest"
        );

        // Run one settle frame with active_username set, then click Continue Watching "查看全部"
        state.active_username = Some("Shinji".into());
        let mut settle_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1400.0))),
                time: Some(0.02),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        settle_out.textures_delta.clear();
        let settle_texts = collect_text_shapes(&settle_out.shapes);
        assert!(
            !settle_texts.iter().any(|(_, t)| t == "Shinji"),
            "home_view must not render a floating active_username badge over the Hero"
        );
        let see_all_rect = settle_texts
            .iter()
            .find(|(_, t)| t.contains("查看全部"))
            .map(|(r, _)| *r)
            .expect("Continue Watching 查看全部 button visible");
        let click_pos = see_all_rect.center();
        for (dt, pressed) in [(0.05, true), (0.10, false)] {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 1400.0))),
                    time: Some(dt),
                    events: vec![
                        egui::Event::PointerMoved(click_pos),
                        egui::Event::PointerButton {
                            pos: click_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let _ = render_home_view(
                        ui,
                        &tokens,
                        UiLang::Zh,
                        &mut state,
                        Some(&bundle),
                        false,
                        false,
                        "srv-1",
                        "Home NAS",
                        None,
                        0,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                },
            );
            o.textures_delta.clear();
            if !pressed {
                let t2 = collect_text_shapes(&o.shapes);
                assert!(
                    !t2.iter().any(|(_, t)| t == "Shinji"),
                    "home_view must not render a floating active_username badge over the Hero"
                );
            }
        }
        assert!(
            state.pending_open_continue_watching,
            "clicking Continue Watching 查看全部 must set pending_open_continue_watching"
        );
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn onboarding_welcome_renders_and_triggers_actions() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                let act = render_onboarding_welcome(ui, &tokens, UiLang::Zh);
                assert_eq!(act, HomeAction::None);
            },
        );
        out.textures_delta.clear();
        let texts = collect_text_shapes(&out.shapes);
        assert!(texts.iter().any(|(_, t)| t.contains("添加第一个 Emby 服务器")));
        assert!(texts.iter().any(|(_, t)| t.contains("播放本地 / 蓝光原盘")));
    }

    #[test]
    fn light_mode_hero_uses_silver_white_scrim_dark_ink_and_topbar_scrim() {
        fn collect_colored_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String, Color32)> {
            fn walk(shape: &Shape, out: &mut Vec<(Rect, String, Color32)>) {
                match shape {
                    Shape::Text(ts) => {
                        let col = ts
                            .override_text_color
                            .or_else(|| ts.galley.job.sections.first().map(|s| s.format.color))
                            .unwrap_or(Color32::TRANSPARENT);
                        out.push((ts.visual_bounding_rect(), ts.galley.text().to_string(), col));
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        }

        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let mut state = HomeViewState::default();
        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [],
                "resume": [],
                "featured": [
                    {
                        "Id": "f-1",
                        "Name": "星际穿越",
                        "Type": "Movie",
                        "Overview": "穿越虫洞寻找家园",
                        "ProductionYear": 2014,
                        "Genres": ["科幻"],
                        "CommunityRating": 8.9,
                        "BackdropImageTags": ["bd-1"]
                    }
                ],
                "nextUp": [],
                "latestByLibrary": []
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &light,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out.textures_delta.clear();

        let texts = collect_colored_texts(&out.shapes);
        let dark_ink = Color32::from_rgb(29, 29, 31); // #1D1D1F

        let (_, _, title_col) = texts
            .iter()
            .find(|(_, t, _)| t == "星际穿越")
            .cloned()
            .expect("hero fallback title");
        assert_eq!(title_col, dark_ink, "Light mode hero title must use #1D1D1F");

        let (_, _, rating_col) = texts
            .iter()
            .find(|(_, t, _)| t == "8.9")
            .cloned()
            .expect("hero rating text 8.9");
        assert_eq!(rating_col, dark_ink, "Light mode hero rating must use #1D1D1F");

        let (_, _, cta_col) = texts
            .iter()
            .find(|(_, t, _)| t.contains("立即播放"))
            .cloned()
            .expect("hero primary CTA 立即播放");
        assert_eq!(cta_col, dark_ink, "Light mode play CTA label must use #1D1D1F");

        let has_silver_topbar_scrim = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == Color32::from_rgba_unmultiplied(245, 245, 247, 215))
            )
        });
        assert!(
            has_silver_topbar_scrim,
            "Light mode hero must paint y=0..72px Apple silver-white topbar scrim"
        );

        let has_light_glass_circle = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Circle(c) if (c.radius - 27.0).abs() <= 1.0 && c.fill == light.hero_circle_glass_fill
            )
        });
        assert!(has_light_glass_circle, "Light mode hero play button must use light frosted glass fill");

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn home_hero_renders_logo_contrast_modes_and_text_fallback() {
        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();

        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [],
                "resume": [],
                "featured": [
                    {
                        "Id": "f-logo-1",
                        "Name": "银翼杀手 2049",
                        "Type": "Movie",
                        "Overview": "复制人调查尘封的秘密",
                        "ProductionYear": 2017,
                        "Genres": ["科幻"],
                        "CommunityRating": 9.0,
                        "BackdropImageTags": ["bd-logo-1"],
                        "ImageTags": { "Logo": "tag-logo-1" }
                    }
                ],
                "nextUp": [],
                "latestByLibrary": []
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        let logo_key = TextureCache::emby_image_key(
            "srv-1",
            "f-logo-1",
            "Logo",
            "tag=tag-logo-1&format=Png",
        );

        // 1. Before Logo is decoded -> graceful text title fallback
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = HomeViewState::default();
        let mut out_fallback = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &dark,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out_fallback.textures_delta.clear();
        let fallback_texts = collect_text_shapes(&out_fallback.shapes);
        assert!(
            fallback_texts.iter().any(|(_, t)| t == "银翼杀手 2049"),
            "when Logo is absent or pending, hero must render display_lg fallback title"
        );

        // 2. White monochrome Logo in Light mode -> tinted #1D1D1F without dark capsule
        let white_logo_rgba = vec![250, 250, 252, 255].repeat(200 * 50);
        textures.on_texture_decoded(
            &ctx,
            logo_key.clone(),
            200,
            50,
            white_logo_rgba.clone(),
            white_logo_rgba.len(),
        );
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let mut out_white_light = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &light,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out_white_light.textures_delta.clear();
        let white_light_texts = collect_text_shapes(&out_white_light.shapes);
        assert!(
            !white_light_texts.iter().any(|(_, t)| t == "银翼杀手 2049"),
            "when Logo texture is loaded, hero must render Logo instead of duplicate text title"
        );
        let logo_tex_id = textures.get(&logo_key).unwrap();
        let has_tinted_logo = out_white_light.shapes.iter().any(|cs| match &cs.shape {
            Shape::Rect(r) => {
                r.fill_texture_id() == logo_tex_id && r.fill == Color32::from_rgb(29, 29, 31)
            }
            Shape::Mesh(m) => {
                m.texture_id == logo_tex_id
                    && m.vertices
                        .iter()
                        .all(|v| v.color == Color32::from_rgb(29, 29, 31))
            }
            _ => false,
        });
        assert!(
            has_tinted_logo,
            "Light mode white/silver Logo must be tinted #1D1D1F"
        );

        // 3. Bright colored Logo in Light mode -> soft dark-mist translucent capsule behind Logo
        let bright_gold_rgba = vec![255, 210, 40, 255].repeat(200 * 50);
        textures.on_texture_decoded(
            &ctx,
            logo_key.clone(),
            200,
            50,
            bright_gold_rgba.clone(),
            bright_gold_rgba.len(),
        );
        let mut out_colored_light = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &light,
                    UiLang::Zh,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out_colored_light.textures_delta.clear();
        let has_dark_mist_capsule = out_colored_light.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.fill == Color32::from_rgba_unmultiplied(20, 20, 24, 175)
            )
        });
        assert!(
            has_dark_mist_capsule,
            "Light mode bright colored Logo must render soft dark-mist capsule behind Logo"
        );

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn home_hero_circular_play_and_info_buttons_emit_actions() {
        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = HomeViewState::default();
        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [],
                "resume": [],
                "featured": [
                    {
                        "Id": "m-cta-1",
                        "Name": "沙丘 2",
                        "Type": "Movie",
                        "Overview": "沙漠史诗",
                        "ProductionYear": 2024,
                        "BackdropImageTags": ["bd-cta-1"]
                    }
                ],
                "nextUp": [],
                "latestByLibrary": []
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        let mut settle = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_home_view(
                    ui,
                    &tokens,
                    UiLang::En,
                    &mut state,
                    Some(&bundle),
                    false,
                    false,
                    "srv-1",
                    "Home NAS",
                    None,
                    0,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        settle.textures_delta.clear();

        let play_circle_center = settle
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Circle(c) if (c.radius - 27.0).abs() <= 1.0 => Some(c.center),
                _ => None,
            })
            .expect("54x54 play circle present");

        let info_circle_center = settle
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Circle(c) if (c.radius - 20.0).abs() <= 1.0 => Some(c.center),
                _ => None,
            })
            .expect("40x40 info circle present");

        let mut play_act = HomeAction::None;
        for (dt, pressed) in [(0.05, true), (0.10, false)] {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                    time: Some(dt),
                    events: vec![
                        egui::Event::PointerMoved(play_circle_center),
                        egui::Event::PointerButton {
                            pos: play_circle_center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    play_act = render_home_view(
                        ui,
                        &tokens,
                        UiLang::En,
                        &mut state,
                        Some(&bundle),
                        false,
                        false,
                        "srv-1",
                        "Home NAS",
                        None,
                        0,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                },
            );
            o.textures_delta.clear();
        }
        assert_eq!(
            play_act,
            HomeAction::PlayItem {
                server_id: "srv-1".into(),
                item_id: "m-cta-1".into()
            }
        );

        let mut info_act = HomeAction::None;
        for (dt, pressed) in [(0.20, true), (0.25, false)] {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                    time: Some(dt),
                    events: vec![
                        egui::Event::PointerMoved(info_circle_center),
                        egui::Event::PointerButton {
                            pos: info_circle_center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    info_act = render_home_view(
                        ui,
                        &tokens,
                        UiLang::En,
                        &mut state,
                        Some(&bundle),
                        false,
                        false,
                        "srv-1",
                        "Home NAS",
                        None,
                        0,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                },
            );
            o.textures_delta.clear();
        }
        assert!(matches!(
            info_act,
            HomeAction::OpenDetail { ref server_id, ref item_id, .. }
                if server_id == "srv-1" && item_id == "m-cta-1"
        ));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn home_shelves_are_borderless_at_rest_across_16_9_and_2_3_and_themes() {
        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();
        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [
                    { "Id": "v-1", "Name": "Movies", "CollectionType": "movies", "ChildCount": 120 }
                ],
                "resume": [
                    { "Id": "r-1", "Name": "Resume 1", "Type": "Movie", "ProductionYear": 2024 }
                ],
                "featured": [
                    { "Id": "f-1", "Name": "Featured 1", "Type": "Movie", "ProductionYear": 2024, "BackdropImageTags": ["bd-1"] }
                ],
                "nextUp": [
                    { "Id": "n-1", "Name": "Next Up 1", "Type": "Episode", "SeriesName": "Show", "ParentIndexNumber": 1, "IndexNumber": 2 }
                ],
                "latestByLibrary": [
                    {
                        "libraryId": "lib-1",
                        "libraryName": "Latest Movies",
                        "items": [{ "Id": "l-1", "Name": "Latest 1", "Type": "Movie", "ProductionYear": 2025 }]
                    }
                ]
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut state = HomeViewState::default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 2200.0))),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_home_view(
                        ui,
                        &tokens,
                        UiLang::En,
                        &mut state,
                        Some(&bundle),
                        false,
                        false,
                        "srv-1",
                        "Home NAS",
                        None,
                        0,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                },
            );
            out.textures_delta.clear();

            let has_rest_border = out.shapes.iter().any(|cs| {
                matches!(
                    &cs.shape,
                    Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                        && r.stroke == Stroke::new(1.0, tokens.border)
                )
            });
            assert!(
                !has_rest_border,
                "{mode:?} home 16:9, 2:3, and category shelves must omit 1px rest borders"
            );
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn home_hero_meshes_preserve_premultiplied_color32_invariants() {
        fn assert_shape_meshes_premultiplied(shape: &Shape, mesh_count: &mut usize) {
            match shape {
                Shape::Mesh(m) => {
                    *mesh_count += 1;
                    for v in &m.vertices {
                        let c = v.color;
                        assert!(
                            c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                            "home Hero raw Mesh vertex color {:?} violates premultiplied invariant",
                            c
                        );
                    }
                }
                Shape::Vec(v) => {
                    for s in v {
                        assert_shape_meshes_premultiplied(s, mesh_count);
                    }
                }
                _ => {}
            }
        }

        let (rt, bus, _rx, store, image_cache, mut textures, tmp_dir) = make_test_deps();
        let ctx = egui::Context::default();
        let bundle = CachedHomePayload {
            bundle: json!({
                "views": [],
                "resume": [],
                "featured": [
                    {
                        "Id": "f-hero-1",
                        "Name": "星际穿越",
                        "Type": "Movie",
                        "Overview": "穿越虫洞寻找人类新家园",
                        "ProductionYear": 2014,
                        "CommunityRating": 9.4,
                        "RunTimeTicks": 101_400_000_000_u64,
                        "Genres": ["科幻", "冒险"],
                        "BackdropImageTags": ["bd-hero-1"],
                        "MediaSources": [{ "Name": "Interstellar.2160p.REMUX.mkv" }],
                        "MediaStreams": [
                            { "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" },
                            { "Type": "Audio", "DisplayTitle": "TrueHD Atmos 7.1" }
                        ]
                    }
                ],
                "nextUp": [],
                "latestByLibrary": []
            }),
            updated_at_ms: 0,
            from_cache: false,
        };

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut state = HomeViewState::default();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 900.0))),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_home_view(
                        ui,
                        &tokens,
                        UiLang::Zh,
                        &mut state,
                        Some(&bundle),
                        false,
                        false,
                        "srv-1",
                        "Home NAS",
                        None,
                        0,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                },
            );
            out.textures_delta.clear();

            let mut raw_mesh_count = 0usize;
            for cs in &out.shapes {
                assert_shape_meshes_premultiplied(&cs.shape, &mut raw_mesh_count);
            }
            assert!(
                raw_mesh_count >= 4,
                "{mode:?} home Hero must emit gradient Mesh shapes (got {raw_mesh_count})"
            );

            let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
            let mut tess_mesh_count = 0usize;
            for cp in &primitives {
                if let egui::epaint::Primitive::Mesh(m) = &cp.primitive {
                    tess_mesh_count += 1;
                    for v in &m.vertices {
                        let c = v.color;
                        assert!(
                            c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                            "{mode:?} tessellated Hero vertex color {:?} violates premultiplied invariant",
                            c
                        );
                    }
                }
            }
            assert!(tess_mesh_count > 0, "{mode:?} must produce tessellated meshes");
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
