use crate::core::danmaku::{DanmakuAnimeMatch, DanmakuItem};
use crate::core::store::PlayerSettings;
use crate::ui::i18n::{tr, UiLang};
use crate::ui::theme::{radii, typography, ThemeTokens};
use crate::ui::widgets::{
    cinepulse_switch, ease_out_cubic, frosted_glass_frame, hairline_separator, icon_circle_button,
    pill_button, primary_cta_button,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Galley, Id, Key, Layout, Margin,
    Order, Rect, RichText, ScrollArea, Slider, Spinner, Ui, pos2, vec2,
};
use egui_phosphor::regular;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

const MAX_ACTIVE_DANMAKU: usize = 96;
const FIXED_DANMAKU_DURATION_SEC: f64 = 3.6;
const DANMAKU_ACTIVE_WINDOW_SEC: f64 = 13.0;
const DANMAKU_GALLEY_CACHE_CAP: usize = 256;

#[derive(Clone)]
struct CachedDanmakuGalley {
    text: String,
    fg: Arc<Galley>,
    outline: Arc<Galley>,
    last_used_seq: u64,
}

#[derive(Clone, Default)]
struct DanmakuGalleyCache {
    font_size_bits: u32,
    outline_alpha: u8,
    ppp_bits: u32,
    seq: u64,
    entries: HashMap<(u64, u32, usize), CachedDanmakuGalley>,
}

impl DanmakuGalleyCache {
    fn sync_params(&mut self, font_size: f32, outline_alpha: u8, ppp: f32) {
        let fs_bits = font_size.to_bits();
        let ppp_bits = ppp.to_bits();
        if self.font_size_bits != fs_bits
            || self.outline_alpha != outline_alpha
            || self.ppp_bits != ppp_bits
        {
            self.entries.clear();
            self.font_size_bits = fs_bits;
            self.outline_alpha = outline_alpha;
            self.ppp_bits = ppp_bits;
        }
    }

    fn get_or_layout(
        &mut self,
        painter: &egui::Painter,
        text: &str,
        font_id: &FontId,
        color: Color32,
        outline_color: Color32,
    ) -> (Arc<Galley>, Arc<Galley>) {
        self.seq = self.seq.saturating_add(1);
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        let color_u32 = u32::from_le_bytes(color.to_array());
        let key = (h.finish(), color_u32, text.len());

        if let Some(entry) = self.entries.get_mut(&key) {
            if entry.text == text {
                entry.last_used_seq = self.seq;
                return (Arc::clone(&entry.fg), Arc::clone(&entry.outline));
            }
        }

        if self.entries.len() >= DANMAKU_GALLEY_CACHE_CAP {
            let cutoff = self.seq.saturating_sub((DANMAKU_GALLEY_CACHE_CAP / 2) as u64);
            self.entries.retain(|_, v| v.last_used_seq >= cutoff);
            if self.entries.len() >= DANMAKU_GALLEY_CACHE_CAP {
                self.entries.clear();
            }
        }

        let fg = painter.layout_no_wrap(text.to_string(), font_id.clone(), color);
        let outline = painter.layout_no_wrap(text.to_string(), font_id.clone(), outline_color);
        self.entries.insert(
            key,
            CachedDanmakuGalley {
                text: text.to_string(),
                fg: Arc::clone(&fg),
                outline: Arc::clone(&outline),
                last_used_seq: self.seq,
            },
        );
        (fg, outline)
    }
}

/// Computes when the UI next needs a repaint for smooth danmaku motion without busy-spinning
/// at 120Hz during quiet scenes with zero active danmaku on screen.
pub fn next_danmaku_repaint_delay(
    current_time_sec: f64,
    settings: &PlayerSettings,
    state: &DanmakuLayerState,
) -> Option<Duration> {
    if !settings.danmaku_enabled || state.items.is_empty() {
        return None;
    }
    let effective_time = (current_time_sec + settings.danmaku_offset_sec).max(0.0);
    let window_start = (effective_time - DANMAKU_ACTIVE_WINDOW_SEC).max(0.0);
    let start_idx = state.items.partition_point(|it| it.time < window_start);

    for item in &state.items[start_idx..] {
        if item.time > effective_time {
            if is_mode_allowed(item.mode, settings, state) {
                let wait_sec = (item.time - effective_time).clamp(0.016, 0.50);
                return Some(Duration::from_secs_f64(wait_sec));
            }
            continue;
        }
        if !is_mode_allowed(item.mode, settings, state) {
            continue;
        }
        let age = effective_time - item.time;
        let max_age = if item.mode == 5 || item.mode == 4 {
            FIXED_DANMAKU_DURATION_SEC
        } else {
            DANMAKU_ACTIVE_WINDOW_SEC
        };
        if (0.0..=max_age).contains(&age) {
            return Some(Duration::ZERO);
        }
    }
    None
}

#[derive(Debug, Clone, Default)]
pub struct DanmakuLayerState {
    pub items: Vec<DanmakuItem>,
    pub blocked_scroll: bool,
    pub blocked_top: bool,
    pub blocked_bottom: bool,
    pub keyword_filters: Vec<String>,
    pub new_keyword: String,
    pub search_query: String,
    pub anime_matches: Vec<DanmakuAnimeMatch>,
    pub selected_anime_title: String,
    pub drawer_open: bool,
    pub searching: bool,
}

#[derive(Debug, Clone)]
pub enum DanmakuAction {
    None,
    CloseDrawer,
    SearchAnime(String),
    LoadEpisode(i64),
    ImportXml,
    ToggleEnabled(bool),
    UpdateSettings(PlayerSettings),
}

fn parse_hex_color(hex: &str, alpha: u8) -> Color32 {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            return Color32::from_rgba_unmultiplied(r, g, b, alpha);
        }
    }
    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
}

fn is_mode_allowed(mode: u8, settings: &PlayerSettings, state: &DanmakuLayerState) -> bool {
    match mode {
        5 => settings.danmaku_show_top && !state.blocked_top,
        4 => settings.danmaku_show_bottom && !state.blocked_bottom,
        _ => settings.danmaku_show_scroll && !state.blocked_scroll,
    }
}

fn matches_keyword_filter(text: &str, filters_lower: &[String]) -> bool {
    if filters_lower.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    filters_lower
        .iter()
        .any(|kw| !kw.is_empty() && lower.contains(kw))
}

#[derive(Clone, Copy)]
struct ScrollLaneTail {
    enter_time: f64,
    vx: f32,
    text_w: f32,
}

pub fn render_danmaku_canvas(
    painter: &egui::Painter,
    rect: Rect,
    current_time_sec: f64,
    settings: &PlayerSettings,
    state: &DanmakuLayerState,
) {
    if !settings.danmaku_enabled
        || state.items.is_empty()
        || rect.width() <= 40.0
        || rect.height() <= 40.0
    {
        return;
    }

    let effective_time = (current_time_sec + settings.danmaku_offset_sec).max(0.0);
    let max_window_sec = 13.0_f64;
    let window_start = (effective_time - max_window_sec).max(0.0);

    let start_idx = state.items.partition_point(|it| it.time < window_start);
    if start_idx >= state.items.len() {
        return;
    }

    let font_size = settings.danmaku_font_size.clamp(14, 48) as f32;
    let line_height = (font_size * 1.35).round().max(18.0);
    let usable_h = (rect.height() * settings.danmaku_area.clamp(0.25, 0.95) as f32)
        .max(line_height * 2.0)
        .min(rect.height() - 16.0);
    let num_rows = ((usable_h / line_height).floor() as usize).clamp(2, 36);

    let speed_mult = settings.danmaku_speed.clamp(0.5, 2.0) as f32;
    let opacity = settings.danmaku_opacity.clamp(0.15, 1.0) as f32;
    let alpha = (opacity * 255.0).round() as u8;
    let outline_alpha = (opacity * 0.85 * 255.0).round() as u8;
    let outline_color = Color32::from_rgba_unmultiplied(0, 0, 0, outline_alpha);

    let filters_lower: Vec<String> = state
        .keyword_filters
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut scroll_lanes: Vec<Option<ScrollLaneTail>> = vec![None; num_rows];
    let mut top_lanes: Vec<f64> = vec![-1.0; num_rows];
    let mut bottom_lanes: Vec<f64> = vec![-1.0; num_rows];

    let clipped = painter.with_clip_rect(rect);
    let font_id = FontId::proportional(font_size);
    let ctx = painter.ctx().clone();
    let cache_id = Id::unique("danmaku_galley_cache");
    let mut galley_cache = ctx
        .data_mut(|d| d.remove_temp::<DanmakuGalleyCache>(cache_id))
        .unwrap_or_default();
    galley_cache.sync_params(font_size, outline_alpha, ctx.pixels_per_point());
    let mut drawn = 0usize;

    for item in &state.items[start_idx..] {
        if item.time > effective_time {
            break;
        }
        if !is_mode_allowed(item.mode, settings, state) {
            continue;
        }
        if matches_keyword_filter(&item.text, &filters_lower) {
            continue;
        }

        if item.mode == 5 || item.mode == 4 {
            let age = effective_time - item.time;
            if !(0.0..=FIXED_DANMAKU_DURATION_SEC).contains(&age) {
                continue;
            }
            if drawn >= MAX_ACTIVE_DANMAKU {
                continue;
            }

            let lanes = if item.mode == 5 {
                &mut top_lanes
            } else {
                &mut bottom_lanes
            };

            let mut chosen_row = 0usize;
            let mut found = false;
            for (r, end_t) in lanes.iter().enumerate() {
                if *end_t <= item.time {
                    chosen_row = r;
                    found = true;
                    break;
                }
            }
            if !found {
                // Pick the lane that expires earliest
                if let Some((best_r, _)) = lanes
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
                {
                    chosen_row = best_r;
                }
            }
            lanes[chosen_row] = item.time + FIXED_DANMAKU_DURATION_SEC;

            let color = parse_hex_color(&item.color, alpha);
            let (galley, outline_galley) =
                galley_cache.get_or_layout(&clipped, &item.text, &font_id, color, outline_color);
            let text_w = galley.size().x;
            let x = rect.center().x - text_w * 0.5;
            let y = if item.mode == 5 {
                rect.min.y + 62.0 + chosen_row as f32 * line_height
            } else {
                let row_from_bottom = num_rows.saturating_sub(1).saturating_sub(chosen_row);
                rect.min.y + 62.0 + row_from_bottom as f32 * line_height
            };

            clipped.galley(pos2(x + 1.3, y + 1.3), outline_galley.clone(), outline_color);
            clipped.galley(pos2(x - 0.9, y - 0.9), outline_galley, outline_color);
            clipped.galley(pos2(x, y), galley, color);
            drawn += 1;
        } else {
            // Scroll danmaku: compute analytical duration & velocity
            let approx_w = (item.text.chars().count() as f32 * font_size * 0.85).max(40.0);
            let approx_dur =
                ((rect.width() + approx_w) / (165.0 * speed_mult)).clamp(5.5, 11.5) as f64;
            let age = effective_time - item.time;
            if age < 0.0 || age > approx_dur + 1.2 {
                continue;
            }

            let color = parse_hex_color(&item.color, alpha);
            let (galley, outline_galley) =
                galley_cache.get_or_layout(&clipped, &item.text, &font_id, color, outline_color);
            let text_w = galley.size().x;
            let base_dur =
                ((rect.width() + text_w) / (165.0 * speed_mult)).clamp(5.5, 11.5) as f64;
            if age > base_dur {
                continue;
            }

            let vx = (rect.width() + text_w + 40.0) / base_dur as f32;
            let mut chosen_row = 0usize;
            let mut best_right_edge = f32::INFINITY;
            let mut assigned_free = false;

            for (r, tail_opt) in scroll_lanes.iter().enumerate() {
                match tail_opt {
                    None => {
                        chosen_row = r;
                        assigned_free = true;
                        break;
                    }
                    Some(prev) => {
                        let dt_since_prev = (item.time - prev.enter_time).max(0.0) as f32;
                        let prev_right_at_enter =
                            (rect.max.x + 16.0 - prev.vx * dt_since_prev) + prev.text_w;
                        let right_gap_ok = prev_right_at_enter < rect.max.x - 28.0;

                        let prev_exit_time = prev.enter_time
                            + ((rect.width() + prev.text_w + 40.0) / prev.vx) as f64;
                        let new_left_at_prev_exit = rect.max.x + 16.0
                            - vx * ((prev_exit_time - item.time).max(0.0) as f32);
                        let catchup_ok = new_left_at_prev_exit > rect.min.x + 10.0;

                        if right_gap_ok && catchup_ok {
                            chosen_row = r;
                            assigned_free = true;
                            break;
                        }
                        if prev_right_at_enter < best_right_edge {
                            best_right_edge = prev_right_at_enter;
                            chosen_row = r;
                        }
                    }
                }
            }

            // Avoid severe overlap if all lanes are saturated
            if !assigned_free && drawn >= MAX_ACTIVE_DANMAKU {
                continue;
            }

            scroll_lanes[chosen_row] = Some(ScrollLaneTail {
                enter_time: item.time,
                vx,
                text_w,
            });

            if drawn >= MAX_ACTIVE_DANMAKU {
                continue;
            }

            let x = rect.max.x + 16.0 - vx * age as f32;
            if x + text_w < rect.min.x - 24.0 || x > rect.max.x + 24.0 {
                continue;
            }
            let y = rect.min.y + 62.0 + chosen_row as f32 * line_height;

            clipped.galley(pos2(x + 1.3, y + 1.3), outline_galley.clone(), outline_color);
            clipped.galley(pos2(x - 0.9, y - 0.9), outline_galley, outline_color);
            clipped.galley(pos2(x, y), galley, color);
            drawn += 1;
        }
    }

    ctx.data_mut(|d| d.insert_temp(cache_id, galley_cache));
}

fn apply_cinepulse_control_visuals(ui: &mut Ui, tokens: &ThemeTokens) {
    let v = ui.visuals_mut();
    v.text_edit_bg_color = Some(tokens.surface);
    v.widgets.inactive.bg_fill = tokens.surface_highest;
    v.widgets.inactive.weak_bg_fill = tokens.surface_highest;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.5, tokens.primary);
    v.widgets.hovered.bg_fill = tokens.surface_highest;
    v.widgets.hovered.weak_bg_fill = tokens.surface_highest;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(2.0, tokens.primary);
    v.widgets.active.bg_fill = tokens.primary;
    v.widgets.active.weak_bg_fill = tokens.primary;
    v.widgets.active.bg_stroke = Stroke::new(1.0, tokens.primary);
    v.widgets.active.fg_stroke = Stroke::new(2.0, tokens.text);
    v.selection.bg_fill = tokens.primary;
    v.selection.stroke = Stroke::new(1.0, tokens.primary);
}

fn render_count_badge(ui: &mut Ui, tokens: &ThemeTokens, count: usize) {
    Frame::new()
        .fill(tokens.primary)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{count}"))
                        .font(FontId::new(11.0, FontFamily::Monospace))
                        .strong()
                        .color(tokens.on_primary),
                )
                .extend(),
            );
        });
}

pub fn render_danmaku_drawer(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    state: &mut DanmakuLayerState,
) -> DanmakuAction {
    render_danmaku_drawer_in_rect(ctx, tokens, lang, settings, state, ctx.content_rect())
}

pub fn render_danmaku_drawer_in_rect(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    state: &mut DanmakuLayerState,
    available_rect: Rect,
) -> DanmakuAction {
    let open_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("danmaku_drawer_open_anim"),
        state.drawer_open,
        0.14,
    ));
    if !state.drawer_open && open_t <= 0.01 {
        return DanmakuAction::None;
    }

    let mut action = DanmakuAction::None;
    let screen = ctx.content_rect();
    let bounds = available_rect.intersect(screen);
    let bounds = if bounds.is_positive() { bounds } else { screen };

    let drawer_w = 388.0_f32.min((bounds.width() - 16.0).max(260.0));
    let drawer_h = (bounds.height() - 16.0).max(280.0);
    let drawer_x = (bounds.max.x - drawer_w - 8.0).max(bounds.min.x + 8.0);
    let drawer_pos = pos2(drawer_x, bounds.min.y + 8.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && open_t >= 0.99;

    Area::new(Id::unique("danmaku_drawer_area"))
        .order(Order::Foreground)
        .interactable(state.drawer_open)
        .fixed_pos(drawer_pos)
        .show(ctx, |ui| {
            ui.set_opacity(open_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_width((drawer_w - 32.0).max(220.0));
                        ui.set_height((drawer_h - 32.0).max(240.0));
                        ui.spacing_mut().item_spacing.y = 10.0;
                        apply_cinepulse_control_visuals(ui, tokens);

                        // Header
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(regular::CHAT_TEARDROP_TEXT)
                                    .size(16.0)
                                    .color(tokens.primary),
                            );
                            ui.label(typography::title_md(
                                tr(lang, "弹幕匹配、过滤与时间轴", "Danmaku, Filters & Sync"),
                                tokens.text,
                            ));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_circle_button(
                                    ui,
                                    tokens,
                                    26.0,
                                    regular::X,
                                    false,
                                    Some(tr(lang, "关闭", "Close")),
                                )
                                .clicked()
                                {
                                    state.drawer_open = false;
                                    action = DanmakuAction::CloseDrawer;
                                }
                                if !state.items.is_empty() {
                                    render_count_badge(ui, tokens, state.items.len());
                                }
                            });
                        });

                        if !state.selected_anime_title.is_empty() {
                            ui.horizontal(|ui| {
                                ui.painter().circle_filled(
                                    pos2(ui.cursor().min.x + 4.0, ui.cursor().min.y + 8.0),
                                    3.0,
                                    tokens.secondary,
                                );
                                ui.add_space(10.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&state.selected_anime_title)
                                            .size(12.0)
                                            .color(tokens.secondary),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            });
                        }

                        hairline_separator(ui, tokens);

                        ScrollArea::vertical()
                            .id_salt("danmaku_drawer_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 10.0;

                                // Top Action Row: CinePulse Switch + Import XML
                                Frame::new()
                                    .fill(tokens.surface)
                                    .stroke(Stroke::new(1.0, tokens.border))
                                    .corner_radius(CornerRadius::same(radii::MD as u8))
                                    .inner_margin(Margin::symmetric(12, 9))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(if settings.danmaku_enabled {
                                                    tr(lang, "弹幕已开启", "Danmaku On")
                                                } else {
                                                    tr(lang, "弹幕已关闭", "Danmaku Off")
                                                })
                                                .size(13.0)
                                                .strong()
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if cinepulse_switch(
                                                        ui,
                                                        tokens,
                                                        "danmaku_master_enable",
                                                        &mut settings.danmaku_enabled,
                                                    ) {
                                                        action = DanmakuAction::ToggleEnabled(
                                                            settings.danmaku_enabled,
                                                        );
                                                    }

                                                    if pill_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::UPLOAD),
                                                        tr(lang, "导入 XML", "Import XML"),
                                                        false,
                                                    )
                                                    .clicked()
                                                    {
                                                        action = DanmakuAction::ImportXml;
                                                    }
                                                },
                                            );
                                        });
                                    });

                                // Track Filters (Scroll / Top / Bottom)
                                ui.horizontal(|ui| {
                                    let scroll_on =
                                        settings.danmaku_show_scroll && !state.blocked_scroll;
                                    if pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "滚动", "Scroll"),
                                        scroll_on,
                                    )
                                    .clicked()
                                    {
                                        let next = !scroll_on;
                                        settings.danmaku_show_scroll = next;
                                        state.blocked_scroll = !next;
                                        action = DanmakuAction::UpdateSettings(settings.clone());
                                    }

                                    let top_on = settings.danmaku_show_top && !state.blocked_top;
                                    if pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "顶部", "Top"),
                                        top_on,
                                    )
                                    .clicked()
                                    {
                                        let next = !top_on;
                                        settings.danmaku_show_top = next;
                                        state.blocked_top = !next;
                                        action = DanmakuAction::UpdateSettings(settings.clone());
                                    }

                                    let bot_on =
                                        settings.danmaku_show_bottom && !state.blocked_bottom;
                                    if pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "底部", "Bottom"),
                                        bot_on,
                                    )
                                    .clicked()
                                    {
                                        let next = !bot_on;
                                        settings.danmaku_show_bottom = next;
                                        state.blocked_bottom = !next;
                                        action = DanmakuAction::UpdateSettings(settings.clone());
                                    }
                                });

                                // Time Offset & Appearance Card
                                Frame::new()
                                    .fill(tokens.surface)
                                    .stroke(Stroke::new(1.0, tokens.border))
                                    .corner_radius(CornerRadius::same(radii::MD as u8))
                                    .inner_margin(Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.spacing_mut().item_spacing.y = 8.0;

                                        // Offset quick buttons + slider
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "时间轴偏移",
                                                    "Time Offset",
                                                ))
                                                .size(12.0)
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 4.0;
                                                    if pill_button(ui, tokens, None, "+0.5s", false)
                                                        .clicked()
                                                    {
                                                        settings.danmaku_offset_sec =
                                                            (settings.danmaku_offset_sec + 0.5)
                                                                .clamp(-30.0, 30.0);
                                                        action = DanmakuAction::UpdateSettings(
                                                            settings.clone(),
                                                        );
                                                    }
                                                    let zero_lbl = if settings.danmaku_offset_sec
                                                        >= 0.0
                                                    {
                                                        format!("+{:.1}s", settings.danmaku_offset_sec)
                                                    } else {
                                                        format!("{:.1}s", settings.danmaku_offset_sec)
                                                    };
                                                    if pill_button(
                                                        ui,
                                                        tokens,
                                                        None,
                                                        &zero_lbl,
                                                        settings.danmaku_offset_sec.abs() > 0.05,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.danmaku_offset_sec = 0.0;
                                                        action = DanmakuAction::UpdateSettings(
                                                            settings.clone(),
                                                        );
                                                    }
                                                    if pill_button(ui, tokens, None, "-0.5s", false)
                                                        .clicked()
                                                    {
                                                        settings.danmaku_offset_sec =
                                                            (settings.danmaku_offset_sec - 0.5)
                                                                .clamp(-30.0, 30.0);
                                                        action = DanmakuAction::UpdateSettings(
                                                            settings.clone(),
                                                        );
                                                    }
                                                },
                                            );
                                        });
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width(), 20.0),
                                                Slider::new(
                                                    &mut settings.danmaku_offset_sec,
                                                    -30.0..=30.0,
                                                )
                                                .step_by(0.5)
                                                .trailing_fill(true)
                                                .show_value(false),
                                            )
                                            .changed()
                                        {
                                            action =
                                                DanmakuAction::UpdateSettings(settings.clone());
                                        }

                                        // Opacity
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(lang, "不透明度", "Opacity"))
                                                    .size(12.0)
                                                    .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(typography::label_sm(
                                                        format!(
                                                            "{}%",
                                                            (settings.danmaku_opacity * 100.0)
                                                                .round()
                                                        ),
                                                        tokens.primary,
                                                    ));
                                                },
                                            );
                                        });
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width(), 20.0),
                                                Slider::new(&mut settings.danmaku_opacity, 0.2..=1.0)
                                                    .step_by(0.05)
                                                    .trailing_fill(true)
                                                    .show_value(false),
                                            )
                                            .changed()
                                        {
                                            action =
                                                DanmakuAction::UpdateSettings(settings.clone());
                                        }

                                        // Speed
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(lang, "弹幕速度", "Speed"))
                                                    .size(12.0)
                                                    .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(typography::label_sm(
                                                        format!("{:.1}x", settings.danmaku_speed),
                                                        tokens.primary,
                                                    ));
                                                },
                                            );
                                        });
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width(), 20.0),
                                                Slider::new(&mut settings.danmaku_speed, 0.5..=2.0)
                                                    .step_by(0.1)
                                                    .trailing_fill(true)
                                                    .show_value(false),
                                            )
                                            .changed()
                                        {
                                            action =
                                                DanmakuAction::UpdateSettings(settings.clone());
                                        }

                                        // Font size
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(lang, "字号大小", "Font Size"))
                                                    .size(12.0)
                                                    .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(typography::label_sm(
                                                        format!("{}px", settings.danmaku_font_size),
                                                        tokens.primary,
                                                    ));
                                                },
                                            );
                                        });
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width(), 20.0),
                                                Slider::new(
                                                    &mut settings.danmaku_font_size,
                                                    16..=38,
                                                )
                                                .step_by(2.0)
                                                .trailing_fill(true)
                                                .show_value(false),
                                            )
                                            .changed()
                                        {
                                            action =
                                                DanmakuAction::UpdateSettings(settings.clone());
                                        }

                                        // Screen area
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "显示区域",
                                                    "Screen Area",
                                                ))
                                                .size(12.0)
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(typography::label_sm(
                                                        format!(
                                                            "{}%",
                                                            (settings.danmaku_area * 100.0).round()
                                                        ),
                                                        tokens.primary,
                                                    ));
                                                },
                                            );
                                        });
                                        if ui
                                            .add_sized(
                                                vec2(ui.available_width(), 20.0),
                                                Slider::new(&mut settings.danmaku_area, 0.25..=0.95)
                                                    .step_by(0.05)
                                                    .trailing_fill(true)
                                                    .show_value(false),
                                            )
                                            .changed()
                                        {
                                            action =
                                                DanmakuAction::UpdateSettings(settings.clone());
                                        }
                                    });

                                // Keyword Blocking Section
                                ui.label(
                                    RichText::new(tr(lang, "屏蔽关键词", "Blocked Keywords"))
                                        .size(12.5)
                                        .strong()
                                        .color(tokens.text),
                                );
                                ui.horizontal(|ui| {
                                    let kw_w = (ui.available_width() - 72.0).max(110.0);
                                    let kw_edit = Frame::new()
                                        .fill(tokens.surface)
                                        .stroke(Stroke::new(1.0, tokens.border))
                                        .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                                        .inner_margin(Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.new_keyword)
                                                    .frame(Frame::NONE)
                                                    .desired_width((kw_w - 16.0).max(80.0))
                                                    .hint_text(tr(
                                                        lang,
                                                        "输入屏蔽词…",
                                                        "Add keyword filter…",
                                                    )),
                                            )
                                        })
                                        .inner;
                                    let add_enter = kw_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                    if (pill_button(
                                        ui,
                                        tokens,
                                        Some(regular::PLUS),
                                        tr(lang, "添加", "Add"),
                                        false,
                                    )
                                    .clicked()
                                        || add_enter)
                                        && !state.new_keyword.trim().is_empty()
                                    {
                                        let kw = state.new_keyword.trim().to_string();
                                        if !state
                                            .keyword_filters
                                            .iter()
                                            .any(|x| x.eq_ignore_ascii_case(&kw))
                                        {
                                            state.keyword_filters.push(kw);
                                        }
                                        state.new_keyword.clear();
                                    }
                                });

                                if !state.keyword_filters.is_empty() {
                                    let mut remove_idx: Option<usize> = None;
                                    ui.horizontal_wrapped(|ui| {
                                        for (idx, kw) in state.keyword_filters.iter().enumerate() {
                                            if pill_button(
                                                ui,
                                                tokens,
                                                Some(regular::X),
                                                kw,
                                                true,
                                            )
                                            .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                        }
                                    });
                                    if let Some(idx) = remove_idx {
                                        state.keyword_filters.remove(idx);
                                    }
                                }

                                hairline_separator(ui, tokens);

                                // DanDanPlay Search
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "弹弹play 番剧搜索",
                                        "DanDanPlay Anime Search",
                                    ))
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text),
                                );
                                ui.horizontal(|ui| {
                                    let search_w = (ui.available_width() - 88.0).max(110.0);
                                    let search_edit = Frame::new()
                                        .fill(tokens.surface)
                                        .stroke(Stroke::new(1.0, tokens.border))
                                        .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.add(
                                                egui::TextEdit::singleline(&mut state.search_query)
                                                    .frame(Frame::NONE)
                                                    .desired_width((search_w - 16.0).max(80.0))
                                                    .hint_text(tr(
                                                        lang,
                                                        "输入番剧名搜索弹幕…",
                                                        "Search anime title…",
                                                    )),
                                            )
                                        })
                                        .inner;
                                    let submit_enter = search_edit.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter));
                                    if state.searching {
                                        ui.add(Spinner::new().size(16.0).color(tokens.primary));
                                    } else if (primary_cta_button(
                                        ui,
                                        tokens,
                                        Some(regular::MAGNIFYING_GLASS),
                                        tr(lang, "搜索", "Search"),
                                    )
                                    .clicked()
                                        || submit_enter)
                                        && !state.search_query.trim().is_empty()
                                    {
                                        state.searching = true;
                                        action = DanmakuAction::SearchAnime(
                                            state.search_query.trim().to_string(),
                                        );
                                    }
                                });

                                if state.anime_matches.is_empty() {
                                    ui.label(
                                        RichText::new(tr(
                                            lang,
                                            "输入番剧名搜索弹弹play 剧集，或拖入本地 .xml 弹幕文件。",
                                            "Search DanDanPlay episodes or drag & drop a local .xml file.",
                                        ))
                                        .size(11.5)
                                        .color(tokens.muted),
                                    );
                                } else {
                                    for m in &state.anime_matches {
                                        let row_w = ui.available_width();
                                        let (row_rect, row_resp) = ui.allocate_exact_size(
                                            vec2(row_w, 44.0),
                                            egui::Sense::click(),
                                        );
                                        let hover_t = ease_out_cubic(
                                            ui.ctx().animate_bool_with_time(
                                                row_resp.id.with("dm_row_hover"),
                                                row_resp.hovered(),
                                                0.12,
                                            ),
                                        );
                                        if ui.is_rect_visible(row_rect) {
                                            let p = ui.painter();
                                            let liquid_glass = tokens.mode.is_dark()
                                                && tokens.glass_strong_tint.a() < 220;
                                            let bg = tokens
                                                .surface
                                                .lerp_to_gamma(tokens.surface_high, hover_t);
                                            let border = if liquid_glass {
                                                Stroke::NONE
                                            } else {
                                                Stroke::new(
                                                    1.0,
                                                    tokens
                                                        .border
                                                        .lerp_to_gamma(tokens.border_strong, hover_t),
                                                )
                                            };
                                            p.rect(
                                                row_rect,
                                                CornerRadius::same(radii::MD as u8),
                                                bg,
                                                border,
                                                StrokeKind::Inside,
                                            );
                                            let max_w = (row_rect.width() - 20.0).max(40.0);
                                            let mut t_job = egui::text::LayoutJob::simple_singleline(
                                                m.anime_title.clone(),
                                                FontId::proportional(12.0),
                                                tokens.text,
                                            );
                                            t_job.wrap =
                                                egui::epaint::text::TextWrapping::truncate_at_width(
                                                    max_w,
                                                );
                                            let t_galley = p.layout_job(t_job);
                                            p.galley(
                                                pos2(row_rect.min.x + 10.0, row_rect.min.y + 6.0),
                                                t_galley,
                                                tokens.text,
                                            );

                                            let mut e_job = egui::text::LayoutJob::simple_singleline(
                                                m.episode_title.clone(),
                                                FontId::proportional(11.0),
                                                tokens.muted,
                                            );
                                            e_job.wrap =
                                                egui::epaint::text::TextWrapping::truncate_at_width(
                                                    max_w,
                                                );
                                            let e_galley = p.layout_job(e_job);
                                            p.galley(
                                                pos2(row_rect.min.x + 10.0, row_rect.min.y + 23.0),
                                                e_galley,
                                                tokens.muted,
                                            );
                                        }
                                        if row_resp
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .clicked()
                                        {
                                            state.selected_anime_title =
                                                format!("{} · {}", m.anime_title, m.episode_title);
                                            action = DanmakuAction::LoadEpisode(m.episode_id);
                                        }
                                    }
                                }
                            });
                    });
                },
            );
        });

    if matches!(action, DanmakuAction::None) && ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.drawer_open = false;
        return DanmakuAction::CloseDrawer;
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::Shape;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Text(ts) => {
                    out.push((ts.visual_bounding_rect(), ts.galley.text().to_string()));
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

    fn has_callback(shape: &Shape) -> bool {
        match shape {
            Shape::Callback(_) => true,
            Shape::Vec(v) => v.iter().any(has_callback),
            _ => false,
        }
    }

    #[test]
    fn danmaku_canvas_filters_modes_and_keywords() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let settings = PlayerSettings {
            danmaku_enabled: true,
            danmaku_show_scroll: true,
            danmaku_show_top: false,
            danmaku_show_bottom: true,
            ..Default::default()
        };
        let state = DanmakuLayerState {
            items: vec![
                DanmakuItem {
                    time: 10.0,
                    mode: 1,
                    color: "#F5F5F7".into(),
                    text: "VisibleScroll".into(),
                },
                DanmakuItem {
                    time: 10.1,
                    mode: 5,
                    color: "#FFFFFF".into(),
                    text: "HiddenTopMode".into(),
                },
                DanmakuItem {
                    time: 10.2,
                    mode: 4,
                    color: "#D4D4D8".into(),
                    text: "VisibleBottom".into(),
                },
                DanmakuItem {
                    time: 10.3,
                    mode: 1,
                    color: "#FFFFFF".into(),
                    text: "BlockedSpoiler".into(),
                },
            ],
            keyword_filters: vec!["spoiler".into()],
            ..Default::default()
        };

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let rect = ui.max_rect();
            render_danmaku_canvas(ui.painter(), rect, 11.0, &settings, &state);
        });
        out.textures_delta.clear();

        let texts = collect_text_shapes(&out.shapes);
        assert!(texts.iter().any(|(_, t)| t == "VisibleScroll"));
        assert!(texts.iter().any(|(_, t)| t == "VisibleBottom"));
        assert!(!texts.iter().any(|(_, t)| t == "HiddenTopMode"));
        assert!(!texts.iter().any(|(_, t)| t == "BlockedSpoiler"));
    }

    #[test]
    fn danmaku_drawer_renders_and_clamps_inside_available_rect() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut settings = PlayerSettings::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let available_rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0 - 332.0, 720.0));

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut state = DanmakuLayerState {
                drawer_open: true,
                selected_anime_title: "Arcane S02E05".into(),
                keyword_filters: vec!["剧透".into()],
                items: vec![DanmakuItem {
                    time: 1.0,
                    mode: 1,
                    color: "#FFFFFF".into(),
                    text: "Hi".into(),
                }],
                ..Default::default()
            };
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |_| {
                    let _ = render_danmaku_drawer_in_rect(
                        &ctx,
                        &tokens,
                        UiLang::Zh,
                        &mut settings,
                        &mut state,
                        available_rect,
                    );
                });
                out.textures_delta.clear();

                if step == 1 {
                    let texts = collect_text_shapes(&out.shapes);
                    assert!(texts.iter().any(|(_, t)| t.contains("弹幕匹配")));
                    for (rect, txt) in &texts {
                        if txt.is_empty() || !rect.is_finite() {
                            continue;
                        }
                        assert!(
                            rect.max.x <= available_rect.max.x + 1.0,
                            "danmaku drawer text '{txt}' overflowed right_limit ({}): {rect:?}",
                            available_rect.max.x
                        );
                    }
                }
            }
        }

        // Secondary non-ROOT viewport must skip GL PaintCallback
        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay_dm");
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            secondary_vp,
            egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                focused: Some(true),
                ..Default::default()
            },
        );
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = DanmakuLayerState {
            drawer_open: true,
            ..Default::default()
        };
        let mut sec_shapes = Vec::new();
        for step in 0..2 {
            let raw_sec = egui::RawInput {
                viewport_id: secondary_vp,
                viewports: viewports.clone(),
                screen_rect: Some(screen),
                time: Some(step as f64 * 0.05),
                ..Default::default()
            };
            let mut out_sec = ctx.run_ui(raw_sec, |_| {
                let _ =
                    render_danmaku_drawer(&ctx, &tokens, UiLang::En, &mut settings, &mut state);
            });
            out_sec.textures_delta.clear();
            sec_shapes = out_sec.shapes;
        }
        assert!(
            collect_text_shapes(&sec_shapes)
                .iter()
                .any(|(_, t)| t.contains("Danmaku")),
            "secondary viewport must render danmaku drawer text"
        );
        assert!(!sec_shapes.iter().any(|cs| has_callback(&cs.shape)));
    }

    #[test]
    fn next_danmaku_repaint_delay_distinguishes_active_quiet_and_disabled() {
        let mut settings = PlayerSettings::default();
        settings.danmaku_enabled = true;
        let state = DanmakuLayerState {
            items: vec![
                DanmakuItem {
                    time: 10.0,
                    mode: 1,
                    color: "#FFFFFF".to_string(),
                    text: "第一条滚动弹幕".to_string(),
                },
                DanmakuItem {
                    time: 40.0,
                    mode: 5,
                    color: "#FFD700".to_string(),
                    text: "顶部弹幕".to_string(),
                },
            ],
            ..Default::default()
        };

        // Quiet before first danmaku -> scheduled wait, never busy-spin ZERO
        let before = next_danmaku_repaint_delay(5.0, &settings, &state);
        assert!(
            matches!(before, Some(d) if d > Duration::ZERO && d <= Duration::from_millis(500)),
            "quiet scene before danmaku should sleep instead of busy-spinning: {before:?}"
        );

        // Active scrolling danmaku in window -> immediate 120Hz frame
        assert_eq!(
            next_danmaku_repaint_delay(12.0, &settings, &state),
            Some(Duration::ZERO)
        );

        // Quiet gap between t=25 and t=40 -> scheduled wait
        let gap = next_danmaku_repaint_delay(28.0, &settings, &state);
        assert!(matches!(gap, Some(d) if d > Duration::ZERO));

        // Past all danmaku -> None (zero idle repaints)
        assert_eq!(next_danmaku_repaint_delay(60.0, &settings, &state), None);

        // Disabled -> None
        settings.danmaku_enabled = false;
        assert_eq!(next_danmaku_repaint_delay(12.0, &settings, &state), None);
    }
}
