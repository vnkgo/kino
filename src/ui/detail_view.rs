use crate::core::db::CatalogDb;
use crate::core::emby::{resolve_item_logo_spec, MediaSegment, SharedImageCache};
use crate::core::event_bus::CoreEventBus;
use crate::core::store::ConfigStore;
use crate::ui::glass_blur::{
    build_frosted_backdrop_shapes, paint_frosted_backdrop_ex, DEFAULT_GLASS_SATURATION,
};
use crate::ui::i18n::{
    common, format_play_episode_label, format_play_movie_label, normalize_season_label, tr,
    UiLang,
};
use crate::ui::poster_card::{
    card_height_for, render_borderless_episode_card, render_poster_card, EpisodeStripCardConfig,
    PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{cover_uv_rect, TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    badge_pill, ease_out_cubic, empty_state, five_star_rating_row, frosted_dropdown_item,
    frosted_glass_circle_button, frosted_glass_frame, frosted_select_dropdown, icon_circle_button,
    loading_spinner, paint_hero_vignette_scrim, paint_icon, pill_button, render_horizontal_strip,
    underline_season_tab,
};
use egui::epaint::{CornerRadius, Mesh, Shape, Stroke, StrokeKind};
use egui::{
    pos2, vec2, Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, IdSalt, Image,
    Key, Label, Layout, Margin, Order, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder,
};
use egui_phosphor::{fill, regular};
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
    pub preplay_expanded: bool,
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

fn format_runtime_minutes(sec: f64, lang: UiLang) -> String {
    let mins = (sec / 60.0).round().max(1.0) as u64;
    match lang {
        UiLang::Zh => format!("{mins} 分钟"),
        UiLang::En => format!("{mins} min"),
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

fn short_audio_tag(
    active_streams: &[Value],
    selected_audio_index: Option<i64>,
    lang: UiLang,
) -> String {
    let audio_st = selected_audio_index
        .and_then(|idx| {
            active_streams.iter().find(|s| {
                item_str(s, "Type").eq_ignore_ascii_case("Audio")
                    && s.get("Index").and_then(|v| v.as_i64()) == Some(idx)
            })
        })
        .or_else(|| {
            active_streams
                .iter()
                .find(|s| item_str(s, "Type").eq_ignore_ascii_case("Audio"))
        });

    let Some(st) = audio_st else {
        return tr(lang, "自动音轨", "Auto Audio").to_string();
    };
    let code = item_str(st, "Language").trim().to_ascii_lowercase();
    match code.as_str() {
        "jpn" | "ja" => tr(lang, "日语", "JPN").to_string(),
        "chi" | "zho" | "zh" | "chs" | "cht" => tr(lang, "中文", "CHI").to_string(),
        "eng" | "en" => tr(lang, "英语", "ENG").to_string(),
        "kor" | "ko" => tr(lang, "韩语", "KOR").to_string(),
        c if !c.is_empty() => c.to_ascii_uppercase(),
        _ => {
            let dt = item_str(st, "DisplayTitle").trim();
            if dt.is_empty() {
                tr(lang, "自动音轨", "Auto Audio").to_string()
            } else {
                dt.chars().take(8).collect()
            }
        }
    }
}

fn short_resolution_tag(
    active_source: Option<&Value>,
    active_streams: &[Value],
    lang: UiLang,
) -> String {
    let video = active_streams
        .iter()
        .find(|s| item_str(s, "Type").eq_ignore_ascii_case("Video"));
    if let Some(v) = video {
        let w = v.get("Width").and_then(|x| x.as_u64()).unwrap_or(0);
        let h = v.get("Height").and_then(|x| x.as_u64()).unwrap_or(0);
        if w >= 3500 || h >= 2000 {
            return "4K".to_string();
        } else if w >= 1800 || h >= 1000 {
            return "1080p".to_string();
        } else if h > 0 {
            return format!("{h}p");
        }
    }
    if let Some(src) = active_source {
        let name = item_str(src, "Name").to_ascii_lowercase();
        if name.contains("4k") || name.contains("2160") {
            return "4K".to_string();
        } else if name.contains("1080") {
            return "1080p".to_string();
        }
    }
    tr(lang, "默认", "Default").to_string()
}

fn build_preplay_capsule_summary(
    active_source: Option<&Value>,
    active_streams: &[Value],
    selected_audio_index: Option<i64>,
    selected_primary_sub_index: Option<i64>,
    selected_secondary_sub_index: Option<i64>,
    sub_streams: &[(i64, String)],
    lang: UiLang,
) -> String {
    let res = short_resolution_tag(active_source, active_streams, lang);
    let aud = short_audio_tag(active_streams, selected_audio_index, lang);
    let sub = if selected_secondary_sub_index.is_some() {
        tr(lang, "双字幕", "Dual Sub").to_string()
    } else if selected_primary_sub_index == Some(-1) {
        tr(lang, "关闭字幕", "Sub Off").to_string()
    } else if let Some(idx) = selected_primary_sub_index {
        sub_streams
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, l)| l.chars().take(8).collect())
            .unwrap_or_else(|| tr(lang, "字幕", "Sub").to_string())
    } else if !sub_streams.is_empty() {
        tr(lang, "自动字幕", "Auto Sub").to_string()
    } else {
        tr(lang, "无字幕", "No Sub").to_string()
    };
    format!("{res} · {aud} · {sub}")
}

#[allow(clippy::too_many_arguments)]
fn render_hero_logo_or_title(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    focused_item: &Value,
    parent_item: &Value,
    fallback_title: &str,
    max_w: f32,
    max_h: f32,
    narrow: bool,
) {
    let logo_tex = resolve_item_logo_spec(focused_item, Some(parent_item)).and_then(
        |(logo_item_id, logo_query)| {
            let cache_key =
                TextureCache::emby_image_key(server_id, &logo_item_id, "Logo", &logo_query);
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
            textures.get_with_logo_metrics(&cache_key)
        },
    );

    if let Some((tex_id, tex_size, avg_luma, avg_sat)) = logo_tex {
        let tw = tex_size[0].max(1) as f32;
        let th = tex_size[1].max(1) as f32;
        let bounded_w = max_w.min(340.0).max(120.0);
        let bounded_h = max_h.min(80.0).max(36.0);
        let scale = (bounded_w / tw).min(bounded_h / th);
        let ppp = ui.painter().pixels_per_point().max(1.0);
        let snap_len = |v: f32| (v * ppp).round() / ppp;
        let snap_pos = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);
        let draw_w = snap_len((tw * scale).clamp(24.0, bounded_w));
        let draw_h = snap_len((th * scale).clamp(16.0, bounded_h));
        let draw_size = vec2(draw_w, draw_h);

        let is_light = !tokens.mode.is_dark();
        let needs_dark_mist = is_light && avg_luma > 0.62 && avg_sat >= 0.18;
        let needs_charcoal_tint = is_light && avg_luma > 0.62 && avg_sat < 0.18;

        if needs_dark_mist {
            let cap_size = vec2((draw_w + 16.0).min(max_w), draw_h + 12.0);
            let (cap_rect, _) = ui.allocate_exact_size(cap_size, Sense::hover());
            if ui.is_rect_visible(cap_rect) {
                ui.painter().rect_filled(
                    cap_rect,
                    CornerRadius::same(12),
                    Color32::from_rgba_unmultiplied(20, 20, 24, 175),
                );
                let min_pt = snap_pos(cap_rect.center() - draw_size * 0.5);
                let logo_rect = Rect::from_min_size(min_pt, draw_size);
                Image::from_texture((tex_id, draw_size)).paint_at(ui, logo_rect);
            }
        } else {
            let (alloc_rect, _) = ui.allocate_exact_size(draw_size, Sense::hover());
            if ui.is_rect_visible(alloc_rect) {
                let logo_rect = Rect::from_min_size(snap_pos(alloc_rect.min), draw_size);
                let mut img = Image::from_texture((tex_id, draw_size));
                if needs_charcoal_tint {
                    img = img.tint(Color32::from_rgb(29, 29, 31));
                }
                img.paint_at(ui, logo_rect);
            }
        }
    } else {
        ui.add(
            Label::new(typography::display_lg(
                fallback_title,
                narrow,
                tokens.hero_fg_primary,
            ))
            .truncate()
            .selectable(false),
        );
    }
}

fn render_hero_metadata_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    item: &Value,
    focused_item: &Value,
    is_series_like: bool,
    seasons_len: usize,
) {
    let year_opt = focused_item
        .get("ProductionYear")
        .or_else(|| item.get("ProductionYear"))
        .and_then(|v| v.as_u64())
        .filter(|&y| y > 0);

    let secondary_meta = if is_series_like {
        let count = if seasons_len > 0 {
            seasons_len as u64
        } else {
            item.get("ChildCount").and_then(|v| v.as_u64()).unwrap_or(0)
        };
        if count > 0 {
            Some(match lang {
                UiLang::Zh => format!("{count} 季"),
                UiLang::En => {
                    if count == 1 {
                        "1 Season".to_string()
                    } else {
                        format!("{count} Seasons")
                    }
                }
            })
        } else {
            None
        }
    } else {
        let rt_sec = ticks_to_sec(
            focused_item
                .get("RunTimeTicks")
                .or_else(|| item.get("RunTimeTicks"))
                .and_then(|v| v.as_f64()),
        );
        if rt_sec > 0.0 {
            Some(format_runtime_minutes(rt_sec, lang))
        } else {
            None
        }
    };

    let genre1 = item
        .get("Genres")
        .or_else(|| focused_item.get("Genres"))
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .filter_map(|g| g.as_str())
                .map(str::trim)
                .find(|s| !s.is_empty())
        });

    let rating_opt = item
        .get("CommunityRating")
        .or_else(|| focused_item.get("CommunityRating"))
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0);

    if year_opt.is_none() && secondary_meta.is_none() && genre1.is_none() && rating_opt.is_none() {
        return;
    }

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        let mut need_dot = false;
        let paint_dot = |ui: &mut Ui| {
            ui.add(
                Label::new(RichText::new("·").size(12.5).color(tokens.hero_fg_muted))
                    .selectable(false),
            );
        };

        if let Some(yr) = year_opt {
            ui.add(
                Label::new(
                    RichText::new(yr.to_string())
                        .size(12.5)
                        .color(tokens.hero_fg_primary),
                )
                .selectable(false),
            );
            need_dot = true;
        }

        if let Some(sec_txt) = secondary_meta {
            if need_dot {
                paint_dot(ui);
            }
            ui.add(
                Label::new(
                    RichText::new(sec_txt)
                        .size(12.5)
                        .color(tokens.hero_fg_primary),
                )
                .selectable(false),
            );
            need_dot = true;
        }

        if let Some(g) = genre1 {
            if need_dot {
                paint_dot(ui);
            }
            Frame::new()
                .fill(tokens.hero_genre_fill)
                .stroke(Stroke::new(1.0, tokens.hero_genre_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    ui.add(
                        Label::new(
                            RichText::new(g)
                                .size(11.5)
                                .color(tokens.hero_fg_primary),
                        )
                        .selectable(false),
                    );
                });
            need_dot = true;
        }

        if let Some(rating) = rating_opt {
            if need_dot {
                paint_dot(ui);
            }
            five_star_rating_row(ui, tokens, rating as f32, 10.0, tokens.hero_fg_primary);
        }
    });
}

fn hero_glass_pill_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: Option<&str>,
    label: &str,
    height: f32,
) -> egui::Response {
    let fg = tokens.hero_fg_primary;
    let icon_w = icon
        .map(|ic| {
            ui.painter()
                .layout_no_wrap(ic.to_string(), FontId::proportional(12.5), fg)
                .size()
                .x
        })
        .unwrap_or(0.0);
    let label_font = crate::ui::fonts::medium_font(12.5);
    let label_w = if label.is_empty() {
        0.0
    } else {
        ui.painter()
            .layout_no_wrap(label.to_string(), label_font.clone(), fg)
            .size()
            .x
    };
    let gap = if icon.is_some() && !label.is_empty() {
        6.0
    } else {
        0.0
    };
    let w = (icon_w + gap + label_w + 24.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("hero_glass_pill"),
        resp.hovered(),
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = tokens
            .hero_circle_glass_fill
            .lerp_to_gamma(tokens.hero_circle_glass_hover, hover_t);
        let border = tokens
            .hero_circle_glass_border
            .lerp_to_gamma(tokens.primary, hover_t * 0.45);
        p.rect(
            rect,
            CornerRadius::same((height * 0.5).round().clamp(1.0, 255.0) as u8),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let start_x = rect.min.x + 12.0;
        let cy = rect.center().y;
        if let Some(ic) = icon {
            paint_icon(ui, pos2(start_x + icon_w * 0.5, cy), ic, 12.5, fg);
        }
        if !label.is_empty() {
            let lg = p.layout_no_wrap(label.to_string(), label_font, fg);
            p.galley(
                pos2(start_x + icon_w + gap, cy - lg.size().y * 0.5),
                lg,
                fg,
            );
        }
    }
    resp
}

fn render_preplay_capsule_in_rect(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    rect: Rect,
    summary: &str,
    expanded: bool,
    lang: UiLang,
) -> egui::Response {
    let resp = ui
        .interact(
            rect,
            ui.make_persistent_id("detail_preplay_capsule_btn"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(common::source_and_subs(lang));

    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("preplay_cap_hover"),
        resp.hovered() || expanded,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let tint = if expanded {
            tokens.hero_circle_glass_hover
        } else {
            tokens
                .hero_glass_pill_tint
                .lerp_to_gamma(tokens.hero_circle_glass_hover, hover_t * 0.7)
        };
        let border = if expanded {
            tokens.primary
        } else {
            tokens
                .hero_circle_glass_border
                .lerp_to_gamma(tokens.primary, hover_t * 0.45)
        };

        paint_frosted_backdrop_ex(
            ui,
            rect,
            17.0,
            tint,
            18.0,
            tokens.specular_rim,
            DEFAULT_GLASS_SATURATION,
            true,
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(17),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );

        let fg = tokens.hero_fg_primary;
        let p = ui.painter();
        paint_icon(
            ui,
            pos2(rect.min.x + 16.0, rect.center().y),
            regular::GEAR,
            13.5,
            fg,
        );
        let caret = if expanded {
            regular::CARET_UP
        } else {
            regular::CARET_DOWN
        };
        paint_icon(
            ui,
            pos2(rect.max.x - 15.0, rect.center().y),
            caret,
            12.0,
            tokens.hero_fg_muted,
        );

        let max_text_w = (rect.width() - 56.0).max(40.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            summary.to_string(),
            crate::ui::fonts::medium_font(12.0),
            fg,
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let text_g = p.layout_job(job);
        let text_pos = pos2(
            rect.min.x + 28.0,
            rect.center().y - text_g.size().y * 0.5,
        );
        p.galley(text_pos, text_g, fg);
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
    if let Some(forced) = ui
        .ctx()
        .data_mut(|d| d.remove_temp::<bool>(Id::unique("detail_test_preplay_expanded")))
    {
        state.preplay_expanded = forced;
    }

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

    let viewport_w = ui.available_width().max(320.0);
    let viewport_h = ui.available_height().max(480.0);
    let desktop_split = viewport_w >= 900.0;

    let mut scroll_area = ScrollArea::vertical()
        .id_salt(("detail_scroll", &state.server_id, &state.item_id))
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let mut capsule_anchor_rect = Rect::NOTHING;
    let preplay_summary = build_preplay_capsule_summary(
        active_source,
        active_streams,
        state.selected_audio_index,
        state.selected_primary_sub_index,
        state.selected_secondary_sub_index,
        &sub_streams,
        lang,
    );

    let hero_h = if is_boxset {
        (viewport_h * 0.50).clamp(300.0, 360.0)
    } else {
        (viewport_h * 0.56).clamp(310.0, 440.0)
    };

    let scroll_out = scroll_area.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;

        let avail_w = ui.available_width().max(320.0);
        let top_pad = if topbar_collapsed { 16.0 } else { 52.0 };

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
        // 1. FULL-BLEED y=0 HERO STAGE (Unobstructed Right-Side Key Art)
        // =========================================================================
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
                    tokens.poster_placeholder_top,
                    tokens.canvas,
                );
            }

            // Soft left-side vignette (0..52% width) + Light-mode y=0..72px topbar scrim + bottom dissolve into tokens.canvas
            paint_hero_vignette_scrim(ui, hero_rect, tokens, 0.52);
            tokens.paint_hero_topbar_scrim(ui.painter(), hero_rect);
        }

        let inner_hero = Rect::from_min_max(
            pos2(hero_rect.min.x + spacing::PAGE_MARGIN, hero_rect.min.y + top_pad),
            pos2(hero_rect.max.x - spacing::PAGE_MARGIN, hero_rect.max.y - 16.0),
        );
        let mut hero_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(inner_hero)
                .id_salt(IdSalt::new(("detail_hero_ui", &state.item_id)))
                .layout(Layout::top_down(Align::Min)),
        );

        // Top Contextual Row: `< 返回` / `< Back` glass pill + optional Episode -> Series breadcrumb
        hero_ui.horizontal(|ui| {
            ui.set_width(inner_hero.width());
            ui.spacing_mut().item_spacing = vec2(8.0, 4.0);

            if hero_glass_pill_button(
                ui,
                tokens,
                Some(regular::CARET_LEFT),
                common::back(lang),
                30.0,
            )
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
                            .size(11.0)
                            .color(tokens.hero_fg_muted),
                    );
                    let crumb_label = if sname.is_empty() {
                        tr(lang, "剧集", "Series")
                    } else {
                        sname
                    };
                    if hero_glass_pill_button(ui, tokens, None, crumb_label, 28.0).clicked() {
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
                    tokens.hero_circle_glass_fill,
                    tokens.hero_fg_primary,
                    &format!("S{s:02}E{e:02}"),
                );
            }
        });

        let remaining_h = (hero_ui.available_height() - 6.0).max(0.0);
        if is_boxset {
            hero_ui.add_space((remaining_h - 210.0).max(8.0));
            hero_ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                let pw = if hero_h < 330.0 { 116.0 } else { 136.0 };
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
                    ui.set_max_width((inner_hero.width() - pw - 20.0).clamp(220.0, 440.0));
                    ui.spacing_mut().item_spacing.y = 6.0;
                    badge_pill(
                        ui,
                        tokens.hero_circle_glass_fill,
                        tokens.hero_fg_primary,
                        &format!("{}  {}", regular::FOLDER, tr(lang, "系列合集", "Collection")),
                    );
                    ui.add(
                        Label::new(typography::display_lg(
                            item_str(&item, "Name"),
                            !desktop_split,
                            tokens.hero_fg_primary,
                        ))
                        .truncate()
                        .selectable(false),
                    );
                    let sub = match lang {
                        UiLang::Zh => format!("共 {} 部作品", state.boxset_children.len()),
                        UiLang::En => format!("{} Titles", state.boxset_children.len()),
                    };
                    ui.label(
                        RichText::new(sub)
                            .size(12.5)
                            .color(tokens.hero_fg_muted),
                    );
                    let ov = item_str(&item, "Overview");
                    if !ov.is_empty() {
                        let clipped: String = ov.chars().take(110).collect();
                        let ell = if ov.chars().count() > 110 { "…" } else { "" };
                        ui.add(
                            Label::new(
                                RichText::new(format!("{clipped}{ell}"))
                                    .size(12.5)
                                    .color(tokens.hero_fg_muted),
                            )
                            .wrap()
                            .selectable(false),
                        );
                    }
                    if frosted_glass_circle_button(
                        ui,
                        tokens,
                        38.0,
                        if is_fav {
                            fill::HEART
                        } else {
                            regular::HEART
                        },
                        is_fav,
                        Some(if is_fav {
                            tr(lang, "取消收藏", "Remove favorite")
                        } else {
                            tr(lang, "收藏", "Favorite")
                        }),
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
            // 2. LEFT-ANCHORED HERO LOCKUP (Right-Side Key Art Unobstructed)
            // =========================================================================
            let lockup_w = if desktop_split {
                (inner_hero.width() * 0.48).clamp(280.0, 440.0)
            } else {
                inner_hero.width().min(440.0)
            };

            let lockup_h_id = Id::unique(("detail_hero_lockup_h", &state.item_id));
            let prev_lockup_h = hero_ui
                .ctx()
                .data(|d| d.get_temp::<f32>(lockup_h_id).unwrap_or(205.0));
            let min_top_y = hero_ui.cursor().min.y + 4.0;
            let lockup_top_y = (inner_hero.max.y - prev_lockup_h).max(min_top_y);
            let lockup_rect = Rect::from_min_max(
                pos2(inner_hero.min.x, lockup_top_y),
                pos2((inner_hero.min.x + lockup_w).min(inner_hero.max.x), inner_hero.max.y),
            );
            let mut lockup_ui = hero_ui.new_child(
                UiBuilder::new()
                    .max_rect(lockup_rect)
                    .id_salt(IdSalt::new(("detail_hero_lockup", &state.item_id)))
                    .layout(Layout::top_down(Align::Min)),
            );

            let compact_hero = hero_h < 370.0;
            let lockup_inner = lockup_ui.vertical(|ui| {
                ui.set_width(lockup_w);
                ui.spacing_mut().item_spacing.y = if compact_hero { 6.0 } else { 8.0 };

                // Eyebrow label
                let orig_title = item_str(&item, "OriginalTitle");
                let eyebrow = if is_series_like {
                    if !orig_title.is_empty() && orig_title != hero_title {
                        format!("Kino · {}", orig_title.to_ascii_uppercase())
                    } else {
                        tr(lang, "Kino · 剧集", "Kino · Series").to_string()
                    }
                } else if !orig_title.is_empty() && orig_title != hero_title {
                    orig_title.to_ascii_uppercase()
                } else {
                    tr(lang, "Kino · 电影", "Kino · Movie").to_string()
                };
                ui.add(
                    Label::new(
                        RichText::new(eyebrow)
                            .font(typography::label_sm_font())
                            .color(tokens.hero_fg_muted),
                    )
                    .truncate()
                    .selectable(false),
                );

                // Emby /Items/{Id}/Images/Logo or display_lg fallback
                let logo_max_h = if compact_hero { 64.0 } else { 80.0 };
                render_hero_logo_or_title(
                    ui,
                    tokens,
                    textures,
                    rt,
                    bus,
                    store,
                    image_cache,
                    db,
                    &state.server_id,
                    &focused_item,
                    &item,
                    hero_title,
                    lockup_w.min(340.0),
                    logo_max_h,
                    !desktop_split,
                );

                // Single-line metadata row (`{Year} · {SeasonCount/Runtime} · [{Genre1}] · ★★★★★ {Rating:.1}`)
                render_hero_metadata_row(
                    ui,
                    tokens,
                    lang,
                    &item,
                    &focused_item,
                    is_series_like,
                    state.seasons.len(),
                );

                // Concise synopsis (<= 110 chars, 2-3 lines max)
                let overview = {
                    let o1 = item_str(&focused_item, "Overview");
                    if !o1.is_empty() {
                        o1
                    } else {
                        item_str(&item, "Overview")
                    }
                };
                if !overview.is_empty() {
                    let max_chars = if compact_hero { 86 } else { 110 };
                    let clipped: String = overview.chars().take(max_chars).collect();
                    let ell = if overview.chars().count() > max_chars {
                        "…"
                    } else {
                        ""
                    };
                    ui.add(
                        Label::new(
                            RichText::new(format!("{clipped}{ell}"))
                                .size(12.5)
                                .color(tokens.hero_fg_muted),
                        )
                        .wrap()
                        .selectable(false),
                    );
                }

                ui.add_space(2.0);

                // Action Controls Row: 52x52 Frosted-Glass Play Circle + Clickable Label + 2 Light Circular Glass Buttons (38x38)
                let resume_sec = ticks_to_sec(
                    focused_item
                        .get("UserData")
                        .and_then(|u| u.get("PlaybackPositionTicks"))
                        .and_then(|v| v.as_f64()),
                );
                let is_resume = resume_sec > 10.0;
                let play_label = if is_series_like {
                    let s_num = focused_item
                        .get("ParentIndexNumber")
                        .and_then(|v| v.as_u64())
                        .or_else(|| {
                            state
                                .seasons
                                .first()
                                .and_then(|s| s.get("IndexNumber"))
                                .and_then(|v| v.as_u64())
                        })
                        .unwrap_or(1);
                    let e_num = focused_item
                        .get("IndexNumber")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1);
                    format_play_episode_label(lang, s_num, e_num, is_resume)
                } else {
                    format_play_movie_label(lang, is_resume).to_string()
                };

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    let play_circle_clicked = frosted_glass_circle_button(
                        ui,
                        tokens,
                        52.0,
                        fill::PLAY,
                        false,
                        Some(&play_label),
                    )
                    .clicked();

                    let label_font = crate::ui::fonts::medium_font(14.0);
                    let label_galley = ui.painter().layout_no_wrap(
                        play_label.clone(),
                        label_font.clone(),
                        tokens.hero_fg_primary,
                    );
                    let (lbl_rect, lbl_resp) = ui.allocate_exact_size(
                        vec2(label_galley.size().x + 6.0, 36.0),
                        Sense::click(),
                    );
                    let lbl_resp = lbl_resp.on_hover_cursor(CursorIcon::PointingHand);
                    if ui.is_rect_visible(lbl_rect) {
                        let lbl_col = if lbl_resp.hovered() {
                            tokens.primary
                        } else {
                            tokens.hero_fg_primary
                        };
                        let g = ui
                            .painter()
                            .layout_no_wrap(play_label.clone(), label_font, lbl_col);
                        ui.painter().galley(
                            pos2(lbl_rect.min.x + 2.0, lbl_rect.center().y - g.size().y * 0.5),
                            g,
                            lbl_col,
                        );
                    }

                    if play_circle_clicked || lbl_resp.clicked() {
                        action = DetailAction::Play {
                            server_id: state.server_id.clone(),
                            item_id: focused_id.clone(),
                            media_source_id: active_source_id.clone(),
                            audio_index: state.selected_audio_index,
                            primary_sub_index: state.selected_primary_sub_index,
                            secondary_sub_index: state.selected_secondary_sub_index,
                        };
                    }

                    ui.add_space(4.0);

                    // Light circular glass button 1: Favorite
                    if frosted_glass_circle_button(
                        ui,
                        tokens,
                        38.0,
                        if is_fav {
                            fill::HEART
                        } else {
                            regular::HEART
                        },
                        is_fav,
                        Some(if is_fav {
                            tr(lang, "取消收藏", "Remove favorite")
                        } else {
                            tr(lang, "收藏", "Favorite")
                        }),
                    )
                    .clicked()
                    {
                        action = DetailAction::ToggleFavorite {
                            item_id: focused_id.clone(),
                            is_fav: !is_fav,
                        };
                    }

                    // Light circular glass button 2: TogglePlayed
                    if frosted_glass_circle_button(
                        ui,
                        tokens,
                        38.0,
                        regular::CHECK,
                        is_played,
                        Some(if is_played {
                            tr(lang, "已看（点击标为未看）", "Watched (click to mark unwatched)")
                        } else {
                            tr(lang, "标记已看", "Mark as watched")
                        }),
                    )
                    .clicked()
                    {
                        action = DetailAction::TogglePlayed {
                            item_id: focused_id.clone(),
                            is_played: !is_played,
                        };
                    }
                });
            });

            let actual_lockup_h = lockup_inner.response.rect.height();
            lockup_ui
                .ctx()
                .data_mut(|d| d.insert_temp(lockup_h_id, actual_lockup_h));
            if (actual_lockup_h - prev_lockup_h).abs() > 1.5 {
                lockup_ui.ctx().request_repaint();
            }

            // Desktop bottom-right floating pre-play capsule (`height 34px, width <= 320px`)
            if desktop_split {
                let text_w = hero_ui
                    .painter()
                    .layout_no_wrap(
                        preplay_summary.clone(),
                        crate::ui::fonts::medium_font(12.0),
                        tokens.hero_fg_primary,
                    )
                    .size()
                    .x;
                let cap_w = (text_w + 64.0).clamp(176.0, 320.0);
                let cap_h = 34.0_f32;
                let cap_rect = Rect::from_min_size(
                    pos2(
                        hero_rect.max.x - spacing::PAGE_MARGIN - cap_w,
                        hero_rect.max.y - 18.0 - cap_h,
                    ),
                    vec2(cap_w, cap_h),
                );
                capsule_anchor_rect = cap_rect;
                if render_preplay_capsule_in_rect(
                    &mut hero_ui,
                    tokens,
                    cap_rect,
                    &preplay_summary,
                    state.preplay_expanded,
                    lang,
                )
                .clicked()
                {
                    state.preplay_expanded = !state.preplay_expanded;
                }
            }
        }

        // =========================================================================
        // BODY SECTIONS (`28px` horizontal margin, `32px` section spacing)
        // =========================================================================
        Frame::new()
            .inner_margin(Margin {
                left: spacing::PAGE_MARGIN as i8,
                right: spacing::PAGE_MARGIN as i8,
                top: 2,
                bottom: spacing::PAGE_MARGIN as i8,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing::GUTTER_LG;

                // Narrow (< 900px) compact full-width expandable glass bar below Hero
                if !is_boxset && !desktop_split {
                    let bar_w = ui.available_width().max(240.0);
                    let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 36.0), Sense::hover());
                    let bar_label = format!(
                        "{}: {}",
                        common::source_and_subs(lang),
                        preplay_summary
                    );
                    if render_preplay_capsule_in_rect(
                        ui,
                        tokens,
                        bar_rect,
                        &bar_label,
                        state.preplay_expanded,
                        lang,
                    )
                    .clicked()
                    {
                        state.preplay_expanded = !state.preplay_expanded;
                    }
                    if state.preplay_expanded {
                        let _ = render_preplay_selector_panel_with_anchors(
                            ui,
                            tokens,
                            lang,
                            state,
                            &focused_id,
                            &focused_item,
                            series_id_opt.as_deref(),
                            sources,
                            active_source_id.as_deref(),
                            &audio_streams,
                            &sub_streams,
                            active_anime4k_preset,
                            bar_w,
                            tokens.mode.is_dark(),
                            Rect::NOTHING,
                            Rect::NOTHING,
                            &mut action,
                        );
                    }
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

                // 4. Pure Underline Season Tabs + Single-Screen Borderless 16:9 Episode Strip
                if is_series_like && (!state.seasons.is_empty() || !state.episodes.is_empty()) {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 10.0;

                        if !state.seasons.is_empty() {
                            let strip_w = ui.available_width().max(260.0);
                            let baseline_idx = ui.painter().add(Shape::Noop);
                            let tab_row = ScrollArea::horizontal()
                                .id_salt(("detail_season_tabs", &state.item_id))
                                .auto_shrink([false, true])
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                )
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.set_min_width(strip_w);
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for season in &state.seasons {
                                            let sid = item_str(season, "Id");
                                            let active =
                                                state.selected_season_id.as_deref() == Some(sid);
                                            let raw_name = item_str(season, "Name");
                                            let idx_num = season
                                                .get("IndexNumber")
                                                .and_then(|v| v.as_u64());
                                            let label =
                                                normalize_season_label(lang, raw_name, idx_num);
                                            if underline_season_tab(ui, tokens, &label, active)
                                                .clicked()
                                                && !active
                                            {
                                                state.selected_season_id = Some(sid.to_string());
                                                action = DetailAction::SelectSeason(sid.to_string());
                                            }
                                        }
                                    });
                                });
                            let tab_rect = tab_row.inner_rect;
                            if tab_rect.is_positive() {
                                let y = tab_rect.max.y - 0.5;
                                ui.painter().set(
                                    baseline_idx,
                                    Shape::line_segment(
                                        [
                                            pos2(tab_rect.min.x, y),
                                            pos2(tab_rect.min.x + strip_w, y),
                                        ],
                                        Stroke::new(1.0, tokens.border),
                                    ),
                                );
                            }
                        }

                        if !state.episodes.is_empty() {
                            let ew = if hero_h < 370.0 { 200.0 } else { 224.0 };
                            let art_h = PosterAspect::Landscape16x9.art_height(ew);
                            render_horizontal_strip(
                                ui,
                                ("detail_episodes_strip", &state.item_id, state.selected_season_id.as_deref().unwrap_or("")),
                                state.episodes.len(),
                                ew,
                                art_h,
                                12.0,
                                |ui, idx| {
                                    let ep = &state.episodes[idx];
                                    let eid = item_str(ep, "Id");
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
                                    let mut ep_cfg = EpisodeStripCardConfig::new(ep, ew);
                                    ep_cfg.is_focused = eid == focused_id;
                                    match render_borderless_episode_card(
                                        ui, tokens, lang, &ep_cfg, tex,
                                    ) {
                                        PosterCardAction::OpenDetail
                                        | PosterCardAction::OpenPerson => {
                                            state.focused_episode_id = Some(eid.to_string());
                                            action = DetailAction::FocusEpisode(eid.to_string());
                                        }
                                        PosterCardAction::PlayNow => {
                                            action = DetailAction::Play {
                                                server_id: state.server_id.clone(),
                                                item_id: eid.to_string(),
                                                media_source_id: None,
                                                audio_index: state.selected_audio_index,
                                                primary_sub_index: state.selected_primary_sub_index,
                                                secondary_sub_index: state
                                                    .selected_secondary_sub_index,
                                            };
                                        }
                                        PosterCardAction::None => {}
                                    }
                                },
                            );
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

    // Desktop Order::Foreground Pre-Play Overlay anchored above bottom-right capsule
    if !is_boxset && desktop_split && state.preplay_expanded && capsule_anchor_rect.is_positive() {
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let panel_w = 372.0_f32.min((screen.width() - 32.0).max(260.0));
        let est_h_id = Id::unique(("detail_preplay_overlay_h", &state.item_id));
        let est_h = ctx.data(|d| d.get_temp::<f32>(est_h_id).unwrap_or(260.0));
        let pop_x = (capsule_anchor_rect.max.x - panel_w)
            .clamp(screen.min.x + 12.0, (screen.max.x - panel_w - 12.0).max(12.0));
        let min_y = screen.min.y + if topbar_collapsed { 16.0 } else { 56.0 };
        let max_y = (screen.max.y - est_h - 12.0).max(min_y);
        let pop_y = (capsule_anchor_rect.min.y - 8.0 - est_h).clamp(min_y, max_y);

        let area_resp = Area::new(Id::unique(("detail_preplay_overlay", &state.item_id)))
            .order(Order::Foreground)
            .constrain(false)
            .fixed_pos(pos2(pop_x, pop_y))
            .show(&ctx, |ui| {
                ui.set_width(panel_w);
                let _ = render_preplay_selector_panel_with_anchors(
                    ui,
                    tokens,
                    lang,
                    state,
                    &focused_id,
                    &focused_item,
                    series_id_opt.as_deref(),
                    sources,
                    active_source_id.as_deref(),
                    &audio_streams,
                    &sub_streams,
                    active_anime4k_preset,
                    panel_w,
                    tokens.mode.is_dark(),
                    Rect::NOTHING,
                    Rect::NOTHING,
                    &mut action,
                );
            });
        let actual_h = area_resp.response.rect.height();
        if actual_h > 10.0 {
            ctx.data_mut(|d| d.insert_temp(est_h_id, actual_h));
            if (actual_h - est_h).abs() > 2.0 {
                ctx.request_repaint();
            }
        }
        let ext_open_now = ctx.data(|d| {
            d.get_temp::<bool>(Id::unique(("detail_ext_player_open", &focused_id)))
                .unwrap_or(false)
        });
        if !state.show_anime4k_popover
            && !ext_open_now
            && ctx.input(|i| i.key_pressed(Key::Escape))
        {
            state.preplay_expanded = false;
        }
    }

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
    let item_owned = state.item.clone().unwrap_or(Value::Null);
    render_preplay_selector_panel_with_anchors(
        ui,
        tokens,
        lang,
        state,
        focused_id,
        &item_owned,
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
    focused_item: &Value,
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
                id: 4,
                icon: regular::GLOBE,
                label: common::other_sources(lang),
                active: false,
                interactive: true,
                tooltip: None,
                width: 0.0,
            },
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
                                4 => {
                                    if resp.clicked() {
                                        *action = DetailAction::SearchOtherSources {
                                            item: focused_item.clone(),
                                        };
                                    }
                                }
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

    fn collect_circles(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Pos2, f32, Color32, Stroke)> {
        fn walk(shape: &Shape, out: &mut Vec<(egui::Pos2, f32, Color32, Stroke)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Circle(cs) => {
                    out.push((cs.center, cs.radius, cs.fill, cs.stroke));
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

    fn collect_filled_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Color32, Stroke)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, Color32, Stroke)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Rect(rs) => {
                    out.push((rs.rect, rs.fill, rs.stroke));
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

    fn collect_mesh_colors(shapes: &[egui::epaint::ClippedShape]) -> Vec<Color32> {
        fn walk(shape: &Shape, out: &mut Vec<Color32>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Mesh(m) => {
                    for v in &m.vertices {
                        out.push(v.color);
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
                (180.0..=295.0).contains(&panel_h),
                "expected compact panel height in 180..=295px with 4 rows + wrapped 28px pill rows, got {panel_h}"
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
                    callback_count >= 6,
                    "expected Shape::Callback backdrop for card + 5 pills, got {callback_count}"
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
                for ctrl in [
                    "关闭次字幕",
                    "其他服务器片源",
                    "字幕搜索",
                    "外部播放器",
                    "Anime4K",
                    "跳过标记",
                ] {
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
                for ctrl in ["关闭次字幕", "其他服务器片源", "字幕搜索", "外部播放器", "跳过标记"] {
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
    fn detail_view_slothui_hero_scrims_glass_buttons_metadata_and_single_screen_fit() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("detail_slothui_test_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
        let bus = CoreEventBus::noop();
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(64)));
        let mut textures = TextureCache::default();

        let sample_series = json!({
            "Id": "ser-1",
            "Name": "新世纪福音战士",
            "OriginalTitle": "Neon Genesis Evangelion",
            "Type": "Series",
            "ProductionYear": 1995,
            "CommunityRating": 9.4,
            "Genres": ["科幻", "机战"],
            "Overview": "公元2015年，少年碇真嗣驾驶EVA初号机迎战使徒。"
        });
        let sample_ep = json!({
            "Id": "ep-1",
            "Name": "使徒袭来",
            "SeriesId": "ser-1",
            "SeriesName": "新世纪福音战士",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "RunTimeTicks": 14_400_000_000_u64,
            "UserData": { "PlaybackPositionTicks": 0_u64, "Played": false },
            "Overview": "少年碇真嗣来到第三新东京市，与神秘少女绫波丽及EVA初号机命运相遇。",
            "MediaSources": [{
                "Id": "src-1",
                "Name": "4K REMUX",
                "Container": "mkv",
                "MediaStreams": [
                    { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 2160, "VideoRangeType": "HDR10" },
                    { "Type": "Audio", "Index": 1, "Codec": "flac", "Language": "jpn", "DisplayTitle": "日语 FLAC" },
                    { "Type": "Subtitle", "Index": 2, "Codec": "ass", "Language": "chi", "DisplayTitle": "简中 ASS" },
                    { "Type": "Subtitle", "Index": 3, "Codec": "ass", "Language": "jpn", "DisplayTitle": "日文 ASS" }
                ]
            }]
        });
        let sample_seasons = vec![
            json!({ "Id": "s-1", "Name": "Season 1", "IndexNumber": 1, "ChildCount": 26 }),
            json!({ "Id": "s-2", "Name": "第 2 季", "IndexNumber": 2, "ChildCount": 12 }),
        ];

        for (tokens, win_w, win_h, lang, expected_play, expected_s1, expected_s2) in [
            (&dark, 960.0_f32, 620.0_f32, UiLang::Zh, "播放 S1 E1", "第 1 季", "第 2 季"),
            (&light, 1280.0_f32, 800.0_f32, UiLang::En, "Play S1 E1", "Season 1", "Season 2"),
            (&dark, 1280.0_f32, 800.0_f32, UiLang::Zh, "播放 S1 E1", "第 1 季", "第 2 季"),
            (&light, 960.0_f32, 620.0_f32, UiLang::Zh, "播放 S1 E1", "第 1 季", "第 2 季"),
        ] {
            let mut state = DetailViewState {
                server_id: "srv-1".into(),
                item_id: "ser-1".into(),
                item: Some(sample_series.clone()),
                seasons: sample_seasons.clone(),
                selected_season_id: Some("s-1".into()),
                episodes: vec![sample_ep.clone()],
                focused_episode_id: Some("ep-1".into()),
                selected_primary_sub_index: Some(2),
                selected_secondary_sub_index: Some(3),
                ..Default::default()
            };
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(win_w, win_h))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::Panel::left("test_rail")
                    .exact_size(60.0)
                    .frame(Frame::NONE)
                    .show(ui, |_| {});
                egui::CentralPanel::default()
                    .frame(Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        let _ = render_detail_view(
                            ui,
                            tokens,
                            lang,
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
            let circles = collect_circles(&out.shapes);
            let rects = collect_filled_rects(&out.shapes);
            let mesh_cols = collect_mesh_colors(&out.shapes);

            // 1. Hero scrims match theme mode (Dark #0A0A0C vs Light #F5F5F7 topbar+vignette)
            let base = tokens.hero_scrim_base;
            let has_theme_scrim = mesh_cols
                .iter()
                .any(|c| c.r() == base.r() && c.g() == base.g() && c.b() == base.b() && c.a() >= 200);
            assert!(
                has_theme_scrim,
                "[{:?} {win_w}x{win_h}] must paint theme-aware hero vignette scrim",
                tokens.mode
            );

            // 2. Fallback title rendered when Logo absent
            let title_entry = texts
                .iter()
                .find(|(_, t, _)| t == "新世纪福音战士")
                .expect("fallback hero title missing");
            assert_eq!(title_entry.2, tokens.hero_fg_primary);

            // 3. Play label + 52px play circle + exact 2 x 38px circular glass buttons
            assert!(
                texts.iter().any(|(_, t, _)| t == expected_play),
                "[{:?} {win_w}x{win_h}] missing '{expected_play}'",
                tokens.mode
            );
            assert!(
                circles.iter().any(|(_, r, _, _)| (*r - 26.0).abs() <= 1.2),
                "missing 52px frosted-glass play circle"
            );
            let glass_38_count = circles
                .iter()
                .filter(|(_, r, _, _)| (*r - 19.0).abs() <= 1.2)
                .count();
            assert_eq!(
                glass_38_count, 2,
                "expected exact 2 x 38px circular glass buttons (Favorite + TogglePlayed), got {glass_38_count}"
            );

            // 4. Single-line metadata with star_gold and thin-bordered genre capsule
            assert!(
                texts.iter().any(|(_, t, c)| t == fill::STAR && *c == tokens.star_gold),
                "[{:?}] rating stars must use tokens.star_gold",
                tokens.mode
            );
            assert!(texts.iter().any(|(_, t, _)| t == "9.4"));
            let genre_rect = rects
                .iter()
                .find(|(_, fill, stroke)| {
                    *fill == tokens.hero_genre_fill
                        && *stroke == Stroke::new(1.0, tokens.hero_genre_border)
                })
                .map(|(r, _, _)| *r);
            assert!(genre_rect.is_some(), "missing thin-bordered genre capsule");

            // 5. Pure underline season tabs with EN/ZH normalization + 2.5px underline bar
            assert!(
                texts.iter().any(|(_, t, _)| t == expected_s1),
                "missing normalized season 1 label '{expected_s1}'"
            );
            assert!(
                texts.iter().any(|(_, t, _)| t == expected_s2),
                "missing normalized season 2 label '{expected_s2}'"
            );
            if lang == UiLang::En {
                assert!(!texts.iter().any(|(_, t, _)| t == "第 2 季"));
            } else {
                assert!(!texts.iter().any(|(_, t, _)| t == "Season 1"));
            }
            assert!(
                rects.iter().any(|(r, fill, _)| *fill == tokens.primary && (r.height() - 2.5).abs() <= 0.2),
                "missing 2.5px primary underline on selected season tab"
            );

            // 6. Single-screen fit at 960x620 & 1280x800: episode title inside viewport height
            let ep_txt = texts
                .iter()
                .find(|(_, t, _)| t.contains("E1: 使徒袭来"))
                .expect("missing borderless 16:9 episode strip overlay title");
            assert!(
                ep_txt.0.max.y <= win_h,
                "[{win_w}x{win_h}] episode strip must fit on one screen (bottom={} > {win_h})",
                ep_txt.0.max.y
            );

            // 7. Right-side hero key art stays unobstructed (lockup stays in left half)
            assert!(
                title_entry.0.max.x <= win_w * 0.56,
                "hero lockup must stay on left side leaving right-side key art unobstructed"
            );

            // 8. Pre-play capsule collapsed summary in bottom-right
            let expected_cap = match lang {
                UiLang::Zh => "4K · 日语 · 双字幕",
                UiLang::En => "4K · JPN · Dual Sub",
            };
            assert!(
                texts.iter().any(|(_, t, _)| t == expected_cap),
                "missing collapsed pre-play capsule summary '{expected_cap}'"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detail_view_logo_rendering_light_contrast_and_preplay_expand_override() {
        let ctx = Context::default();
        install_fonts(&ctx);
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("detail_logo_test_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
        let bus = CoreEventBus::noop();
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(64)));
        let mut textures = TextureCache::default();

        // Populate cached white monochrome Logo (avg_luma > 0.62, avg_sat < 0.18) on ser-white
        let white_logo_key = TextureCache::emby_image_key(
            "srv-1",
            "ser-white",
            "Logo",
            "tag=tag-white&format=Png",
        );
        let white_rgba = vec![250, 250, 250, 255].repeat(200 * 50);
        textures.on_texture_decoded(&ctx, white_logo_key.clone(), 200, 50, white_rgba, 200 * 50 * 4);
        let white_logo_tex_id = textures.get_with_logo_metrics(&white_logo_key).unwrap().0;

        // Populate cached bright colored Logo (avg_luma > 0.62, avg_sat >= 0.18) on mov-color
        let color_logo_key = TextureCache::emby_image_key(
            "srv-1",
            "mov-color",
            "Logo",
            "tag=tag-color&format=Png",
        );
        let color_rgba = vec![255, 215, 40, 255].repeat(200 * 50);
        textures.on_texture_decoded(&ctx, color_logo_key, 200, 50, color_rgba, 200 * 50 * 4);

        // 1. Episode inheriting ParentLogoItemId in Light mode -> white logo tinted #1D1D1F, title fallback suppressed
        let ep_inherited_logo = json!({
            "Id": "ep-logo-1",
            "Name": "测试集",
            "SeriesId": "ser-white",
            "SeriesName": "White Logo Series",
            "ParentLogoItemId": "ser-white",
            "ParentLogoImageTag": "tag-white",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "ProductionYear": 2024,
            "Genres": ["Sci-Fi"],
            "CommunityRating": 8.8
        });
        let mut state_white = DetailViewState {
            server_id: "srv-1".into(),
            item_id: "ser-white".into(),
            item: Some(ep_inherited_logo),
            ..Default::default()
        };
        let mut out_white = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_detail_view(
                    ui,
                    &light,
                    UiLang::En,
                    &mut state_white,
                    "off",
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
        out_white.textures_delta.clear();
        let texts_white = collect_text_shapes(&out_white.shapes);
        assert!(
            !texts_white
                .iter()
                .any(|(r, t, _)| t == "White Logo Series" && r.height() >= 22.0),
            "when Emby Logo texture is cached, display_lg fallback title must not render (top breadcrumb pill is <= 20px)"
        );
        // Verify textured Logo rect has #1D1D1F tint for white logo in Light mode
        fn has_tinted_tex(shape: &Shape, tid: egui::TextureId, tint: Color32) -> bool {
            match shape {
                Shape::Vec(v) => v.iter().any(|s| has_tinted_tex(s, tid, tint)),
                Shape::Rect(rs) => rs.fill_texture_id() == tid && rs.fill == tint,
                _ => false,
            }
        }
        assert!(
            out_white
                .shapes
                .iter()
                .any(|cs| has_tinted_tex(&cs.shape, white_logo_tex_id, Color32::from_rgb(29, 29, 31))),
            "Light-mode white monochrome Logo must be tinted #1D1D1F"
        );

        // 2. Movie with bright colored Logo in Light mode -> dark-mist capsule rgba(20,20,24,175) behind logo
        let mov_color = json!({
            "Id": "mov-color",
            "Name": "Bright Color Movie",
            "Type": "Movie",
            "ProductionYear": 2025,
            "RunTimeTicks": 72_000_000_000_u64,
            "Genres": ["Action"],
            "CommunityRating": 9.0,
            "ImageTags": { "Logo": "tag-color" },
            "MediaSources": [{
                "Id": "ms-1",
                "Name": "4K",
                "MediaStreams": [
                    { "Type": "Video", "Index": 0, "Width": 3840, "Height": 2160 },
                    { "Type": "Audio", "Index": 1, "Language": "eng" },
                    { "Type": "Subtitle", "Index": 2, "Language": "chi", "DisplayTitle": "简中" }
                ]
            }]
        });
        let mut state_color = DetailViewState {
            server_id: "srv-1".into(),
            item_id: "mov-color".into(),
            item: Some(mov_color),
            ..Default::default()
        };
        // Set test_driver preplay expand override -> verify consumed cleanly and renders Order::Foreground panel
        ctx.data_mut(|d| {
            d.insert_temp(Id::unique("detail_test_preplay_expanded"), true);
        });
        let mut out_color_1 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_detail_view(
                    ui,
                    &light,
                    UiLang::En,
                    &mut state_color,
                    "off",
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
        out_color_1.textures_delta.clear();
        assert!(state_color.preplay_expanded, "detail_test_preplay_expanded must expand panel");
        assert!(
            ctx.data(|d| d.get_temp::<bool>(Id::unique("detail_test_preplay_expanded")).is_none()),
            "detail_test_preplay_expanded temp key must be consumed on render"
        );
        // Second frame renders the newly opened Area after its frame-1 sizing pass
        let mut out_color = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                time: Some(0.05),
                ..Default::default()
            },
            |ui| {
                let _ = render_detail_view(
                    ui,
                    &light,
                    UiLang::En,
                    &mut state_color,
                    "off",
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
        out_color.textures_delta.clear();

        let rects_color = collect_filled_rects(&out_color.shapes);
        assert!(
            rects_color
                .iter()
                .any(|(_, fill, _)| *fill == Color32::from_rgba_unmultiplied(20, 20, 24, 175)),
            "Light-mode bright colored Logo must render soft dark-mist capsule rgba(20,20,24,175)"
        );

        let texts_color = collect_text_shapes(&out_color.shapes);
        for lbl in ["Version", "Audio", "Subtitle", "Secondary", "Other Sources", "Subtitles"] {
            assert!(
                texts_color.iter().any(|(_, t, _)| t == lbl),
                "expanded pre-play panel missing '{lbl}'; found texts: {:?}",
                texts_color.iter().map(|(r, t, _)| (t.as_str(), r.min, r.max)).collect::<Vec<_>>()
            );
        }

        // 3. Narrow (< 900px) renders compact inline expandable bar in Dark mode
        let mut state_narrow = DetailViewState {
            server_id: "srv-1".into(),
            item_id: "mov-color".into(),
            item: state_color.item.clone(),
            preplay_expanded: false,
            ..Default::default()
        };
        let mut out_narrow = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(780.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_detail_view(
                    ui,
                    &dark,
                    UiLang::En,
                    &mut state_narrow,
                    "off",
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
        out_narrow.textures_delta.clear();
        let texts_narrow = collect_text_shapes(&out_narrow.shapes);
        assert!(
            texts_narrow
                .iter()
                .any(|(_, t, _)| t.starts_with("Source & Subs:")),
            "narrow (<900px) view must render compact Source & Subs bar"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
