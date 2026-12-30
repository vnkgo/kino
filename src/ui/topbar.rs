use crate::ui::glass_blur::{
    build_frosted_backdrop_shapes, paint_frosted_backdrop, paint_frosted_backdrop_ex,
    DEFAULT_GLASS_SATURATION,
};
use crate::ui::i18n::{tr, UiLang};
use crate::ui::theme::{radii, ThemeMode, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, frosted_glass_frame, hairline_separator, paint_icon, segmented_lang_control,
    theme_toggle_switch,
};
use egui::epaint::{CornerRadius, Shadow, Shape, Stroke, StrokeKind};
use egui::{
    Align, Align2, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin,
    Order, PointerButton, Rect, RichText, Sense, Ui, ViewportCommand, ViewportId, pos2, vec2,
};
use egui_phosphor::regular;

pub const TOPBAR_EXPANDED_HEIGHT: f32 = 52.0;
pub const TOPBAR_COLLAPSED_DRAG_HEIGHT: f32 = 10.0;

const CONTROL_HEIGHT: f32 = 32.0;
const WINDOW_CAPSULE_WIDTH: f32 = 128.0;
const THEME_TOGGLE_WIDTH: f32 = 54.0;
const LANG_CONTROL_WIDTH: f32 = 72.0;
const CIRCLE_BTN_SIZE: f32 = 32.0;
const RIGHT_CLUSTER_GAP: f32 = 6.0;
const LEFT_CLUSTER_GAP: f32 = 8.0;

#[derive(Debug, Clone, Default)]
pub struct TopbarState {
    pub can_go_back: bool,
    pub show_sidebar_toggle: bool,
    pub active_server_name: Option<String>,
    pub active_server_host: Option<String>,
    pub active_ping_ms: Option<u32>,
    pub mpv_available: bool,
    pub loading_home: bool,
    pub probing_latency: bool,
    pub is_maximized: bool,
    pub topbar_collapsed: bool,
    pub top_scrolled: bool,
    pub utility_popover_open: bool,
    pub sync_running: bool,
    pub sync_synced_count: usize,
    pub sync_total_count: usize,
    pub watch_sync_count: usize,
    pub from_cache: bool,
    pub lang: UiLang,
    pub theme: ThemeMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopbarAction {
    None,
    Back,
    ToggleSidebarDrawer,
    ToggleRoutePopover,
    ToggleUtilityPopover,
    CloseUtilityPopover,
    OpenCommandSearch,
    OpenLocalMedia,
    Refresh,
    SyncWatchNow,
    IncrementalSync,
    SetLang(UiLang),
    ToggleTheme,
    ToggleTopbarCollapsed,
    Minimize,
    ToggleMaximize,
    Close,
}

fn display_host(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = if lower.starts_with("https://") {
        &trimmed[8..]
    } else if lower.starts_with("http://") {
        &trimmed[7..]
    } else {
        trimmed
    };
    stripped.trim_end_matches('/').to_string()
}

fn capsule_shadow(tokens: &ThemeTokens) -> Shadow {
    let color = if tokens.mode.is_dark() {
        Color32::from_rgba_unmultiplied(0, 0, 0, 88)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 22)
    };
    Shadow {
        offset: [0, 2],
        blur: 8,
        spread: 0,
        color,
    }
}

fn paint_frosted_capsule(
    ui: &Ui,
    tokens: &ThemeTokens,
    rect: Rect,
    rounding: f32,
    tint: Color32,
    border_col: Color32,
) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }
    let r_u8 = rounding.round().clamp(0.0, 255.0) as u8;
    let cr = CornerRadius::same(r_u8);
    ui.painter().add(capsule_shadow(tokens).as_shape(rect, cr));
    paint_frosted_backdrop(
        ui,
        rect,
        rounding,
        tint,
        tokens.specular_rim,
        DEFAULT_GLASS_SATURATION,
        true,
    );
    ui.painter()
        .rect_stroke(rect, cr, Stroke::new(1.0, border_col), StrokeKind::Inside);
}

fn handle_drag_and_dblclick(ui: &Ui, rect: Rect, id: Id) -> bool {
    let drag_resp = ui.interact(rect, id, Sense::click_and_drag());
    if drag_resp.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    drag_resp.double_clicked()
}

fn topbar_circle_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    glyph: &str,
    active: bool,
    pulse_dot: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(CIRCLE_BTN_SIZE, CIRCLE_BTN_SIZE), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("circle_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let tint = if active {
            tokens.active_bg
        } else {
            tokens.capsule_tint.lerp_to_gamma(tokens.surface, hover_t)
        };
        let border = if active {
            tokens.primary
        } else {
            tokens.border.lerp_to_gamma(tokens.border_strong, hover_t)
        };
        paint_frosted_capsule(ui, tokens, rect, 16.0, tint, border);
        if hover_t > 0.01 && !active {
            ui.painter()
                .circle_filled(rect.center(), 15.0, tokens.hover_bg.gamma_multiply(hover_t));
        }
        let fg = if active {
            tokens.primary
        } else {
            tokens
                .text
                .gamma_multiply(0.88)
                .lerp_to_gamma(tokens.text, hover_t)
        };
        paint_icon(ui, rect.center(), glyph, 15.0, fg);

        if pulse_dot {
            let t = ui.input(|i| i.time) as f32;
            let pulse = 0.5 + 0.5 * (t * 4.0).sin();
            let dot_col = tokens.primary.gamma_multiply(0.50 + 0.50 * pulse);
            ui.painter()
                .circle_filled(pos2(rect.max.x - 6.5, rect.min.y + 6.5), 2.0, dot_col);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));
        }
    }

    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn capsule_icon_btn_at(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    rect: Rect,
    id_salt: &str,
    glyph: &str,
    hover_bg: Color32,
    hover_fg: Color32,
    tooltip: &str,
) -> bool {
    let id = ui.make_persistent_id(("topbar_win_cap_btn", id_salt));
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let hovered = resp.hovered();
    if ui.is_rect_visible(rect) {
        if hovered {
            ui.painter().circle_filled(rect.center(), 12.0, hover_bg);
        }
        let fg = if hovered {
            hover_fg
        } else {
            tokens.text.gamma_multiply(0.84)
        };
        paint_icon(ui, rect.center(), glyph, 13.0, fg);
    }
    resp.clicked()
}

fn render_window_capsule(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    collapsed: bool,
    is_maximized: bool,
) -> TopbarAction {
    let mut action = TopbarAction::None;
    let (rect, _) = ui.allocate_exact_size(
        vec2(WINDOW_CAPSULE_WIDTH, CONTROL_HEIGHT),
        Sense::hover(),
    );

    paint_frosted_capsule(
        ui,
        tokens,
        rect,
        16.0,
        tokens.capsule_tint,
        tokens.border,
    );

    let cy = rect.center().y;
    let btn_sz = vec2(26.0, 26.0);
    let caret_rect = Rect::from_center_size(pos2(rect.min.x + 19.5, cy), btn_sz);
    let div_x = rect.min.x + 36.0;
    let min_rect = Rect::from_center_size(pos2(rect.min.x + 52.5, cy), btn_sz);
    let max_rect = Rect::from_center_size(pos2(rect.min.x + 80.5, cy), btn_sz);
    let close_rect = Rect::from_center_size(pos2(rect.min.x + 108.5, cy), btn_sz);

    let collapse_glyph = if collapsed {
        regular::CARET_DOWN
    } else {
        regular::CARET_UP
    };
    let collapse_tip = if collapsed {
        tr(
            lang,
            "展开顶栏（Ctrl+K 搜索随时可用）",
            "Expand top bar (Ctrl+K search stays active)",
        )
    } else {
        tr(
            lang,
            "收起顶栏（沉浸海报模式）",
            "Collapse top bar (immersive hero mode)",
        )
    };
    if capsule_icon_btn_at(
        ui,
        tokens,
        caret_rect,
        "collapse",
        collapse_glyph,
        tokens.hover_bg,
        tokens.text,
        collapse_tip,
    ) {
        action = TopbarAction::ToggleTopbarCollapsed;
    }

    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [pos2(div_x, cy - 7.0), pos2(div_x, cy + 7.0)],
            Stroke::new(1.0, tokens.border),
        );
    }

    if capsule_icon_btn_at(
        ui,
        tokens,
        min_rect,
        "minimize",
        regular::MINUS,
        tokens.hover_bg,
        tokens.text,
        tr(lang, "最小化", "Minimize"),
    ) {
        action = TopbarAction::Minimize;
    }

    let max_glyph = if is_maximized {
        regular::COPY
    } else {
        regular::SQUARE
    };
    let max_tip = if is_maximized {
        tr(lang, "向下还原", "Restore")
    } else {
        tr(lang, "最大化", "Maximize")
    };
    if capsule_icon_btn_at(
        ui,
        tokens,
        max_rect,
        "maximize",
        max_glyph,
        tokens.hover_bg,
        tokens.text,
        max_tip,
    ) {
        action = TopbarAction::ToggleMaximize;
    }

    if capsule_icon_btn_at(
        ui,
        tokens,
        close_rect,
        "close",
        regular::X,
        tokens.danger,
        Color32::WHITE,
        tr(lang, "关闭", "Close"),
    ) {
        action = TopbarAction::Close;
    }

    action
}

struct RoutePillLayout {
    name_galley: std::sync::Arc<egui::Galley>,
    width: f32,
}

fn measure_route_pill(ui: &Ui, tokens: &ThemeTokens, srv_name: &str) -> RoutePillLayout {
    let mut name_job = egui::text::LayoutJob::simple_singleline(
        srv_name.to_string(),
        FontId::proportional(12.5),
        tokens.text,
    );
    name_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(145.0);
    let name_galley = ui.painter().layout_job(name_job);

    // Left pad 12 + dot(8) + gap(8) + name + right pad 12
    let width = (12.0 + 8.0 + 8.0 + name_galley.size().x + 12.0).ceil();

    RoutePillLayout { name_galley, width }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
struct TopbarLayoutMetrics {
    left_w: f32,
    right_w: f32,
    avail_center: f32,
    search_w: f32,
    search_x: f32,
    show_kbd: bool,
}

fn compute_topbar_metrics(
    inner_rect: Rect,
    left_prefix_w: f32,
    route_w: f32,
) -> TopbarLayoutMetrics {
    let right_w = WINDOW_CAPSULE_WIDTH
        + RIGHT_CLUSTER_GAP
        + THEME_TOGGLE_WIDTH
        + RIGHT_CLUSTER_GAP
        + LANG_CONTROL_WIDTH
        + RIGHT_CLUSTER_GAP
        + CIRCLE_BTN_SIZE;

    let left_w = left_prefix_w + route_w;
    let avail_center = (inner_rect.width() - left_w - right_w - 16.0).max(0.0);
    let search_w = avail_center.min(440.0);
    let min_x = inner_rect.min.x + left_w + 8.0;
    let max_x = (inner_rect.max.x - right_w - 8.0 - search_w).max(min_x);
    let search_x = (inner_rect.center().x - search_w * 0.5).clamp(min_x, max_x);
    let show_kbd = search_w >= 175.0;

    TopbarLayoutMetrics {
        left_w,
        right_w,
        avail_center,
        search_w,
        search_x,
        show_kbd,
    }
}

fn utility_action_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: &str,
    glyph: &str,
    label: &str,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let id = ui.make_persistent_id(("topbar_utility_action_row", id_salt));
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(id, hovered, 0.12));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if hover_t > 0.01 {
            p.rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface_high.gamma_multiply(hover_t),
            );
        }
        let icon_col = tokens.muted.lerp_to_gamma(tokens.primary, hover_t);
        let text_col = tokens
            .text
            .gamma_multiply(0.90)
            .lerp_to_gamma(tokens.text, hover_t);
        paint_icon(ui, pos2(rect.min.x + 14.0, rect.center().y), glyph, 15.0, icon_col);

        let text_rect = Rect::from_min_max(
            pos2(rect.min.x + 30.0, rect.min.y),
            pos2((rect.max.x - 8.0).max(rect.min.x + 40.0), rect.max.y),
        );
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        child_ui.add(
            egui::Label::new(RichText::new(label).size(12.5).color(text_col))
                .truncate()
                .selectable(false),
        );
    }

    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn render_utility_popover(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    state: &TopbarState,
    anchor_right_x: f32,
    anchor_top_y: f32,
    has_server: bool,
) -> TopbarAction {
    let current_frame = ctx.cumulative_pass_nr();
    let opened_frame = ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with(
            Id::unique("topbar_utility_opened_frame"),
            || current_frame,
        )
    });
    let just_opened = current_frame <= opened_frame.saturating_add(1);

    let mut action = TopbarAction::None;
    let content_rect = ctx.content_rect();
    let pop_w = 276.0_f32.min((content_rect.width() - 16.0).max(240.0));
    let clamped_x = (anchor_right_x - pop_w).clamp(
        content_rect.min.x + 8.0,
        (content_rect.max.x - pop_w - 8.0).max(content_rect.min.x + 8.0),
    );
    let clamped_y = anchor_top_y.clamp(
        content_rect.min.y + 8.0,
        (content_rect.max.y - 220.0).max(content_rect.min.y + 8.0),
    );

    let ping_val = match state.active_ping_ms {
        Some(ms) => format!("{ms}ms"),
        None => "N/A".to_string(),
    };
    let ping_text = format!("{} {ping_val}", tr(state.lang, "延迟", "Ping"));
    let mpv_status = if state.mpv_available {
        tr(state.lang, "MPV D3D11 就绪", "MPV D3D11 Ready")
    } else {
        tr(state.lang, "缺少 mpv.exe", "mpv.exe Missing")
    };
    let mpv_col = if state.mpv_available {
        tokens.success
    } else {
        tokens.danger
    };
    let catalog_text = if state.sync_running {
        if state.sync_total_count > 0 {
            match state.lang {
                UiLang::Zh => format!("增量同步 {}/{}", state.sync_synced_count, state.sync_total_count),
                UiLang::En => format!("Syncing {}/{}", state.sync_synced_count, state.sync_total_count),
            }
        } else {
            match state.lang {
                UiLang::Zh => format!("增量同步 {}/{}", state.sync_synced_count, state.sync_synced_count),
                UiLang::En => format!("Syncing {}", state.sync_synced_count),
            }
        }
    } else {
        match state.lang {
            UiLang::Zh => format!("已缓存 {} 条", state.sync_synced_count),
            UiLang::En => format!("Cached {}", state.sync_synced_count),
        }
    };
    let watch_sync_text = match state.lang {
        UiLang::Zh => format!("跨端已同步 {} 条", state.watch_sync_count),
        UiLang::En => format!("Synced {}", state.watch_sync_count),
    };

    let on_opaque_canvas = ctx.viewport_id() == ViewportId::ROOT;
    let area_resp = Area::new(Id::unique("topbar_utility_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos2(clamped_x, clamped_y))
        .show(ctx, |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
                        ui.set_width((pop_w - 28.0).max(212.0));
                        ui.spacing_mut().item_spacing.y = 8.0;

                        ui.label(
                            RichText::new(tr(state.lang, "引擎与同步状态", "Engine & Sync Status"))
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .strong()
                                .color(tokens.muted),
                        );

                        Frame::new()
                            .fill(tokens.surface)
                            .stroke(Stroke::new(1.0, tokens.border))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 5.0;

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&ping_text)
                                            .font(FontId::new(11.5, FontFamily::Monospace))
                                            .strong()
                                            .color(tokens.text),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(mpv_status)
                                                .font(FontId::new(11.0, FontFamily::Monospace))
                                                .color(mpv_col),
                                        );
                                    });
                                });

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(tr(state.lang, "片库缓存", "Catalog"))
                                            .size(11.5)
                                            .color(tokens.muted),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(&catalog_text)
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(if state.sync_running {
                                                    tokens.primary
                                                } else {
                                                    tokens.text
                                                }),
                                        );
                                    });
                                });

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(tr(state.lang, "观看同步", "Watch Sync"))
                                            .size(11.5)
                                            .color(tokens.muted),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(&watch_sync_text)
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(tokens.text),
                                        );
                                    });
                                });
                            });

                        hairline_separator(ui, tokens);

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;

                            if utility_action_row(
                                ui,
                                tokens,
                                "open_local",
                                regular::HARD_DRIVE,
                                tr(
                                    state.lang,
                                    "打开本地 / SMB 视频或原盘",
                                    "Open local / SMB video or disc",
                                ),
                            ) {
                                action = TopbarAction::OpenLocalMedia;
                            }

                            if utility_action_row(
                                ui,
                                tokens,
                                "refresh",
                                regular::ARROWS_CLOCKWISE,
                                tr(state.lang, "刷新延迟与首页数据", "Refresh latency & home"),
                            ) {
                                action = TopbarAction::Refresh;
                            }

                            if utility_action_row(
                                ui,
                                tokens,
                                "sync_watch",
                                regular::CLOUD_ARROW_UP,
                                tr(state.lang, "同步跨端观看进度", "Sync watch history"),
                            ) {
                                action = TopbarAction::SyncWatchNow;
                            }

                            if has_server
                                && utility_action_row(
                                    ui,
                                    tokens,
                                    "incremental_sync",
                                    regular::DATABASE,
                                    tr(state.lang, "触发片库增量同步", "Incremental catalog sync"),
                                )
                            {
                                action = TopbarAction::IncrementalSync;
                            }
                        });
                    });
                },
            );
        });

    if action == TopbarAction::None {
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        if esc || (!just_opened && area_resp.response.clicked_elsewhere()) {
            action = TopbarAction::CloseUtilityPopover;
        }
    }

    action
}

/// Render the custom frameless CinePulse titlebar.
/// - When `topbar_collapsed == false`: draws an integrated 52px bar inside `canvas_rect`.
/// - When `topbar_collapsed == true`: draws a 10px invisible drag strip + floating top-right capsule.
pub fn render_topbar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &TopbarState,
    canvas_rect: Rect,
) -> TopbarAction {
    if state.topbar_collapsed {
        ui.ctx().data_mut(|d| {
            d.remove::<u64>(Id::unique("topbar_utility_opened_frame"));
        });
        let mut action = TopbarAction::None;

        let strip_rect = Rect::from_min_size(
            canvas_rect.min,
            vec2(
                (canvas_rect.width() - WINDOW_CAPSULE_WIDTH - 20.0).max(60.0),
                TOPBAR_COLLAPSED_DRAG_HEIGHT,
            ),
        );
        Area::new(Id::unique("topbar_collapsed_drag_strip"))
            .order(Order::Foreground)
            .fixed_pos(strip_rect.min)
            .show(ui.ctx(), |ui| {
                let (r, _) = ui.allocate_exact_size(strip_rect.size(), Sense::hover());
                if handle_drag_and_dblclick(ui, r, Id::unique("topbar_collapsed_drag_area")) {
                    action = TopbarAction::ToggleMaximize;
                }
            });

        let capsule_pos = pos2(
            canvas_rect.max.x - WINDOW_CAPSULE_WIDTH - 12.0,
            canvas_rect.min.y + 8.0,
        );
        Area::new(Id::unique("topbar_collapsed_capsule"))
            .order(Order::Foreground)
            .fixed_pos(capsule_pos)
            .show(ui.ctx(), |ui| {
                let cap_act = render_window_capsule(
                    ui,
                    tokens,
                    state.lang,
                    true,
                    state.is_maximized,
                );
                if cap_act != TopbarAction::None {
                    action = cap_act;
                }
            });

        return action;
    }

    let mut action = TopbarAction::None;
    let bar_rect = Rect::from_min_size(
        canvas_rect.min,
        vec2(canvas_rect.width(), TOPBAR_EXPANDED_HEIGHT),
    );

    if state.top_scrolled {
        paint_frosted_backdrop_ex(
            ui,
            bar_rect,
            0.0,
            tokens.topbar_frosted_tint,
            18.0,
            Color32::TRANSPARENT,
            DEFAULT_GLASS_SATURATION,
            true,
        );
    }

    if handle_drag_and_dblclick(ui, bar_rect, Id::unique("topbar_drag_bg")) {
        action = TopbarAction::ToggleMaximize;
    }

    let inner_rect = bar_rect.shrink2(vec2(18.0, 10.0));
    let has_server = state.active_server_name.is_some();
    let toggle_w = if state.show_sidebar_toggle {
        CIRCLE_BTN_SIZE
            + if state.can_go_back || has_server {
                LEFT_CLUSTER_GAP
            } else {
                0.0
            }
    } else {
        0.0
    };
    let back_w = if state.can_go_back {
        CIRCLE_BTN_SIZE + if has_server { LEFT_CLUSTER_GAP } else { 0.0 }
    } else {
        0.0
    };
    let left_prefix_w = toggle_w + back_w;

    let route_layout = state
        .active_server_name
        .as_deref()
        .map(|srv_name| measure_route_pill(ui, tokens, srv_name));
    let route_w = route_layout.as_ref().map(|l| l.width).unwrap_or(0.0);

    let metrics = compute_topbar_metrics(inner_rect, left_prefix_w, route_w);

    // 1. Left Cluster: Conditional Drawer Toggle + Back Button + Server Route Pill
    if metrics.left_w > 0.0 {
        let left_rect = Rect::from_min_size(
            inner_rect.min,
            vec2(metrics.left_w, CONTROL_HEIGHT),
        );
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        left_ui.spacing_mut().item_spacing.x = LEFT_CLUSTER_GAP;

        if state.show_sidebar_toggle
            && topbar_circle_button(
                &mut left_ui,
                tokens,
                regular::LIST,
                false,
                false,
                tr(state.lang, "打开导航菜单", "Toggle navigation drawer"),
            )
            .clicked()
        {
            action = TopbarAction::ToggleSidebarDrawer;
        }

        if state.can_go_back
            && topbar_circle_button(
                &mut left_ui,
                tokens,
                regular::ARROW_LEFT,
                false,
                false,
                tr(state.lang, "返回", "Back"),
            )
            .clicked()
        {
            action = TopbarAction::Back;
        }

        if let (Some(srv_name), Some(layout)) =
            (state.active_server_name.as_deref(), route_layout)
        {
            let (pill_rect, pill_resp) =
                left_ui.allocate_exact_size(vec2(layout.width, CONTROL_HEIGHT), Sense::click());
            let hovered = pill_resp.hovered();
            let hover_t = ease_out_cubic(left_ui.ctx().animate_bool_with_time(
                pill_resp.id.with("route_pill_hover"),
                hovered,
                0.12,
            ));

            if left_ui.is_rect_visible(pill_rect) {
                let border = tokens.border.lerp_to_gamma(tokens.border_strong, hover_t);
                paint_frosted_capsule(
                    &left_ui,
                    tokens,
                    pill_rect,
                    16.0,
                    tokens.capsule_tint,
                    border,
                );
                if hover_t > 0.01 {
                    left_ui.painter().rect_filled(
                        pill_rect,
                        CornerRadius::same(16),
                        tokens.hover_bg.gamma_multiply(hover_t),
                    );
                }

                let cy = pill_rect.center().y;
                let mut cursor_x = pill_rect.min.x + 12.0;
                left_ui
                    .painter()
                    .circle_filled(pos2(cursor_x + 4.0, cy), 4.0, tokens.primary);
                cursor_x += 8.0 + 8.0;

                let name_pos = pos2(cursor_x, cy - layout.name_galley.size().y * 0.5);
                left_ui
                    .painter()
                    .galley(name_pos, layout.name_galley, tokens.text);
            }

            let route_tip = match (&state.active_server_host, state.active_ping_ms) {
                (Some(h), Some(ms)) if !h.is_empty() => format!(
                    "{} · {} · {} · {ms} ms",
                    srv_name,
                    tr(state.lang, "切换线路 / 测速", "Switch route / Ping"),
                    display_host(h)
                ),
                _ => tr(state.lang, "切换线路 / 测速", "Switch route / Ping").to_string(),
            };
            if pill_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(route_tip)
                .clicked()
            {
                action = TopbarAction::ToggleRoutePopover;
            }
        }
    }

    // 2. Center Cluster: Responsive Frosted Search Pill
    if metrics.search_w >= 48.0 {
        let search_rect = Rect::from_min_size(
            pos2(metrics.search_x, inner_rect.min.y),
            vec2(metrics.search_w, CONTROL_HEIGHT),
        );
        let search_id = ui.make_persistent_id("topbar_search_pill");
        let search_resp = ui
            .interact(search_rect, search_id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let hovered = search_resp.hovered();
        let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
            search_id.with("hover"),
            hovered,
            0.12,
        ));

        if ui.is_rect_visible(search_rect) {
            let border = tokens.border.lerp_to_gamma(tokens.primary, hover_t);
            paint_frosted_capsule(
                ui,
                tokens,
                search_rect,
                16.0,
                tokens.capsule_tint,
                border,
            );
            if hover_t > 0.01 {
                ui.painter().rect_filled(
                    search_rect,
                    CornerRadius::same(16),
                    tokens.hover_bg.gamma_multiply(hover_t),
                );
            }

            let cy = search_rect.center().y;
            paint_icon(
                ui,
                pos2(search_rect.min.x + 16.0, cy),
                regular::MAGNIFYING_GLASS,
                14.5,
                tokens.muted,
            );

            let right_text_limit = if metrics.show_kbd {
                let kbd_w = 46.0;
                let kbd_rect = Rect::from_min_size(
                    pos2(search_rect.max.x - kbd_w - 7.0, cy - 10.0),
                    vec2(kbd_w, 20.0),
                );
                ui.painter()
                    .rect_filled(kbd_rect, CornerRadius::same(6), tokens.surface_highest);
                ui.painter().text(
                    kbd_rect.center(),
                    Align2::CENTER_CENTER,
                    "Ctrl+K",
                    FontId::monospace(9.5),
                    tokens.muted,
                );
                kbd_rect.min.x - 8.0
            } else {
                search_rect.max.x - 12.0
            };

            let viewport_w = ui.ctx().content_rect().width();
            let placeholder = if viewport_w >= 1120.0 && metrics.search_w >= 210.0 {
                tr(
                    state.lang,
                    "搜索影片、剧集、演员…",
                    "Search movies, shows, cast…",
                )
            } else {
                tr(state.lang, "搜电影", "Search movies")
            };

            let max_hint_w = (right_text_limit - (search_rect.min.x + 32.0)).max(12.0);
            let mut hint_job = egui::text::LayoutJob::simple_singleline(
                placeholder.to_string(),
                FontId::proportional(13.0),
                tokens.muted,
            );
            hint_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_hint_w);
            let hint_galley = ui.painter().layout_job(hint_job);
            ui.painter().galley(
                pos2(search_rect.min.x + 32.0, cy - hint_galley.size().y * 0.5),
                hint_galley,
                tokens.muted,
            );
        }

        if search_resp.clicked() {
            action = TopbarAction::OpenCommandSearch;
        }
    }

    // 3. Right Cluster (right-to-left, strictly bounded within right_w)
    let right_rect = Rect::from_min_size(
        pos2(inner_rect.max.x - metrics.right_w, inner_rect.min.y),
        vec2(metrics.right_w, CONTROL_HEIGHT),
    );
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_rect)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right_ui.spacing_mut().item_spacing.x = RIGHT_CLUSTER_GAP;

    // (1) Window Control Capsule [ ⌃ | — □ × ]
    let cap_act = render_window_capsule(
        &mut right_ui,
        tokens,
        state.lang,
        false,
        state.is_maximized,
    );
    if cap_act != TopbarAction::None {
        action = cap_act;
    }

    // (2) Pill Theme Toggle (54x28 centered vertically in 32px slot) + soft shadow
    let toggle_clicked = right_ui
        .allocate_ui_with_layout(
            vec2(THEME_TOGGLE_WIDTH, CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                let bg_idx = ui.painter().add(Shape::Noop);
                let clicked = theme_toggle_switch(ui, tokens, state.theme);
                let r = ui.min_rect();
                if r.is_positive() && ui.is_rect_visible(r) {
                    ui.painter().set(
                        bg_idx,
                        capsule_shadow(tokens).as_shape(r, CornerRadius::same(14)),
                    );
                }
                clicked
            },
        )
        .inner;
    if toggle_clicked {
        action = TopbarAction::ToggleTheme;
    }

    // (3) [ 中 | EN ] Segmented Language Control (72x32) + frosted backdrop & soft shadow
    let next_lang = right_ui
        .allocate_ui_with_layout(
            vec2(LANG_CONTROL_WIDTH, CONTROL_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                let bg_idx = ui.painter().add(Shape::Noop);
                let switched = segmented_lang_control(ui, tokens, state.lang);
                let r = ui.min_rect();
                if r.is_positive() && ui.is_rect_visible(r) {
                    let mut shapes: Vec<Shape> = vec![Shape::from(
                        capsule_shadow(tokens).as_shape(r, CornerRadius::same(16)),
                    )];
                    shapes.extend(build_frosted_backdrop_shapes(
                        ui,
                        r,
                        16.0,
                        Color32::TRANSPARENT,
                        24.0,
                        tokens.specular_rim,
                        DEFAULT_GLASS_SATURATION,
                        true,
                    ));
                    ui.painter().set(bg_idx, Shape::Vec(shapes));
                }
                switched
            },
        )
        .inner;
    if let Some(next_lang) = next_lang {
        action = TopbarAction::SetLang(next_lang);
    }

    // (4) Compact Utility & Status Circle Button (32x32 DOTS_THREE)
    let is_busy = state.loading_home || state.probing_latency || state.sync_running;
    let utility_resp = topbar_circle_button(
        &mut right_ui,
        tokens,
        regular::DOTS_THREE,
        state.utility_popover_open,
        is_busy,
        tr(state.lang, "状态与快捷操作", "Status & quick actions"),
    );
    let utility_btn_rect = utility_resp.rect;
    if utility_resp.clicked() {
        action = TopbarAction::ToggleUtilityPopover;
    }

    if state.utility_popover_open {
        let pop_act = render_utility_popover(
            ui.ctx(),
            tokens,
            state,
            utility_btn_rect.max.x,
            bar_rect.max.y + 4.0,
            has_server,
        );
        if pop_act != TopbarAction::None && action == TopbarAction::None {
            action = pop_act;
        }
    } else {
        ui.ctx().data_mut(|d| {
            d.remove::<u64>(Id::unique("topbar_utility_opened_frame"));
        });
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Context;

    fn collect_text_shapes_with_rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(Rect, String)>) {
            match shape {
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                egui::epaint::Shape::Text(ts) => {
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

    #[test]
    fn four_digit_latency_pill_grows_without_overlapping_drive_or_search() {
        let ctx = Context::default();
        crate::ui::fonts::install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let state_closed = TopbarState {
            can_go_back: true,
            active_server_name: Some("UHD".into()),
            active_server_host: Some("https://media.example.invalid".into()),
            active_ping_ms: Some(1411),
            mpv_available: true,
            sync_running: false,
            sync_synced_count: 320,
            watch_sync_count: 14,
            lang: UiLang::Zh,
            theme: ThemeMode::Dark,
            ..Default::default()
        };
        let state_open = TopbarState {
            utility_popover_open: true,
            ..state_closed.clone()
        };

        let canvas_rect = Rect::from_min_size(pos2(240.0, 0.0), vec2(1040.0, 720.0));
        let bar_rect = Rect::from_min_size(
            canvas_rect.min,
            vec2(canvas_rect.width(), TOPBAR_EXPANDED_HEIGHT),
        );
        let inner_rect = bar_rect.shrink2(vec2(18.0, 10.0));
        let mut metrics_out = None;
        let mut closed_out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let route = measure_route_pill(ui, &tokens, "UHD");
                let m = compute_topbar_metrics(
                    inner_rect,
                    CIRCLE_BTN_SIZE + LEFT_CLUSTER_GAP,
                    route.width,
                );
                metrics_out = Some(m);
                let _ = render_topbar(ui, &tokens, &state_closed, canvas_rect);
            },
        );
        closed_out.textures_delta.clear();

        let m = metrics_out.unwrap();
        let utility_min_x = inner_rect.max.x - m.right_w;
        assert!(
            m.search_x + m.search_w + 8.0 <= utility_min_x + 0.01,
            "search pill collided with compact right cluster"
        );

        let closed_texts = collect_text_shapes_with_rects(&closed_out.shapes);
        assert!(
            !closed_texts.iter().any(|(_, t)| t.contains("1411ms")),
            "persistent topbar must not show telemetry pill when utility popover is closed"
        );
        assert!(
            !closed_texts.iter().any(|(_, t)| t.contains("media.example.invalid")),
            "persistent route pill must not show raw server host"
        );

        // Open utility popover and verify 1411ms + MPV status render cleanly without overlap
        for t in [0.05, 0.10] {
            let mut open_out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_topbar(ui, &tokens, &state_open, canvas_rect);
                },
            );
            open_out.textures_delta.clear();
            if t >= 0.09 {
                let open_texts = collect_text_shapes_with_rects(&open_out.shapes);
                let ping_r = open_texts
                    .iter()
                    .find(|(_, t)| t == "延迟 1411ms")
                    .map(|(r, _)| *r)
                    .expect("utility popover must render 延迟 1411ms");
                let mpv_r = open_texts
                    .iter()
                    .find(|(_, t)| t == "MPV D3D11 就绪")
                    .map(|(r, _)| *r)
                    .expect("utility popover must render MPV D3D11 就绪");
                assert!(
                    ping_r.max.x < mpv_r.min.x,
                    "1411ms ({ping_r:?}) overlapped MPV status ({mpv_r:?})"
                );
            }
        }
    }

    #[test]
    fn lang_control_and_theme_toggle_and_min_width_960_have_zero_overlap() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Light);
        let state = TopbarState {
            can_go_back: true,
            show_sidebar_toggle: true,
            active_server_name: Some("UHD".into()),
            active_server_host: Some("https://stream.example.invalid".into()),
            active_ping_ms: Some(1411),
            mpv_available: true,
            top_scrolled: true,
            lang: UiLang::Zh,
            theme: ThemeMode::Light,
            ..Default::default()
        };

        // 960px total window width minus 60px collapsed rail => 900px canvas width
        let canvas_rect = Rect::from_min_size(pos2(60.0, 0.0), vec2(900.0, 620.0));
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
            ..Default::default()
        };

        let mut metrics_out = None;
        let mut out = ctx.run_ui(raw, |ui| {
            let bar_rect = Rect::from_min_size(
                canvas_rect.min,
                vec2(canvas_rect.width(), TOPBAR_EXPANDED_HEIGHT),
            );
            let inner_rect = bar_rect.shrink2(vec2(18.0, 10.0));
            let route = measure_route_pill(ui, &tokens, "UHD");
            let left_prefix_w = (CIRCLE_BTN_SIZE + LEFT_CLUSTER_GAP) * 2.0;
            let m = compute_topbar_metrics(inner_rect, left_prefix_w, route.width);
            metrics_out = Some((inner_rect, m));
            let _ = render_topbar(ui, &tokens, &state, canvas_rect);
        });
        out.textures_delta.clear();

        let (inner_rect, m) = metrics_out.unwrap();
        assert!(
            m.search_w <= m.avail_center + 0.01,
            "search_w ({}) exceeded avail_center ({})",
            m.search_w,
            m.avail_center
        );
        assert!(
            m.search_x >= inner_rect.min.x + m.left_w + 7.9,
            "search pill overlapped left cluster: search_x={}, left_end={}",
            m.search_x,
            inner_rect.min.x + m.left_w
        );
        assert!(
            m.search_x + m.search_w <= inner_rect.max.x - m.right_w - 7.9,
            "search pill overlapped right cluster: search_end={}, right_start={}",
            m.search_x + m.search_w,
            inner_rect.max.x - m.right_w
        );

        let right_end = inner_rect.max.x;
        let win_min_x = right_end - WINDOW_CAPSULE_WIDTH;
        let theme_max_x = win_min_x - RIGHT_CLUSTER_GAP;
        let theme_min_x = theme_max_x - THEME_TOGGLE_WIDTH;
        let lang_max_x = theme_min_x - RIGHT_CLUSTER_GAP;
        let lang_min_x = lang_max_x - LANG_CONTROL_WIDTH;
        let util_max_x = lang_min_x - RIGHT_CLUSTER_GAP;
        let util_min_x = util_max_x - CIRCLE_BTN_SIZE;
        assert!(lang_max_x <= theme_min_x - 5.9);
        assert!(util_max_x <= lang_min_x - 5.9);
        assert!(util_min_x > inner_rect.min.x + m.left_w);
    }

    #[test]
    fn utility_popover_opens_dismisses_and_emits_actions() {
        let ctx = Context::default();
        crate::ui::fonts::install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = TopbarState {
            active_server_name: Some("UHD".into()),
            active_ping_ms: Some(42),
            mpv_available: true,
            sync_running: true,
            sync_synced_count: 120,
            sync_total_count: 480,
            watch_sync_count: 9,
            lang: UiLang::Zh,
            theme: ThemeMode::Dark,
            ..Default::default()
        };
        let canvas_rect = Rect::from_min_size(pos2(240.0, 0.0), vec2(1040.0, 720.0));
        // Right cluster DOTS_THREE center x:
        // inner_rect.max.x = 1280 - 18 = 1262.0
        // right_w = 128 + 6 + 54 + 6 + 72 + 6 + 32 = 304.0
        // util_btn_min_x = 1262 - 304 = 958.0 -> center = (974.0, 26.0)
        let util_pos = pos2(974.0, 26.0);

        let mut out0 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_topbar(ui, &tokens, &state, canvas_rect);
            },
        );
        out0.textures_delta.clear();

        // Click DOTS_THREE -> ToggleUtilityPopover
        let mut toggle_act = TopbarAction::None;
        for (t, pressed) in [(0.05, true), (0.10, false)] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(util_pos),
                        egui::Event::PointerButton {
                            pos: util_pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let a = render_topbar(ui, &tokens, &state, canvas_rect);
                    if a != TopbarAction::None {
                        toggle_act = a;
                    }
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(toggle_act, TopbarAction::ToggleUtilityPopover);

        // Open popover and verify sync readouts + action rows
        state.utility_popover_open = true;
        let mut open_shapes = Vec::new();
        for t in [0.15, 0.20, 0.25] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_topbar(ui, &tokens, &state, canvas_rect);
                },
            );
            out.textures_delta.clear();
            open_shapes = out.shapes;
        }
        let texts = collect_text_shapes_with_rects(&open_shapes);
        assert!(texts.iter().any(|(_, t)| t == "增量同步 120/480"));
        assert!(texts.iter().any(|(_, t)| t == "跨端已同步 9 条"));

        let sync_watch_pos = texts
            .iter()
            .find(|(_, t)| t == "同步跨端观看进度")
            .map(|(r, _)| r.center())
            .expect("SyncWatchNow action row rendered");

        let mut row_act = TopbarAction::None;
        for (t, pressed) in [(0.30, true), (0.35, false)] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(sync_watch_pos),
                        egui::Event::PointerButton {
                            pos: sync_watch_pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let a = render_topbar(ui, &tokens, &state, canvas_rect);
                    if a != TopbarAction::None {
                        row_act = a;
                    }
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(row_act, TopbarAction::SyncWatchNow);

        // Escape dismisses utility popover
        let mut esc_act = TopbarAction::None;
        let mut out_esc = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(0.40),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| {
                esc_act = render_topbar(ui, &tokens, &state, canvas_rect);
            },
        );
        out_esc.textures_delta.clear();
        assert_eq!(esc_act, TopbarAction::CloseUtilityPopover);

        // Clicking elsewhere after opening frame dismisses utility popover
        let mut click_away_act = TopbarAction::None;
        let outside_pos = pos2(400.0, 400.0);
        for (t, pressed) in [(0.45, true), (0.50, false)] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(outside_pos),
                        egui::Event::PointerButton {
                            pos: outside_pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let a = render_topbar(ui, &tokens, &state, canvas_rect);
                    if a != TopbarAction::None {
                        click_away_act = a;
                    }
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(click_away_act, TopbarAction::CloseUtilityPopover);
    }

    #[test]
    fn sidebar_toggle_button_renders_and_emits_action() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let state = TopbarState {
            can_go_back: false,
            show_sidebar_toggle: true,
            active_server_name: Some("Home".into()),
            mpv_available: true,
            lang: UiLang::Zh,
            theme: ThemeMode::Dark,
            ..Default::default()
        };
        let canvas_rect = Rect::from_min_size(pos2(60.0, 0.0), vec2(900.0, 620.0));
        // Toggle button sits at inner_rect.min (60+18, 10) size 32x32 -> center (94, 26)
        let toggle_pos = pos2(94.0, 26.0);

        // Warm-up frame so egui registers widget bounds before PointerButton events
        let mut warmup = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_topbar(ui, &tokens, &state, canvas_rect);
            },
        );
        warmup.textures_delta.clear();

        let mut act = TopbarAction::None;
        for (t, pressed) in [(0.05, true), (0.10, false)] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                    time: Some(t),
                    events: vec![
                        egui::Event::PointerMoved(toggle_pos),
                        egui::Event::PointerButton {
                            pos: toggle_pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    let a = render_topbar(ui, &tokens, &state, canvas_rect);
                    if a != TopbarAction::None {
                        act = a;
                    }
                },
            );
            out.textures_delta.clear();
        }
        assert_eq!(act, TopbarAction::ToggleSidebarDrawer);
    }

    #[test]
    fn scrolled_topbar_omits_bottom_divider_line() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let state = TopbarState {
            active_server_name: Some("Home".into()),
            top_scrolled: true,
            lang: UiLang::Zh,
            theme: ThemeMode::Dark,
            ..Default::default()
        };
        let canvas_rect = Rect::from_min_size(pos2(240.0, 0.0), vec2(1040.0, 720.0));
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_topbar(ui, &tokens, &state, canvas_rect);
            },
        );
        out.textures_delta.clear();

        fn has_bottom_divider(shape: &egui::epaint::Shape, bottom_y: f32) -> bool {
            match shape {
                egui::epaint::Shape::Vec(v) => v.iter().any(|s| has_bottom_divider(s, bottom_y)),
                egui::epaint::Shape::LineSegment { points, .. } => {
                    (points[0].y - points[1].y).abs() < 0.5
                        && (points[0].y - bottom_y).abs() < 1.5
                        && (points[1].x - points[0].x).abs() > 200.0
                }
                _ => false,
            }
        }
        assert!(
            !out.shapes
                .iter()
                .any(|cs| has_bottom_divider(&cs.shape, TOPBAR_EXPANDED_HEIGHT)),
            "scrolled frosted topbar must not paint a full-width bottom divider line"
        );
    }
}
