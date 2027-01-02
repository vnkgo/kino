use crate::core::emby::FederatedItem;
use crate::core::store::PublicServerProfile;
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::theme::{radii, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, frosted_glass_frame, hairline_separator, loading_spinner, paint_icon,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin,
    Order, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, pos2, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::time::{Duration, Instant};

const DEBOUNCE_MS: u64 = 260;

#[derive(Debug, Clone, Default)]
pub struct CommandSearchState {
    pub open: bool,
    pub query: String,
    pub last_dispatched_query: String,
    pub query_changed_at: Option<Instant>,
    pub loading: bool,
    pub current_results: Vec<Value>,
    pub federated_results: Vec<FederatedItem>,
    pub focus_input: bool,
    /// Set to `true` when the user explicitly triggers "在筛选矩阵中查看全部" / "Open in Search Matrix".
    pub open_in_search_matrix: bool,
    /// Active keyboard/hover row index inside the palette list.
    pub selected_index: usize,
}

impl CommandSearchState {
    pub fn open_palette(&mut self) {
        self.open = true;
        self.focus_input = true;
        self.open_in_search_matrix = false;
        self.selected_index = 0;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.last_dispatched_query.clear();
        self.query_changed_at = None;
        self.loading = false;
        self.current_results.clear();
        self.federated_results.clear();
        self.focus_input = false;
        self.open_in_search_matrix = false;
        self.selected_index = 0;
    }

    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open_palette();
        }
    }
}

#[derive(Debug, Clone)]
pub enum CommandSearchAction {
    None,
    RunDebouncedSearch { query: String },
    SubmitFullSearch { server_id: String, query: String },
    SelectItem { server_id: String, item: Value },
    NavigateHome,
    NavigateFavorites,
    NavigateFederated,
    OpenLibrary { server_id: String, library_id: String, library_name: String },
    SelectServer(String),
    Close,
}

#[derive(Debug, Clone, Copy)]
struct RightTag<'a> {
    text: &'a str,
    accent: bool,
    boxed: bool,
    icon: Option<&'a str>,
}

impl<'a> RightTag<'a> {
    #[inline]
    fn plain(text: &'a str) -> Self {
        Self {
            text,
            accent: false,
            boxed: false,
            icon: None,
        }
    }

    #[inline]
    fn chip(text: &'a str, accent: bool) -> Self {
        Self {
            text,
            accent,
            boxed: true,
            icon: None,
        }
    }

    #[inline]
    fn server_chip(text: &'a str, accent: bool) -> Self {
        Self {
            text,
            accent,
            boxed: true,
            icon: Some(regular::HARD_DRIVES),
        }
    }
}

#[inline]
fn mono_12() -> FontId {
    FontId::new(12.0, FontFamily::Monospace)
}

fn detect_quality_tag(item: &Value) -> Option<&'static str> {
    let streams = item
        .get("MediaStreams")
        .and_then(|v| v.as_array())
        .or_else(|| {
            item.get("MediaSources")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|s| s.get("MediaStreams"))
                .and_then(|v| v.as_array())
        })?;

    let mut has_4k = false;
    let mut has_1080p = false;
    let mut has_dv = false;
    let mut has_hdr = false;
    for st in streams {
        let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or("");
        if !st_type.eq_ignore_ascii_case("Video") {
            continue;
        }
        let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
        let height = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
        if width >= 3500 || height >= 2000 {
            has_4k = true;
        } else if height >= 1000 || width >= 1800 {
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
        } else if range_type.contains("hdr") || range.contains("hdr") {
            has_hdr = true;
        }
    }

    match (has_4k, has_1080p, has_dv, has_hdr) {
        (true, _, true, _) => Some("4K DV"),
        (true, _, false, true) => Some("4K HDR"),
        (true, _, false, false) => Some("4K"),
        (false, _, true, _) => Some("DV"),
        (false, _, false, true) => Some("HDR10"),
        (false, true, false, false) => Some("1080P"),
        _ => None,
    }
}

fn format_item_type_tag(item: &Value, lang: UiLang) -> Option<String> {
    let itype = item.get("Type").and_then(|v| v.as_str()).unwrap_or("");
    match itype {
        "Episode" => {
            let s = item
                .get("ParentIndexNumber")
                .and_then(|v| v.as_u64())
                .unwrap_or(1);
            let e = item
                .get("IndexNumber")
                .and_then(|v| v.as_u64())
                .unwrap_or(1);
            Some(format!("S{s:02}E{e:02}"))
        }
        "Series" => Some(tr(lang, "剧集", "Series").to_string()),
        "Movie" => Some(tr(lang, "电影", "Movie").to_string()),
        "BoxSet" => Some(tr(lang, "合集", "Collection").to_string()),
        "Season" => Some(tr(lang, "季", "Season").to_string()),
        "Person" => Some(tr(lang, "演职员", "Person").to_string()),
        "" => None,
        other => Some(other.to_string()),
    }
}

fn format_item_year_rating(item: &Value) -> Option<String> {
    let year = item
        .get("ProductionYear")
        .and_then(|v| v.as_u64())
        .map(|y| y.to_string());
    let rating = item
        .get("CommunityRating")
        .and_then(|v| v.as_f64())
        .filter(|&r| r > 0.0)
        .map(|r| format!("★ {r:.1}"));
    match (year, rating) {
        (Some(y), Some(r)) => Some(format!("{y} · {r}")),
        (Some(y), None) => Some(y),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

fn paint_section_header(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    title: &str,
    count: Option<usize>,
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(6.0);
        ui.label(
            RichText::new(title)
                .font(mono_12())
                .strong()
                .color(tokens.muted),
        );
        if let Some(n) = count {
            let badge_txt = n.to_string();
            let galley = ui.painter().layout_no_wrap(
                badge_txt,
                mono_12(),
                tokens.muted,
            );
            let w = (galley.size().x + 12.0).max(22.0);
            let (rect, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            if ui.is_rect_visible(rect) {
                ui.painter().rect(
                    rect,
                    CornerRadius::same(radii::SM as u8),
                    tokens.surface,
                    Stroke::new(1.0, tokens.border),
                    StrokeKind::Inside,
                );
                ui.painter().galley(
                    pos2(
                        rect.center().x - galley.size().x * 0.5,
                        rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    tokens.muted,
                );
            }
        }
    });
}

fn measure_mono_tag_width(ui: &Ui, tag: RightTag<'_>, color: Color32) -> f32 {
    let raw_w = ui
        .painter()
        .layout_no_wrap(tag.text.to_string(), mono_12(), color)
        .size()
        .x
        .ceil();
    let pad_x = if tag.boxed { 14.0 } else { 4.0 };
    let icon_w = if tag.icon.is_some() { 14.0 } else { 0.0 };
    raw_w + pad_x + icon_w + 1.0
}

fn paint_mono_tag_chip(
    ui: &Ui,
    tokens: &ThemeTokens,
    right_x: f32,
    center_y: f32,
    tag: RightTag<'_>,
    max_w: f32,
) -> f32 {
    let fg = if tag.accent {
        tokens.on_primary
    } else {
        tokens.muted
    };
    let pad_x = if tag.boxed { 14.0 } else { 4.0 };
    let icon_w = if tag.icon.is_some() { 14.0 } else { 0.0 };
    let text_budget = (max_w - pad_x - icon_w).max(20.0);

    let full_galley = ui
        .painter()
        .layout_no_wrap(tag.text.to_string(), mono_12(), fg);
    let galley = if full_galley.size().x <= text_budget + 0.5 {
        full_galley
    } else {
        let mut job =
            egui::text::LayoutJob::simple_singleline(tag.text.to_string(), mono_12(), fg);
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(text_budget);
        ui.painter().layout_job(job)
    };

    let content_w = icon_w + galley.size().x;
    let chip_w = (content_w + pad_x).min(max_w);
    if tag.boxed {
        let br = Rect::from_min_size(pos2(right_x - chip_w, center_y - 10.0), vec2(chip_w, 20.0));
        let (bg, border) = if tag.accent {
            (tokens.primary, Stroke::NONE)
        } else {
            (tokens.surface, Stroke::new(1.0, tokens.border))
        };
        ui.painter().rect(
            br,
            CornerRadius::same(radii::SM as u8),
            bg,
            border,
            StrokeKind::Inside,
        );
        let content_start_x = br.center().x - content_w * 0.5;
        if let Some(ic) = tag.icon {
            paint_icon(
                ui,
                pos2(content_start_x + 5.0, br.center().y),
                ic,
                11.0,
                fg,
            );
        }
        let text_y = if galley.mesh_bounds.is_positive() {
            br.center().y - galley.mesh_bounds.center().y
        } else {
            br.center().y - galley.size().y * 0.5
        };
        ui.painter()
            .galley(pos2(content_start_x + icon_w, text_y), galley, fg);
    } else {
        let content_start_x = right_x - chip_w + pad_x * 0.5;
        if let Some(ic) = tag.icon {
            paint_icon(
                ui,
                pos2(content_start_x + 5.0, center_y),
                ic,
                11.0,
                fg,
            );
        }
        let text_y = if galley.mesh_bounds.is_positive() {
            center_y - galley.mesh_bounds.center().y
        } else {
            center_y - galley.size().y * 0.5
        };
        ui.painter()
            .galley(pos2(content_start_x + icon_w, text_y), galley, fg);
    }
    chip_w
}

#[allow(clippy::too_many_arguments)]
fn render_cmd_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    row_index: usize,
    selected_index: &mut usize,
    pointer_moved: bool,
    scroll_to_selected: bool,
    icon: &str,
    label: &str,
    tags: &[RightTag<'_>],
    enabled: bool,
) -> bool {
    let w = ui.available_width().max(160.0);
    let row_h = 38.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
    let hovered = enabled && resp.hovered();
    if hovered && pointer_moved {
        *selected_index = row_index;
    }
    let active = enabled && (*selected_index == row_index || hovered);
    let active_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("cmd_row_active"),
        active,
        0.12,
    ));
    if enabled && *selected_index == row_index && scroll_to_selected {
        ui.scroll_to_rect(rect, Some(Align::Center));
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active_t > 0.01 {
            p.rect(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface_high.gamma_multiply(active_t),
                Stroke::new(1.0, tokens.primary.gamma_multiply(0.32 * active_t)),
                StrokeKind::Inside,
            );
            let bar = Rect::from_min_size(
                pos2(rect.min.x + 3.0, rect.min.y + 8.0),
                vec2(2.5, rect.height() - 16.0),
            );
            p.rect_filled(
                bar,
                CornerRadius::same(2),
                tokens.primary.gamma_multiply(active_t),
            );
        }

        let fg = if !enabled {
            tokens.tertiary
        } else {
            tokens.text
        };
        let ic = if !enabled {
            tokens.tertiary
        } else if active {
            tokens.primary
        } else {
            tokens.muted
        };
        paint_icon(
            ui,
            pos2(rect.min.x + 20.0, rect.center().y),
            icon,
            15.0,
            ic,
        );

        // Measure and render right-side Source Code Pro 12px tags without colliding with title.
        let mut right_x = rect.max.x - 10.0;
        let max_tags_budget = (rect.width() * 0.48).max(72.0);
        let min_title_space = 110.0;
        let available_for_tags = (rect.width() - 40.0 - min_title_space)
            .clamp(0.0, max_tags_budget);

        let mut tags_used = 0.0;
        for &tag in tags.iter().rev() {
            if tag.text.is_empty() {
                continue;
            }
            let est_w = measure_mono_tag_width(ui, tag, tokens.muted);
            let max_single = if tag.boxed { 136.0 } else { 156.0 };
            let capped_w = est_w.min(max_single);
            if tags_used + capped_w > available_for_tags && tags_used > 0.0 {
                continue;
            }
            if available_for_tags < 36.0 {
                break;
            }
            let drawn_w = paint_mono_tag_chip(
                ui,
                tokens,
                right_x,
                rect.center().y,
                tag,
                capped_w.min(available_for_tags - tags_used),
            );
            right_x -= drawn_w + 6.0;
            tags_used += drawn_w + 6.0;
        }

        let title_x = rect.min.x + 38.0;
        let max_title_w = (right_x - title_x - 6.0).max(48.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            FontId::proportional(13.5),
            fg,
        );
        title_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_title_w);
        let galley = p.layout_job(title_job);
        p.galley(
            pos2(title_x, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

fn matches_filter(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    haystack.to_ascii_lowercase().contains(needle_lower)
}

pub fn render_command_search(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut CommandSearchState,
    servers: &[PublicServerProfile],
    active_server_id: Option<&str>,
    views: &[Value],
) -> CommandSearchAction {
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("cmd_search_backdrop_fade"),
        state.open,
        0.15,
    ));
    if !state.open {
        return CommandSearchAction::None;
    }

    let mut action = CommandSearchAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return CommandSearchAction::Close;
    }

    // 260ms Debounced search trigger
    let trimmed = state.query.trim().to_string();
    if trimmed.chars().count() < 2 {
        state.current_results.clear();
        state.federated_results.clear();
        state.loading = false;
        state.last_dispatched_query.clear();
    } else if state.last_dispatched_query != trimmed {
        if let Some(changed_at) = state.query_changed_at {
            let elapsed = changed_at.elapsed();
            let wait = Duration::from_millis(DEBOUNCE_MS);
            if elapsed >= wait {
                state.last_dispatched_query = trimmed.clone();
                state.loading = true;
                action = CommandSearchAction::RunDebouncedSearch {
                    query: trimmed.clone(),
                };
            } else {
                ctx.request_repaint_after(wait - elapsed);
            }
        }
    }

    let screen = ctx.content_rect();
    let base_alpha = if tokens.mode.is_dark() { 165.0 } else { 96.0 };
    let backdrop_alpha = (base_alpha * fade_t).round().clamp(0.0, 255.0) as u8;
    Area::new(Id::unique("cmd_search_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, backdrop_alpha),
            );
            if resp.clicked() {
                state.close();
                action = CommandSearchAction::Close;
            }
        });

    // Narrow-window safe geometry
    let modal_w = (screen.width() - 32.0).max(260.0).min(680.0);
    let top_y = (screen.height() * 0.10)
        .clamp(24.0, 96.0)
        .min((screen.height() - 180.0).max(12.0));
    let bottom_margin = 24.0;
    let chrome_h = 114.0;
    let list_max_h = (screen.height() - top_y - bottom_margin - chrome_h)
        .max(100.0)
        .min(440.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    let effective_server_id = active_server_id
        .or_else(|| servers.first().map(|s| s.id.as_str()));

    // Keyboard navigation inputs read once per frame
    let (arrow_down, arrow_up, enter_pressed, pointer_moved) = ctx.input(|i| {
        (
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::Enter),
            i.pointer.delta().length_sq() > 0.25,
        )
    });
    let mut scroll_to_selected = false;
    if arrow_down {
        state.selected_index = state.selected_index.saturating_add(1);
        scroll_to_selected = true;
    } else if arrow_up {
        state.selected_index = state.selected_index.saturating_sub(1);
        scroll_to_selected = true;
    }

    let input_id = Id::unique("cmd_search_text_input");
    let was_focused = ctx.memory(|m| m.has_focus(input_id)) || state.focus_input;

    Area::new(Id::unique("cmd_search_window"))
        .order(Order::Foreground)
        .fixed_pos(pos2(screen.center().x - modal_w * 0.5, top_y))
        .show(ctx, |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                radii::XL,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    ui.set_width(modal_w);
                    ui.set_max_width(modal_w);

                    // Top Search Input Bar (#20222B with 2px #FF6B1A focus border)
                    Frame::new()
                        .inner_margin(Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            let input_frame_stroke = if was_focused {
                                Stroke::new(1.5, tokens.primary.gamma_multiply(0.75))
                            } else {
                                Stroke::new(1.0, tokens.border)
                            };
                            let input_resp = Frame::new()
                                .fill(tokens.surface)
                                .stroke(input_frame_stroke)
                                .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                                .inner_margin(Margin::symmetric(12, 9))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let glass_color = if was_focused || !trimmed.is_empty() {
                                            tokens.primary
                                        } else {
                                            tokens.muted
                                        };
                                        ui.label(
                                            RichText::new(regular::MAGNIFYING_GLASS)
                                                .size(16.0)
                                                .color(glass_color),
                                        );

                                        let right_reserve = if state.query.is_empty() {
                                            50.0
                                        } else {
                                            76.0
                                        };
                                        let input_w = (ui.available_width() - right_reserve).max(80.0);
                                        let te_resp = ui.add(
                                            TextEdit::singleline(&mut state.query)
                                                .id(input_id)
                                                .frame(Frame::NONE)
                                                .font(FontId::proportional(14.0))
                                                .text_color(tokens.text)
                                                .hint_text(tr(
                                                    lang,
                                                    "搜索电影、剧集、演员，或跳转服务器与媒体库…",
                                                    "Search movies, series, cast, or jump to servers…",
                                                ))
                                                .desired_width(input_w),
                                        );
                                        if state.focus_input || arrow_down || arrow_up {
                                            te_resp.request_focus();
                                            state.focus_input = false;
                                        }
                                        if te_resp.changed() {
                                            state.query_changed_at = Some(Instant::now());
                                            state.selected_index = 0;
                                        }

                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            // ESC badge (Source Code Pro 12px)
                                            let esc_galley = ui.painter().layout_no_wrap(
                                                "ESC".to_string(),
                                                mono_12(),
                                                tokens.muted,
                                            );
                                            let esc_w = esc_galley.size().x + 12.0;
                                            let (esc_rect, _) = ui.allocate_exact_size(
                                                vec2(esc_w, 22.0),
                                                Sense::hover(),
                                            );
                                            if ui.is_rect_visible(esc_rect) {
                                                ui.painter().rect(
                                                    esc_rect,
                                                    CornerRadius::same(radii::SM as u8),
                                                    tokens.rail_bg,
                                                    Stroke::new(1.0, tokens.border),
                                                    StrokeKind::Inside,
                                                );
                                                ui.painter().galley(
                                                    pos2(
                                                        esc_rect.center().x - esc_galley.size().x * 0.5,
                                                        esc_rect.center().y - esc_galley.size().y * 0.5,
                                                    ),
                                                    esc_galley,
                                                    tokens.muted,
                                                );
                                            }

                                            if !state.query.is_empty() {
                                                let clr_btn = ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(regular::X)
                                                                .size(13.0)
                                                                .color(tokens.muted),
                                                        )
                                                        .fill(tokens.surface_high)
                                                        .stroke(Stroke::NONE)
                                                        .corner_radius(CornerRadius::same(11))
                                                        .min_size(vec2(22.0, 22.0)),
                                                    )
                                                    .on_hover_cursor(CursorIcon::PointingHand);
                                                if clr_btn.clicked() {
                                                    state.query.clear();
                                                    state.last_dispatched_query.clear();
                                                    state.query_changed_at = None;
                                                    state.current_results.clear();
                                                    state.federated_results.clear();
                                                    state.loading = false;
                                                    state.selected_index = 0;
                                                    state.focus_input = true;
                                                }
                                            }
                                        });
                                        te_resp
                                    })
                                    .inner
                                });
                            if input_resp.inner.has_focus() && !was_focused {
                                ui.ctx().request_repaint();
                            }
                        });

                    hairline_separator(ui, tokens);

                    // Count total enabled rows beforehand for wrap/clamp of selected_index
                    let q_lower = trimmed.to_ascii_lowercase();
                    let matching_views: Vec<&Value> = if active_server_id.is_some() {
                        views
                            .iter()
                            .filter(|v| {
                                let name = v.get("Name").and_then(|n| n.as_str()).unwrap_or("");
                                matches_filter(&format!("library 媒体库 {name}"), &q_lower)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let matching_servers: Vec<&PublicServerProfile> = servers
                        .iter()
                        .filter(|s| {
                            matches_filter(
                                &format!("server 服务器 {} {}", s.name, s.url),
                                &q_lower,
                            )
                        })
                        .collect();

                    let show_home = matches_filter("首页 home", &q_lower);
                    let show_fav = matches_filter("我的收藏 favorites", &q_lower);
                    let show_fed = matches_filter("跨服聚合 federated", &q_lower);
                    let show_matrix_nav = trimmed.is_empty()
                        && effective_server_id.is_some()
                        && matches_filter("search matrix 筛选 搜索 矩阵", &q_lower);

                    let mut total_enabled_rows: usize = 0;
                    if !trimmed.is_empty() && effective_server_id.is_some() {
                        total_enabled_rows += 1;
                    }
                    if active_server_id.is_some() {
                        total_enabled_rows += state.current_results.len();
                    }
                    total_enabled_rows += state.federated_results.len();
                    if show_home {
                        total_enabled_rows += 1;
                    }
                    if show_fav && active_server_id.is_some() {
                        total_enabled_rows += 1;
                    }
                    if show_fed && !servers.is_empty() {
                        total_enabled_rows += 1;
                    }
                    if show_matrix_nav {
                        total_enabled_rows += 1;
                    }
                    total_enabled_rows += matching_views.len();
                    total_enabled_rows += matching_servers.len();

                    if total_enabled_rows > 0 {
                        state.selected_index = state.selected_index.min(total_enabled_rows - 1);
                    } else {
                        state.selected_index = 0;
                    }

                    let mut row_cursor: usize = 0;
                    let mut matrix_clicked = false;
                    let mut triggered_action: Option<CommandSearchAction> = None;

                    ScrollArea::vertical()
                        .id_salt("cmd_search_list")
                        .max_height(list_max_h)
                        .show(ui, |ui| {
                            Frame::new()
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;

                                    if state.loading {
                                        ui.add_space(4.0);
                                        loading_spinner(
                                            ui,
                                            tokens,
                                            Some(tr(
                                                lang,
                                                "正在检索当前服与跨服片单…",
                                                "Searching current & federated servers…",
                                            )),
                                        );
                                        ui.add_space(4.0);
                                    }

                                    // 1. Quick Full Search / Open in Search Matrix Trigger
                                    if !trimmed.is_empty() {
                                        if let Some(sid) = effective_server_id {
                                            paint_section_header(
                                                ui,
                                                tokens,
                                                tr(lang, "即时检索", "QUICK SEARCH"),
                                                None,
                                            );
                                            let lbl = match lang {
                                                UiLang::Zh => format!("在筛选矩阵中查看「{trimmed}」"),
                                                UiLang::En => format!("Open \"{trimmed}\" in Search Matrix"),
                                            };
                                            let idx = row_cursor;
                                            row_cursor += 1;
                                            let is_sel = state.selected_index == idx;
                                            let tags = [RightTag::chip("Enter", is_sel)];
                                            let clicked = render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                regular::SLIDERS_HORIZONTAL,
                                                &lbl,
                                                &tags,
                                                true,
                                            );
                                            if clicked || (enter_pressed && is_sel) {
                                                matrix_clicked = true;
                                                triggered_action = Some(
                                                    CommandSearchAction::SubmitFullSearch {
                                                        server_id: sid.to_string(),
                                                        query: trimmed.clone(),
                                                    },
                                                );
                                            }
                                        }
                                    }

                                    // 2. Current Server Search Results
                                    if triggered_action.is_none() && !state.current_results.is_empty() {
                                        if let Some(sid) = active_server_id {
                                            paint_section_header(
                                                ui,
                                                tokens,
                                                tr(lang, "当前服务器结果", "CURRENT SERVER"),
                                                Some(state.current_results.len()),
                                            );
                                            for item in state.current_results.clone() {
                                                let name = item
                                                    .get("Name")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("Untitled");
                                                let itype = item
                                                    .get("Type")
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("Media");
                                                let glyph = if itype == "Series" || itype == "Episode" {
                                                    regular::TELEVISION
                                                } else if itype == "BoxSet" {
                                                    regular::FOLDER
                                                } else {
                                                    regular::FILM_STRIP
                                                };
                                                let quality = detect_quality_tag(&item);
                                                let type_tag = format_item_type_tag(&item, lang);
                                                let meta_tag = format_item_year_rating(&item);

                                                let idx = row_cursor;
                                                row_cursor += 1;
                                                let is_sel = state.selected_index == idx;

                                                let mut tags: Vec<RightTag<'_>> = Vec::with_capacity(3);
                                                if let Some(q) = quality {
                                                    tags.push(RightTag::chip(q, is_sel));
                                                }
                                                if let Some(ref t) = type_tag {
                                                    tags.push(RightTag::chip(t.as_str(), false));
                                                }
                                                if let Some(ref m) = meta_tag {
                                                    tags.push(RightTag::plain(m.as_str()));
                                                }

                                                let clicked = render_cmd_row(
                                                    ui,
                                                    tokens,
                                                    idx,
                                                    &mut state.selected_index,
                                                    pointer_moved,
                                                    scroll_to_selected,
                                                    glyph,
                                                    name,
                                                    &tags,
                                                    true,
                                                );
                                                if clicked || (enter_pressed && is_sel) {
                                                    triggered_action = Some(
                                                        CommandSearchAction::SelectItem {
                                                            server_id: sid.to_string(),
                                                            item,
                                                        },
                                                    );
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    // 3. Federated Matches
                                    if triggered_action.is_none() && !state.federated_results.is_empty() {
                                        paint_section_header(
                                            ui,
                                            tokens,
                                            tr(lang, "跨服聚合匹配", "FEDERATED MATCHES"),
                                            Some(state.federated_results.len()),
                                        );
                                        for fi in state.federated_results.clone() {
                                            let name = fi
                                                .item
                                                .get("Name")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("Untitled");
                                            let ftype = fi
                                                .item
                                                .get("Type")
                                                .and_then(|v| v.as_str())
                                                .unwrap_or("Media");
                                            let glyph = if ftype == "Series" || ftype == "Episode" {
                                                regular::TELEVISION
                                            } else if ftype == "BoxSet" {
                                                regular::FOLDER
                                            } else {
                                                regular::FILM_STRIP
                                            };
                                            let quality = detect_quality_tag(&fi.item);
                                            let type_tag = if quality.is_none() {
                                                format_item_type_tag(&fi.item, lang)
                                            } else {
                                                None
                                            };
                                            let meta_tag = format_item_year_rating(&fi.item);

                                            let idx = row_cursor;
                                            row_cursor += 1;
                                            let is_sel = state.selected_index == idx;

                                            let mut tags: Vec<RightTag<'_>> = Vec::with_capacity(3);
                                            if let Some(q) = quality {
                                                tags.push(RightTag::chip(q, false));
                                            } else if let Some(ref t) = type_tag {
                                                tags.push(RightTag::chip(t.as_str(), false));
                                            }
                                            tags.push(RightTag::server_chip(
                                                &fi.server_name,
                                                is_sel,
                                            ));
                                            if let Some(ref m) = meta_tag {
                                                tags.push(RightTag::plain(m.as_str()));
                                            }

                                            let clicked = render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                glyph,
                                                name,
                                                &tags,
                                                true,
                                            );
                                            if clicked || (enter_pressed && is_sel) {
                                                triggered_action = Some(
                                                    CommandSearchAction::SelectItem {
                                                        server_id: fi.server_id,
                                                        item: fi.item,
                                                    },
                                                );
                                                break;
                                            }
                                        }
                                    }

                                    // 4. Navigation Section
                                    if triggered_action.is_none()
                                        && (show_home || show_fav || show_fed || show_matrix_nav)
                                    {
                                        paint_section_header(
                                            ui,
                                            tokens,
                                            tr(lang, "导航视图", "NAVIGATION"),
                                            None,
                                        );
                                        if show_home {
                                            let idx = row_cursor;
                                            row_cursor += 1;
                                            let is_sel = state.selected_index == idx;
                                            if render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                regular::HOUSE,
                                                common::home(lang),
                                                &[],
                                                true,
                                            ) || (enter_pressed && is_sel)
                                            {
                                                triggered_action =
                                                    Some(CommandSearchAction::NavigateHome);
                                            }
                                        }
                                        if triggered_action.is_none() && show_fav {
                                            let enabled = active_server_id.is_some();
                                            let idx = if enabled {
                                                let i = row_cursor;
                                                row_cursor += 1;
                                                i
                                            } else {
                                                usize::MAX
                                            };
                                            let is_sel = enabled && state.selected_index == idx;
                                            if render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                regular::HEART,
                                                common::favorites(lang),
                                                &[],
                                                enabled,
                                            ) || (enter_pressed && is_sel)
                                            {
                                                triggered_action =
                                                    Some(CommandSearchAction::NavigateFavorites);
                                            }
                                        }
                                        if triggered_action.is_none() && show_fed {
                                            let enabled = !servers.is_empty();
                                            let idx = if enabled {
                                                let i = row_cursor;
                                                row_cursor += 1;
                                                i
                                            } else {
                                                usize::MAX
                                            };
                                            let is_sel = enabled && state.selected_index == idx;
                                            if render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                regular::INFINITY,
                                                common::federated(lang),
                                                &[],
                                                enabled,
                                            ) || (enter_pressed && is_sel)
                                            {
                                                triggered_action =
                                                    Some(CommandSearchAction::NavigateFederated);
                                            }
                                        }
                                        if triggered_action.is_none() && show_matrix_nav {
                                            if let Some(sid) = effective_server_id {
                                                let idx = row_cursor;
                                                row_cursor += 1;
                                                let is_sel = state.selected_index == idx;
                                                let tags = [RightTag::chip(
                                                    tr(lang, "筛选矩阵", "Matrix"),
                                                    is_sel,
                                                )];
                                                if render_cmd_row(
                                                    ui,
                                                    tokens,
                                                    idx,
                                                    &mut state.selected_index,
                                                    pointer_moved,
                                                    scroll_to_selected,
                                                    regular::SLIDERS_HORIZONTAL,
                                                    tr(
                                                        lang,
                                                        "在筛选矩阵中查看全部",
                                                        "Open in Search Matrix",
                                                    ),
                                                    &tags,
                                                    true,
                                                ) || (enter_pressed && is_sel)
                                                {
                                                    matrix_clicked = true;
                                                    triggered_action = Some(
                                                        CommandSearchAction::SubmitFullSearch {
                                                            server_id: sid.to_string(),
                                                            query: String::new(),
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    }

                                    // 5. Libraries
                                    if triggered_action.is_none() && !matching_views.is_empty() {
                                        if let Some(sid) = active_server_id {
                                            paint_section_header(
                                                ui,
                                                tokens,
                                                tr(lang, "当前服务器媒体库", "LIBRARIES"),
                                                Some(matching_views.len()),
                                            );
                                            for v in matching_views {
                                                let lib_id = v
                                                    .get("Id")
                                                    .and_then(|x| x.as_str())
                                                    .unwrap_or("")
                                                    .to_string();
                                                let lib_name = v
                                                    .get("Name")
                                                    .and_then(|x| x.as_str())
                                                    .unwrap_or("")
                                                    .to_string();
                                                let count_str = v
                                                    .get("ChildCount")
                                                    .and_then(|x| x.as_u64())
                                                    .filter(|&c| c > 0)
                                                    .map(|c| c.to_string());
                                                let idx = row_cursor;
                                                row_cursor += 1;
                                                let is_sel = state.selected_index == idx;
                                                let mut tags: Vec<RightTag<'_>> = Vec::new();
                                                if let Some(ref c) = count_str {
                                                    tags.push(RightTag::chip(c.as_str(), false));
                                                }
                                                if render_cmd_row(
                                                    ui,
                                                    tokens,
                                                    idx,
                                                    &mut state.selected_index,
                                                    pointer_moved,
                                                    scroll_to_selected,
                                                    regular::FOLDER,
                                                    &lib_name,
                                                    &tags,
                                                    true,
                                                ) || (enter_pressed && is_sel)
                                                {
                                                    triggered_action = Some(
                                                        CommandSearchAction::OpenLibrary {
                                                            server_id: sid.to_string(),
                                                            library_id: lib_id,
                                                            library_name: lib_name,
                                                        },
                                                    );
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    // 6. Switch Servers
                                    if triggered_action.is_none() && !matching_servers.is_empty() {
                                        paint_section_header(
                                            ui,
                                            tokens,
                                            tr(lang, "切换服务器", "SWITCH SERVER"),
                                            Some(matching_servers.len()),
                                        );
                                        for srv in matching_servers {
                                            let is_active_srv =
                                                active_server_id == Some(srv.id.as_str());
                                            let idx = row_cursor;
                                            row_cursor += 1;
                                            let is_sel = state.selected_index == idx;
                                            let mut tags: Vec<RightTag<'_>> = Vec::new();
                                            if is_active_srv {
                                                tags.push(RightTag::chip(
                                                    tr(lang, "当前", "Active"),
                                                    true,
                                                ));
                                            }
                                            if render_cmd_row(
                                                ui,
                                                tokens,
                                                idx,
                                                &mut state.selected_index,
                                                pointer_moved,
                                                scroll_to_selected,
                                                regular::HARD_DRIVES,
                                                &srv.name,
                                                &tags,
                                                true,
                                            ) || (enter_pressed && is_sel)
                                            {
                                                triggered_action = Some(
                                                    CommandSearchAction::SelectServer(srv.id.clone()),
                                                );
                                                break;
                                            }
                                        }
                                    }

                                    if trimmed.chars().count() >= 2
                                        && !state.loading
                                        && state.current_results.is_empty()
                                        && state.federated_results.is_empty()
                                    {
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            ui.add_space(8.0);
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "未找到直接匹配条目，按 Enter 在筛选矩阵中检索全部",
                                                    "No direct media matches — press Enter to open in Search Matrix",
                                                ))
                                                .size(12.0)
                                                .color(tokens.tertiary),
                                            );
                                        });
                                    }
                                });
                        });

                    hairline_separator(ui, tokens);

                    // Footer bar with tabular keyboard hints & "在筛选矩阵中查看全部" quick button
                    Frame::new()
                        .inner_margin(Margin::symmetric(16, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "↑↓ 选择  ·  ↵ 打开",
                                        "↑↓ Navigate  ·  ↵ Open",
                                    ))
                                    .font(mono_12())
                                    .color(tokens.tertiary),
                                );
                                if modal_w >= 460.0 {
                                    ui.label(
                                        RichText::new("Ctrl+K")
                                            .font(mono_12())
                                            .color(tokens.tertiary),
                                    );
                                }

                                if let Some(sid) = effective_server_id {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let btn = ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(tr(
                                                        lang,
                                                        "在筛选矩阵中查看全部",
                                                        "Open in Search Matrix",
                                                    ))
                                                    .font(mono_12())
                                                    .strong()
                                                    .color(tokens.primary),
                                                )
                                                .fill(tokens.surface)
                                                .stroke(Stroke::new(1.0, tokens.border))
                                                .corner_radius(CornerRadius::same(radii::SM as u8))
                                                .min_size(vec2(0.0, 24.0)),
                                            )
                                            .on_hover_cursor(CursorIcon::PointingHand);
                                        if btn.clicked() {
                                            matrix_clicked = true;
                                            triggered_action = Some(
                                                CommandSearchAction::SubmitFullSearch {
                                                    server_id: sid.to_string(),
                                                    query: trimmed.clone(),
                                                },
                                            );
                                        }
                                    });
                                }
                            });
                        });

                    if let Some(act) = triggered_action {
                        state.close();
                        state.open_in_search_matrix = matrix_clicked;
                        action = act;
                    }
                },
            );
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::store::PublicServerProfile;
    use crate::ui::theme::{ThemeMode, ThemeTokens};
    use egui::{Event, Key, Modifiers, RawInput};
    use serde_json::json;

    fn sample_servers() -> Vec<PublicServerProfile> {
        vec![
            PublicServerProfile {
                id: "srv-1".into(),
                name: "Home NAS".into(),
                url: "http://127.0.0.1:8096".into(),
                backup_urls: Vec::new(),
                username: "alex".into(),
                user_id: "u-1".into(),
                authenticated: true,
                device_id: "dev-1".into(),
                client_preset: "SenPlayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Windows".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: false,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            },
            PublicServerProfile {
                id: "srv-2".into(),
                name: "4K 原盘库".into(),
                url: "http://127.0.0.1:8097".into(),
                backup_urls: Vec::new(),
                username: String::new(),
                user_id: "u-2".into(),
                authenticated: true,
                device_id: "dev-2".into(),
                client_preset: "Yamby".into(),
                client_name: "Yamby".into(),
                device_name: "Windows".into(),
                client_version: "1.0.0".into(),
                user_agent: "Yamby/1.0.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: false,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            },
        ]
    }

    fn sample_views() -> Vec<Value> {
        vec![
            json!({ "Id": "lib-1", "Name": "电影", "ChildCount": 1428 }),
            json!({ "Id": "lib-2", "Name": "剧集", "ChildCount": 312 }),
        ]
    }

    fn sample_items() -> Vec<Value> {
        vec![
            json!({
                "Id": "m-1",
                "Name": "沙丘 2：超长标题测试在窄窗口下不会与右侧技术标签发生重叠",
                "Type": "Movie",
                "ProductionYear": 2024,
                "CommunityRating": 8.7,
                "MediaStreams": [
                    { "Type": "Video", "Width": 3840, "Height": 2160, "VideoRangeType": "DOVI" }
                ]
            }),
            json!({
                "Id": "e-1",
                "Name": "Arcane",
                "Type": "Episode",
                "ParentIndexNumber": 2,
                "IndexNumber": 5,
                "ProductionYear": 2024,
                "MediaStreams": [
                    { "Type": "Video", "Width": 1920, "Height": 1080, "VideoRangeType": "SDR" }
                ]
            }),
        ]
    }

    fn run_palette_pass(
        width: f32,
        height: f32,
        mode: ThemeMode,
        lang: UiLang,
        state: &mut CommandSearchState,
        events: Vec<Event>,
    ) -> (CommandSearchAction, Option<Rect>) {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(mode);
        let servers = sample_servers();
        let views = sample_views();
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))),
            events,
            ..Default::default()
        };

        let mut act = CommandSearchAction::None;
        let mut out = ctx.run_ui(raw, |ui| {
            act = render_command_search(
                ui.ctx(),
                &tokens,
                lang,
                state,
                &servers,
                Some("srv-1"),
                &views,
            );
        });
        out.textures_delta.clear();

        let modal_rect = ctx.memory(|m| {
            m.area_rect(Id::unique("cmd_search_window"))
        });
        (act, modal_rect)
    }

    #[test]
    fn palette_open_close_and_toggle_reset_state() {
        let mut st = CommandSearchState::default();
        assert!(!st.open);
        st.open_palette();
        assert!(st.open);
        assert!(st.focus_input);
        assert!(!st.open_in_search_matrix);

        st.query = "dune".into();
        st.selected_index = 3;
        st.open_in_search_matrix = true;
        st.toggle();
        assert!(!st.open);
        assert!(st.query.is_empty());
        assert_eq!(st.selected_index, 0);
        assert!(!st.open_in_search_matrix);
    }

    #[test]
    fn render_closed_palette_returns_none() {
        let mut st = CommandSearchState::default();
        let (act, _) = run_palette_pass(960.0, 620.0, ThemeMode::Dark, UiLang::Zh, &mut st, vec![]);
        assert!(matches!(act, CommandSearchAction::None));
    }

    #[test]
    fn escape_closes_palette() {
        let mut st = CommandSearchState::default();
        st.open_palette();
        let esc = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let (act, _) = run_palette_pass(960.0, 620.0, ThemeMode::Dark, UiLang::Zh, &mut st, vec![esc]);
        assert!(matches!(act, CommandSearchAction::Close));
        assert!(!st.open);
    }

    #[test]
    fn render_open_palette_dark_and_light_narrow_widths_no_overflow() {
        for &(w, h) in &[(420.0, 500.0), (840.0, 520.0), (960.0, 620.0), (1280.0, 800.0)] {
            for mode in [ThemeMode::Dark, ThemeMode::Light] {
                for lang in [UiLang::Zh, UiLang::En] {
                    let mut st = CommandSearchState::default();
                    st.open_palette();
                    st.query = "沙丘".into();
                    st.last_dispatched_query = "沙丘".into();
                    st.current_results = sample_items();
                    st.federated_results = vec![FederatedItem {
                        server_id: "srv-2".into(),
                        server_name: "4K 原盘库".into(),
                        item: json!({
                            "Id": "f-1",
                            "Name": "Interstellar",
                            "Type": "Movie",
                            "ProductionYear": 2014,
                            "MediaStreams": [
                                { "Type": "Video", "Width": 3840, "Height": 2160, "VideoRangeType": "HDR10" }
                            ]
                        }),
                    }];

                    let (act, modal_rect) = run_palette_pass(w, h, mode, lang, &mut st, vec![]);
                    assert!(matches!(act, CommandSearchAction::None));
                    assert!(st.open);
                    if let Some(mr) = modal_rect {
                        assert!(
                            mr.width() <= w && mr.height() <= h && mr.left() >= 0.0 && mr.right() <= w,
                            "modal rect {mr:?} overflowed viewport {w}x{h}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn enter_on_query_triggers_search_matrix_submission() {
        let mut st = CommandSearchState::default();
        st.open_palette();
        st.query = "Dune".into();
        st.last_dispatched_query = "Dune".into();

        let enter = Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let (act, _) = run_palette_pass(960.0, 620.0, ThemeMode::Dark, UiLang::Zh, &mut st, vec![enter]);
        match act {
            CommandSearchAction::SubmitFullSearch { server_id, query } => {
                assert_eq!(server_id, "srv-1");
                assert_eq!(query, "Dune");
            }
            other => panic!("expected SubmitFullSearch, got {other:?}"),
        }
        assert!(!st.open);
        assert!(st.open_in_search_matrix);
    }

    #[test]
    fn quality_and_metadata_extraction_handles_4k_dv_hdr_1080p() {
        let dv = json!({
            "Type": "Movie",
            "ProductionYear": 2024,
            "CommunityRating": 9.4,
            "MediaStreams": [
                { "Type": "Video", "Width": 3840, "Height": 2160, "VideoRangeType": "DOVI" }
            ]
        });
        assert_eq!(detect_quality_tag(&dv), Some("4K DV"));
        assert_eq!(
            format_item_type_tag(&dv, UiLang::En).as_deref(),
            Some("Movie")
        );
        assert_eq!(
            format_item_type_tag(&dv, UiLang::Zh).as_deref(),
            Some("电影")
        );
        assert_eq!(format_item_year_rating(&dv).as_deref(), Some("2024 · ★ 9.4"));

        let series = json!({ "Type": "Series" });
        assert_eq!(
            format_item_type_tag(&series, UiLang::Zh).as_deref(),
            Some("剧集")
        );
        assert_eq!(
            format_item_type_tag(&series, UiLang::En).as_deref(),
            Some("Series")
        );

        let hdr = json!({
            "Type": "Episode",
            "ParentIndexNumber": 2,
            "IndexNumber": 5,
            "MediaStreams": [
                { "Type": "Video", "Width": 3840, "Height": 2160, "VideoRange": "HDR10" }
            ]
        });
        assert_eq!(detect_quality_tag(&hdr), Some("4K HDR"));
        assert_eq!(
            format_item_type_tag(&hdr, UiLang::Zh).as_deref(),
            Some("S02E05")
        );

        let fhd = json!({
            "MediaSources": [
                { "MediaStreams": [{ "Type": "Video", "Width": 1920, "Height": 1080 }] }
            ]
        });
        assert_eq!(detect_quality_tag(&fhd), Some("1080P"));
    }

    #[test]
    fn rating_tag_is_never_truncated_at_standard_modal_width() {
        let ctx = egui::Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = sample_servers();
        let views = sample_views();
        let mut st = CommandSearchState::default();
        st.open_palette();
        st.query = "绝命毒师".into();
        st.last_dispatched_query = "绝命毒师".into();
        st.current_results = vec![json!({
            "Id": "s-1",
            "Name": "绝命毒师",
            "Type": "Series",
            "ProductionYear": 2008,
            "CommunityRating": 9.5,
        })];
        st.federated_results = vec![FederatedItem {
            server_id: "srv-2".into(),
            server_name: "UHD".into(),
            item: json!({
                "Id": "m-2",
                "Name": "绝命海拔",
                "Type": "Movie",
                "ProductionYear": 2015,
                "CommunityRating": 7.1,
                "MediaStreams": [
                    { "Type": "Video", "Width": 3840, "Height": 2160, "VideoRangeType": "HDR10" }
                ]
            }),
        }];

        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            let _ = render_command_search(
                ui.ctx(),
                &tokens,
                UiLang::Zh,
                &mut st,
                &servers,
                Some("srv-1"),
                &views,
            );
        });
        out.textures_delta.clear();
        // Second pass ensures ScrollArea / Area layout has settled.
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_command_search(
                ui.ctx(),
                &tokens,
                UiLang::Zh,
                &mut st,
                &servers,
                Some("srv-1"),
                &views,
            );
        });
        out.textures_delta.clear();

        fn collect_texts(shape: &egui::epaint::Shape, acc: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(ts) => acc.push(ts.galley.text().to_string()),
                egui::epaint::Shape::Vec(list) => {
                    for s in list {
                        collect_texts(s, acc);
                    }
                }
                _ => {}
            }
        }

        let mut texts = Vec::new();
        for clipped in &out.shapes {
            collect_texts(&clipped.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t == "2008 · ★ 9.5"),
            "expected full unclipped rating '2008 · ★ 9.5', got: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "2015 · ★ 7.1"),
            "expected full unclipped rating '2015 · ★ 7.1', got: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "剧集"),
            "expected localized '剧集' chip in Zh mode, got: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Series"),
            "English 'Series' chip should not leak in Zh mode: {texts:?}"
        );
    }
}
