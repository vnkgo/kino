use crate::ui::i18n::{format_relative_watched_compact, tr, UiLang};
use crate::ui::texture_cache::cover_uv_rect;
use crate::ui::theme::{radii, ThemeTokens};
use crate::ui::widgets::{ease_out_cubic, paint_icon};
use egui::epaint::{CornerRadius, Mesh, Shape, Stroke, StrokeKind};
use egui::{Color32, CursorIcon, Image, Label, Rect, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::{fill, regular};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosterAspect {
    Portrait2x3,
    Landscape16x9,
}

impl PosterAspect {
    pub fn art_height(self, width: f32) -> f32 {
        match self {
            PosterAspect::Portrait2x3 => (width * 1.5).ceil(),
            PosterAspect::Landscape16x9 => (width * 9.0 / 16.0).ceil(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PosterCardAction {
    None,
    OpenDetail,
    PlayNow,
    OpenPerson,
}

pub struct PosterCardConfig<'a> {
    pub server_id: &'a str,
    pub item: &'a Value,
    pub aspect: PosterAspect,
    pub width: f32,
    pub server_badge: Option<&'a str>,
    pub quick_play_enabled: bool,
    pub is_person: bool,
    pub last_watched_at_ms: Option<u64>,
    /// When true (Home `slothUI` shelves), omit resting `1px` border and only show subtle monochrome ring on hover/focus.
    pub borderless: bool,
}

impl<'a> PosterCardConfig<'a> {
    pub fn new(server_id: &'a str, item: &'a Value, width: f32, aspect: PosterAspect) -> Self {
        Self {
            server_id,
            item,
            aspect,
            width,
            server_badge: None,
            quick_play_enabled: true,
            is_person: false,
            last_watched_at_ms: None,
            borderless: false,
        }
    }
}

/// Configuration for a borderless `16:9` bottom-gradient episode strip card (Detail View).
pub struct EpisodeStripCardConfig<'a> {
    pub item: &'a Value,
    pub width: f32,
    pub is_focused: bool,
    pub quick_play_enabled: bool,
}

impl<'a> EpisodeStripCardConfig<'a> {
    pub fn new(item: &'a Value, width: f32) -> Self {
        Self {
            item,
            width,
            is_focused: false,
            quick_play_enabled: true,
        }
    }
}

fn paint_card_vertical_gradient(ui: &Ui, rect: Rect, top_color: Color32, bottom_color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_color);
    mesh.colored_vertex(rect.right_top(), top_color);
    mesh.colored_vertex(rect.right_bottom(), bottom_color);
    mesh.colored_vertex(rect.left_bottom(), bottom_color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

/// Deterministic total card height (artwork + 2-line caption + spacing).
pub fn card_height_for(width: f32, aspect: PosterAspect) -> f32 {
    aspect.art_height(width) + 48.0
}

fn item_str<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

pub fn detect_top_tech_badge(item: &Value) -> Option<&'static str> {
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
    let mut has_1080p = false;
    let mut has_dv = false;
    let mut has_hdr = false;

    if let Some(streams) = streams {
        for st in streams {
            let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or("");
            if !st_type.eq_ignore_ascii_case("Video") {
                continue;
            }
            let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
            if width >= 3500 {
                has_4k = true;
            } else if width >= 1800 {
                has_1080p = true;
            }
            let range = st
                .get("VideoRange")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let range_type = st
                .get("VideoRangeType")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if range_type.contains("dovi") || range.contains("dolby") {
                has_dv = true;
            } else if range_type.contains("hdr")
                || range.contains("hdr")
                || range_type.contains("hlg")
                || range_type.contains("pq")
            {
                has_hdr = true;
            }
        }
    }

    if has_4k && has_dv {
        Some("4K DV")
    } else if has_4k && has_hdr {
        Some("4K HDR")
    } else if has_dv {
        Some("4K DV")
    } else if has_hdr {
        Some("4K HDR")
    } else if is_remux {
        Some("REMUX")
    } else if has_4k {
        Some("4K")
    } else if has_1080p {
        Some("1080P")
    } else {
        None
    }
}

fn played_progress_fraction(item: &Value) -> f32 {
    let ud = match item.get("UserData") {
        Some(u) => u,
        None => return 0.0,
    };
    if let Some(pct) = ud.get("PlayedPercentage").and_then(|v| v.as_f64()) {
        return (pct as f32 / 100.0).clamp(0.0, 1.0);
    }
    let pos = ud
        .get("PlaybackPositionTicks")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let runtime = item
        .get("RunTimeTicks")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if runtime > 0.0 && pos > 0.0 {
        (pos / runtime).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

fn remaining_minutes(item: &Value) -> Option<u64> {
    let runtime = item.get("RunTimeTicks").and_then(|v| v.as_f64())?;
    let pos = item
        .get("UserData")
        .and_then(|u| u.get("PlaybackPositionTicks"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if runtime <= 0.0 || pos <= 0.0 || pos >= runtime {
        return None;
    }
    let rem_sec = ((runtime - pos) / 10_000_000.0).max(0.0);
    let mins = (rem_sec / 60.0).round() as u64;
    if mins > 0 {
        Some(mins)
    } else {
        Some(1)
    }
}

fn format_remaining_compact(mins: u64, lang: UiLang) -> String {
    if mins >= 60 {
        let h = mins / 60;
        let m = mins % 60;
        match lang {
            UiLang::Zh => {
                if m == 0 {
                    format!("剩余 {h} 小时")
                } else {
                    format!("剩余 {h} 小时 {m} 分钟")
                }
            }
            UiLang::En => {
                if m == 0 {
                    format!("{h}h left")
                } else {
                    format!("{h}h {m}m left")
                }
            }
        }
    } else {
        match lang {
            UiLang::Zh => format!("剩余 {mins} 分钟"),
            UiLang::En => format!("{mins}m left"),
        }
    }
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

fn build_subtitle(item: &Value, aspect: PosterAspect, lang: UiLang) -> String {
    let item_type = item_str(item, "Type");
    if item_type == "Episode" {
        let series = item_str(item, "SeriesName");
        let s = item
            .get("ParentIndexNumber")
            .and_then(|v| v.as_u64())
            .unwrap_or(1);
        let e = item
            .get("IndexNumber")
            .and_then(|v| v.as_u64())
            .unwrap_or(1);
        if aspect == PosterAspect::Landscape16x9 {
            if let Some(rem) = remaining_minutes(item) {
                return format!("S{s:02}E{e:02} · {}", format_remaining_compact(rem, lang));
            }
        }
        if series.is_empty() {
            format!("S{s:02}E{e:02}")
        } else {
            format!("{series} · S{s:02}E{e:02}")
        }
    } else if item_type == "BoxSet" {
        let yr = item
            .get("ProductionYear")
            .and_then(|v| v.as_u64())
            .map(|y| y.to_string());
        match yr {
            Some(y) => format!("{y} · {}", tr(lang, "合集", "Collection")),
            None => tr(lang, "合集", "Collection").to_string(),
        }
    } else {
        if aspect == PosterAspect::Landscape16x9 {
            if let Some(rem) = remaining_minutes(item) {
                let rem_str = format_remaining_compact(rem, lang);
                if let Some(y) = item.get("ProductionYear").and_then(|v| v.as_u64()) {
                    return format!("{rem_str} · {y}");
                }
                return rem_str;
            }
        }
        let mut parts = Vec::with_capacity(2);
        if let Some(y) = item.get("ProductionYear").and_then(|v| v.as_u64()) {
            parts.push(y.to_string());
        }
        if let Some(g) = item
            .get("Genres")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
        {
            if !g.is_empty() {
                parts.push(g.to_string());
            }
        }
        if parts.is_empty() {
            item_type.to_string()
        } else {
            parts.join(" · ")
        }
    }
}

/// Render a CinePulse rounded-corner (`12px`) Cinema PosterCard or 16:9 Landscape Card.
/// `texture` should be resolved from `TextureCache::request_emby_image` (with size `[w, h]`).
pub fn render_poster_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    cfg: &PosterCardConfig<'_>,
    texture: Option<(egui::TextureId, [u32; 2])>,
) -> PosterCardAction {
    let art_w = cfg.width.max(80.0);
    let art_h = cfg.aspect.art_height(art_w);
    let rounding: u8 = radii::MD as u8; // 12px
    let badge_rounding: u8 = radii::SM as u8; // 6px
    let badge_bg_dark = Color32::from_rgba_unmultiplied(10, 10, 12, 217); // #0A0A0C/85
    let badge_border_light = Color32::from_rgba_unmultiplied(255, 255, 255, 36);
    let badge_fg_light = Color32::from_rgb(245, 245, 247); // #F5F5F7

    let item_name = {
        let n = item_str(cfg.item, "Name");
        if n.is_empty() {
            tr(lang, "未命名", "Untitled")
        } else {
            n
        }
    };
    let item_type = item_str(cfg.item, "Type");
    let is_boxset = item_type == "BoxSet";
    let can_quick_play = !cfg.is_person
        && cfg.quick_play_enabled
        && matches!(item_type, "Movie" | "Episode" | "Video");

    let mut action = PosterCardAction::None;

    ui.vertical(|ui| {
        ui.set_width(art_w);
        ui.spacing_mut().item_spacing.y = 6.0;

        let (art_rect, art_resp) = ui.allocate_exact_size(vec2(art_w, art_h), Sense::click());
        let art_resp = art_resp.on_hover_cursor(CursorIcon::PointingHand);
        let hovered = art_resp.hovered() || art_resp.has_focus() || ui.rect_contains_pointer(art_rect);
        let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
            art_resp.id.with("poster_hover"),
            hovered,
            0.14,
        ));

        if ui.is_rect_visible(art_rect) {
            let painter = ui.painter();
            let ppp = painter.pixels_per_point().max(1.0);
            let snap_px = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);

            // 1. Artwork with subtle inward UV zoom on hover, or monochrome gradient placeholder
            if let Some((tex_id, tex_size)) = texture {
                let base_uv = cover_uv_rect(tex_size, vec2(art_w, art_h));
                let uv = if hover_t > 0.001 {
                    let zoom = 1.0 + 0.03 * hover_t;
                    let center = base_uv.center();
                    let half = base_uv.size() * (0.5 / zoom);
                    Rect::from_center_size(center, half * 2.0)
                } else {
                    base_uv
                };
                Image::from_texture((tex_id, vec2(art_w, art_h)))
                    .uv(uv)
                    .corner_radius(CornerRadius::same(rounding))
                    .paint_at(ui, art_rect);
            } else {
                painter.rect_filled(
                    art_rect,
                    CornerRadius::same(rounding),
                    tokens.poster_placeholder_bottom,
                );
                paint_card_vertical_gradient(
                    ui,
                    art_rect.shrink(1.0),
                    tokens.poster_placeholder_top,
                    tokens.poster_placeholder_bottom,
                );
                let glyph = if cfg.is_person {
                    regular::USER
                } else if is_boxset {
                    regular::FOLDER
                } else {
                    regular::FILM_STRIP
                };
                paint_icon(
                    ui,
                    art_rect.center() - vec2(0.0, 6.0),
                    glyph,
                    26.0,
                    tokens.muted.gamma_multiply(0.55),
                );
            }

            // 2. Smooth bottom gradient vignette on hover or when progress bar is visible
            let frac = played_progress_fraction(cfg.item);
            let has_progress = frac > 0.01 && frac < 0.98;
            if hover_t > 0.01 || has_progress {
                let vig_h = if has_progress {
                    egui::lerp(28.0..=54.0, hover_t)
                } else {
                    54.0
                };
                let vig_alpha = if has_progress {
                    egui::lerp(115.0..=165.0, hover_t).round() as u8
                } else {
                    (165.0 * hover_t).round() as u8
                };
                let vig_rect = Rect::from_min_max(
                    pos2(art_rect.min.x + 1.0, (art_rect.max.y - vig_h).max(art_rect.min.y)),
                    pos2(art_rect.max.x - 1.0, art_rect.max.y - 1.0),
                );
                paint_card_vertical_gradient(
                    ui,
                    vig_rect,
                    Color32::TRANSPARENT,
                    Color32::from_rgba_unmultiplied(10, 10, 12, vig_alpha),
                );
            }

            // 3. Top-left badge (server_badge / BoxSet / Quality: 4K DV, 4K HDR, 4K, REMUX, 1080P)
            let left_badge = cfg
                .server_badge
                .map(|s| (s, badge_bg_dark, badge_border_light, badge_fg_light))
                .or_else(|| {
                    if is_boxset {
                        Some((
                            tr(lang, "合集", "Collection"),
                            badge_bg_dark,
                            badge_border_light,
                            badge_fg_light,
                        ))
                    } else {
                        detect_top_tech_badge(cfg.item).map(|t| {
                            (
                                t,
                                badge_bg_dark,
                                badge_border_light,
                                badge_fg_light,
                            )
                        })
                    }
                });
            if let Some((badge_text, bg, border_col, fg)) = left_badge {
                let badge_font = crate::ui::fonts::medium_font(10.5);
                let galley = painter.layout_no_wrap(badge_text.to_string(), badge_font, fg);
                let badge_w = (galley.size().x + 12.0).ceil().min(art_w * 0.68);
                let badge_min = snap_px(art_rect.min + vec2(8.0, 8.0));
                let badge_rect = Rect::from_min_size(badge_min, vec2(badge_w, 20.0));
                painter.rect(
                    badge_rect,
                    CornerRadius::same(badge_rounding),
                    bg,
                    Stroke::new(1.0, border_col),
                    StrokeKind::Inside,
                );
                let text_pos = if galley.mesh_bounds.is_positive() {
                    let center = pos2(badge_rect.center().x, badge_rect.center().y);
                    snap_px(center - galley.mesh_bounds.center().to_vec2())
                } else {
                    snap_px(pos2(
                        badge_rect.min.x + 6.0,
                        badge_rect.center().y - galley.size().y * 0.5,
                    ))
                };
                painter.galley(text_pos, galley, fg);
            }

            // 4. Top-right badges (Watched check / Unplayed count pill / Rating ★ 9.4)
            let mut right_cursor_x = art_rect.max.x - 8.0;
            let user_data = cfg.item.get("UserData");
            let played = user_data
                .and_then(|u| u.get("Played"))
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let unplayed_count = user_data
                .and_then(|u| u.get("UnplayedItemCount"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);

            if played {
                let center = pos2(right_cursor_x - 10.0, art_rect.min.y + 18.0);
                painter.circle(
                    center,
                    10.0,
                    tokens.success,
                    Stroke::new(1.0, badge_border_light),
                );
                paint_icon(ui, center, regular::CHECK, 11.5, tokens.on_primary);
                right_cursor_x -= 24.0;
            } else if unplayed_count > 0 {
                let label = unplayed_count.to_string();
                let galley = painter.layout_no_wrap(
                    label,
                    crate::ui::fonts::medium_font(10.5),
                    tokens.on_primary,
                );
                let w = (galley.size().x + 12.0).ceil().max(20.0);
                let r_min = snap_px(pos2(right_cursor_x - w, art_rect.min.y + 8.0));
                let r = Rect::from_min_size(r_min, vec2(w, 20.0));
                painter.rect(
                    r,
                    CornerRadius::same(badge_rounding),
                    tokens.primary,
                    Stroke::new(1.0, badge_border_light),
                    StrokeKind::Inside,
                );
                let text_pos = if galley.mesh_bounds.is_positive() {
                    snap_px(r.center() - galley.mesh_bounds.center().to_vec2())
                } else {
                    snap_px(pos2(
                        r.center().x - galley.size().x * 0.5,
                        r.center().y - galley.size().y * 0.5,
                    ))
                };
                painter.galley(text_pos, galley, tokens.on_primary);
                right_cursor_x -= w + 4.0;
            }

            if let Some(rating) = cfg.item.get("CommunityRating").and_then(|v| v.as_f64()) {
                if rating > 0.0 {
                    let star_col = badge_fg_light;
                    let text = format!("{rating:.1}");
                    let galley = painter.layout_no_wrap(
                        text,
                        crate::ui::fonts::medium_font(10.5),
                        star_col,
                    );
                    let star_galley = painter.layout_no_wrap(
                        fill::STAR.to_string(),
                        crate::ui::fonts::icon_fill_font(10.5),
                        star_col,
                    );
                    let w = (galley.size().x + 24.0).ceil();
                    let r_min = snap_px(pos2(right_cursor_x - w, art_rect.min.y + 8.0));
                    let r = Rect::from_min_size(r_min, vec2(w, 20.0));
                    painter.rect(
                        r,
                        CornerRadius::same(badge_rounding),
                        badge_bg_dark,
                        Stroke::new(1.0, badge_border_light),
                        StrokeKind::Inside,
                    );
                    let star_center = pos2(r.min.x + 10.5, r.center().y);
                    let star_pos = if star_galley.mesh_bounds.is_positive() {
                        snap_px(star_center - star_galley.mesh_bounds.center().to_vec2())
                    } else {
                        snap_px(star_center - star_galley.size() * 0.5)
                    };
                    painter.galley(star_pos, star_galley, star_col);

                    let text_center = pos2(r.min.x + 17.5 + galley.size().x * 0.5, r.center().y);
                    let text_pos = if galley.mesh_bounds.is_positive() {
                        snap_px(text_center - galley.mesh_bounds.center().to_vec2())
                    } else {
                        snap_px(pos2(
                            r.min.x + 17.5,
                            r.center().y - galley.size().y * 0.5,
                        ))
                    };
                    painter.galley(text_pos, galley, star_col);
                }
            }

            // 5. Bottom 4px progress track
            if has_progress {
                let inset_x = if cfg.aspect == PosterAspect::Landscape16x9 {
                    6.0
                } else {
                    8.0
                };
                let bar_bg = Rect::from_min_max(
                    pos2(art_rect.min.x + inset_x, art_rect.max.y - 6.0),
                    pos2(art_rect.max.x - inset_x, art_rect.max.y - 2.0),
                );
                painter.rect_filled(bar_bg, CornerRadius::same(2), tokens.surface_highest);
                let bar_fg = Rect::from_min_max(
                    bar_bg.min,
                    pos2(bar_bg.min.x + bar_bg.width() * frac, bar_bg.max.y),
                );
                painter.rect_filled(bar_fg, CornerRadius::same(2), tokens.primary);
            }

            // 6. Card border: borderless omits resting 1px stroke; bordered uses 1.0px tokens.border -> 1.5px tokens.primary
            if cfg.borderless {
                if hover_t > 0.001 {
                    let border_w = egui::lerp(0.6..=1.5, hover_t);
                    let border_col = tokens.primary.gamma_multiply(hover_t);
                    painter.rect_stroke(
                        art_rect,
                        CornerRadius::same(rounding),
                        Stroke::new(border_w, border_col),
                        StrokeKind::Inside,
                    );
                }
            } else {
                let border_w = egui::lerp(1.0..=1.5, hover_t);
                let border_col = tokens.border.lerp_to_gamma(tokens.primary, hover_t);
                painter.rect_stroke(
                    art_rect,
                    CornerRadius::same(rounding),
                    Stroke::new(border_w, border_col),
                    StrokeKind::Inside,
                );
            }

            // 7. Hover quick-play circle with smooth scale & fade
            if can_quick_play && (hovered || hover_t > 0.01) {
                let btn_center = pos2(art_rect.max.x - 22.0, art_rect.max.y - 24.0);
                let btn_rect = Rect::from_center_size(btn_center, vec2(30.0, 30.0));
                let play_resp = ui
                    .interact(
                        btn_rect,
                        ui.scope_id().with(("quick_play", item_str(cfg.item, "Id"))),
                        Sense::click(),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tr(lang, "立即内置 MPV 播放", "Quick Play in MPV"));
                let btn_bg = if play_resp.hovered() {
                    tokens.primary_hover
                } else {
                    tokens.primary
                }
                .gamma_multiply(hover_t.max(0.02));
                let radius = 12.0 + 3.0 * hover_t;
                painter.circle_filled(btn_center, radius, btn_bg);
                paint_icon(
                    ui,
                    btn_center + vec2(1.0, 0.0),
                    regular::PLAY,
                    13.5 * (0.85 + 0.15 * hover_t),
                    tokens.on_primary.gamma_multiply(hover_t.max(0.02)),
                );
                if play_resp.clicked() {
                    action = PosterCardAction::PlayNow;
                }
            }
        }

        if action == PosterCardAction::None && art_resp.clicked() {
            action = if cfg.is_person {
                PosterCardAction::OpenPerson
            } else {
                PosterCardAction::OpenDetail
            };
        }

        // 8. Strict 2-line caption economy below artwork
        ui.vertical(|ui| {
            ui.set_width(art_w);
            ui.spacing_mut().item_spacing.y = 2.0;

            ui.add(
                Label::new(
                    RichText::new(item_name)
                        .font(crate::ui::fonts::medium_font(13.0))
                        .color(tokens.text),
                )
                .truncate()
                .selectable(false),
            );

            let subtitle = if cfg.is_person {
                let role = item_str(cfg.item, "Role");
                let ptype = item_str(cfg.item, "Type");
                if !role.is_empty() {
                    role.to_string()
                } else if !ptype.is_empty() {
                    ptype.to_string()
                } else {
                    tr(lang, "演职员", "Cast & Crew").to_string()
                }
            } else {
                build_subtitle(cfg.item, cfg.aspect, lang)
            };

            let watched_ms = cfg
                .last_watched_at_ms
                .filter(|&v| v > 0)
                .unwrap_or_else(|| parse_last_played_ms(cfg.item));

            ui.horizontal(|ui| {
                ui.set_width(art_w);
                ui.add(
                    Label::new(RichText::new(subtitle).size(12.0).color(tokens.muted))
                        .truncate()
                        .selectable(false),
                );
                if watched_ms > 0 {
                    let rel = format_relative_watched_compact(watched_ms, lang);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(rel).size(10.5).color(tokens.tertiary));
                    });
                }
            });
        });
    });

    action
}

/// Render a borderless `16:9` bottom-gradient episode card (`12px` radius) with title overlaid inside
/// the bottom gradient so Hero + Underline Season Tabs + Episode Strip fit cleanly on a single screen.
pub fn render_borderless_episode_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    cfg: &EpisodeStripCardConfig<'_>,
    texture: Option<(egui::TextureId, [u32; 2])>,
) -> PosterCardAction {
    let art_w = cfg.width.max(120.0);
    let art_h = PosterAspect::Landscape16x9.art_height(art_w);
    let rounding: u8 = radii::MD as u8; // 12px
    let badge_rounding: u8 = radii::SM as u8;
    let badge_bg_dark = Color32::from_rgba_unmultiplied(10, 10, 12, 208);
    let badge_border_light = Color32::from_rgba_unmultiplied(255, 255, 255, 40);
    let fg_light = Color32::from_rgb(245, 245, 247);

    let ep_num = cfg
        .item
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .unwrap_or(1);
    let season_num = cfg
        .item
        .get("ParentIndexNumber")
        .and_then(|v| v.as_u64())
        .unwrap_or(1);
    let raw_name = item_str(cfg.item, "Name");
    let display_title = if raw_name.is_empty() {
        format!("E{ep_num}")
    } else {
        format!("E{ep_num}: {raw_name}")
    };

    let mut action = PosterCardAction::None;
    let (art_rect, art_resp) = ui.allocate_exact_size(vec2(art_w, art_h), Sense::click());
    let art_resp = art_resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = art_resp.hovered() || art_resp.has_focus() || ui.rect_contains_pointer(art_rect);
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        art_resp.id.with("ep_strip_hover"),
        hovered,
        0.14,
    ));

    if ui.is_rect_visible(art_rect) {
        let painter = ui.painter();
        let ppp = painter.pixels_per_point().max(1.0);
        let snap_px = |p: egui::Pos2| pos2((p.x * ppp).round() / ppp, (p.y * ppp).round() / ppp);

        if let Some((tex_id, tex_size)) = texture {
            let base_uv = cover_uv_rect(tex_size, vec2(art_w, art_h));
            let uv = if hover_t > 0.001 {
                let zoom = 1.0 + 0.03 * hover_t;
                let center = base_uv.center();
                let half = base_uv.size() * (0.5 / zoom);
                Rect::from_center_size(center, half * 2.0)
            } else {
                base_uv
            };
            Image::from_texture((tex_id, vec2(art_w, art_h)))
                .uv(uv)
                .corner_radius(CornerRadius::same(rounding))
                .paint_at(ui, art_rect);
        } else {
            painter.rect_filled(
                art_rect,
                CornerRadius::same(rounding),
                tokens.poster_placeholder_bottom,
            );
            paint_card_vertical_gradient(
                ui,
                art_rect.shrink(1.0),
                tokens.poster_placeholder_top,
                tokens.poster_placeholder_bottom,
            );
            paint_icon(
                ui,
                art_rect.center() - vec2(0.0, 6.0),
                regular::FILM_STRIP,
                22.0,
                tokens.muted.gamma_multiply(0.55),
            );
        }

        // Bottom 48% smooth dark gradient for crisp white title overlay regardless of Dark/Light theme
        let grad_h = (art_h * 0.48).max(46.0).min(art_h);
        let grad_rect = Rect::from_min_max(
            pos2(art_rect.min.x, art_rect.max.y - grad_h),
            art_rect.max,
        );
        paint_card_vertical_gradient(
            ui,
            grad_rect,
            Color32::TRANSPARENT,
            Color32::from_rgba_unmultiplied(10, 10, 12, 218),
        );

        // Top-left episode code micro-badge (e.g., S1E1)
        let code = format!("S{season_num}E{ep_num}");
        let code_galley =
            painter.layout_no_wrap(code, crate::ui::fonts::medium_font(10.0), fg_light);
        let code_w = (code_galley.size().x + 10.0).ceil();
        let code_rect = Rect::from_min_size(
            snap_px(art_rect.min + vec2(8.0, 8.0)),
            vec2(code_w, 18.0),
        );
        painter.rect(
            code_rect,
            CornerRadius::same(badge_rounding),
            badge_bg_dark,
            Stroke::new(1.0, badge_border_light),
            StrokeKind::Inside,
        );
        let code_pos = if code_galley.mesh_bounds.is_positive() {
            snap_px(code_rect.center() - code_galley.mesh_bounds.center().to_vec2())
        } else {
            snap_px(code_rect.center() - code_galley.size() * 0.5)
        };
        painter.galley(code_pos, code_galley, fg_light);

        // Top-right watched checkmark
        let played = cfg
            .item
            .get("UserData")
            .and_then(|u| u.get("Played"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if played {
            let c = pos2(art_rect.max.x - 16.0, art_rect.min.y + 17.0);
            painter.circle(
                c,
                9.0,
                tokens.success,
                Stroke::new(1.0, badge_border_light),
            );
            paint_icon(ui, c, regular::CHECK, 10.5, tokens.on_primary);
        }

        // Overlaid title inside bottom gradient (above optional 3px progress bar)
        let frac = played_progress_fraction(cfg.item);
        let has_progress = frac > 0.01 && frac < 0.98;
        let title_bottom_pad = if has_progress { 11.0 } else { 8.0 };
        let max_title_w = (art_w - 20.0).max(40.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            display_title,
            crate::ui::fonts::medium_font(12.5),
            fg_light,
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_title_w);
        let title_galley = painter.layout_job(job);
        let title_pos = snap_px(pos2(
            art_rect.min.x + 10.0,
            art_rect.max.y - title_bottom_pad - title_galley.size().y,
        ));
        painter.galley(title_pos, title_galley, fg_light);

        if has_progress {
            let bar_bg = Rect::from_min_max(
                pos2(art_rect.min.x + 8.0, art_rect.max.y - 5.0),
                pos2(art_rect.max.x - 8.0, art_rect.max.y - 2.0),
            );
            painter.rect_filled(
                bar_bg,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(255, 255, 255, 64),
            );
            let bar_fg = Rect::from_min_max(
                bar_bg.min,
                pos2(bar_bg.min.x + bar_bg.width() * frac, bar_bg.max.y),
            );
            painter.rect_filled(bar_fg, CornerRadius::same(2), fg_light);
        }

        // Borderless at rest; crisp 1.5px monochrome ring when focused or hovered
        if cfg.is_focused {
            painter.rect_stroke(
                art_rect,
                CornerRadius::same(rounding),
                Stroke::new(1.5, tokens.primary),
                StrokeKind::Inside,
            );
        } else if hover_t > 0.001 {
            let bw = egui::lerp(0.6..=1.5, hover_t);
            painter.rect_stroke(
                art_rect,
                CornerRadius::same(rounding),
                Stroke::new(bw, tokens.primary.gamma_multiply(hover_t)),
                StrokeKind::Inside,
            );
        }

        // Hover quick-play frosted circle
        if cfg.quick_play_enabled && (hovered || hover_t > 0.01) {
            let btn_center = art_rect.center() - vec2(0.0, 4.0);
            let btn_rect = Rect::from_center_size(btn_center, vec2(34.0, 34.0));
            let play_resp = ui
                .interact(
                    btn_rect,
                    ui.scope_id().with(("ep_quick_play", item_str(cfg.item, "Id"))),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tr(lang, "立即内置 MPV 播放", "Quick Play in MPV"));
            let radius = 14.0 + 3.0 * hover_t;
            let fill = if play_resp.hovered() {
                Color32::from_rgba_unmultiplied(255, 255, 255, (72.0 * hover_t).round() as u8)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, (44.0 * hover_t).round() as u8)
            };
            painter.circle(
                btn_center,
                radius,
                fill,
                Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, (110.0 * hover_t).round() as u8),
                ),
            );
            paint_icon(
                ui,
                btn_center + vec2(1.0, 0.0),
                regular::PLAY,
                14.0 * (0.85 + 0.15 * hover_t),
                fg_light.gamma_multiply(hover_t.max(0.02)),
            );
            if play_resp.clicked() {
                action = PosterCardAction::PlayNow;
            }
        }
    }

    if action == PosterCardAction::None && art_resp.clicked() {
        action = PosterCardAction::OpenDetail;
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{ThemeMode, ThemeTokens};
    use serde_json::json;

    #[test]
    fn tech_badge_detection_matches_cinepulse_tags() {
        let dv = json!({
            "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
        });
        assert_eq!(detect_top_tech_badge(&dv), Some("4K DV"));

        let hdr = json!({
            "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "HDR10" }]
        });
        assert_eq!(detect_top_tech_badge(&hdr), Some("4K HDR"));

        let remux = json!({
            "MediaSources": [{ "Name": "Interstellar.2014.BluRay.REMUX.mkv" }],
            "MediaStreams": [{ "Type": "Video", "Width": 3840 }]
        });
        assert_eq!(detect_top_tech_badge(&remux), Some("REMUX"));

        let hd = json!({
            "MediaStreams": [{ "Type": "Video", "Width": 1920 }]
        });
        assert_eq!(detect_top_tech_badge(&hd), Some("1080P"));
    }

    #[test]
    fn poster_and_landscape_cards_render_cinepulse_rings_progress_and_badges() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        let movie = json!({
            "Id": "m-1",
            "Name": "沙丘 2",
            "Type": "Movie",
            "ProductionYear": 2024,
            "Genres": ["科幻"],
            "CommunityRating": 9.4,
            "RunTimeTicks": 100_000_000_000_u64,
            "UserData": {
                "PlaybackPositionTicks": 75_000_000_000_u64,
                "PlayedPercentage": 75.0
            },
            "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
        });

        let mut cfg_portrait = PosterCardConfig::new("srv-1", &movie, 160.0, PosterAspect::Portrait2x3);
        cfg_portrait.server_badge = None;
        let mut out_idle = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let act = render_poster_card(ui, &tokens, UiLang::Zh, &cfg_portrait, None);
                assert_eq!(act, PosterCardAction::None);
            },
        );
        out_idle.textures_delta.clear();
        let has_12px_rest_border = out_idle.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(has_12px_rest_border, "rest card must have 12px radius and 1px border");

        // Hover over landscape card and advance frames (>= 0.20s) so 0.14s animation settles
        let cfg_land = PosterCardConfig::new("srv-1", &movie, 260.0, PosterAspect::Landscape16x9);
        let mut out_hover = egui::FullOutput::default();
        for (idx, t) in [0.05, 0.15, 0.26, 0.35].into_iter().enumerate() {
            let events = if idx == 0 {
                vec![egui::Event::PointerMoved(pos2(100.0, 70.0))]
            } else {
                vec![]
            };
            out_hover = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_poster_card(ui, &tokens, UiLang::Zh, &cfg_land, None);
                },
            );
            out_hover.textures_delta.clear();
        }
        let has_settled_hover_ring = out_hover.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.5, tokens.primary)
            )
        });
        assert!(has_settled_hover_ring, "settled hovered card must show 1.5px tokens.primary ring");

        let has_4px_progress_track = out_hover.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if (r.rect.height() - 4.0).abs() < 0.2
                    && r.fill == tokens.surface_highest
            )
        });
        assert!(has_4px_progress_track, "16:9 card must render 4px progress track");

        // Settled hover must not request continuous idle repaints
        let repaint_delay = out_hover
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or_default();
        assert!(
            repaint_delay >= std::time::Duration::from_secs(1),
            "settled card hover must not trigger continuous idle repaints (delay={repaint_delay:?})"
        );
    }

    #[test]
    fn light_mode_community_rating_uses_bright_ink_and_badge_rings() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Light);
        let expected_fg = Color32::from_rgb(245, 245, 247); // #F5F5F7
        let expected_dark_bg = Color32::from_rgba_unmultiplied(10, 10, 12, 217);
        let expected_ring = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
        assert_ne!(
            tokens.primary, expected_fg,
            "Light mode primary ink should be dark (#1D1D1F), distinct from #F5F5F7"
        );

        let movie_played = json!({
            "Id": "m-light-1",
            "Name": "Light Contrast Check",
            "Type": "Movie",
            "ProductionYear": 2024,
            "CommunityRating": 8.9,
            "UserData": { "Played": true },
            "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
        });
        let cfg_played = PosterCardConfig::new("srv-1", &movie_played, 160.0, PosterAspect::Portrait2x3);
        let mut out_played = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_poster_card(ui, &tokens, UiLang::Zh, &cfg_played, None);
            },
        );
        out_played.textures_delta.clear();

        let rating_badge_rect = out_played.shapes.iter().find_map(|cs| match &cs.shape {
            Shape::Rect(r) if r.fill == expected_dark_bg && r.stroke == expected_ring => {
                // Distinguish top-right rating badge from top-left tech badge (left badge x < 40)
                (r.rect.min.x > 40.0).then_some(r.rect)
            }
            _ => None,
        });
        let rating_rect = rating_badge_rect.expect(
            "CommunityRating badge in Light mode must render with #0A0A0C/85 fill and light hairline border",
        );

        let rating_texts: Vec<&egui::epaint::TextShape> = out_played
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Text(ts) if rating_rect.contains(ts.pos) => Some(ts),
                _ => None,
            })
            .collect();
        assert_eq!(
            rating_texts.len(),
            2,
            "CommunityRating badge must contain star icon and rating label"
        );
        for ts in rating_texts {
            let effective_col = ts.override_text_color.or_else(|| {
                ts.galley
                    .job
                    .sections
                    .first()
                    .map(|sec| sec.format.color)
            });
            assert_eq!(
                effective_col,
                Some(expected_fg),
                "CommunityRating star/text in Light mode must use #F5F5F7 instead of tokens.primary (#1D1D1F)"
            );
        }

        let has_played_ring = out_played.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Circle(c) if c.fill == tokens.success && c.stroke == expected_ring
            )
        });
        assert!(has_played_ring, "played badge must have 1px light ring");

        // Also check unplayed_count badge gets the 1px light ring
        let series_unplayed = json!({
            "Id": "s-light-1",
            "Name": "Unplayed Series",
            "Type": "Series",
            "CommunityRating": 9.5,
            "UserData": { "UnplayedItemCount": 12 }
        });
        let cfg_unplayed =
            PosterCardConfig::new("srv-1", &series_unplayed, 160.0, PosterAspect::Portrait2x3);
        let mut out_unplayed = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_poster_card(ui, &tokens, UiLang::Zh, &cfg_unplayed, None);
            },
        );
        out_unplayed.textures_delta.clear();

        let has_unplayed_ring = out_unplayed.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.fill == tokens.primary && r.stroke == expected_ring
            )
        });
        assert!(has_unplayed_ring, "unplayed_count badge must have 1px light ring");
    }

    #[test]
    fn poster_card_meshes_preserve_premultiplied_color32_invariants() {
        fn assert_shape_meshes_premultiplied(shape: &Shape, mesh_count: &mut usize) {
            match shape {
                Shape::Mesh(m) => {
                    *mesh_count += 1;
                    for v in &m.vertices {
                        let c = v.color;
                        assert!(
                            c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                            "poster card raw Mesh vertex color {:?} violates premultiplied invariant",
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

        let ctx = egui::Context::default();
        let movie = json!({
            "Id": "m-4kdv-prog",
            "Name": "沙丘 2",
            "Type": "Movie",
            "ProductionYear": 2024,
            "Genres": ["科幻"],
            "CommunityRating": 9.4,
            "RunTimeTicks": 100_000_000_000_u64,
            "UserData": {
                "PlaybackPositionTicks": 60_000_000_000_u64,
                "PlayedPercentage": 60.0
            },
            "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
        });
        assert_eq!(detect_top_tech_badge(&movie), Some("4K DV"));

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            for (aspect, width) in [
                (PosterAspect::Portrait2x3, 160.0),
                (PosterAspect::Landscape16x9, 260.0),
            ] {
                let cfg = PosterCardConfig::new("srv-1", &movie, width, aspect);
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                        events: vec![egui::Event::PointerMoved(pos2(60.0, 60.0))],
                        time: Some(0.25),
                        ..Default::default()
                    },
                    |ui| {
                        let _ = render_poster_card(ui, &tokens, UiLang::Zh, &cfg, None);
                    },
                );
                out.textures_delta.clear();

                let mut raw_mesh_count = 0usize;
                for cs in &out.shapes {
                    assert_shape_meshes_premultiplied(&cs.shape, &mut raw_mesh_count);
                }
                assert!(
                    raw_mesh_count >= 2,
                    "{mode:?} {aspect:?} poster card must emit placeholder & vignette gradient meshes (got {raw_mesh_count})"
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
                                "{mode:?} {aspect:?} tessellated vertex color {:?} violates premultiplied invariant",
                                c
                            );
                        }
                    }
                }
                assert!(tess_mesh_count > 0, "{mode:?} {aspect:?} must produce tessellated meshes");
            }
        }
    }

    #[test]
    fn borderless_poster_and_episode_strip_cards_omit_rest_border() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let movie = json!({
            "Id": "m-borderless-1",
            "Name": "Borderless Film",
            "Type": "Movie",
            "ProductionYear": 2025,
            "CommunityRating": 8.8
        });

        let mut cfg = PosterCardConfig::new("srv-1", &movie, 160.0, PosterAspect::Portrait2x3);
        assert!(!cfg.borderless, "PosterCardConfig::new must default borderless=false");
        cfg.borderless = true;

        let mut out_idle = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let act = render_poster_card(ui, &tokens, UiLang::En, &cfg, None);
                assert_eq!(act, PosterCardAction::None);
            },
        );
        out_idle.textures_delta.clear();
        let has_rest_border = out_idle.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(!has_rest_border, "borderless=true must emit Stroke::NONE at rest");

        // Hovered borderless card still renders 1.5px tokens.primary ring after animation settles
        let mut out_hover = egui::FullOutput::default();
        for (idx, t) in [0.05, 0.15, 0.30].into_iter().enumerate() {
            let events = if idx == 0 {
                vec![egui::Event::PointerMoved(pos2(80.0, 80.0))]
            } else {
                vec![]
            };
            out_hover = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                    time: Some(t),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let _ = render_poster_card(ui, &tokens, UiLang::En, &cfg, None);
                },
            );
            out_hover.textures_delta.clear();
        }
        let has_hover_ring = out_hover.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.5, tokens.primary)
            )
        });
        assert!(has_hover_ring, "borderless hovered card must still render 1.5px tokens.primary ring");

        // Borderless 16:9 episode strip card: exact 16:9 height, no +48px caption, focused ring
        let episode = json!({
            "Id": "ep-1",
            "Name": "Angel Attack",
            "Type": "Episode",
            "ParentIndexNumber": 1,
            "IndexNumber": 1,
            "RunTimeTicks": 14_400_000_000_u64,
            "UserData": { "PlaybackPositionTicks": 7_200_000_000_u64 }
        });
        let mut ep_cfg = EpisodeStripCardConfig::new(&episode, 224.0);
        ep_cfg.is_focused = true;
        let mut alloc_rect = Rect::NOTHING;
        let mut out_ep = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(0.35),
                ..Default::default()
            },
            |ui| {
                alloc_rect = ui
                    .scope(|ui| {
                        let _ = render_borderless_episode_card(ui, &tokens, UiLang::En, &ep_cfg, None);
                    })
                    .response
                    .rect;
            },
        );
        out_ep.textures_delta.clear();
        assert!((alloc_rect.width() - 224.0).abs() <= 0.5);
        assert!((alloc_rect.height() - 126.0).abs() <= 0.5);
        let has_focused_ep_ring = out_ep.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r) if r.corner_radius == CornerRadius::same(12)
                    && r.stroke == Stroke::new(1.5, tokens.primary)
            )
        });
        assert!(has_focused_ep_ring, "focused episode strip card must render 1.5px tokens.primary ring");
    }
}
