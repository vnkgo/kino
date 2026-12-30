use crate::core::db::CatalogDb;
use crate::core::emby::{MediaSegment, SharedImageCache};
use crate::core::event_bus::CoreEventBus;
use crate::core::store::ConfigStore;
use crate::ui::glass_blur::{
    build_frosted_backdrop_shapes, paint_cover_ambient_glow, paint_frosted_backdrop_ex,
    DEFAULT_GLASS_SATURATION,
};
use crate::ui::i18n::{common, format_relative_watched, tr, UiLang};
use crate::ui::poster_card::{
    card_height_for, render_poster_card, PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{cover_uv_rect, TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    badge_pill, ease_out_cubic, empty_state, frosted_dropdown_item, frosted_glass_frame,
    frosted_select_dropdown, icon_circle_button, loading_spinner, paint_icon, pill_button,
    render_horizontal_strip,
};
use egui::epaint::{CornerRadius, Mesh, Shape, Stroke, StrokeKind};
use egui::{
    pos2, vec2, Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, IdSalt, Image,
    Key, Label, Layout, Margin, Order, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct DetailViewState {
    pub server_id: String,
    pub item_id: String,
    pub item: Option<Value>,
    pub seasons: Vec<Value>,
    pub selected_season_id: Option<String>,
    pub episodes: Vec<Value>,
    pub focused_episode_id: Option<String>,
    pub boxset_children: Vec<Value>,
    pub similar_items: Vec<Value>,
    pub media_segments: Vec<MediaSegment>,
    pub selected_source_id: Option<String>,
    pub selected_audio_index: Option<i64>,
    pub selected_primary_sub_index: Option<i64>,
    pub selected_secondary_sub_index: Option<i64>,
    pub loading: bool,
    pub offline: bool,
    pub show_anime4k_popover: bool,
    pub scrolled: bool,
    pub pending_scroll_y: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DetailAction {
    None,
    Back,
    Play {
        server_id: String,
        item_id: String,
        media_source_id: Option<String>,
        audio_index: Option<i64>,
        primary_sub_index: Option<i64>,
        secondary_sub_index: Option<i64>,
    },
    SelectSeason(String),
    FocusEpisode(String),
    OpenDetail {
        server_id: String,
        item_id: String,
        item: Option<Value>,
    },
    OpenPerson {
        server_id: String,
        person_id: String,
        person_name: String,
    },
    SearchOtherSources {
        item: Value,
    },
    OpenSubtitleSearch {
        item_id: String,
        title: String,
    },
    ToggleFavorite {
        item_id: String,
        is_fav: bool,
    },
    TogglePlayed {
        item_id: String,
        is_played: bool,
    },
    LaunchExternal {
        player: String,
        item_id: String,
        media_source_id: Option<String>,
    },
    SetAnime4kPreset(String),
    SaveSeriesPrefs {
        series_id: String,
        audio_index: Option<i64>,
        sub_index: Option<i64>,
        sec_sub_index: Option<i64>,
    },
}

fn item_str<'a>(val: &'a Value, key: &str) -> &'a str {
    val.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn ticks_to_sec(ticks: Option<f64>) -> f64 {
    match ticks {
        Some(t) if t.is_finite() && t > 0.0 => t / 10_000_000.0,
        _ => 0.0,
    }
}

fn format_duration_sec(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn format_runtime_minutes(sec: f64, lang: UiLang) -> String {
    let mins = (sec / 60.0).round().max(1.0) as u64;
    match lang {
        UiLang::Zh => format!("{mins} 分钟"),
        UiLang::En => format!("{mins} min"),
    }
}

fn format_remaining_minutes(runtime_sec: f64, pos_sec: f64, lang: UiLang) -> String {
    let rem_mins = ((runtime_sec - pos_sec).max(0.0) / 60.0).round().max(1.0) as u64;
    match lang {
        UiLang::Zh => format!("剩余 {rem_mins} 分钟"),
        UiLang::En => format!("{rem_mins}m left"),
    }
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut idx = 0usize;
    while v >= 1024.0 && idx + 1 < UNITS.len() {
        v /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.2} {}", UNITS[idx])
    }
}

fn format_bitrate_human(bps: u64) -> String {
    if bps == 0 {
        return String::new();
    }
    if bps >= 1_000_000 {
        format!("{:.1} Mbps", bps as f64 / 1_000_000.0)
    } else {
        format!("{} kbps", (bps as f64 / 1000.0).round() as u64)
    }
}

fn format_premiere_iso(item: &Value) -> String {
    if let Some(raw) = item.get("PremiereDate").and_then(|v| v.as_str()) {
        if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
            return dt.format("%Y-%m-%d").to_string();
        }
        if raw.len() >= 10 {
            return raw[..10].to_string();
        }
    }
    item.get("ProductionYear")
        .and_then(|v| v.as_u64())
        .map(|y| y.to_string())
        .unwrap_or_default()
}

fn parse_last_played_ms(item: &Value) -> u64 {
    let Some(raw) = item
        .get("UserData")
        .and_then(|u| u.get("LastPlayedDate"))
        .and_then(|v| v.as_str())
    else {
        return 0;
    };
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.timestamp_millis().max(0) as u64)
        .unwrap_or(0)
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

fn paint_horizontal_gradient(ui: &Ui, rect: Rect, left_color: Color32, right_color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), left_color);
    mesh.colored_vertex(rect.right_top(), right_color);
    mesh.colored_vertex(rect.right_bottom(), right_color);
    mesh.colored_vertex(rect.left_bottom(), left_color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

fn extract_tech_badges(streams: &[Value]) -> Vec<String> {
    let mut badges: Vec<String> = Vec::new();
    let mut push_unique = |s: &str| {
        if !badges.iter().any(|x| x == s) {
            badges.push(s.to_string());
        }
    };

    for st in streams {
        let st_type = item_str(st, "Type");
        let codec = item_str(st, "Codec").to_ascii_uppercase();
        let title = item_str(st, "DisplayTitle").to_ascii_lowercase();
        if st_type.eq_ignore_ascii_case("Video") {
            let w = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
            let h = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
            if w >= 3500 || h >= 2000 {
                push_unique("4K");
            } else if w >= 1800 || h >= 1000 {
                push_unique("1080P");
            }
            let rt = item_str(st, "VideoRangeType").to_ascii_lowercase();
            let vr = item_str(st, "VideoRange").to_ascii_lowercase();
            if rt.contains("dovi") || vr.contains("dolby") {
                push_unique("DOLBY VISION");
            } else if rt.contains("hdr10plus") {
                push_unique("HDR10+");
            } else if rt.contains("hdr") || vr.contains("hdr") {
                push_unique("HDR10");
            }
            if !codec.is_empty() {
                push_unique(&codec);
            }
            if let Some(bd) = st.get("BitDepth").and_then(|v| v.as_u64()) {
                if bd >= 10 {
                    push_unique("10BIT");
                }
            }
        } else if st_type.eq_ignore_ascii_case("Audio") {
            if title.contains("atmos") {
                push_unique("ATMOS");
            } else if codec == "TRUEHD" || title.contains("truehd") {
                push_unique("TRUEHD");
            } else if codec.contains("DTS") || title.contains("dts-hd") {
                push_unique("DTS-HD");
            } else if matches!(codec.as_str(), "FLAC" | "AAC" | "EAC3" | "AC3") {
                push_unique(&codec);
            }
        }
    }
    badges.truncate(6);
    badges
}

fn format_media_source_label(src: &Value, lang: UiLang) -> String {
    let streams = src
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let video = streams
        .iter()
        .find(|s| item_str(s, "Type").eq_ignore_ascii_case("Video"));
    let res = video
        .and_then(|v| {
            let w = v.get("Width").and_then(|x| x.as_u64()).unwrap_or(0);
            let h = v.get("Height").and_then(|x| x.as_u64()).unwrap_or(0);
            if w >= 3800 || h >= 2000 {
                Some("4K".to_string())
            } else if h > 0 {
                Some(format!("{h}p"))
            } else {
                None
            }
        })
        .unwrap_or_default();
    let codec = video
        .map(|v| item_str(v, "Codec").to_ascii_uppercase())
        .unwrap_or_default();
    let bitrate = src
        .get("Bitrate")
        .and_then(|v| v.as_u64())
        .map(format_bitrate_human)
        .unwrap_or_default();
    let size = src
        .get("Size")
        .and_then(|v| v.as_u64())
        .filter(|&s| s > 0)
        .map(format_bytes_human)
        .unwrap_or_default();

    let meta: Vec<String> = [res, codec, bitrate, size]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    let base = {
        let n = item_str(src, "Name");
        if !n.is_empty() {
            n
        } else {
            let c = item_str(src, "Container");
            if !c.is_empty() {
                c
            } else {
                tr(lang, "默认版本", "Default")
            }
        }
    };
    if meta.is_empty() {
        base.to_string()
    } else {
        format!("{base} ({})", meta.join(" · "))
    }
}

fn format_audio_label(st: &Value, ordinal: usize, lang: UiLang) -> String {
    let dt = item_str(st, "DisplayTitle").trim();
    if !dt.is_empty() {
        return dt.to_string();
    }
    let l = item_str(st, "Language").to_ascii_uppercase();
    let t = item_str(st, "Title").to_string();
    let c = item_str(st, "Codec").to_ascii_uppercase();
    let ch = {
        let layout = item_str(st, "ChannelLayout");
        if !layout.is_empty() {
            layout.to_string()
        } else if let Some(n) = st.get("Channels").and_then(|v| v.as_u64()) {
            format!("{n}ch")
        } else {
            String::new()
        }
    };
    let parts: Vec<String> = [l, t, c, ch]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        match lang {
            UiLang::Zh => format!("音轨 #{ordinal}"),
            UiLang::En => format!("Audio #{ordinal}"),
        }
    } else {
        parts.join(" · ")
    }
}

fn format_sub_label(st: &Value, ordinal: usize, lang: UiLang) -> String {
    let dt = item_str(st, "DisplayTitle").trim();
    let base = if !dt.is_empty() {
        dt.to_string()
    } else {
        let parts: Vec<String> = [
            item_str(st, "Language").to_ascii_uppercase(),
            item_str(st, "Title").to_string(),
            item_str(st, "Codec").to_ascii_uppercase(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
        if parts.is_empty() {
            match lang {
                UiLang::Zh => format!("字幕 #{ordinal}"),
                UiLang::En => format!("Subtitle #{ordinal}"),
            }
        } else {
            parts.join(" · ")
        }
    };
    let is_ext = st
        .get("IsExternal")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if is_ext {
        format!("{base} ({})", tr(lang, "外挂", "External"))
    } else {
        base
    }
}

fn anime4k_presets(lang: UiLang) -> [(&'static str, &'static str); 10] {
    [
        ("off", tr(lang, "关闭 Anime4K", "Off")),
        ("mode_a", tr(lang, "Mode A（高频细节恢复 · Fast）", "Mode A (Fast)")),
        ("mode_b", tr(lang, "Mode B（柔和降噪恢复 · Fast）", "Mode B (Soft · Fast)")),
        ("mode_c", tr(lang, "Mode C（强力去噪超分 · Fast）", "Mode C (Denoise · Fast)")),
        ("mode_aa", tr(lang, "Mode A+A（双倍锐化 · 经典番剧）", "Mode A+A (Sharp)")),
        ("mode_bb", tr(lang, "Mode B+B（双倍柔和 · 柔和作画）", "Mode B+B (Soft)")),
        ("mode_ca", tr(lang, "Mode C+A（去噪+锐化 · 老片修复）", "Mode C+A (Restore)")),
        ("mode_a_hq", tr(lang, "Mode A HQ（VL 高精度 · 推荐高端卡）", "Mode A HQ (VL)")),
        ("mode_b_hq", tr(lang, "Mode B HQ（VL 柔和高质量）", "Mode B HQ (VL)")),
        ("mode_c_hq", tr(lang, "Mode C HQ（VL 强去噪高质量）", "Mode C HQ (VL)")),
    ]
}

fn request_backdrop_or_primary(
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    item: &Value,
    max_width: u32,
) -> Option<(egui::TextureId, [u32; 2])> {
    let iid = item_str(item, "Id");
    if iid.is_empty() {
        return None;
    }
    if let Some(tag) = item
        .get("BackdropImageTags")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
    {
        let qs = format!("tag={tag}&maxWidth={max_width}&quality=88");
        return textures.request_emby_image(
            rt,
            bus,
            store,
            image_cache,
            db,
            server_id,
            iid,
            "Backdrop",
            &qs,
            TexturePriority::Immediate,
        );
    }
    let parent_bd_id = item_str(item, "ParentBackdropItemId");
    if !parent_bd_id.is_empty() {
        let tag = item
            .get("ParentBackdropImageTags")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let qs = if tag.is_empty() {
            format!("maxWidth={max_width}&quality=88")
        } else {
            format!("tag={tag}&maxWidth={max_width}&quality=88")
        };
        return textures.request_emby_image(
            rt,
            bus,
            store,
            image_cache,
            db,
            server_id,
            parent_bd_id,
            "Backdrop",
            &qs,
            TexturePriority::Immediate,
        );
    }
    let pri_tag = item
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let qs = if pri_tag.is_empty() {
        format!("maxWidth={max_width}&quality=88")
    } else {
        format!("tag={pri_tag}&maxWidth={max_width}&quality=88")
    };
    textures.request_emby_image(
        rt,
        bus,
        store,
        image_cache,
        db,
        server_id,
        iid,
        "Primary",
        &qs,
        TexturePriority::Immediate,
    )
}

fn smooth_ambient_color(
    ctx: &egui::Context,
    server_id: &str,
    item_id: &str,
    target: Option<Color32>,
) -> Option<Color32> {
    let key = Id::unique(("detail_ambient_rgb", server_id, item_id));
    let prev = ctx.data(|d| d.get_temp::<[f32; 3]>(key));
    let Some(t_col) = target else {
        return prev.map(|p| {
            Color32::from_rgb(
                p[0].round().clamp(0.0, 255.0) as u8,
                p[1].round().clamp(0.0, 255.0) as u8,
                p[2].round().clamp(0.0, 255.0) as u8,
            )
        });
    };
    let target_rgb = [t_col.r() as f32, t_col.g() as f32, t_col.b() as f32];
    let Some(p) = prev else {
        ctx.data_mut(|d| d.insert_temp(key, target_rgb));
        return Some(t_col);
    };
    let max_diff = (target_rgb[0] - p[0])
        .abs()
        .max((target_rgb[1] - p[1]).abs())
        .max((target_rgb[2] - p[2]).abs());
    if max_diff < 0.5 {
        ctx.data_mut(|d| d.insert_temp(key, target_rgb));
        return Some(t_col);
    }
    let dt = ctx.input(|i| i.unstable_dt).clamp(0.0, 0.1);
    if dt <= 0.0 {
        return Some(Color32::from_rgb(
            p[0].round().clamp(0.0, 255.0) as u8,
            p[1].round().clamp(0.0, 255.0) as u8,
            p[2].round().clamp(0.0, 255.0) as u8,
        ));
    }
    let alpha = 1.0 - (-dt / 0.15).exp();
    let next = [
        p[0] + (target_rgb[0] - p[0]) * alpha,
        p[1] + (target_rgb[1] - p[1]) * alpha,
        p[2] + (target_rgb[2] - p[2]) * alpha,
    ];
    let rem_diff = (target_rgb[0] - next[0])
        .abs()
        .max((target_rgb[1] - next[1]).abs())
        .max((target_rgb[2] - next[2]).abs());
    if rem_diff >= 0.5 {
        ctx.data_mut(|d| d.insert_temp(key, next));
        ctx.request_repaint();
        Some(Color32::from_rgb(
            next[0].round().clamp(0.0, 255.0) as u8,
            next[1].round().clamp(0.0, 255.0) as u8,
            next[2].round().clamp(0.0, 255.0) as u8,
        ))
    } else {
        ctx.data_mut(|d| d.insert_temp(key, target_rgb));
        Some(t_col)
    }
}

fn hero_action_circle_button(
    ui: &mut Ui,
    _tokens: &ThemeTokens,
    diameter: f32,
    glyph: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("hero_action_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        let fg = Color32::from_rgb(245, 245, 247); // #F5F5F7
        let bg = if active {
            Color32::from_rgba_unmultiplied(245, 245, 247, 56)
        } else {
            Color32::from_rgba_unmultiplied(20, 20, 24, 224)
                .lerp_to_gamma(Color32::from_rgb(38, 38, 43), hover_t)
        };
        let border = if active {
            fg
        } else {
            Color32::from_rgb(42, 42, 48).lerp_to_gamma(Color32::from_rgb(72, 72, 82), hover_t)
        };
        ui.painter()
            .circle(rect.center(), diameter * 0.5, bg, Stroke::new(1.0, border));
        paint_icon(ui, rect.center(), glyph, diameter * 0.45, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn hero_top_circle_button(
    ui: &mut Ui,
    _tokens: &ThemeTokens,
    diameter: f32,
    glyph: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("hero_top_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        let fg = Color32::from_rgb(245, 245, 247); // #F5F5F7
        let bg = if active {
            Color32::from_rgba_unmultiplied(245, 245, 247, 68)
        } else {
            Color32::from_rgba_unmultiplied(10, 10, 12, 192)
                .lerp_to_gamma(Color32::from_rgb(28, 28, 32), hover_t)
        };
        let border = if active {
            fg
        } else {
            Color32::from_rgb(42, 42, 48).lerp_to_gamma(Color32::from_rgb(72, 72, 82), hover_t)
        };
        ui.painter()
            .circle(rect.center(), diameter * 0.5, bg, Stroke::new(1.0, border));
        paint_icon(ui, rect.center(), glyph, diameter * 0.48, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn paint_hero_spec_pill(ui: &mut Ui, text: &str) {
    Frame::new()
        .fill(Color32::from_rgba_unmultiplied(28, 28, 32, 230)) // #1C1C20/90
        .stroke(Stroke::new(1.0, Color32::from_rgb(42, 42, 48))) // #2A2A30
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(text)
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .strong()
                        .color(Color32::from_rgb(245, 245, 247)),
                )
                .selectable(false),
            );
        });
}

fn hero_resume_pill_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    width: f32,
    label: &str,
) -> egui::Response {
    const H: f32 = 44.0;
    let w = width.clamp(180.0, 340.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if resp.hovered() {
            tokens.primary_hover
        } else {
            tokens.primary
        };
        let fg = tokens.on_primary;
        p.rect_filled(rect, CornerRadius::same(22), bg);

        let icon_g = p.layout_no_wrap(regular::PLAY.to_string(), FontId::proportional(17.0), fg);
        let text_g = p.layout_no_wrap(label.to_string(), FontId::proportional(14.0), fg);
        let gap = 8.0_f32;
        let max_text_w = (w - 32.0 - icon_g.size().x - gap).max(40.0);
        let text_w = text_g.size().x.min(max_text_w);
        let total_w = icon_g.size().x + gap + text_w;
        let start_x = rect.center().x - total_w * 0.5;

        p.galley(
            pos2(start_x, rect.center().y - icon_g.size().y * 0.5),
            icon_g,
            fg,
        );

        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            FontId::proportional(14.0),
            fg,
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let clipped_g = p.layout_job(job);
        p.galley(
            pos2(
                start_x + (total_w - clipped_g.size().x),
                rect.center().y - clipped_g.size().y * 0.5,
            ),
            clipped_g,
            fg,
        );
    }
    resp
}

pub fn render_detail_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut DetailViewState,
    active_anime4k_preset: &str,
    topbar_collapsed: bool,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
) -> DetailAction {
    let mut action = DetailAction::None;

    if state.loading && state.item.is_none() {
        Frame::new()
            .inner_margin(Margin::symmetric(28, if topbar_collapsed { 18 } else { 58 }))
            .show(ui, |ui| {
                if pill_button(ui, tokens, Some(regular::ARROW_LEFT), common::back(lang), false)
                    .clicked()
                {
                    action = DetailAction::Back;
                }
                ui.add_space(90.0);
                ui.vertical_centered(|ui| {
                    loading_spinner(
                        ui,
                        tokens,
                        Some(tr(
                            lang,
                            "正在加载影片元数据与多版本片源…",
                            "Loading metadata and media sources…",
                        )),
                    );
                });
            });
        return action;
    }

    let Some(item) = state.item.clone() else {
        Frame::new()
            .inner_margin(Margin::symmetric(28, if topbar_collapsed { 18 } else { 58 }))
            .show(ui, |ui| {
                if pill_button(ui, tokens, Some(regular::ARROW_LEFT), common::back(lang), false)
                    .clicked()
                {
                    action = DetailAction::Back;
                }
                empty_state(
                    ui,
                    tokens,
                    regular::INFO,
                    tr(lang, "未能加载影片详情", "Failed to Load Details"),
                    tr(
                        lang,
                        "请检查服务器连接或稍后重试。",
                        "Check your server connection or try again.",
                    ),
                );
            });
        return action;
    };

    let item_type = item_str(&item, "Type");
    let is_boxset = item_type == "BoxSet";
    let is_series_like = item_type == "Series" || item_type == "Episode";
    let series_id_opt = if item_type == "Series" {
        Some(item_str(&item, "Id").to_string())
    } else {
        let sid = item_str(&item, "SeriesId");
        if sid.is_empty() {
            None
        } else {
            Some(sid.to_string())
        }
    };

    let focused_item: Value = if !is_boxset && is_series_like && !state.episodes.is_empty() {
        let found = state
            .focused_episode_id
            .as_deref()
            .and_then(|fid| state.episodes.iter().find(|e| item_str(e, "Id") == fid))
            .or_else(|| {
                state
                    .episodes
                    .iter()
                    .find(|e| item_str(e, "Id") == item_str(&item, "Id"))
            })
            .or_else(|| {
                state.episodes.iter().find(|e| {
                    let ud = e.get("UserData");
                    let played = ud
                        .and_then(|u| u.get("Played"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let pos = ud
                        .and_then(|u| u.get("PlaybackPositionTicks"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    !played && pos > 10_000_000.0
                })
            })
            .or_else(|| {
                state.episodes.iter().find(|e| {
                    !e.get("UserData")
                        .and_then(|u| u.get("Played"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                })
            })
            .unwrap_or(&state.episodes[0]);
        found.clone()
    } else {
        item.clone()
    };

    let focused_id = item_str(&focused_item, "Id").to_string();
    let sources = focused_item
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let active_source = state
        .selected_source_id
        .as_deref()
        .and_then(|sid| sources.iter().find(|s| item_str(s, "Id") == sid))
        .or_else(|| sources.first());
    let active_source_id = active_source
        .map(|s| item_str(s, "Id").to_string())
        .filter(|s| !s.is_empty());

    let active_streams: &[Value] = active_source
        .and_then(|s| s.get("MediaStreams").and_then(|v| v.as_array()))
        .or_else(|| focused_item.get("MediaStreams").and_then(|v| v.as_array()))
        .map(|a| a.as_slice())
        .unwrap_or(&[]);

    let audio_streams: Vec<(i64, String)> = active_streams
        .iter()
        .filter(|s| item_str(s, "Type").eq_ignore_ascii_case("Audio"))
        .enumerate()
        .map(|(i, st)| {
            let idx = st.get("Index").and_then(|v| v.as_i64()).unwrap_or(i as i64);
            (idx, format_audio_label(st, i + 1, lang))
        })
        .collect();

    let sub_streams: Vec<(i64, String)> = active_streams
        .iter()
        .filter(|s| item_str(s, "Type").eq_ignore_ascii_case("Subtitle"))
        .enumerate()
        .map(|(i, st)| {
            let idx = st.get("Index").and_then(|v| v.as_i64()).unwrap_or(i as i64);
            (idx, format_sub_label(st, i + 1, lang))
        })
        .collect();

    let is_fav = focused_item
        .get("UserData")
        .and_then(|u| u.get("IsFavorite"))
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            item.get("UserData")
                .and_then(|u| u.get("IsFavorite"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        });
    let is_played = focused_item
        .get("UserData")
        .and_then(|u| u.get("Played"))
        .and_then(|v| v.as_bool())
        .unwrap_or_else(|| {
            item.get("UserData")
                .and_then(|u| u.get("Played"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
        });

    let mut scroll_area = ScrollArea::vertical()
        .id_salt(("detail_scroll", &state.server_id, &state.item_id))
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let ext_open_id = Id::unique(("detail_ext_player_open", &focused_id));
    let ext_opened_frame_id = Id::unique(("detail_ext_player_opened_frame", &focused_id));
    let a4k_opened_frame_id = Id::unique(("detail_a4k_opened_frame", &focused_id));
    let mut left_ext_btn_rect = Rect::NOTHING;
    let mut left_a4k_btn_rect = Rect::NOTHING;

    let scroll_out = scroll_area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = spacing::GUTTER_LG;

        let avail_w = ui.available_width().max(320.0);
        let desktop_split = avail_w >= 900.0;
        let top_pad = if topbar_collapsed { 16.0 } else { 56.0 };

        let hero_title = if is_series_like {
            let sn = item_str(&item, "SeriesName");
            let fsn = item_str(&focused_item, "SeriesName");
            if !sn.is_empty() {
                sn
            } else if !fsn.is_empty() {
                fsn
            } else {
                item_str(&item, "Name")
            }
        } else {
            item_str(&item, "Name")
        };

        // =========================================================================
        // 1. FULL-BLEED INFUSE HERO (`min_h 520px`, dynamic growth for narrow/tall)
        // =========================================================================
        let hero_min_h: f32 = if is_boxset { 380.0 } else { 520.0 };
        let hero_split_h_id = Id::unique(("detail_hero_split_h", &state.item_id));
        let prev_split_h = ui
            .ctx()
            .data(|d| d.get_temp::<f32>(hero_split_h_id).unwrap_or(320.0));
        let hero_h = if is_boxset {
            hero_min_h
        } else {
            hero_min_h.max(top_pad + 38.0 + 16.0 + prev_split_h + 24.0)
        };

        let hero_bg = request_backdrop_or_primary(
            textures,
            rt,
            bus,
            store,
            image_cache,
            db,
            &state.server_id,
            &focused_item,
            1600,
        );
        let target_glow = hero_bg
            .and_then(|(tex_id, _)| textures.get_dominant_color_by_id(tex_id))
            .or_else(|| {
                textures.get_dominant_color_for_item(
                    &state.server_id,
                    &focused_id,
                    series_id_opt.as_deref(),
                )
            });
        let glow_color =
            smooth_ambient_color(ui.ctx(), &state.server_id, &state.item_id, target_glow);

        let (hero_rect, _) = ui.allocate_exact_size(vec2(avail_w, hero_h), Sense::hover());

        if ui.is_rect_visible(hero_rect) {
            if let Some((tex_id, tex_size)) = hero_bg {
                let uv = cover_uv_rect(tex_size, hero_rect.size());
                Image::from_texture((tex_id, hero_rect.size()))
                    .uv(uv)
                    .paint_at(ui, hero_rect);
            } else {
                paint_vertical_gradient(
                    ui,
                    hero_rect,
                    Color32::from_rgb(20, 20, 24),
                    Color32::from_rgb(10, 10, 12),
                );
            }

            // Neutral Obsidian `#0A0A0C` directional scrims
            let obs_canvas = Color32::from_rgb(10, 10, 12);
            let obs_dim = Color32::from_rgb(10, 10, 12);
            let mid_x = hero_rect.min.x + avail_w * 0.55;
            let left_seg = Rect::from_min_max(hero_rect.min, pos2(mid_x, hero_rect.max.y));
            let right_seg = Rect::from_min_max(pos2(mid_x, hero_rect.min.y), hero_rect.max);
            paint_horizontal_gradient(
                ui,
                left_seg,
                obs_canvas.gamma_multiply(0.84),
                obs_canvas.gamma_multiply(0.28),
            );
            paint_horizontal_gradient(
                ui,
                right_seg,
                obs_canvas.gamma_multiply(0.28),
                Color32::TRANSPARENT,
            );

            let top_scrim = Rect::from_min_max(
                hero_rect.min,
                pos2(hero_rect.max.x, (hero_rect.min.y + top_pad + 64.0).min(hero_rect.max.y)),
            );
            paint_vertical_gradient(ui, top_scrim, obs_dim.gamma_multiply(0.55), Color32::TRANSPARENT);

            let bot_scrim = Rect::from_min_max(
                pos2(hero_rect.min.x, hero_rect.max.y - hero_h * 0.68),
                hero_rect.max,
            );
            paint_vertical_gradient(
                ui,
                bot_scrim,
                Color32::TRANSPARENT,
                obs_canvas.gamma_multiply(0.92),
            );

            // Smooth bottom dissolve into `tokens.canvas` (kept compact in light mode so white hero text never touches light canvas)
            let dissolve_h = if tokens.mode.is_dark() { 88.0 } else { 24.0 };
            let dissolve = Rect::from_min_max(
                pos2(hero_rect.min.x, hero_rect.max.y - dissolve_h),
                hero_rect.max,
            );
            paint_vertical_gradient(ui, dissolve, Color32::TRANSPARENT, tokens.canvas);
        }

        // Cover-tinted soft ambient glow spanning the hero bottom transition & upper body
        let glow_rect = Rect::from_min_max(
            pos2(hero_rect.min.x, hero_rect.min.y + hero_h * 0.18),
            pos2(hero_rect.max.x, hero_rect.max.y + 320.0),
        );
        paint_cover_ambient_glow(ui, glow_rect, glow_color, tokens);

        // Overlay UI inside hero_rect
        let inner_hero = Rect::from_min_max(
            pos2(hero_rect.min.x + spacing::PAGE_MARGIN, hero_rect.min.y + top_pad),
            pos2(hero_rect.max.x - spacing::PAGE_MARGIN, hero_rect.max.y - 24.0),
        );
        let mut hero_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(inner_hero)
                .id_salt(IdSalt::new(("detail_hero_ui", &state.item_id)))
                .layout(Layout::top_down(Align::Min)),
        );

        // Top Contextual Bar: Left `< 剧名` Breadcrumb Pill + Right Circular Actions
        hero_ui.horizontal(|ui| {
            ui.set_width(inner_hero.width());
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);

            let pill_label = if hero_title.is_empty() {
                common::back(lang).to_string()
            } else {
                hero_title.chars().take(28).collect::<String>()
            };
            let back_btn = egui::Button::new(
                RichText::new(format!("{}  {pill_label}", regular::CARET_LEFT))
                    .size(13.0)
                    .strong()
                    .color(Color32::from_rgb(245, 245, 247)),
            )
            .fill(Color32::from_rgba_unmultiplied(10, 10, 12, 192)) // #0A0A0C/75
            .stroke(Stroke::new(1.0, Color32::from_rgb(42, 42, 48))) // #2A2A30
            .corner_radius(CornerRadius::same(18))
            .min_size(vec2(0.0, 34.0));
            if ui
                .add(back_btn)
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(common::back(lang))
                .clicked()
            {
                action = DetailAction::Back;
            }

            if item_type == "Episode" {
                let sid = item_str(&item, "SeriesId");
                let sname = item_str(&item, "SeriesName");
                if !sid.is_empty() {
                    ui.label(
                        RichText::new(regular::CARET_RIGHT)
                            .size(11.5)
                            .color(Color32::from_rgba_unmultiplied(245, 245, 247, 150)),
                    );
                    let series_btn = egui::Button::new(
                        RichText::new(if sname.is_empty() {
                            tr(lang, "剧集", "Series")
                        } else {
                            sname
                        })
                        .size(12.0)
                        .color(Color32::from_rgb(245, 245, 247)),
                    )
                    .fill(Color32::from_rgba_unmultiplied(10, 10, 12, 180))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(42, 42, 48)))
                    .corner_radius(CornerRadius::same(16))
                    .min_size(vec2(0.0, 30.0));
                    if ui
                        .add(series_btn)
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        action = DetailAction::OpenDetail {
                            server_id: state.server_id.clone(),
                            item_id: sid.to_string(),
                            item: None,
                        };
                    }
                }
                let s = focused_item
                    .get("ParentIndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                let e = focused_item
                    .get("IndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                badge_pill(
                    ui,
                    Color32::from_rgba_unmultiplied(10, 10, 12, 192),
                    Color32::from_rgb(245, 245, 247),
                    &format!("S{s:02}E{e:02}"),
                );
            }

            // Top-right circular actions (cast/sources + subtitle/anime4k)
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if hero_top_circle_button(
                    ui,
                    tokens,
                    36.0,
                    regular::DOTS_THREE,
                    state.show_anime4k_popover,
                    tr(lang, "Anime4K 超分与画质预设", "Anime4K Upscaler"),
                )
                .clicked()
                {
                    state.show_anime4k_popover = !state.show_anime4k_popover;
                    let frame = ui.ctx().cumulative_pass_nr();
                    ui.ctx().data_mut(|d| {
                        if state.show_anime4k_popover {
                            d.insert_temp(a4k_opened_frame_id, frame);
                            d.insert_temp(ext_open_id, false);
                        } else {
                            d.remove::<u64>(a4k_opened_frame_id);
                        }
                    });
                }
                if hero_top_circle_button(
                    ui,
                    tokens,
                    36.0,
                    regular::GLOBE,
                    false,
                    tr(lang, "搜索其他服务器片源", "Search other server sources"),
                )
                .clicked()
                {
                    action = DetailAction::SearchOtherSources {
                        item: focused_item.clone(),
                    };
                }
            });
        });

        // Hero sits on an always-dark cinema scrim (#0A0A0C), so primary Hero CTAs use crisp #F5F5F7 fill + #0A0A0C ink in both modes.
        let hero_cta_tokens = ThemeTokens {
            primary: Color32::from_rgb(245, 245, 247),
            primary_hover: Color32::WHITE,
            on_primary: Color32::from_rgb(10, 10, 12),
            ..*tokens
        };

        let remaining_h = (hero_ui.available_height() - 10.0).max(0.0);
        if is_boxset {
            hero_ui.add_space((remaining_h - 230.0).max(12.0));
            hero_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                let pw = 148.0_f32;
                let ph = (pw * 1.5_f32).ceil();
                let (prect, _) = ui.allocate_exact_size(vec2(pw, ph), Sense::hover());
                let pri_tag = item
                    .get("ImageTags")
                    .and_then(|v| v.get("Primary"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let pqs = if pri_tag.is_empty() {
                    "maxWidth=480&quality=88".to_string()
                } else {
                    format!("tag={pri_tag}&maxWidth=480&quality=88")
                };
                let ptex = textures.request_emby_image(
                    rt,
                    bus,
                    store,
                    image_cache,
                    db,
                    &state.server_id,
                    &focused_id,
                    "Primary",
                    &pqs,
                    TexturePriority::Immediate,
                );
                if let Some((tid, tsz)) = ptex {
                    Image::from_texture((tid, vec2(pw, ph)))
                        .uv(cover_uv_rect(tsz, vec2(pw, ph)))
                        .corner_radius(CornerRadius::same(radii::MD as u8))
                        .paint_at(ui, prect);
                } else {
                    ui.painter().rect_filled(
                        prect,
                        CornerRadius::same(radii::MD as u8),
                        tokens.poster_placeholder_top,
                    );
                }

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    badge_pill(
                        ui,
                        Color32::from_rgba_unmultiplied(28, 28, 32, 210),
                        Color32::from_rgb(245, 245, 247),
                        &format!("{}  {}", regular::FOLDER, tr(lang, "系列合集", "Collection")),
                    );
                    ui.label(typography::display_lg(
                        item_str(&item, "Name"),
                        !desktop_split,
                        Color32::from_rgb(245, 245, 247),
                    ));
                    let sub = match lang {
                        UiLang::Zh => format!("共 {} 部作品", state.boxset_children.len()),
                        UiLang::En => format!("{} Titles", state.boxset_children.len()),
                    };
                    ui.label(
                        RichText::new(sub)
                            .size(13.0)
                            .color(Color32::from_rgb(161, 161, 170)),
                    );
                    let ov = item_str(&item, "Overview");
                    if !ov.is_empty() {
                        ui.label(
                            RichText::new(ov)
                                .size(13.5)
                                .color(Color32::from_rgba_unmultiplied(245, 245, 247, 215)),
                        );
                    }
                    if pill_button(
                        ui,
                        &hero_cta_tokens,
                        Some(regular::HEART),
                        if is_fav {
                            tr(lang, "已收藏", "Favorited")
                        } else {
                            tr(lang, "收藏", "Favorite")
                        },
                        is_fav,
                    )
                    .clicked()
                    {
                        action = DetailAction::ToggleFavorite {
                            item_id: focused_id.clone(),
                            is_fav: !is_fav,
                        };
                    }
                });
            });
        } else {
            // =========================================================================
            // 2. BOTTOM TWO-COLUMN LOCKUP (5:7 split on avail_w >= 900.0, stack < 900.0)
            // =========================================================================
            let gap_x = spacing::GUTTER_XL;
            let (left_w, right_w) = if desktop_split {
                let usable = (inner_hero.width() - gap_x).max(400.0);
                let lw = (usable * (5.0 / 12.0)).round().max(260.0);
                let rw = (usable - lw).max(320.0);
                (lw, rw)
            } else {
                (inner_hero.width(), inner_hero.width())
            };

            let min_split_top = hero_ui.cursor().min.y + 12.0;
            let split_floor_y = inner_hero.max.y;
            let split_avail_h = (split_floor_y - min_split_top).max(180.0);

            let left_h_id = Id::unique(("detail_hero_left_h", &state.item_id));
            let right_h_id = Id::unique(("detail_hero_right_h", &state.item_id));
            let prev_left_h = hero_ui
                .ctx()
                .data(|d| d.get_temp::<f32>(left_h_id).unwrap_or(210.0));
            let prev_right_h = hero_ui
                .ctx()
                .data(|d| d.get_temp::<f32>(right_h_id).unwrap_or(310.0));

            let (split_area_rect, _) =
                hero_ui.allocate_exact_size(vec2(inner_hero.width(), split_avail_h), Sense::hover());

            let left_top_y = if desktop_split {
                (split_area_rect.max.y - prev_left_h).max(split_area_rect.min.y)
            } else {
                split_area_rect.min.y.max(split_area_rect.max.y - prev_left_h - prev_right_h - 14.0)
            };
            let left_rect = Rect::from_min_max(
                pos2(split_area_rect.min.x, left_top_y),
                pos2(split_area_rect.min.x + left_w, split_area_rect.max.y),
            );
            let mut left_ui = hero_ui.new_child(
                UiBuilder::new()
                    .max_rect(left_rect)
                    .id_salt(IdSalt::new(("detail_hero_left", &state.item_id)))
                    .layout(Layout::top_down(Align::Min)),
            );

            // LEFT COLUMN: Series/Original Label + 36px/28px Title + #FF6B1A Pill Resume + 5x 40px Circular Actions
            let left_inner = left_ui.vertical(|ui| {
                ui.set_width(left_w);
                ui.spacing_mut().item_spacing.y = 10.0;

                // Series/Original Label (`SOURCE CODE PRO` uppercase muted)
                let orig_title = item_str(&item, "OriginalTitle");
                let eyebrow = if is_series_like {
                    let s_num = focused_item
                        .get("ParentIndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    let base = if !orig_title.is_empty() {
                        orig_title.to_ascii_uppercase()
                    } else if !hero_title.is_empty() {
                        hero_title.to_ascii_uppercase()
                    } else {
                        "SERIES".to_string()
                    };
                    format!("{base} · SEASON {s_num}")
                } else if !orig_title.is_empty() && orig_title != hero_title {
                    orig_title.to_ascii_uppercase()
                } else if let Some(yr) = item.get("ProductionYear").and_then(|v| v.as_u64()) {
                    let off = item_str(&item, "OfficialRating");
                    if off.is_empty() {
                        format!("{yr}")
                    } else {
                        format!("{yr} · {}", off.to_ascii_uppercase())
                    }
                } else {
                    String::new()
                };

                if !eyebrow.is_empty() {
                    ui.add(
                        Label::new(
                            RichText::new(eyebrow)
                                .font(FontId::new(12.0, FontFamily::Monospace))
                                .strong()
                                .color(Color32::from_rgb(161, 161, 170)),
                        )
                        .truncate()
                        .selectable(false),
                    );
                }

                // 36px bold Title (28px when narrow)
                ui.add(
                    Label::new(typography::display_lg(
                        hero_title,
                        !desktop_split,
                        Color32::from_rgb(245, 245, 247),
                    ))
                    .selectable(false),
                );

                ui.add_space(2.0);

                // Full-width #FF6B1A pill Resume/Play button
                let resume_sec = ticks_to_sec(
                    focused_item
                        .get("UserData")
                        .and_then(|u| u.get("PlaybackPositionTicks"))
                        .and_then(|v| v.as_f64()),
                );
                let ep_code = if item_str(&focused_item, "Type") == "Episode" {
                    let s = focused_item
                        .get("ParentIndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    let e = focused_item
                        .get("IndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    Some(format!("S{s:02}E{e:02}"))
                } else {
                    None
                };
                let play_label = if resume_sec > 10.0 {
                    match (&ep_code, lang) {
                        (Some(code), UiLang::Zh) => {
                            format!("继续播放 {code} · {}", format_duration_sec(resume_sec))
                        }
                        (Some(code), UiLang::En) => {
                            format!("Resume {code} · {}", format_duration_sec(resume_sec))
                        }
                        (None, UiLang::Zh) => {
                            format!("继续播放 · {}", format_duration_sec(resume_sec))
                        }
                        (None, UiLang::En) => {
                            format!("Resume · {}", format_duration_sec(resume_sec))
                        }
                    }
                } else {
                    match (&ep_code, lang) {
                        (Some(code), UiLang::Zh) => format!("立即播放 {code}"),
                        (Some(code), UiLang::En) => format!("Play {code}"),
                        (None, UiLang::Zh) => "立即播放".to_string(),
                        (None, UiLang::En) => "Play Now".to_string(),
                    }
                };

                if hero_resume_pill_button(ui, &hero_cta_tokens, left_w, &play_label).clicked() {
                    action = DetailAction::Play {
                        server_id: state.server_id.clone(),
                        item_id: focused_id.clone(),
                        media_source_id: active_source_id.clone(),
                        audio_index: state.selected_audio_index,
                        primary_sub_index: state.selected_primary_sub_index,
                        secondary_sub_index: state.selected_secondary_sub_index,
                    };
                }

                // Row of 40px circular action buttons:
                // 标记已看, 收藏, 其他服务器片源, Anime4K / 音轨与字幕, 外部播放器
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);

                    if hero_action_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::CHECK,
                        is_played,
                        if is_played {
                            tr(lang, "已看（点击标为未看）", "Watched (click to mark unwatched)")
                        } else {
                            tr(lang, "标记已看", "Mark as watched")
                        },
                    )
                    .clicked()
                    {
                        action = DetailAction::TogglePlayed {
                            item_id: focused_id.clone(),
                            is_played: !is_played,
                        };
                    }

                    if hero_action_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::HEART,
                        is_fav,
                        if is_fav {
                            tr(lang, "取消收藏", "Remove favorite")
                        } else {
                            tr(lang, "收藏", "Favorite")
                        },
                    )
                    .clicked()
                    {
                        action = DetailAction::ToggleFavorite {
                            item_id: focused_id.clone(),
                            is_fav: !is_fav,
                        };
                    }

                    if hero_action_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::GLOBE,
                        false,
                        tr(lang, "其他服务器片源", "Other server sources"),
                    )
                    .clicked()
                    {
                        action = DetailAction::SearchOtherSources {
                            item: focused_item.clone(),
                        };
                    }

                    let a4k_on = !active_anime4k_preset.is_empty() && active_anime4k_preset != "off";
                    let a4k_circ = hero_action_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::SUBTITLES,
                        state.show_anime4k_popover || a4k_on,
                        tr(lang, "Anime4K / 音轨与字幕", "Anime4K / Audio & Subtitles"),
                    );
                    left_a4k_btn_rect = a4k_circ.rect;
                    if a4k_circ.clicked() {
                        state.show_anime4k_popover = !state.show_anime4k_popover;
                        let frame = ui.ctx().cumulative_pass_nr();
                        ui.ctx().data_mut(|d| {
                            if state.show_anime4k_popover {
                                d.insert_temp(a4k_opened_frame_id, frame);
                                d.insert_temp(ext_open_id, false);
                            } else {
                                d.remove::<u64>(a4k_opened_frame_id);
                            }
                        });
                    }

                    let ext_open_cur = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(ext_open_id).unwrap_or(false));
                    let ext_circ = hero_action_circle_button(
                        ui,
                        tokens,
                        40.0,
                        regular::MONITOR_PLAY,
                        ext_open_cur,
                        tr(lang, "外部播放器", "External Player"),
                    );
                    left_ext_btn_rect = ext_circ.rect;
                    if ext_circ.clicked() {
                        let next_open = !ext_open_cur;
                        let frame = ui.ctx().cumulative_pass_nr();
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(ext_open_id, next_open);
                            if next_open {
                                d.insert_temp(ext_opened_frame_id, frame);
                            } else {
                                d.remove::<u64>(ext_opened_frame_id);
                            }
                        });
                        if next_open {
                            state.show_anime4k_popover = false;
                        }
                    }
                });
            });
            let actual_left_h = left_inner.response.rect.height();
            left_ui
                .ctx()
                .data_mut(|d| d.insert_temp(left_h_id, actual_left_h));

            // RIGHT COLUMN: Episode Heading + Meta + Synopsis + Spec Pills + Frosted Pre-Play Selector Card
            let right_top_y = if desktop_split {
                (split_area_rect.max.y - prev_right_h).max(split_area_rect.min.y)
            } else {
                left_inner.response.rect.max.y + 12.0
            };
            let right_x = if desktop_split {
                split_area_rect.max.x - right_w
            } else {
                split_area_rect.min.x
            };
            let right_rect = Rect::from_min_max(
                pos2(right_x, right_top_y),
                pos2(right_x + right_w, split_area_rect.max.y),
            );
            let mut right_ui = hero_ui.new_child(
                UiBuilder::new()
                    .max_rect(right_rect)
                    .id_salt(IdSalt::new(("detail_hero_right", &state.item_id)))
                    .layout(Layout::top_down(Align::Min)),
            );

            let right_inner = right_ui.vertical(|ui| {
                ui.set_width(right_w);
                ui.spacing_mut().item_spacing.y = 7.0;

                // Episode / Subtitle heading (S02 · E05 - ...)
                let sub_heading = if item_str(&focused_item, "Type") == "Episode" {
                    let s = focused_item
                        .get("ParentIndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    let e = focused_item
                        .get("IndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    format!("S{s:02} · E{e:02} - {}", item_str(&focused_item, "Name"))
                } else {
                    let tag_line = item_str(&focused_item, "Taglines")
                        .trim()
                        .to_string();
                    if !tag_line.is_empty() {
                        tag_line
                    } else {
                        let orig = item_str(&focused_item, "OriginalTitle");
                        if !orig.is_empty() && orig != hero_title {
                            orig.to_string()
                        } else {
                            String::new()
                        }
                    }
                };
                if !sub_heading.is_empty() {
                    ui.add(
                        Label::new(typography::headline_lg(
                            sub_heading,
                            Color32::from_rgb(245, 245, 247),
                        ))
                        .selectable(false),
                    );
                }

                // Metadata line: Runtime · Date · OfficialRating · Genres · ★ Rating
                let mut meta_parts: Vec<String> = Vec::new();
                let rt_sec = ticks_to_sec(
                    focused_item
                        .get("RunTimeTicks")
                        .or_else(|| item.get("RunTimeTicks"))
                        .and_then(|v| v.as_f64()),
                );
                if rt_sec > 0.0 {
                    meta_parts.push(format_runtime_minutes(rt_sec, lang));
                }
                let pdate = format_premiere_iso(&focused_item);
                if !pdate.is_empty() {
                    meta_parts.push(pdate);
                }
                let official = item_str(&item, "OfficialRating");
                if !official.is_empty() {
                    meta_parts.push(official.to_string());
                }
                let genres: Vec<&str> = item
                    .get("Genres")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|g| g.as_str())
                            .filter(|s| !s.is_empty())
                            .take(3)
                            .collect()
                    })
                    .unwrap_or_default();
                if !genres.is_empty() {
                    meta_parts.push(genres.join(" / "));
                }

                let rating_opt = item
                    .get("CommunityRating")
                    .and_then(|v| v.as_f64())
                    .filter(|&r| r > 0.0);

                if !meta_parts.is_empty() || rating_opt.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
                        let mut line = meta_parts.join(" · ");
                        if rating_opt.is_some() && !line.is_empty() {
                            line.push_str(" ·");
                        }
                        if !line.is_empty() {
                            ui.add(
                                Label::new(
                                    RichText::new(line)
                                        .size(13.5)
                                        .color(Color32::from_rgb(245, 245, 247)),
                                )
                                .selectable(false),
                            );
                        }
                        if let Some(rating) = rating_opt {
                            ui.add(
                                Label::new(
                                    RichText::new(format!("★ {:.1}", rating))
                                        .font(FontId::new(13.5, FontFamily::Monospace))
                                        .strong()
                                        .color(Color32::from_rgb(245, 245, 247)),
                                )
                                .selectable(false),
                            );
                        }
                    });
                }

                // Synopsis
                let overview = {
                    let o1 = item_str(&focused_item, "Overview");
                    if !o1.is_empty() {
                        o1
                    } else {
                        item_str(&item, "Overview")
                    }
                };
                if !overview.is_empty() {
                    let clipped: String = overview.chars().take(190).collect();
                    let ell = if overview.chars().count() > 190 { "…" } else { "" };
                    ui.add(
                        Label::new(
                            RichText::new(format!("{clipped}{ell}"))
                                .size(13.5)
                                .color(Color32::from_rgba_unmultiplied(209, 209, 214, 235)),
                        )
                        .selectable(false),
                    );
                }

                // Spec Pills (4K, DOLBY VISION, ATMOS, etc. from real streams + size + last watched)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                    for badge in extract_tech_badges(active_streams) {
                        paint_hero_spec_pill(ui, &badge);
                    }
                    if let Some(sz) = active_source
                        .and_then(|s| s.get("Size"))
                        .and_then(|v| v.as_u64())
                        .filter(|&s| s > 0)
                    {
                        paint_hero_spec_pill(ui, &format_bytes_human(sz));
                    }
                    let watched_ms =
                        parse_last_played_ms(&focused_item).max(parse_last_played_ms(&item));
                    let watched_txt = if watched_ms > 0 {
                        format_relative_watched(watched_ms, lang)
                    } else {
                        tr(lang, "尚未观看", "Unwatched").to_string()
                    };
                    paint_hero_spec_pill(ui, &watched_txt);
                });

                // Desktop Right Column: Frosted `#181920/88` Pre-Play Selector Card
                if desktop_split {
                    ui.add_space(4.0);
                    let _ = render_preplay_selector_panel_with_anchors(
                        ui,
                        tokens,
                        lang,
                        state,
                        &focused_id,
                        series_id_opt.as_deref(),
                        sources,
                        active_source_id.as_deref(),
                        &audio_streams,
                        &sub_streams,
                        active_anime4k_preset,
                        right_w,
                        true,
                        left_ext_btn_rect,
                        left_a4k_btn_rect,
                        &mut action,
                    );
                }
            });

            let actual_right_h = right_inner.response.rect.height();
            right_ui
                .ctx()
                .data_mut(|d| d.insert_temp(right_h_id, actual_right_h));

            let needed_split_h = if desktop_split {
                actual_left_h.max(actual_right_h)
            } else {
                actual_left_h + actual_right_h + 14.0
            };
            ui.ctx()
                .data_mut(|d| d.insert_temp(hero_split_h_id, needed_split_h));
            if (actual_left_h - prev_left_h).abs() > 1.5
                || (actual_right_h - prev_right_h).abs() > 1.5
                || (needed_split_h - prev_split_h).abs() > 1.5
            {
                ui.ctx().request_repaint();
            }
        }

        // =========================================================================
        // BODY SECTIONS (`28px` horizontal margin, `32px` section spacing)
        // =========================================================================
        Frame::new()
            .inner_margin(Margin {
                left: spacing::PAGE_MARGIN as i8,
                right: spacing::PAGE_MARGIN as i8,
                top: 0,
                bottom: spacing::PAGE_MARGIN as i8,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing::SECTION;

                // Narrow (< 900px) Pre-Play Selector Card below hero on `tokens.canvas`
                if !is_boxset && !desktop_split {
                    render_preplay_selector_panel_with_anchors(
                        ui,
                        tokens,
                        lang,
                        state,
                        &focused_id,
                        series_id_opt.as_deref(),
                        sources,
                        active_source_id.as_deref(),
                        &audio_streams,
                        &sub_streams,
                        active_anime4k_preset,
                        ui.available_width(),
                        false,
                        left_ext_btn_rect,
                        left_a4k_btn_rect,
                        &mut action,
                    );
                }

                // 3. BoxSet Collection Grid
                if is_boxset {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.horizontal(|ui| {
                            ui.label(typography::headline_md(
                                tr(lang, "合集作品", "Collection Items"),
                                tokens.text,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(state.boxset_children.len().to_string())
                                        .font(FontId::new(12.0, FontFamily::Monospace))
                                        .color(tokens.muted),
                                );
                            });
                        });

                        if state.boxset_children.is_empty() {
                            empty_state(
                                ui,
                                tokens,
                                regular::FOLDER,
                                tr(lang, "该合集暂无收录条目", "No Items in Collection"),
                                tr(
                                    lang,
                                    "Emby 服务器暂未返回关联影片。",
                                    "No items returned for this collection.",
                                ),
                            );
                        } else {
                            let grid_w = ui.available_width().max(260.0);
                            let cols = if grid_w < 560.0 {
                                2
                            } else if grid_w < 760.0 {
                                3
                            } else if grid_w < 1000.0 {
                                4
                            } else if grid_w < 1240.0 {
                                5
                            } else {
                                6
                            };
                            let gap = spacing::GUTTER_MD;
                            let cw =
                                ((grid_w - gap * (cols - 1) as f32) / cols as f32).max(110.0);
                            for chunk in state.boxset_children.chunks(cols) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    for child in chunk {
                                        let cid = item_str(child, "Id");
                                        let ptag = child
                                            .get("ImageTags")
                                            .and_then(|v| v.get("Primary"))
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("");
                                        let qs = if ptag.is_empty() {
                                            "maxWidth=360&quality=88".to_string()
                                        } else {
                                            format!("tag={ptag}&maxWidth=360&quality=88")
                                        };
                                        let tex = textures.request_emby_image(
                                            rt,
                                            bus,
                                            store,
                                            image_cache,
                                            db,
                                            &state.server_id,
                                            cid,
                                            "Primary",
                                            &qs,
                                            TexturePriority::Visible,
                                        );
                                        let cfg = PosterCardConfig::new(
                                            &state.server_id,
                                            child,
                                            cw,
                                            PosterAspect::Portrait2x3,
                                        );
                                        match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                            PosterCardAction::OpenDetail
                                            | PosterCardAction::OpenPerson => {
                                                action = DetailAction::OpenDetail {
                                                    server_id: state.server_id.clone(),
                                                    item_id: cid.to_string(),
                                                    item: Some(child.clone()),
                                                };
                                            }
                                            PosterCardAction::PlayNow => {
                                                action = DetailAction::Play {
                                                    server_id: state.server_id.clone(),
                                                    item_id: cid.to_string(),
                                                    media_source_id: None,
                                                    audio_index: None,
                                                    primary_sub_index: None,
                                                    secondary_sub_index: None,
                                                };
                                            }
                                            PosterCardAction::None => {}
                                        }
                                    }
                                });
                            }
                        }
                    });
                }

                // 4. 剧集列表 (Season Switcher Pills + Responsive 16:9 Episode Cards)
                if is_series_like && (!state.seasons.is_empty() || !state.episodes.is_empty()) {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                            ui.label(typography::headline_md(
                                tr(lang, "剧集列表", "Episodes"),
                                tokens.text,
                            ));

                            for season in &state.seasons {
                                let sid = item_str(season, "Id");
                                let active = state.selected_season_id.as_deref() == Some(sid);
                                let base_name = {
                                    let n = item_str(season, "Name");
                                    if !n.is_empty() {
                                        n.to_string()
                                    } else if let Some(num) =
                                        season.get("IndexNumber").and_then(|v| v.as_u64())
                                    {
                                        match lang {
                                            UiLang::Zh => format!("第 {num} 季"),
                                            UiLang::En => format!("Season {num}"),
                                        }
                                    } else {
                                        tr(lang, "季", "Season").to_string()
                                    }
                                };
                                let ep_count_opt = season
                                    .get("ChildCount")
                                    .and_then(|v| v.as_u64())
                                    .or_else(|| {
                                        if active && !state.episodes.is_empty() {
                                            Some(state.episodes.len() as u64)
                                        } else {
                                            None
                                        }
                                    });
                                let label = if active {
                                    if let Some(cnt) = ep_count_opt {
                                        match lang {
                                            UiLang::Zh => format!("{base_name} · {cnt} 集"),
                                            UiLang::En => format!("{base_name} · {cnt} Eps"),
                                        }
                                    } else {
                                        base_name
                                    }
                                } else {
                                    base_name
                                };

                                if pill_button(ui, tokens, None, &label, active).clicked()
                                    && !active
                                {
                                    state.selected_season_id = Some(sid.to_string());
                                    action = DetailAction::SelectSeason(sid.to_string());
                                }
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let hint = tr(lang, "点击剧集切换预览", "Click episode to preview");
                                ui.label(typography::body_sm(hint, tokens.muted));
                            });
                        });

                        let grid_w = ui.available_width().max(260.0);
                        let cols = if grid_w >= 1120.0 {
                            5
                        } else if grid_w >= 840.0 {
                            4
                        } else if grid_w >= 580.0 {
                            3
                        } else {
                            2
                        };
                        let gap = spacing::GUTTER_MD;
                        let ew = ((grid_w - gap * (cols - 1) as f32) / cols as f32).max(130.0);
                        let art_h = (ew * 9.0 / 16.0).ceil();

                        for chunk in state.episodes.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for ep in chunk {
                                    let eid = item_str(ep, "Id");
                                    let is_focused = eid == focused_id;
                                    let tex = request_backdrop_or_primary(
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        &state.server_id,
                                        ep,
                                        480,
                                    );

                                    ui.vertical(|ui| {
                                        ui.set_width(ew);
                                        ui.spacing_mut().item_spacing.y = 8.0;

                                        let (art_rect, art_resp) =
                                            ui.allocate_exact_size(vec2(ew, art_h), Sense::click());
                                        let hovered = art_resp.hovered()
                                            || ui.rect_contains_pointer(art_rect);
                                        let hover_t = ease_out_cubic(
                                            ui.ctx().animate_bool_with_time(
                                                art_resp.id.with("ep_hover"),
                                                hovered,
                                                0.14,
                                            ),
                                        );

                                        if ui.is_rect_visible(art_rect) {
                                            let p = ui.painter();
                                            let cr = CornerRadius::same(radii::MD as u8);
                                            if let Some((tid, tsz)) = tex {
                                                let base_uv = cover_uv_rect(tsz, vec2(ew, art_h));
                                                let zoom = 1.0 + 0.03 * hover_t;
                                                let uv = if zoom > 1.0001 {
                                                    let c = base_uv.center();
                                                    let half = base_uv.size() * (0.5 / zoom);
                                                    Rect::from_center_size(c, half * 2.0)
                                                } else {
                                                    base_uv
                                                };
                                                Image::from_texture((tid, vec2(ew, art_h)))
                                                    .uv(uv)
                                                    .corner_radius(cr)
                                                    .paint_at(ui, art_rect);
                                            } else {
                                                p.rect_filled(
                                                    art_rect,
                                                    cr,
                                                    tokens.poster_placeholder_top,
                                                );
                                                paint_icon(
                                                    ui,
                                                    art_rect.center(),
                                                    regular::FILM_STRIP,
                                                    24.0,
                                                    tokens.muted.gamma_multiply(0.6),
                                                );
                                            }

                                            let ep_played = ep
                                                .get("UserData")
                                                .and_then(|u| u.get("Played"))
                                                .and_then(|v| v.as_bool())
                                                .unwrap_or(false);
                                            let ep_dur = ticks_to_sec(
                                                ep.get("RunTimeTicks").and_then(|v| v.as_f64()),
                                            );
                                            let ep_pos = ticks_to_sec(
                                                ep.get("UserData")
                                                    .and_then(|u| u.get("PlaybackPositionTicks"))
                                                    .and_then(|v| v.as_f64()),
                                            );

                                            // Progress track (`4px` bottom bar)
                                            let frac = if ep_played {
                                                1.0
                                            } else if ep_dur > 0.0 && ep_pos > 0.0 {
                                                (ep_pos / ep_dur).clamp(0.0, 1.0) as f32
                                            } else {
                                                0.0
                                            };
                                            if frac > 0.01 {
                                                let track = Rect::from_min_max(
                                                    pos2(art_rect.min.x + 1.0, art_rect.max.y - 4.0),
                                                    pos2(art_rect.max.x - 1.0, art_rect.max.y),
                                                );
                                                p.rect_filled(
                                                    track,
                                                    CornerRadius::same(2),
                                                    tokens.surface_highest,
                                                );
                                                p.rect_filled(
                                                    Rect::from_min_max(
                                                        track.min,
                                                        pos2(
                                                            track.min.x + track.width() * frac,
                                                            track.max.y,
                                                        ),
                                                    ),
                                                    CornerRadius::same(2),
                                                    tokens.primary,
                                                );
                                            }

                                            // Active dot vs Played check (monochrome)
                                            if is_focused {
                                                let dot_c = pos2(
                                                    art_rect.max.x - 12.0,
                                                    art_rect.min.y + 12.0,
                                                );
                                                p.circle_filled(dot_c, 5.0, tokens.primary);
                                            } else if ep_played {
                                                let chk_c = pos2(
                                                    art_rect.max.x - 13.0,
                                                    art_rect.min.y + 13.0,
                                                );
                                                p.circle_filled(chk_c, 8.5, tokens.success);
                                                paint_icon(
                                                    ui,
                                                    chk_c,
                                                    regular::CHECK,
                                                    10.0,
                                                    tokens.on_primary,
                                                );
                                            }

                                            let stroke = if is_focused {
                                                Stroke::new(2.0, tokens.primary)
                                            } else {
                                                Stroke::new(
                                                    1.0 + 0.5 * hover_t,
                                                    tokens.border.lerp_to_gamma(
                                                        tokens.primary,
                                                        hover_t,
                                                    ),
                                                )
                                            };
                                            p.rect_stroke(art_rect, cr, stroke, StrokeKind::Inside);

                                            // Smooth 0.14s hover quick-play circle
                                            if hover_t > 0.02 {
                                                let c = art_rect.center();
                                                let radius = 13.0 + 5.0 * hover_t;
                                                p.circle_filled(
                                                    c,
                                                    radius,
                                                    tokens.primary.gamma_multiply(hover_t),
                                                );
                                                paint_icon(
                                                    ui,
                                                    c + vec2(1.0, 0.0),
                                                    regular::PLAY,
                                                    12.0 + 3.0 * hover_t,
                                                    tokens.on_primary.gamma_multiply(hover_t),
                                                );
                                            }
                                            if hovered {
                                                let c = art_rect.center();
                                                let play_r =
                                                    Rect::from_center_size(c, vec2(36.0, 36.0));
                                                let pr = ui
                                                    .interact(
                                                        play_r,
                                                        Id::unique(("ep_play", eid)),
                                                        Sense::click(),
                                                    )
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                if pr.clicked() {
                                                    action = DetailAction::Play {
                                                        server_id: state.server_id.clone(),
                                                        item_id: eid.to_string(),
                                                        media_source_id: None,
                                                        audio_index: state.selected_audio_index,
                                                        primary_sub_index: state
                                                            .selected_primary_sub_index,
                                                        secondary_sub_index: state
                                                            .selected_secondary_sub_index,
                                                    };
                                                }
                                            }
                                        }

                                        if action == DetailAction::None
                                            && art_resp
                                                .on_hover_cursor(CursorIcon::PointingHand)
                                                .clicked()
                                        {
                                            state.focused_episode_id = Some(eid.to_string());
                                            action = DetailAction::FocusEpisode(eid.to_string());
                                        }

                                        let ep_num = ep
                                            .get("IndexNumber")
                                            .and_then(|v| v.as_u64())
                                            .map(|n| format!("{n}. "))
                                            .unwrap_or_default();
                                        let ep_title =
                                            format!("{ep_num}{}", item_str(ep, "Name"));
                                        ui.add(
                                            Label::new(typography::title_md(
                                                ep_title,
                                                if is_focused {
                                                    tokens.primary
                                                } else {
                                                    tokens.text
                                                },
                                            ))
                                            .truncate()
                                            .selectable(false),
                                        );

                                        let ep_dur = ticks_to_sec(
                                            ep.get("RunTimeTicks").and_then(|v| v.as_f64()),
                                        );
                                        let ep_pos = ticks_to_sec(
                                            ep.get("UserData")
                                                .and_then(|u| u.get("PlaybackPositionTicks"))
                                                .and_then(|v| v.as_f64()),
                                        );
                                        let ep_played = ep
                                            .get("UserData")
                                            .and_then(|u| u.get("Played"))
                                            .and_then(|v| v.as_bool())
                                            .unwrap_or(false);
                                        let mut sub_parts = Vec::new();
                                        if ep_dur > 0.0 {
                                            sub_parts.push(format_runtime_minutes(ep_dur, lang));
                                        }
                                        if ep_played {
                                            sub_parts.push(
                                                tr(lang, "已看完", "Watched").to_string(),
                                            );
                                        } else if ep_dur > 0.0 && ep_pos > 10.0 && ep_pos < ep_dur
                                        {
                                            sub_parts.push(format_remaining_minutes(
                                                ep_dur, ep_pos, lang,
                                            ));
                                        }
                                        let ep_sub = if !sub_parts.is_empty() {
                                            sub_parts.join(" · ")
                                        } else {
                                            item_str(ep, "Overview").to_string()
                                        };
                                        if !ep_sub.is_empty() {
                                            ui.add(
                                                Label::new(typography::body_sm(
                                                    ep_sub,
                                                    tokens.muted,
                                                ))
                                                .truncate()
                                                .selectable(false),
                                            );
                                        }
                                    });
                                }
                            });
                        }
                    });
                }

                // 5. 媒体流信息 (Media Info)
                let stream_cards: Vec<&Value> = active_streams
                    .iter()
                    .filter(|s| matches!(item_str(s, "Type"), "Video" | "Audio" | "Subtitle"))
                    .collect();

                if !is_boxset && !stream_cards.is_empty() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.label(typography::headline_md(
                                tr(lang, "媒体流信息", "Media Info"),
                                tokens.text,
                            ));
                            if let Some(src) = active_source {
                                let fname = item_str(src, "Path")
                                    .rsplit(['/', '\\'])
                                    .next()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| item_str(src, "Name"));
                                if !fname.is_empty() {
                                    ui.label(
                                        RichText::new(format!("· {fname}"))
                                            .size(12.0)
                                            .color(tokens.muted),
                                    );
                                }
                            }
                        });

                        render_horizontal_strip(
                            ui,
                            ("detail_streams", &focused_id),
                            stream_cards.len(),
                            220.0,
                            90.0,
                            12.0,
                            |ui, idx| {
                                let st = stream_cards[idx];
                                let st_type = item_str(st, "Type");
                                let (type_label, type_glyph) = match st_type {
                                    "Video" => (tr(lang, "视频", "Video"), regular::FILM_STRIP),
                                    "Audio" => (tr(lang, "音频", "Audio"), regular::SPEAKER_HIGH),
                                    _ => (tr(lang, "字幕", "Subtitle"), regular::SUBTITLES),
                                };
                                let sidx = st
                                    .get("Index")
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(idx as i64);

                                Frame::new()
                                    .fill(tokens.rail_bg)
                                    .stroke(Stroke::new(1.0, tokens.border))
                                    .corner_radius(CornerRadius::same(radii::MD as u8))
                                    .inner_margin(Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(196.0);
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{type_glyph} {type_label}"))
                                                    .size(11.0)
                                                    .strong()
                                                    .color(tokens.primary),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format!("#{sidx}"))
                                                            .font(FontId::new(
                                                                11.0,
                                                                FontFamily::Monospace,
                                                            ))
                                                            .color(tokens.muted),
                                                    );
                                                },
                                            );
                                        });
                                        let title = {
                                            let d = item_str(st, "DisplayTitle");
                                            if !d.is_empty() {
                                                d
                                            } else {
                                                let t = item_str(st, "Title");
                                                if !t.is_empty() {
                                                    t
                                                } else {
                                                    item_str(st, "Codec")
                                                }
                                            }
                                        };
                                        ui.add(
                                            Label::new(
                                                RichText::new(title)
                                                    .size(12.5)
                                                    .strong()
                                                    .color(tokens.text),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                        let mut meta = Vec::new();
                                        let codec = item_str(st, "Codec").to_ascii_uppercase();
                                        if !codec.is_empty() {
                                            meta.push(codec);
                                        }
                                        let lcode = item_str(st, "Language").to_ascii_uppercase();
                                        if !lcode.is_empty() {
                                            meta.push(lcode);
                                        }
                                        if let (Some(w), Some(h)) = (
                                            st.get("Width").and_then(|v| v.as_u64()),
                                            st.get("Height").and_then(|v| v.as_u64()),
                                        ) {
                                            if w > 0 && h > 0 {
                                                meta.push(format!("{w}x{h}"));
                                            }
                                        }
                                        if let Some(br) = st.get("BitRate").and_then(|v| v.as_u64())
                                        {
                                            let b = format_bitrate_human(br);
                                            if !b.is_empty() {
                                                meta.push(b);
                                            }
                                        }
                                        if !meta.is_empty() {
                                            ui.add(
                                                Label::new(
                                                    RichText::new(meta.join(" · "))
                                                        .font(FontId::new(
                                                            10.5,
                                                            FontFamily::Monospace,
                                                        ))
                                                        .color(tokens.muted),
                                                )
                                                .truncate()
                                                .selectable(false),
                                            );
                                        }
                                    });
                            },
                        );
                    });
                }

                // 6. 主要配音与主创 (Pill cards with 48px circular avatar -> OpenPerson)
                let people = item
                    .get("People")
                    .and_then(|v| v.as_array())
                    .map(|a| a.as_slice())
                    .unwrap_or(&[]);
                if !people.is_empty() {
                    let people_slice = &people[..people.len().min(15)];
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.label(typography::headline_md(
                            tr(lang, "主要配音与主创", "Cast & Crew"),
                            tokens.text,
                        ));

                        let grid_w = ui.available_width().max(260.0);
                        let cols = if grid_w >= 1120.0 {
                            5
                        } else if grid_w >= 840.0 {
                            4
                        } else if grid_w >= 560.0 {
                            3
                        } else {
                            2
                        };
                        let gap = spacing::GUTTER_MD;
                        let cw = ((grid_w - gap * (cols - 1) as f32) / cols as f32).max(150.0);

                        for chunk in people_slice.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for p in chunk {
                                    let pid = item_str(p, "Id");
                                    let pname = item_str(p, "Name");
                                    let prole = {
                                        let r = item_str(p, "Role");
                                        if !r.is_empty() {
                                            match lang {
                                                UiLang::Zh => format!("配 {r}"),
                                                UiLang::En => r.to_string(),
                                            }
                                        } else {
                                            item_str(p, "Type").to_string()
                                        }
                                    };
                                    let ptag = item_str(p, "PrimaryImageTag");
                                    let tex = if !pid.is_empty() {
                                        let qs = if ptag.is_empty() {
                                            "maxWidth=180&quality=88".to_string()
                                        } else {
                                            format!("tag={ptag}&maxWidth=180&quality=88")
                                        };
                                        textures.request_emby_image(
                                            rt,
                                            bus,
                                            store,
                                            image_cache,
                                            db,
                                            &state.server_id,
                                            pid,
                                            "Primary",
                                            &qs,
                                            TexturePriority::Visible,
                                        )
                                    } else {
                                        None
                                    };

                                    let card_h = 66.0_f32;
                                    let (card_rect, card_resp) = ui.allocate_exact_size(
                                        vec2(cw, card_h),
                                        if pid.is_empty() {
                                            Sense::hover()
                                        } else {
                                            Sense::click()
                                        },
                                    );
                                    let hovered = !pid.is_empty() && card_resp.hovered();
                                    let cast_hover_t = ease_out_cubic(
                                        ui.ctx().animate_bool_with_time(
                                            card_resp.id.with("cast_hover"),
                                            hovered,
                                            0.14,
                                        ),
                                    );
                                    if ui.is_rect_visible(card_rect) {
                                        let painter = ui.painter();
                                        let cr = CornerRadius::same(radii::MD as u8);
                                        painter.rect(
                                            card_rect,
                                            cr,
                                            tokens.rail_bg.lerp_to_gamma(tokens.surface, cast_hover_t),
                                            Stroke::new(
                                                1.0 + 0.5 * cast_hover_t,
                                                tokens.border.lerp_to_gamma(
                                                    tokens.primary,
                                                    cast_hover_t,
                                                ),
                                            ),
                                            StrokeKind::Inside,
                                        );

                                        let av_center = pos2(
                                            card_rect.min.x + 10.0 + 24.0,
                                            card_rect.center().y,
                                        );
                                        let av_rect = Rect::from_center_size(
                                            av_center,
                                            vec2(48.0, 48.0),
                                        );
                                        if let Some((tid, tsz)) = tex {
                                            Image::from_texture((tid, vec2(48.0, 48.0)))
                                                .uv(cover_uv_rect(tsz, vec2(48.0, 48.0)))
                                                .corner_radius(CornerRadius::same(24))
                                                .paint_at(ui, av_rect);
                                        } else {
                                            painter.circle_filled(av_center, 24.0, tokens.well);
                                            paint_icon(
                                                ui,
                                                av_center,
                                                regular::USER,
                                                20.0,
                                                tokens.muted,
                                            );
                                        }
                                        painter.circle_stroke(
                                            av_center,
                                            24.0,
                                            Stroke::new(1.0, tokens.border),
                                        );

                                        let text_x = av_rect.max.x + 12.0;
                                        let text_w = (card_rect.max.x - 10.0 - text_x).max(30.0);
                                        let mut name_job = egui::text::LayoutJob::simple_singleline(
                                            pname.to_string(),
                                            FontId::proportional(14.0),
                                            tokens.text,
                                        );
                                        name_job.wrap =
                                            egui::epaint::text::TextWrapping::truncate_at_width(
                                                text_w,
                                            );
                                        let name_g = painter.layout_job(name_job);

                                        if !prole.is_empty() {
                                            let mut role_job =
                                                egui::text::LayoutJob::simple_singleline(
                                                    prole,
                                                    FontId::proportional(12.0),
                                                    tokens.muted,
                                                );
                                            role_job.wrap =
                                                egui::epaint::text::TextWrapping::truncate_at_width(
                                                    text_w,
                                                );
                                            let role_g = painter.layout_job(role_job);
                                            let block_h =
                                                name_g.size().y + 2.0 + role_g.size().y;
                                            let top_y = card_rect.center().y - block_h * 0.5;
                                            painter.galley(
                                                pos2(text_x, top_y),
                                                name_g,
                                                tokens.text,
                                            );
                                            painter.galley(
                                                pos2(text_x, top_y + block_h - role_g.size().y),
                                                role_g,
                                                tokens.muted,
                                            );
                                        } else {
                                            painter.galley(
                                                pos2(
                                                    text_x,
                                                    card_rect.center().y - name_g.size().y * 0.5,
                                                ),
                                                name_g,
                                                tokens.text,
                                            );
                                        }
                                    }

                                    if !pid.is_empty()
                                        && card_resp
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                    {
                                        action = DetailAction::OpenPerson {
                                            server_id: state.server_id.clone(),
                                            person_id: pid.to_string(),
                                            person_name: pname.to_string(),
                                        };
                                    }
                                }
                            });
                        }
                    });
                }

                // 7. 相似推荐 (More Like This)
                if !state.similar_items.is_empty() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                        ui.label(typography::headline_md(
                            tr(lang, "相似推荐", "More Like This"),
                            tokens.text,
                        ));
                        let sw = 152.0;
                        let sh = card_height_for(sw, PosterAspect::Portrait2x3);
                        render_horizontal_strip(
                            ui,
                            ("detail_similar", &state.item_id),
                            state.similar_items.len(),
                            sw,
                            sh,
                            spacing::GUTTER_MD,
                            |ui, idx| {
                                let sim = &state.similar_items[idx];
                                let sid = item_str(sim, "Id");
                                let ptag = sim
                                    .get("ImageTags")
                                    .and_then(|v| v.get("Primary"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("");
                                let qs = if ptag.is_empty() {
                                    "maxWidth=340&quality=88".to_string()
                                } else {
                                    format!("tag={ptag}&maxWidth=340&quality=88")
                                };
                                let tex = textures.request_emby_image(
                                    rt,
                                    bus,
                                    store,
                                    image_cache,
                                    db,
                                    &state.server_id,
                                    sid,
                                    "Primary",
                                    &qs,
                                    TexturePriority::Visible,
                                );
                                let cfg = PosterCardConfig::new(
                                    &state.server_id,
                                    sim,
                                    sw,
                                    PosterAspect::Portrait2x3,
                                );
                                match render_poster_card(ui, tokens, lang, &cfg, tex) {
                                    PosterCardAction::OpenDetail
                                    | PosterCardAction::OpenPerson => {
                                        action = DetailAction::OpenDetail {
                                            server_id: state.server_id.clone(),
                                            item_id: sid.to_string(),
                                            item: Some(sim.clone()),
                                        };
                                    }
                                    PosterCardAction::PlayNow => {
                                        action = DetailAction::Play {
                                            server_id: state.server_id.clone(),
                                            item_id: sid.to_string(),
                                            media_source_id: None,
                                            audio_index: None,
                                            primary_sub_index: None,
                                            secondary_sub_index: None,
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

#[derive(Clone, Copy)]
struct ActionPillSpec<'a> {
    id: usize,
    icon: &'a str,
    label: &'a str,
    active: bool,
    interactive: bool,
    tooltip: Option<&'a str>,
    width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreplayCardStyle {
    tint: Color32,
    rim: Color32,
    border: Color32,
    label: Color32,
    dual_sub_hint: Color32,
}

fn resolve_preplay_card_style(use_dark_glass: bool, tokens: &ThemeTokens) -> PreplayCardStyle {
    if use_dark_glass {
        PreplayCardStyle {
            tint: Color32::from_rgba_unmultiplied(20, 20, 24, 224),
            rim: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
            border: Color32::from_rgb(42, 42, 48),
            label: Color32::from_rgb(161, 161, 170),
            dual_sub_hint: Color32::from_rgb(245, 245, 247),
        }
    } else {
        PreplayCardStyle {
            tint: tokens.glass_strong_tint,
            rim: tokens.specular_rim,
            border: tokens.border,
            label: tokens.muted,
            dual_sub_hint: tokens.primary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActionPillStyle {
    tint: Color32,
    border: Color32,
    rim: Color32,
    fg: Color32,
}

fn resolve_action_pill_style(
    use_dark_glass: bool,
    active: bool,
    hovered: bool,
    tokens: &ThemeTokens,
) -> ActionPillStyle {
    if use_dark_glass {
        ActionPillStyle {
            tint: if active {
                Color32::from_rgba_unmultiplied(255, 255, 255, 42)
            } else if hovered {
                Color32::from_rgb(38, 38, 43)
            } else {
                Color32::from_rgba_unmultiplied(16, 16, 20, 188)
            },
            border: if active {
                Color32::from_rgb(245, 245, 247)
            } else {
                Color32::from_rgb(42, 42, 48)
            },
            rim: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
            fg: Color32::from_rgb(245, 245, 247),
        }
    } else {
        ActionPillStyle {
            tint: if active {
                tokens.active_bg
            } else if hovered {
                tokens.surface_high
            } else {
                tokens.glass_thin
            },
            border: if active {
                tokens.primary
            } else {
                tokens.border
            },
            rim: tokens.specular_rim,
            fg: if active {
                tokens.primary
            } else {
                tokens.text
            },
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_frosted_action_pill(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    spec: &ActionPillSpec<'_>,
    on_dark_hero: bool,
) -> egui::Response {
    const PILL_H: f32 = 28.0;
    let sense = if spec.interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(spec.width, PILL_H), sense);
    if spec.interactive {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    if let Some(tip) = spec.tooltip {
        resp = resp.on_hover_text(tip);
    }

    if ui.is_rect_visible(rect) {
        let hovered = spec.interactive && resp.hovered();
        let use_dark_glass = on_dark_hero;
        let pill_style = resolve_action_pill_style(use_dark_glass, spec.active, hovered, tokens);
        let (tint, border_col, rim_col, fg) = (
            pill_style.tint,
            pill_style.border,
            pill_style.rim,
            pill_style.fg,
        );

        paint_frosted_backdrop_ex(
            ui,
            rect,
            14.0,
            tint,
            20.0,
            rim_col,
            DEFAULT_GLASS_SATURATION,
            true,
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(14),
            Stroke::new(1.0, border_col),
            StrokeKind::Inside,
        );

        let p = ui.painter();
        let icon_g = p.layout_no_wrap(spec.icon.to_string(), FontId::proportional(13.0), fg);
        let text_g = p.layout_no_wrap(spec.label.to_string(), FontId::proportional(12.0), fg);
        let content_w = icon_g.size().x + 5.0 + text_g.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        p.galley(
            pos2(start_x, rect.center().y - icon_g.size().y * 0.5),
            icon_g,
            fg,
        );
        p.galley(
            pos2(
                start_x + (content_w - text_g.size().x),
                rect.center().y - text_g.size().y * 0.5,
            ),
            text_g,
            fg,
        );
    }

    resp
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn render_preplay_selector_panel(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut DetailViewState,
    focused_id: &str,
    series_id: Option<&str>,
    sources: &[Value],
    active_source_id: Option<&str>,
    audio_streams: &[(i64, String)],
    sub_streams: &[(i64, String)],
    active_anime4k_preset: &str,
    panel_w: f32,
    on_dark_hero: bool,
    action: &mut DetailAction,
) -> f32 {
    render_preplay_selector_panel_with_anchors(
        ui,
        tokens,
        lang,
        state,
        focused_id,
        series_id,
        sources,
        active_source_id,
        audio_streams,
        sub_streams,
        active_anime4k_preset,
        panel_w,
        on_dark_hero,
        Rect::NOTHING,
        Rect::NOTHING,
        action,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_preplay_selector_panel_with_anchors(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut DetailViewState,
    focused_id: &str,
    series_id: Option<&str>,
    sources: &[Value],
    active_source_id: Option<&str>,
    audio_streams: &[(i64, String)],
    sub_streams: &[(i64, String)],
    active_anime4k_preset: &str,
    panel_w: f32,
    on_dark_hero: bool,
    left_ext_anchor: Rect,
    left_a4k_anchor: Rect,
    action: &mut DetailAction,
) -> f32 {
    let mut ext_btn_rect = Rect::NOTHING;
    let mut a4k_btn_rect = Rect::NOTHING;
    let ext_open_id = Id::unique(("detail_ext_player_open", focused_id));
    let ext_opened_frame_id = Id::unique(("detail_ext_player_opened_frame", focused_id));
    let a4k_opened_frame_id = Id::unique(("detail_a4k_opened_frame", focused_id));

    let outer = ui.vertical(|ui| {
        ui.set_width(panel_w);
        ui.spacing_mut().item_spacing.y = 8.0;

        let use_dark_glass = on_dark_hero;
        let card_style = resolve_preplay_card_style(use_dark_glass, tokens);
        let label_col = card_style.label;

        let bg_idx = ui.painter().add(Shape::Noop);
        let card_resp = Frame::new()
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(radii::LG as u8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                let inner_w = (panel_w - 24.0).max(200.0);
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);

                let label_w = 72.0_f32;
                let dropdown_w = (inner_w - label_w - 8.0).max(120.0);

                // 1. Version / Media Source
                let active_src_label = active_source_id
                    .and_then(|sid| sources.iter().find(|s| item_str(s, "Id") == sid))
                    .map(|s| format_media_source_label(s, lang))
                    .unwrap_or_else(|| tr(lang, "默认版本", "Default").to_string());
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(label_w);
                            ui.label(
                                RichText::new(tr(lang, "片源版本", "Version"))
                                    .size(12.0)
                                    .color(label_col),
                            );
                        },
                    );
                    frosted_select_dropdown(
                        ui,
                        ("detail_src", focused_id),
                        &active_src_label,
                        dropdown_w,
                        30.0,
                        use_dark_glass,
                        tokens,
                        |ui| {
                            if sources.is_empty() {
                                let _ = frosted_dropdown_item(
                                    ui,
                                    true,
                                    tr(lang, "默认版本", "Default"),
                                    tokens,
                                );
                            }
                            for src in sources {
                                let sid = item_str(src, "Id");
                                let lbl = format_media_source_label(src, lang);
                                let selected = active_source_id == Some(sid);
                                if frosted_dropdown_item(ui, selected, &lbl, tokens).clicked()
                                    && !selected
                                {
                                    state.selected_source_id = Some(sid.to_string());
                                    state.selected_audio_index = None;
                                    state.selected_primary_sub_index = None;
                                    state.selected_secondary_sub_index = None;
                                }
                            }
                        },
                    );
                });

                // 2. Audio Track
                let active_aud_label = match state.selected_audio_index {
                    None => {
                        let first_lbl = audio_streams
                            .first()
                            .map(|(_, l)| format!(" ({l})"))
                            .unwrap_or_default();
                        format!("{}{first_lbl}", tr(lang, "自动选择", "Auto"))
                    }
                    Some(idx) => audio_streams
                        .iter()
                        .find(|(i, _)| *i == idx)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| tr(lang, "自动选择", "Auto").to_string()),
                };
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(label_w);
                            ui.label(
                                RichText::new(tr(lang, "音轨", "Audio"))
                                    .size(12.0)
                                    .color(label_col),
                            );
                        },
                    );
                    frosted_select_dropdown(
                        ui,
                        ("detail_aud", focused_id),
                        &active_aud_label,
                        dropdown_w,
                        30.0,
                        use_dark_glass,
                        tokens,
                        |ui| {
                            let auto_lbl = format!(
                                "{}{}",
                                tr(lang, "自动选择", "Auto"),
                                audio_streams
                                    .first()
                                    .map(|(_, l)| format!(" ({l})"))
                                    .unwrap_or_default()
                            );
                            if frosted_dropdown_item(
                                ui,
                                state.selected_audio_index.is_none(),
                                &auto_lbl,
                                tokens,
                            )
                            .clicked()
                                && state.selected_audio_index.is_some()
                            {
                                state.selected_audio_index = None;
                                if let Some(sid) = series_id {
                                    *action = DetailAction::SaveSeriesPrefs {
                                        series_id: sid.to_string(),
                                        audio_index: state.selected_audio_index,
                                        sub_index: state.selected_primary_sub_index,
                                        sec_sub_index: state.selected_secondary_sub_index,
                                    };
                                }
                            }
                            for (idx, lbl) in audio_streams {
                                let selected = state.selected_audio_index == Some(*idx);
                                if frosted_dropdown_item(ui, selected, lbl, tokens).clicked()
                                    && !selected
                                {
                                    state.selected_audio_index = Some(*idx);
                                    if let Some(sid) = series_id {
                                        *action = DetailAction::SaveSeriesPrefs {
                                            series_id: sid.to_string(),
                                            audio_index: state.selected_audio_index,
                                            sub_index: state.selected_primary_sub_index,
                                            sec_sub_index: state.selected_secondary_sub_index,
                                        };
                                    }
                                }
                            }
                        },
                    );
                });

                // 3. Primary Subtitle (duplicate guard vs Secondary Subtitle)
                let active_pri_label = match state.selected_primary_sub_index {
                    None => tr(lang, "自动选择", "Auto").to_string(),
                    Some(idx) if idx < 0 => tr(lang, "关闭字幕", "Off").to_string(),
                    Some(idx) => sub_streams
                        .iter()
                        .find(|(i, _)| *i == idx)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| tr(lang, "自动选择", "Auto").to_string()),
                };
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(label_w);
                            ui.label(
                                RichText::new(tr(lang, "主字幕", "Subtitle"))
                                    .size(12.0)
                                    .color(label_col),
                            );
                        },
                    );
                    frosted_select_dropdown(
                        ui,
                        ("detail_pri_sub", focused_id),
                        &active_pri_label,
                        dropdown_w,
                        30.0,
                        use_dark_glass,
                        tokens,
                        |ui| {
                            if frosted_dropdown_item(
                                ui,
                                state.selected_primary_sub_index.is_none(),
                                tr(lang, "自动选择", "Auto"),
                                tokens,
                            )
                            .clicked()
                                && state.selected_primary_sub_index.is_some()
                            {
                                state.selected_primary_sub_index = None;
                                if let Some(sid) = series_id {
                                    *action = DetailAction::SaveSeriesPrefs {
                                        series_id: sid.to_string(),
                                        audio_index: state.selected_audio_index,
                                        sub_index: state.selected_primary_sub_index,
                                        sec_sub_index: state.selected_secondary_sub_index,
                                    };
                                }
                            }
                            if frosted_dropdown_item(
                                ui,
                                state.selected_primary_sub_index == Some(-1),
                                tr(lang, "关闭字幕", "Off"),
                                tokens,
                            )
                            .clicked()
                                && state.selected_primary_sub_index != Some(-1)
                            {
                                state.selected_primary_sub_index = Some(-1);
                                if let Some(sid) = series_id {
                                    *action = DetailAction::SaveSeriesPrefs {
                                        series_id: sid.to_string(),
                                        audio_index: state.selected_audio_index,
                                        sub_index: state.selected_primary_sub_index,
                                        sec_sub_index: state.selected_secondary_sub_index,
                                    };
                                }
                            }
                            for (idx, lbl) in sub_streams {
                                let selected = state.selected_primary_sub_index == Some(*idx);
                                if frosted_dropdown_item(ui, selected, lbl, tokens).clicked()
                                    && !selected
                                {
                                    state.selected_primary_sub_index = Some(*idx);
                                    if state.selected_secondary_sub_index == Some(*idx) {
                                        state.selected_secondary_sub_index = None;
                                    }
                                    if let Some(sid) = series_id {
                                        *action = DetailAction::SaveSeriesPrefs {
                                            series_id: sid.to_string(),
                                            audio_index: state.selected_audio_index,
                                            sub_index: state.selected_primary_sub_index,
                                            sec_sub_index: state.selected_secondary_sub_index,
                                        };
                                    }
                                }
                            }
                        },
                    );
                });

                // 4. Secondary Subtitle (excludes active primary subtitle)
                let active_sec_label = match state.selected_secondary_sub_index {
                    None => tr(lang, "关闭次字幕", "Off").to_string(),
                    Some(idx) => sub_streams
                        .iter()
                        .find(|(i, _)| *i == idx)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| tr(lang, "关闭次字幕", "Off").to_string()),
                };
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(
                        vec2(label_w, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(label_w);
                            ui.label(
                                RichText::new(tr(lang, "次字幕", "Secondary"))
                                    .size(12.0)
                                    .color(label_col),
                            );
                        },
                    );
                    frosted_select_dropdown(
                        ui,
                        ("detail_sec_sub", focused_id),
                        &active_sec_label,
                        dropdown_w,
                        30.0,
                        use_dark_glass,
                        tokens,
                        |ui| {
                            if frosted_dropdown_item(
                                ui,
                                state.selected_secondary_sub_index.is_none(),
                                tr(lang, "关闭次字幕", "Off"),
                                tokens,
                            )
                            .clicked()
                                && state.selected_secondary_sub_index.is_some()
                            {
                                state.selected_secondary_sub_index = None;
                                if let Some(sid) = series_id {
                                    *action = DetailAction::SaveSeriesPrefs {
                                        series_id: sid.to_string(),
                                        audio_index: state.selected_audio_index,
                                        sub_index: state.selected_primary_sub_index,
                                        sec_sub_index: state.selected_secondary_sub_index,
                                    };
                                }
                            }
                            for (idx, lbl) in sub_streams {
                                if state.selected_primary_sub_index == Some(*idx) {
                                    continue;
                                }
                                let selected = state.selected_secondary_sub_index == Some(*idx);
                                if frosted_dropdown_item(ui, selected, lbl, tokens).clicked()
                                    && !selected
                                {
                                    state.selected_secondary_sub_index = Some(*idx);
                                    if let Some(sid) = series_id {
                                        *action = DetailAction::SaveSeriesPrefs {
                                            series_id: sid.to_string(),
                                            audio_index: state.selected_audio_index,
                                            sub_index: state.selected_primary_sub_index,
                                            sec_sub_index: state.selected_secondary_sub_index,
                                        };
                                    }
                                }
                            }
                        },
                    );
                });

                if state.selected_secondary_sub_index.is_some() {
                    ui.label(
                        RichText::new(tr(
                            lang,
                            "双字幕同屏：主字幕居底 · 次字幕居顶",
                            "Dual subtitles: primary bottom · secondary top",
                        ))
                        .size(10.5)
                        .color(card_style.dual_sub_hint),
                    );
                }
            });

        let card_rect = card_resp.response.rect;
        if card_rect.is_positive() && ui.is_rect_visible(card_rect) {
            let mut shapes = build_frosted_backdrop_shapes(
                ui,
                card_rect,
                radii::LG,
                card_style.tint,
                24.0,
                card_style.rim,
                DEFAULT_GLASS_SATURATION,
                true,
            );
            shapes.push(Shape::rect_stroke(
                card_rect,
                CornerRadius::same(radii::LG as u8),
                Stroke::new(1.0, card_style.border),
                StrokeKind::Inside,
            ));
            ui.painter().set(bg_idx, Shape::Vec(shapes));
        }

        // Action Pills Below Card: 2-pass row-measured right-aligned wrapping inside panel_w
        let a4k_active = active_anime4k_preset != "off" && !active_anime4k_preset.is_empty();
        let a4k_label = if a4k_active {
            active_anime4k_preset
        } else {
            "Anime4K"
        };
        let skip_tooltip = match lang {
            UiLang::Zh => format!("跳过标记：{} 个片头/片尾片段", state.media_segments.len()),
            UiLang::En => format!("Skip Markers: {} segments", state.media_segments.len()),
        };
        let mut pills = [
            ActionPillSpec {
                id: 0,
                icon: regular::MAGNIFYING_GLASS,
                label: tr(lang, "字幕搜索", "Subtitles"),
                active: false,
                interactive: true,
                tooltip: None,
                width: 0.0,
            },
            ActionPillSpec {
                id: 1,
                icon: regular::PLAY_CIRCLE,
                label: tr(lang, "外部播放器", "External Player"),
                active: false,
                interactive: true,
                tooltip: None,
                width: 0.0,
            },
            ActionPillSpec {
                id: 2,
                icon: regular::SPARKLE,
                label: a4k_label,
                active: state.show_anime4k_popover || a4k_active,
                interactive: true,
                tooltip: None,
                width: 0.0,
            },
            ActionPillSpec {
                id: 3,
                icon: regular::FAST_FORWARD,
                label: tr(lang, "跳过标记", "Skip Markers"),
                active: false,
                interactive: false,
                tooltip: Some(skip_tooltip.as_str()),
                width: 0.0,
            },
        ];

        for pill in &mut pills {
            let icon_w = ui
                .painter()
                .layout_no_wrap(pill.icon.to_string(), FontId::proportional(13.0), Color32::WHITE)
                .size()
                .x;
            let text_w = ui
                .painter()
                .layout_no_wrap(pill.label.to_string(), FontId::proportional(12.0), Color32::WHITE)
                .size()
                .x;
            pill.width = (22.0 + icon_w + 5.0 + text_w).ceil().min(panel_w);
        }

        const PILL_GAP: f32 = 6.0;
        let mut rows: Vec<Vec<usize>> = Vec::new();
        let mut cur_row: Vec<usize> = Vec::new();
        let mut cur_w = 0.0_f32;
        for (idx, pill) in pills.iter().enumerate() {
            let add_w = if cur_row.is_empty() {
                pill.width
            } else {
                PILL_GAP + pill.width
            };
            if !cur_row.is_empty() && cur_w + add_w > panel_w {
                rows.push(cur_row);
                cur_row = vec![idx];
                cur_w = pill.width;
            } else {
                cur_row.push(idx);
                cur_w += add_w;
            }
        }
        if !cur_row.is_empty() {
            rows.push(cur_row);
        }

        ui.vertical(|ui| {
            ui.set_width(panel_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            for row in rows {
                ui.allocate_ui_with_layout(
                    vec2(panel_w, 28.0),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = PILL_GAP;
                        for &idx in row.iter().rev() {
                            let spec = &pills[idx];
                            let resp = paint_frosted_action_pill(ui, tokens, spec, on_dark_hero);
                            match spec.id {
                                0 => {
                                    if resp.clicked() {
                                        let title = state
                                            .item
                                            .as_ref()
                                            .map(|it| item_str(it, "Name").to_string())
                                            .unwrap_or_default();
                                        *action = DetailAction::OpenSubtitleSearch {
                                            item_id: focused_id.to_string(),
                                            title,
                                        };
                                    }
                                }
                                1 => {
                                    ext_btn_rect = resp.rect;
                                    if resp.clicked() {
                                        let cur_open = ui.ctx().data(|d| {
                                            d.get_temp::<bool>(ext_open_id).unwrap_or(false)
                                        });
                                        let next_open = !cur_open;
                                        let frame = ui.ctx().cumulative_pass_nr();
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(ext_open_id, next_open);
                                            if next_open {
                                                d.insert_temp(ext_opened_frame_id, frame);
                                            } else {
                                                d.remove::<u64>(ext_opened_frame_id);
                                            }
                                        });
                                        if next_open {
                                            state.show_anime4k_popover = false;
                                        }
                                    }
                                }
                                2 => {
                                    a4k_btn_rect = resp.rect;
                                    if resp.clicked() {
                                        state.show_anime4k_popover = !state.show_anime4k_popover;
                                        let frame = ui.ctx().cumulative_pass_nr();
                                        ui.ctx().data_mut(|d| {
                                            if state.show_anime4k_popover {
                                                d.insert_temp(a4k_opened_frame_id, frame);
                                                d.insert_temp(ext_open_id, false);
                                            } else {
                                                d.remove::<u64>(a4k_opened_frame_id);
                                            }
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                    },
                );
            }
        });
    });

    let ctx = ui.ctx().clone();
    let current_frame = ctx.cumulative_pass_nr();
    let screen = ctx.content_rect();

    // Floating Frosted External Player Popover
    let ext_open = ctx.data(|d| d.get_temp::<bool>(ext_open_id).unwrap_or(false));
    let ext_anchor = if ext_btn_rect.is_positive() {
        ext_btn_rect
    } else {
        left_ext_anchor
    };
    if ext_open && ext_anchor.is_positive() {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            ctx.data_mut(|d| {
                d.insert_temp(ext_open_id, false);
                d.remove::<u64>(ext_opened_frame_id);
            });
        } else {
            let pop_w = 216.0_f32;
            let est_h = 112.0_f32;
            let space_below = screen.max.y - (ext_anchor.max.y + 6.0) - 8.0;
            let raw_y = if space_below < est_h {
                ext_anchor.min.y - 6.0 - est_h
            } else {
                ext_anchor.max.y + 6.0
            };
            let pop_x = (ext_anchor.max.x - pop_w)
                .clamp(screen.min.x + 8.0, (screen.max.x - pop_w - 8.0).max(8.0));
            let pop_y = raw_y.clamp(screen.min.y + 8.0, (screen.max.y - est_h - 8.0).max(8.0));

            let area_resp = Area::new(Id::unique(("detail_ext_player_area", focused_id)))
                .order(Order::Foreground)
                .fixed_pos(pos2(pop_x, pop_y))
                .show(&ctx, |ui| {
                    frosted_glass_frame(
                        ui,
                        tokens,
                        14.0,
                        Some(tokens.glass_strong_tint),
                        true,
                        |ui| {
                            Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                                ui.set_width(pop_w - 12.0);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                for (pid, plabel) in [
                                    ("potplayer", "PotPlayer"),
                                    ("mpv", tr(lang, "外部 MPV", "External MPV")),
                                    ("vlc", "VLC Media Player"),
                                ] {
                                    if frosted_dropdown_item(ui, false, plabel, tokens).clicked() {
                                        *action = DetailAction::LaunchExternal {
                                            player: pid.to_string(),
                                            item_id: focused_id.to_string(),
                                            media_source_id: active_source_id.map(|s| s.to_string()),
                                        };
                                        ctx.data_mut(|d| {
                                            d.insert_temp(ext_open_id, false);
                                            d.remove::<u64>(ext_opened_frame_id);
                                        });
                                    }
                                }
                            });
                        },
                    );
                });

            let just_opened =
                ctx.data(|d| d.get_temp::<u64>(ext_opened_frame_id)) == Some(current_frame);
            if !just_opened {
                let pointer_pos = ctx
                    .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
                let outside = ctx.input(|i| i.pointer.any_pressed())
                    && pointer_pos
                        .map(|p| {
                            !ext_btn_rect.contains(p)
                                && !left_ext_anchor.contains(p)
                                && !area_resp.response.rect.contains(p)
                        })
                        .unwrap_or(false);
                if outside {
                    ctx.data_mut(|d| {
                        d.insert_temp(ext_open_id, false);
                        d.remove::<u64>(ext_opened_frame_id);
                    });
                }
            }
        }
    }

    // Floating Frosted Anime4K Popover (Order::Foreground, outside-click & Escape dismiss)
    let a4k_anchor = if a4k_btn_rect.is_positive() {
        a4k_btn_rect
    } else {
        left_a4k_anchor
    };
    if state.show_anime4k_popover && a4k_anchor.is_positive() {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            state.show_anime4k_popover = false;
            ctx.data_mut(|d| d.remove::<u64>(a4k_opened_frame_id));
        } else {
            let pop_w = 296.0_f32;
            let est_h = 340.0_f32;
            let space_below = screen.max.y - (a4k_anchor.max.y + 6.0) - 8.0;
            let raw_y = if space_below < 220.0 {
                a4k_anchor.min.y - 6.0 - est_h
            } else {
                a4k_anchor.max.y + 6.0
            };
            let pop_x = (a4k_anchor.max.x - pop_w)
                .clamp(screen.min.x + 8.0, (screen.max.x - pop_w - 8.0).max(8.0));
            let pop_y = raw_y.clamp(screen.min.y + 8.0, (screen.max.y - est_h - 8.0).max(8.0));

            let area_resp = Area::new(Id::unique(("detail_a4k_area", focused_id)))
                .order(Order::Foreground)
                .fixed_pos(pos2(pop_x, pop_y))
                .show(&ctx, |ui| {
                    frosted_glass_frame(
                        ui,
                        tokens,
                        14.0,
                        Some(tokens.glass_strong_tint),
                        true,
                        |ui| {
                            Frame::new().inner_margin(Margin::same(10)).show(ui, |ui| {
                                ui.set_width(pop_w - 20.0);
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(tr(
                                            lang,
                                            "Anime4K v4 超分预设",
                                            "Anime4K v4 Upscaler",
                                        ))
                                        .size(12.0)
                                        .strong()
                                        .color(tokens.text),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if icon_circle_button(
                                            ui,
                                            tokens,
                                            22.0,
                                            regular::X,
                                            false,
                                            Some(common::close(lang)),
                                        )
                                        .clicked()
                                        {
                                            state.show_anime4k_popover = false;
                                        }
                                    });
                                });
                                ui.add_space(2.0);
                                ScrollArea::vertical()
                                    .id_salt(("detail_a4k_scroll", focused_id))
                                    .max_height(280.0)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 2.0;
                                        for (preset_id, preset_label) in anime4k_presets(lang) {
                                            let selected = active_anime4k_preset == preset_id;
                                            if frosted_dropdown_item(
                                                ui,
                                                selected,
                                                preset_label,
                                                tokens,
                                            )
                                            .clicked()
                                            {
                                                *action = DetailAction::SetAnime4kPreset(
                                                    preset_id.to_string(),
                                                );
                                                state.show_anime4k_popover = false;
                                            }
                                        }
                                    });
                            });
                        },
                    );
                });

            let just_opened =
                ctx.data(|d| d.get_temp::<u64>(a4k_opened_frame_id)) == Some(current_frame);
            if !just_opened {
                let pointer_pos = ctx
                    .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
                let outside = ctx.input(|i| i.pointer.any_pressed())
                    && pointer_pos
                        .map(|p| {
                            !a4k_btn_rect.contains(p)
                                && !left_a4k_anchor.contains(p)
                                && !area_resp.response.rect.contains(p)
                        })
                        .unwrap_or(false);
                if outside {
                    state.show_anime4k_popover = false;
                }
            }
        }
    }

    outer.response.rect.height()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::emby::ImageCache;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::Context;
    use serde_json::json;
    use std::sync::Mutex;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String, Color32)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String, Color32)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Text(ts) => {
                    let b = ts.visual_bounding_rect();
                    let col = ts
                        .override_text_color
                        .or_else(|| ts.galley.job.sections.first().map(|s| s.format.color))
                        .unwrap_or(Color32::TRANSPARENT);
                    out.push((b, ts.galley.text().to_string(), col));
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

    fn relative_luminance(c: Color32) -> f32 {
        let to_lin = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * to_lin(c.r()) + 0.7152 * to_lin(c.g()) + 0.0722 * to_lin(c.b())
    }

    #[test]
    fn detail_preplay_dark_glass_style_tokens_independent_of_light_mode() {
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);

        for tokens in [&light, &dark] {
            let card = resolve_preplay_card_style(true, tokens);
            assert_eq!(card.tint, Color32::from_rgba_unmultiplied(20, 20, 24, 224));
            assert_eq!(card.rim, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
            assert_eq!(card.border, Color32::from_rgb(42, 42, 48));
            assert_eq!(card.label, Color32::from_rgb(161, 161, 170));
            assert_eq!(card.dual_sub_hint, Color32::from_rgb(245, 245, 247));

            let pill_idle = resolve_action_pill_style(true, false, false, tokens);
            assert_eq!(pill_idle.tint, Color32::from_rgba_unmultiplied(16, 16, 20, 188));
            assert_eq!(pill_idle.border, Color32::from_rgb(42, 42, 48));
            assert_eq!(pill_idle.rim, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
            assert_eq!(pill_idle.fg, Color32::from_rgb(245, 245, 247));

            let pill_hover = resolve_action_pill_style(true, false, true, tokens);
            assert_eq!(pill_hover.tint, Color32::from_rgb(38, 38, 43));
            assert_eq!(pill_hover.fg, Color32::from_rgb(245, 245, 247));

            let pill_active = resolve_action_pill_style(true, true, false, tokens);
            assert_eq!(
                pill_active.tint,
                Color32::from_rgba_unmultiplied(255, 255, 255, 42)
            );
            assert_eq!(pill_active.border, Color32::from_rgb(245, 245, 247));
            assert_eq!(pill_active.fg, Color32::from_rgb(245, 245, 247));
        }

        let light_canvas_card = resolve_preplay_card_style(false, &light);
        assert_eq!(light_canvas_card.tint, light.glass_strong_tint);
        assert_eq!(light_canvas_card.rim, light.specular_rim);
        assert_eq!(light_canvas_card.border, light.border);
        assert_eq!(light_canvas_card.label, light.muted);
        assert_eq!(light_canvas_card.dual_sub_hint, light.primary);

        let light_canvas_pill = resolve_action_pill_style(false, false, false, &light);
        assert_eq!(light_canvas_pill.tint, light.glass_thin);
        assert_eq!(light_canvas_pill.border, light.border);
        assert_eq!(light_canvas_pill.fg, light.text);
    }

    #[test]
    fn detail_preplay_panel_renders_frosted_card_and_wrapped_pills_headless() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);

        let sample_sources = vec![json!({
            "Id": "src-1",
            "Name": "恶搞之家 - S01E01 - 第 1 集 - 1080p",
            "Container": "mkv",
            "Bitrate": 8_000_000u64,
            "Size": 420_000_000u64,
            "MediaStreams": [
                { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 1920, "Height": 1080 },
                { "Type": "Audio", "Index": 1, "Codec": "aac", "ChannelLayout": "stereo", "Language": "eng" },
                { "Type": "Subtitle", "Index": 2, "Codec": "ass", "DisplayTitle": "简体中文", "Language": "chi" }
            ]
        })];
        let audio = vec![(1, "AAC - stereo - eng".to_string())];
        let subs = vec![(2, "简体中文".to_string())];

        fn collect_shape_stats(
            shapes: &[egui::epaint::ClippedShape],
        ) -> (Vec<Color32>, Vec<Color32>, usize) {
            fn walk(
                shape: &Shape,
                rect_fills: &mut Vec<Color32>,
                rect_strokes: &mut Vec<Color32>,
                callback_count: &mut usize,
            ) {
                match shape {
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, rect_fills, rect_strokes, callback_count);
                        }
                    }
                    Shape::Rect(rs) => {
                        if rs.fill != Color32::TRANSPARENT {
                            rect_fills.push(rs.fill);
                        }
                        if rs.stroke.width > 0.0 && rs.stroke.color != Color32::TRANSPARENT {
                            rect_strokes.push(rs.stroke.color);
                        }
                    }
                    Shape::Callback(_) => {
                        *callback_count += 1;
                    }
                    _ => {}
                }
            }
            let mut rect_fills = Vec::new();
            let mut rect_strokes = Vec::new();
            let mut callback_count = 0;
            for cs in shapes {
                walk(&cs.shape, &mut rect_fills, &mut rect_strokes, &mut callback_count);
            }
            (rect_fills, rect_strokes, callback_count)
        }

        for (tokens, on_dark_hero, width) in [
            (&dark, true, 372.0),
            (&light, true, 372.0),
            (&light, false, 460.0),
        ] {
            let mut state = DetailViewState {
                server_id: "srv-1".into(),
                item_id: "ep-1".into(),
                show_anime4k_popover: true,
                ..Default::default()
            };
            let mut action = DetailAction::None;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                ..Default::default()
            };

            let mut panel_h = 0.0;
            let mut out = ctx.run_ui(raw, |ui| {
                panel_h = render_preplay_selector_panel(
                    ui,
                    tokens,
                    UiLang::Zh,
                    &mut state,
                    "ep-1",
                    Some("series-1"),
                    &sample_sources,
                    Some("src-1"),
                    &audio,
                    &subs,
                    "off",
                    width,
                    on_dark_hero,
                    &mut action,
                );
            });
            out.textures_delta.clear();
            assert!(
                (180.0..=272.0).contains(&panel_h),
                "expected compact panel height in 180..=272px with 4 rows + wrapped 28px pill rows, got {panel_h}"
            );

            let (rect_fills, rect_strokes, callback_count) = collect_shape_stats(&out.shapes);
            let texts = collect_text_shapes(&out.shapes);

            if on_dark_hero {
                let dark_dropdown_fills = rect_fills
                    .iter()
                    .filter(|c| c.r() < 60 && c.g() < 60 && c.b() < 70 && c.a() >= 200)
                    .count();
                assert!(
                    dark_dropdown_fills >= 4,
                    "expected 4 dark frosted dropdown trigger fills (r<60,g<60,b<70), got {dark_dropdown_fills} in {rect_fills:?}"
                );
                assert!(
                    callback_count >= 5,
                    "expected Shape::Callback backdrop for card + 4 pills, got {callback_count}"
                );
                assert!(
                    rect_strokes.contains(&Color32::from_rgb(42, 42, 48)),
                    "expected dark-glass border rgb(42,42,48) on card/pills, got {rect_strokes:?}"
                );

                for lbl in ["片源版本", "音轨", "主字幕", "次字幕"] {
                    let col = texts
                        .iter()
                        .find(|(_, t, _)| t == lbl)
                        .map(|(_, _, c)| *c)
                        .unwrap();
                    assert_eq!(col, Color32::from_rgb(161, 161, 170));
                }
                for ctrl in ["关闭次字幕", "字幕搜索", "外部播放器", "Anime4K", "跳过标记"] {
                    let col = texts
                        .iter()
                        .find(|(_, t, _)| t == ctrl)
                        .map(|(_, _, c)| *c)
                        .unwrap();
                    assert!(
                        relative_luminance(col) > 0.7,
                        "on_dark_hero control '{ctrl}' must have crisp white text (lum > 0.7), got {col:?}"
                    );
                }
            } else {
                for lbl in ["片源版本", "音轨", "主字幕", "次字幕"] {
                    let col = texts
                        .iter()
                        .find(|(_, t, _)| t == lbl)
                        .map(|(_, _, c)| *c)
                        .unwrap();
                    assert_eq!(col, light.muted);
                }
                for ctrl in ["关闭次字幕", "字幕搜索", "外部播放器", "跳过标记"] {
                    let col = texts
                        .iter()
                        .find(|(_, t, _)| t == ctrl)
                        .map(|(_, _, c)| *c)
                        .unwrap();
                    assert_eq!(col, light.text);
                    assert!(relative_luminance(col) < 0.3);
                }
                let a4k_col = texts
                    .iter()
                    .find(|(_, t, _)| t == "Anime4K")
                    .map(|(_, _, c)| *c)
                    .unwrap();
                assert_eq!(a4k_col, light.primary);
                assert!(relative_luminance(a4k_col) < 0.3);
            }
        }
    }

    #[test]
    fn detail_view_infuse_layout_responsive_and_preplay_invariants() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("detail_infuse_test_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
        let bus = CoreEventBus::noop();
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(64)));
        let mut textures = TextureCache::default();

        let sample_series = json!({
            "Id": "ser-1",
            "Name": "双城之战",
            "OriginalTitle": "Arcane",
            "Type": "Series",
            "ProductionYear": 2024,
            "OfficialRating": "TV-14",
            "CommunityRating": 9.2,
            "Genres": ["动画", "科幻"],
            "Overview": "蔚与金克丝在底城废墟中意外重逢。",
            "People": [
                { "Id": "p-1", "Name": "海莉·斯坦菲尔德", "Role": "蔚 (Vi)", "Type": "Actor" },
                { "Id": "p-2", "Name": "艾拉·珀内尔", "Role": "金克丝", "Type": "Actor" }
            ]
        });
        let sample_ep = json!({
            "Id": "ep-5",
            "Name": "荆棘与玫瑰",
            "SeriesId": "ser-1",
            "SeriesName": "双城之战",
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 5,
            "PremiereDate": "2024-11-16T00:00:00Z",
            "RunTimeTicks": 25_200_000_000_u64,
            "UserData": { "PlaybackPositionTicks": 11_640_000_000_u64, "Played": false },
            "Overview": "蔚与金克丝在底城废墟中意外重逢。",
            "MediaSources": [{
                "Id": "src-1",
                "Name": "4K DV REMUX",
                "Container": "mkv",
                "Bitrate": 24_000_000_u64,
                "Size": 4_200_000_000_u64,
                "MediaStreams": [
                    { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 2160, "VideoRangeType": "DOVI" },
                    { "Type": "Audio", "Index": 1, "Codec": "truehd", "DisplayTitle": "English TrueHD Atmos" },
                    { "Type": "Subtitle", "Index": 2, "Codec": "ass", "DisplayTitle": "简繁双语 ASS" }
                ]
            }]
        });
        let sample_seasons = vec![
            json!({ "Id": "s-1", "Name": "第 1 季", "IndexNumber": 1, "ChildCount": 9 }),
            json!({ "Id": "s-2", "Name": "第 2 季", "IndexNumber": 2, "ChildCount": 9 }),
        ];

        for (tokens, win_w, rail_w) in [
            (&light, 840.0_f32, 60.0_f32),
            (&light, 960.0_f32, 60.0_f32),
            (&light, 1280.0_f32, 240.0_f32),
            (&dark, 990.0_f32, 60.0_f32),
            (&dark, 1280.0_f32, 240.0_f32),
        ] {
            let mut state = DetailViewState {
                server_id: "srv-1".into(),
                item_id: "ser-1".into(),
                item: Some(sample_series.clone()),
                seasons: sample_seasons.clone(),
                selected_season_id: Some("s-2".into()),
                episodes: vec![sample_ep.clone()],
                focused_episode_id: Some("ep-5".into()),
                ..Default::default()
            };
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(win_w, 1600.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::Panel::left("test_rail")
                    .exact_size(rail_w)
                    .frame(Frame::NONE)
                    .show(ui, |_| {});
                egui::CentralPanel::default()
                    .frame(Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        let _ = render_detail_view(
                            ui,
                            tokens,
                            UiLang::Zh,
                            &mut state,
                            "off",
                            false,
                            &mut textures,
                            rt.handle(),
                            &bus,
                            &store,
                            &image_cache,
                            None,
                        );
                    });
            });
            out.textures_delta.clear();
            let texts = collect_text_shapes(&out.shapes);
            for req in [
                "片源版本",
                "音轨",
                "主字幕",
                "次字幕",
                "字幕搜索",
                "外部播放器",
                "Anime4K",
                "跳过标记",
                "剧集列表",
                "主要配音与主创",
            ] {
                assert!(
                    texts.iter().any(|(_, t, _)| t == req),
                    "[win_w={win_w}] missing label '{req}'"
                );
            }
            if !tokens.mode.is_dark() {
                let on_dark_hero = (win_w - rail_w) >= 900.0;
                if on_dark_hero {
                    for lbl in ["片源版本", "音轨", "主字幕", "次字幕"] {
                        let c = texts
                            .iter()
                            .find(|(_, t, _)| t == lbl)
                            .map(|(_, _, c)| *c)
                            .unwrap();
                        assert_eq!(
                            c,
                            Color32::from_rgb(161, 161, 170),
                            "[win_w={win_w}] Light mode desktop hero label '{lbl}' must use dark-glass muted rgb(161,161,170)"
                        );
                    }
                    for ctrl_txt in ["关闭次字幕", "字幕搜索", "外部播放器", "Anime4K", "跳过标记"] {
                        let c = texts
                            .iter()
                            .find(|(_, t, _)| t == ctrl_txt)
                            .map(|(_, _, c)| *c)
                            .unwrap_or_else(|| panic!("[win_w={win_w}] missing '{ctrl_txt}'"));
                        assert!(
                            relative_luminance(c) > 0.7,
                            "[win_w={win_w}] Light mode desktop hero control '{ctrl_txt}' must use crisp white text (lum > 0.7), got {:?}",
                            c
                        );
                    }
                    let src_val_col = texts
                        .iter()
                        .find(|(_, t, _)| t.contains("4K DV REMUX"))
                        .map(|(_, _, c)| *c)
                        .expect("source dropdown value text rendered");
                    assert!(
                        relative_luminance(src_val_col) > 0.7,
                        "[win_w={win_w}] Light mode desktop hero dropdown value must be crisp white, got {:?}",
                        src_val_col
                    );
                    for body_heading in ["剧集列表", "主要配音与主创"] {
                        let c = texts
                            .iter()
                            .find(|(_, t, _)| t == body_heading)
                            .map(|(_, _, c)| *c)
                            .unwrap();
                        assert_eq!(c, light.text, "[win_w={win_w}] lower body heading '{body_heading}' must stay Light Mode light.text");
                        assert!(relative_luminance(c) < 0.3);
                    }
                } else {
                    for lbl in ["片源版本", "音轨", "主字幕", "次字幕"] {
                        let c = texts
                            .iter()
                            .find(|(_, t, _)| t == lbl)
                            .map(|(_, _, c)| *c)
                            .unwrap();
                        assert_eq!(c, light.muted, "[win_w={win_w}] Light mode narrow label '{lbl}' must use dark tokens.muted");
                        assert!(relative_luminance(c) < 0.3, "[win_w={win_w}] Light mode narrow label '{lbl}' luminance too high: {:?}", c);
                    }
                    for ctrl_txt in ["关闭次字幕", "字幕搜索", "外部播放器", "Anime4K", "跳过标记"] {
                        let c = texts
                            .iter()
                            .find(|(_, t, _)| t == ctrl_txt)
                            .map(|(_, _, c)| *c)
                            .unwrap_or_else(|| panic!("[win_w={win_w}] missing '{ctrl_txt}'"));
                        assert_eq!(c, light.text, "[win_w={win_w}] Light mode narrow control '{ctrl_txt}' must use dark tokens.text");
                        assert!(relative_luminance(c) < 0.3, "[win_w={win_w}] Light mode narrow control '{ctrl_txt}' luminance must be < 0.3, got {:?}", c);
                    }
                    let src_val_col = texts
                        .iter()
                        .find(|(_, t, _)| t.contains("4K DV REMUX"))
                        .map(|(_, _, c)| *c)
                        .expect("source dropdown value text rendered");
                    assert_eq!(src_val_col, light.text);
                    assert!(relative_luminance(src_val_col) < 0.3);
                }
            }
            let (cta_rect, _, cta_col) = texts
                .iter()
                .find(|(_, t, _)| t.contains("继续播放 S02E05"))
                .cloned()
                .expect("missing Infuse pill resume label");
            assert_eq!(
                cta_col,
                Color32::from_rgb(10, 10, 12),
                "[win_w={win_w}] Hero primary CTA over dark scrim must use #0A0A0C ink in both Light and Dark modes"
            );
            fn walk_filled_rects(shape: &Shape, out: &mut Vec<(Rect, Color32)>) {
                match shape {
                    Shape::Rect(rs) if rs.fill != Color32::TRANSPARENT => {
                        out.push((rs.rect, rs.fill));
                    }
                    Shape::Vec(v) => {
                        for s in v {
                            walk_filled_rects(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut filled_rects = Vec::new();
            for cs in &out.shapes {
                walk_filled_rects(&cs.shape, &mut filled_rects);
            }
            assert!(
                filled_rects.iter().any(|(r, c)| *c == Color32::from_rgb(245, 245, 247) && r.contains(cta_rect.center())),
                "[win_w={win_w}] Hero primary CTA over dark scrim must have #F5F5F7 pill fill"
            );
            assert!(
                texts.iter().any(|(_, t, _)| t == "DOLBY VISION"),
                "[win_w={win_w}] missing DOLBY VISION tech badge"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
