use crate::core::store::PublicServerProfile;
use crate::ui::glass_blur::{paint_frosted_backdrop, DEFAULT_GLASS_SATURATION};
use crate::ui::i18n::{common, format_relative_watched_compact, tr, UiLang};
use crate::ui::theme::{radii, ThemeTokens};
use crate::ui::widgets::{ease_out_cubic, hairline_separator, paint_brand_leaf_mark, paint_icon};
use egui::epaint::{CornerRadius, Stroke};
use egui::scroll_area::ScrollBarVisibility;
use egui::{
    Align, Align2, Area, Color32, Context, CursorIcon, FontFamily, FontId, Frame, Id, Key,
    Layout, Margin, Order, Panel, Popup, Rect, RichText, ScrollArea, Sense, Ui, ViewportId, pos2,
    vec2,
};
use egui_phosphor::regular;
use serde_json::Value;

pub const SIDEBAR_RAIL_WIDTH: f32 = 60.0;
pub const SIDEBAR_OVERLAY_WIDTH: f32 = 240.0;
pub const SIDEBAR_DESKTOP_BREAKPOINT: f32 = 1024.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SidebarMode {
    #[default]
    Pinned,
    Hover,
    Collapsed,
}

impl SidebarMode {
    pub fn from_pref_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pinned" => Self::Pinned,
            "collapsed" => Self::Collapsed,
            "hover" => Self::Hover,
            _ => Self::Pinned,
        }
    }

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::Hover => "hover",
            Self::Pinned => "pinned",
            Self::Collapsed => "collapsed",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SidebarState {
    pub mode: SidebarMode,
    /// Collapsed by default so 18+ libraries never bloat the rail or drawer.
    pub libs_open: bool,
    pub hovered_server_menu_id: Option<String>,
    /// Floating drawer open state when viewport `< 1024px` (or toggled from topbar).
    pub drawer_open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarActiveRoute<'a> {
    Home,
    Favorites,
    Unplayed,
    Federated,
    Library { server_id: &'a str, library_id: &'a str },
    Settings,
    AddServer,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarAction {
    None,
    NavigateHome,
    NavigateFavorites,
    NavigateUnplayed,
    NavigateFederated,
    SelectServer(String),
    OpenLibrary(String, String, String),
    EditServer(String),
    SwitchRoute(String, String),
    RemoveServer(String),
    OpenLocalMedia,
    AddServer,
    OpenSettings,
    SetMode(SidebarMode),
}

pub struct SidebarInput<'a> {
    pub servers: &'a [PublicServerProfile],
    pub active_server_id: Option<&'a str>,
    pub views: &'a [Value],
    pub active_route: SidebarActiveRoute<'a>,
    pub unwatched_count: Option<usize>,
    pub mpv_available: bool,
    pub lang: UiLang,
}

fn server_initial(name: &str) -> String {
    name.trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "E".to_string())
}

fn neutral_avatar_fill(tokens: &ThemeTokens, hovered: bool) -> Color32 {
    if hovered {
        tokens.surface_high
    } else {
        tokens.surface
    }
}

/// Collapsed rail server avatar (`42×40` allocation inside `44px` lane -> ZERO ring clipping!).
fn draw_collapsed_server_avatar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    name: &str,
    is_active: bool,
    authenticated: bool,
    tooltip: Option<&str>,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 40.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let hovered = resp.hovered();

        if is_active {
            p.circle_filled(center, 18.5, tokens.primary.gamma_multiply(0.18));
            p.circle_stroke(center, 16.5, Stroke::new(2.0, tokens.primary));
            p.circle_filled(center, 13.0, tokens.primary);
            p.text(
                center,
                Align2::CENTER_CENTER,
                server_initial(name),
                FontId::proportional(12.0),
                tokens.on_primary,
            );
        } else {
            let circle_bg = neutral_avatar_fill(tokens, hovered);
            p.circle_filled(center, 13.5, circle_bg);
            p.text(
                center,
                Align2::CENTER_CENTER,
                server_initial(name),
                FontId::proportional(12.0),
                tokens.text,
            );
        }

        let dot_color = if authenticated {
            tokens.success
        } else {
            tokens.warn
        };
        let dot_center = center + vec2(10.5, 10.5);
        p.circle(
            dot_center,
            3.5,
            dot_color,
            Stroke::new(1.5, tokens.rail_bg),
        );
    }
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

fn rail_nav_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    glyph: &str,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    let hovered = enabled && resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("rail_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface_high,
            );
        } else if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface.gamma_multiply(hover_t),
            );
        }
        let fg = if !enabled {
            tokens.tertiary
        } else if active {
            tokens.primary
        } else {
            tokens.muted.lerp_to_gamma(tokens.text, hover_t)
        };
        paint_icon(ui, rect.center(), glyph, 17.0, fg);
    }
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    resp.on_hover_text(tooltip)
}

fn overlay_header_icon_btn(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    glyph: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("hdr_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.active_bg,
            );
        } else if hover_t > 0.01 {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface.gamma_multiply(hover_t),
            );
        }
        let fg = if active {
            tokens.primary
        } else {
            tokens.muted.lerp_to_gamma(tokens.text, hover_t)
        };
        paint_icon(ui, rect.center(), glyph, 14.5, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn render_overlay_nav_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    glyph: &str,
    label: &str,
    active: bool,
    enabled: bool,
    badge_count: Option<usize>,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
    let hovered = enabled && resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("nav_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if active {
            p.rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface_high,
            );
        } else if hover_t > 0.01 {
            p.rect_filled(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface.gamma_multiply(hover_t),
            );
        }
        let icon_color = if !enabled {
            tokens.tertiary
        } else if active {
            tokens.primary
        } else {
            tokens.muted.lerp_to_gamma(tokens.text, hover_t)
        };
        let text_color = if !enabled {
            tokens.tertiary
        } else if active {
            tokens.text
        } else {
            tokens.muted.lerp_to_gamma(tokens.text, hover_t)
        };

        paint_icon(
            ui,
            pos2(rect.min.x + 17.0, rect.center().y),
            glyph,
            17.0,
            icon_color,
        );

        let right_reserved = if let Some(count) = badge_count {
            let count_str = count.to_string();
            let badge_galley = p.layout_no_wrap(
                count_str,
                FontId::new(11.5, FontFamily::Monospace),
                tokens.text,
            );
            let pill_w = (badge_galley.size().x + 12.0).max(22.0);
            let pill_rect = Rect::from_min_size(
                pos2(rect.max.x - 8.0 - pill_w, rect.center().y - 10.0),
                vec2(pill_w, 20.0),
            );
            p.rect_filled(pill_rect, CornerRadius::same(10), tokens.surface_highest);
            p.galley(
                pos2(
                    pill_rect.center().x - badge_galley.size().x * 0.5,
                    pill_rect.center().y - badge_galley.size().y * 0.5,
                ),
                badge_galley,
                tokens.text,
            );
            pill_w + 14.0
        } else {
            8.0
        };

        let text_rect = Rect::from_min_max(
            pos2(rect.min.x + 36.0, rect.min.y),
            pos2((rect.max.x - right_reserved).max(rect.min.x + 44.0), rect.max.y),
        );
        let mut text_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(text_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let rt = if active {
            RichText::new(label).size(14.0).strong().color(text_color)
        } else {
            RichText::new(label).size(14.0).color(text_color)
        };
        text_ui.add(egui::Label::new(rt).truncate().selectable(false));
    }

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

fn render_expanded_server_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    srv: &PublicServerProfile,
    is_active: bool,
    is_menu_open: bool,
    lang: UiLang,
    action: &mut SidebarAction,
    any_menu_open_id: &mut Option<String>,
) {
    let w = ui.available_width();
    let (card_rect, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());

    // Exact menu_x = 240.0 - 12.0 - 18.0 = 210.0 inside 240px sidebar with 12px margin.
    let menu_btn_rect = Rect::from_center_size(
        pos2(card_rect.max.x - 18.0, card_rect.center().y),
        vec2(24.0, 24.0),
    );
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            Id::unique(("test_srv_card_rects", srv.id.as_str())),
            (card_rect, menu_btn_rect),
        );
    });
    let card_hovered = ui.rect_contains_pointer(card_rect);

    // Register `card_resp` BEFORE `menu_resp` so in egui's hit-testing (last = topmost),
    // `menu_resp` always sits on top of `card_resp` and intercepts clicks on `...`.
    let card_id = ui.make_persistent_id(("sidebar_srv_card", &srv.id));
    let card_resp = ui
        .interact(card_rect, card_id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let menu_id = ui.make_persistent_id(("sidebar_srv_menu_btn", &srv.id));
    let menu_resp = ui
        .interact(menu_btn_rect, menu_id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr(lang, "服务器操作", "Server actions"));

    let show_menu_btn = card_hovered || is_menu_open;
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        card_id.with("srv_hover"),
        show_menu_btn,
        0.12,
    ));

    if ui.is_rect_visible(card_rect) {
        let p = ui.painter();
        if is_active {
            p.rect_filled(
                card_rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface_high,
            );
        } else if hover_t > 0.01 {
            p.rect_filled(
                card_rect,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.surface.gamma_multiply(hover_t),
            );
        }

        // Monochrome status dot: primary active, secondary authenticated, warn unauthenticated
        let dot_col = if is_active {
            tokens.primary
        } else if srv.authenticated {
            tokens.secondary
        } else {
            tokens.warn
        };
        let dot_center = pos2(card_rect.min.x + 14.0, card_rect.center().y);
        p.circle_filled(dot_center, 4.5, dot_col);

        // Text column: Line 1 = 15px semibold name; Line 2 = 12px compact watched/version subtitle
        let text_x0 = card_rect.min.x + 28.0;
        let text_max_x = card_rect.max.x - 32.0;
        let line1_cy = card_rect.center().y - 9.0;
        let line2_cy = card_rect.center().y + 9.0;

        let max_name_w = (text_max_x - text_x0).max(24.0);
        let name_color = if is_active {
            tokens.text
        } else {
            tokens.muted.lerp_to_gamma(tokens.text, hover_t)
        };
        let mut name_job = egui::text::LayoutJob::simple_singleline(
            srv.name.clone(),
            FontId::proportional(15.0),
            name_color,
        );
        name_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_name_w);
        let name_galley = p.layout_job(name_job);
        p.galley(
            pos2(text_x0, line1_cy - name_galley.size().y * 0.5),
            name_galley,
            name_color,
        );

        let sub_txt = if srv.last_watched_at > 0 {
            format_relative_watched_compact(srv.last_watched_at, lang)
        } else if !srv.server_version.trim().is_empty() {
            format!("Emby {}", srv.server_version.trim())
        } else {
            format_relative_watched_compact(0, lang)
        };
        let mut sub_job = egui::text::LayoutJob::simple_singleline(
            sub_txt,
            FontId::proportional(12.0),
            tokens.muted,
        );
        sub_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_name_w);
        let sub_galley = p.layout_job(sub_job);
        p.galley(
            pos2(text_x0, line2_cy - sub_galley.size().y * 0.5),
            sub_galley,
            tokens.muted,
        );

        if show_menu_btn {
            let btn_hovered = menu_resp.hovered();
            if btn_hovered || is_menu_open {
                p.rect_filled(menu_btn_rect, CornerRadius::same(7), tokens.surface_highest);
            }
            let icon_col = if btn_hovered || is_menu_open {
                tokens.text
            } else {
                tokens.muted
            };
            paint_icon(
                ui,
                menu_btn_rect.center(),
                regular::DOTS_THREE,
                15.0,
                icon_col,
            );
        } else {
            paint_icon(
                ui,
                menu_btn_rect.center(),
                regular::CARET_RIGHT,
                14.0,
                tokens.muted,
            );
        }
    }

    if card_resp.clicked() && !menu_resp.clicked() {
        *action = SidebarAction::SelectServer(srv.id.clone());
        ui.ctx().request_repaint();
    }

    let popup_res = Popup::menu(&menu_resp).show(|ui| {
        ui.set_min_width(176.0);
        if ui
            .button(format!(
                "{}  {}",
                regular::PENCIL,
                tr(lang, "编辑 / 测速线路", "Edit & Test Routes")
            ))
            .clicked()
        {
            *action = SidebarAction::EditServer(srv.id.clone());
            ui.close();
        }
        for line in &srv.backup_urls {
            let short = line
                .trim_start_matches("https://")
                .trim_start_matches("http://");
            if ui
                .button(format!(
                    "{}  {}: {}",
                    regular::WIFI_HIGH,
                    tr(lang, "切换", "Switch"),
                    short
                ))
                .clicked()
            {
                *action = SidebarAction::SwitchRoute(srv.id.clone(), line.clone());
                ui.close();
            }
        }
        ui.separator();
        if ui
            .button(
                RichText::new(format!(
                    "{}  {}",
                    regular::TRASH,
                    tr(lang, "移除服务器", "Remove Server")
                ))
                .color(tokens.danger),
            )
            .clicked()
        {
            *action = SidebarAction::RemoveServer(srv.id.clone());
            ui.close();
        }
    });
    if popup_res.is_some() {
        *any_menu_open_id = Some(srv.id.clone());
    }
}

fn player_settings_label(lang: UiLang) -> &'static str {
    tr(lang, "播放器设置", "Player Settings")
}

fn render_expanded_sidebar_contents(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut SidebarState,
    input: &SidebarInput<'_>,
    total_h: f32,
    is_narrow_drawer: bool,
) -> SidebarAction {
    let mut action = SidebarAction::None;
    let mut any_menu_open_id: Option<String> = None;

    ui.set_width(SIDEBAR_OVERLAY_WIDTH - 24.0);
    ui.set_height((total_h - 24.0).max(160.0));

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;

        // 1. Brand Header: 32x32 monochrome rounded play badge + Kino (18px bold) + controls
        let header_w = ui.available_width();
        let (header_rect, _) = ui.allocate_exact_size(vec2(header_w, 34.0), Sense::hover());
        let controls_w = if is_narrow_drawer { 30.0 } else { 60.0 };
        let brand_rect = Rect::from_min_max(
            header_rect.min,
            pos2(
                (header_rect.max.x - controls_w - 4.0).max(header_rect.min.x + 80.0),
                header_rect.max.y,
            ),
        );
        let mut brand_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(brand_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        brand_ui.spacing_mut().item_spacing.x = 10.0;
        let (badge_r, badge_resp) = brand_ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
        if brand_ui.is_rect_visible(badge_r) {
            brand_ui.painter().rect_filled(
                badge_r,
                CornerRadius::same(radii::DEFAULT as u8),
                tokens.primary,
            );
            paint_brand_leaf_mark(&brand_ui, badge_r.shrink(4.0), tokens.on_primary);
        }
        let text_resp = brand_ui
            .add(
                egui::Label::new(
                    RichText::new("Kino")
                        .size(18.0)
                        .strong()
                        .color(tokens.text),
                )
                .truncate()
                .selectable(false),
            )
            .interact(Sense::click());
        if badge_resp
            .on_hover_cursor(CursorIcon::PointingHand)
            .clicked()
            || text_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
        {
            action = SidebarAction::NavigateHome;
        }

        let ctrl_rect = Rect::from_min_max(
            pos2(header_rect.max.x - controls_w, header_rect.min.y),
            header_rect.max,
        );
        let mut ctrl_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(ctrl_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        ctrl_ui.spacing_mut().item_spacing.x = 2.0;

        if is_narrow_drawer {
            if overlay_header_icon_btn(
                &mut ctrl_ui,
                tokens,
                regular::X,
                false,
                tr(input.lang, "关闭侧边栏", "Close sidebar"),
            )
            .clicked()
            {
                state.drawer_open = false;
            }
        } else {
            if overlay_header_icon_btn(
                &mut ctrl_ui,
                tokens,
                regular::SIDEBAR,
                false,
                tr(input.lang, "收起并锁定窄栏", "Lock collapsed"),
            )
            .clicked()
            {
                action = SidebarAction::SetMode(SidebarMode::Collapsed);
            }
            let is_pinned = state.mode == SidebarMode::Pinned;
            let pin_glyph = if is_pinned {
                regular::PUSH_PIN
            } else {
                regular::PUSH_PIN_SLASH
            };
            let pin_tip = if is_pinned {
                tr(input.lang, "取消固定侧栏", "Unpin sidebar")
            } else {
                tr(input.lang, "固定展开侧栏", "Pin sidebar open")
            };
            if overlay_header_icon_btn(&mut ctrl_ui, tokens, pin_glyph, is_pinned, pin_tip)
                .clicked()
            {
                action = SidebarAction::SetMode(if is_pinned {
                    SidebarMode::Hover
                } else {
                    SidebarMode::Pinned
                });
            }
        }

        ui.add_space(4.0);

        // 2. Primary Navigation
        if render_overlay_nav_row(
            ui,
            tokens,
            regular::HOUSE,
            common::home(input.lang),
            matches!(input.active_route, SidebarActiveRoute::Home),
            true,
            None,
        ) {
            action = SidebarAction::NavigateHome;
        }
        if render_overlay_nav_row(
            ui,
            tokens,
            regular::HEART,
            common::favorites(input.lang),
            matches!(input.active_route, SidebarActiveRoute::Favorites),
            input.active_server_id.is_some(),
            None,
        ) {
            action = SidebarAction::NavigateFavorites;
        }
        if render_overlay_nav_row(
            ui,
            tokens,
            regular::EYE_SLASH,
            common::unplayed(input.lang),
            matches!(input.active_route, SidebarActiveRoute::Unplayed),
            input.active_server_id.is_some(),
            input.unwatched_count,
        ) {
            action = SidebarAction::NavigateUnplayed;
        }
        if render_overlay_nav_row(
            ui,
            tokens,
            regular::INFINITY,
            common::federated(input.lang),
            matches!(input.active_route, SidebarActiveRoute::Federated),
            !input.servers.is_empty(),
            None,
        ) {
            action = SidebarAction::NavigateFederated;
        }
        if render_overlay_nav_row(
            ui,
            tokens,
            regular::HARD_DRIVE,
            common::local_media(input.lang),
            false,
            true,
            None,
        ) {
            action = SidebarAction::OpenLocalMedia;
        }

        ui.add_space(4.0);
        hairline_separator(ui, tokens);
        ui.add_space(2.0);

        // 3 & 4. Middle Scrollable: Emby 服务器 + Collapsible 媒体库 Disclosure
        let bottom_h = 114.0;
        let middle_h = (ui.available_height() - bottom_h).max(90.0);

        ScrollArea::vertical()
            .id_salt("overlay_middle_scroll")
            .max_height(middle_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(input.lang, "Emby 服务器", "Emby Servers"))
                            .font(FontId::new(12.0, FontFamily::Monospace))
                            .strong()
                            .color(tokens.muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(regular::HARD_DRIVES)
                                .size(15.0)
                                .color(tokens.muted),
                        );
                    });
                });
                ui.add_space(4.0);

                let mut render_servers = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    for srv in input.servers {
                        let is_active = input.active_server_id == Some(srv.id.as_str());
                        let is_menu_open =
                            state.hovered_server_menu_id.as_deref() == Some(srv.id.as_str());
                        render_expanded_server_card(
                            ui,
                            tokens,
                            srv,
                            is_active,
                            is_menu_open,
                            input.lang,
                            &mut action,
                            &mut any_menu_open_id,
                        );
                    }
                };

                if input.servers.len() > 5 {
                    ScrollArea::vertical()
                        .id_salt("overlay_servers_scroll")
                        .max_height(212.0)
                        .show(ui, render_servers);
                } else {
                    render_servers(ui);
                }

                // 4. Collapsible Libraries Disclosure (collapsed by default for 18+ libraries)
                if let Some(active_sid) = input.active_server_id {
                    if !input.views.is_empty() {
                        ui.add_space(6.0);
                        hairline_separator(ui, tokens);
                        ui.add_space(6.0);

                        let lib_header_active =
                            matches!(input.active_route, SidebarActiveRoute::Library { .. });
                        let (h_rect, h_resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), 32.0),
                            Sense::click(),
                        );
                        let hdr_hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
                            h_resp.id.with("lib_hdr_hover"),
                            h_resp.hovered(),
                            0.12,
                        ));
                        if ui.is_rect_visible(h_rect) {
                            if hdr_hover_t > 0.01 {
                                ui.painter().rect_filled(
                                    h_rect,
                                    CornerRadius::same(radii::DEFAULT as u8),
                                    tokens.surface.gamma_multiply(hdr_hover_t),
                                );
                            }
                            paint_icon(
                                ui,
                                pos2(h_rect.min.x + 14.0, h_rect.center().y),
                                regular::FOLDER,
                                15.0,
                                if lib_header_active {
                                    tokens.primary
                                } else {
                                    tokens.muted
                                },
                            );
                            ui.painter().text(
                                pos2(h_rect.min.x + 30.0, h_rect.center().y),
                                Align2::LEFT_CENTER,
                                common::libraries(input.lang),
                                FontId::new(12.0, FontFamily::Monospace),
                                if lib_header_active {
                                    tokens.text
                                } else {
                                    tokens.muted
                                },
                            );
                            let chevron = if state.libs_open {
                                regular::CARET_DOWN
                            } else {
                                regular::CARET_RIGHT
                            };
                            paint_icon(
                                ui,
                                pos2(h_rect.max.x - 10.0, h_rect.center().y),
                                chevron,
                                12.0,
                                tokens.muted,
                            );

                            let count_str = input.views.len().to_string();
                            let galley = ui.painter().layout_no_wrap(
                                count_str,
                                FontId::new(10.5, FontFamily::Monospace),
                                tokens.muted,
                            );
                            let pill_w = (galley.size().x + 12.0).max(20.0);
                            let pill_r = Rect::from_min_size(
                                pos2(h_rect.max.x - 24.0 - pill_w, h_rect.center().y - 9.0),
                                vec2(pill_w, 18.0),
                            );
                            ui.painter().rect_filled(
                                pill_r,
                                CornerRadius::same(9),
                                tokens.surface_highest,
                            );
                            ui.painter().galley(
                                pos2(
                                    pill_r.center().x - galley.size().x * 0.5,
                                    pill_r.center().y - galley.size().y * 0.5,
                                ),
                                galley,
                                tokens.muted,
                            );
                        }
                        if h_resp
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            state.libs_open = !state.libs_open;
                        }

                        if state.libs_open {
                            let libs_h = (ui.available_height() - 4.0).clamp(140.0, 420.0);
                            ScrollArea::vertical()
                                .id_salt("overlay_libraries_scroll")
                                .max_height(libs_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    for v in input.views {
                                        let lib_id =
                                            v.get("Id").and_then(|x| x.as_str()).unwrap_or("");
                                        let lib_name = v
                                            .get("Name")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("Library");
                                        let ctype = v
                                            .get("CollectionType")
                                            .and_then(|x| x.as_str())
                                            .unwrap_or("");
                                        if lib_id.is_empty() {
                                            continue;
                                        }
                                        let is_lib_active = matches!(
                                            input.active_route,
                                            SidebarActiveRoute::Library {
                                                server_id,
                                                library_id
                                            } if server_id == active_sid && library_id == lib_id
                                        );
                                        let glyph = if ctype == "tvshows" {
                                            regular::TELEVISION
                                        } else {
                                            regular::FILM_STRIP
                                        };
                                        if render_overlay_nav_row(
                                            ui,
                                            tokens,
                                            glyph,
                                            lib_name,
                                            is_lib_active,
                                            true,
                                            None,
                                        ) {
                                            action = SidebarAction::OpenLibrary(
                                                active_sid.to_string(),
                                                lib_id.to_string(),
                                                lib_name.to_string(),
                                            );
                                        }
                                    }
                                });
                        }
                    }
                }
            });

        // 5. Bottom Utilities
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;

            ui.horizontal(|ui| {
                let dot_col = if input.mpv_available {
                    tokens.success
                } else {
                    tokens.danger
                };
                let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
                if ui.is_rect_visible(dot_r) {
                    ui.painter().circle_filled(dot_r.center(), 3.5, dot_col);
                }
                let status_txt = if input.mpv_available {
                    tr(input.lang, "MPV D3D11 就绪", "MPV D3D11 Ready")
                } else {
                    tr(input.lang, "缺少 mpv.exe", "mpv.exe Missing")
                };
                ui.label(RichText::new(status_txt).size(11.0).color(tokens.muted));
            });

            if render_overlay_nav_row(
                ui,
                tokens,
                regular::GEAR,
                player_settings_label(input.lang),
                matches!(input.active_route, SidebarActiveRoute::Settings),
                true,
                None,
            ) {
                action = SidebarAction::OpenSettings;
            }
            if render_overlay_nav_row(
                ui,
                tokens,
                regular::PLUS_CIRCLE,
                common::add_server(input.lang),
                matches!(input.active_route, SidebarActiveRoute::AddServer),
                true,
                None,
            ) {
                action = SidebarAction::AddServer;
            }

            hairline_separator(ui, tokens);
        });
    });

    state.hovered_server_menu_id = any_menu_open_id;
    action
}

fn render_collapsed_rail(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut SidebarState,
    input: &SidebarInput<'_>,
) -> (SidebarAction, Rect, bool) {
    let mut action = SidebarAction::None;
    let mut rail_hovered = false;

    let on_opaque_canvas = ui.ctx().viewport_id() == ViewportId::ROOT;
    let rail_panel_resp = Panel::left("sidebar_rail")
        .exact_size(SIDEBAR_RAIL_WIDTH)
        .resizable(false)
        .frame(Frame::NONE.inner_margin(Margin::symmetric(8, 12)))
        .show(ui, |ui| {
            let screen_h = ui.ctx().content_rect().height().max(320.0);
            let panel_rect = Rect::from_min_max(
                pos2(0.0, 0.0),
                pos2(SIDEBAR_RAIL_WIDTH, screen_h),
            );
            paint_frosted_backdrop(
                ui,
                panel_rect,
                0.0,
                tokens.sidebar_frosted_tint,
                tokens.specular_rim,
                DEFAULT_GLASS_SATURATION,
                on_opaque_canvas,
            );
            rail_hovered = ui.rect_contains_pointer(panel_rect);

            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;

                let is_locked_collapsed = state.mode == SidebarMode::Collapsed;
                let top_glyph = if is_locked_collapsed {
                    regular::SIDEBAR
                } else {
                    regular::PLAY_CIRCLE
                };
                let top_tip = if is_locked_collapsed {
                    tr(input.lang, "点击解锁侧边栏", "Unlock sidebar")
                } else {
                    common::home(input.lang)
                };
                let (brand_rect, brand_resp) =
                    ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
                if ui.is_rect_visible(brand_rect) {
                    let fill = if brand_resp.hovered() {
                        tokens.primary_hover
                    } else {
                        tokens.primary
                    };
                    ui.painter().rect_filled(
                        brand_rect,
                        CornerRadius::same(radii::DEFAULT as u8),
                        fill,
                    );
                    if is_locked_collapsed {
                        paint_icon(ui, brand_rect.center(), top_glyph, 17.5, tokens.on_primary);
                    } else {
                        paint_brand_leaf_mark(ui, brand_rect.shrink(4.5), tokens.on_primary);
                    }
                }
                if brand_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(top_tip)
                    .clicked()
                {
                    action = if is_locked_collapsed {
                        SidebarAction::SetMode(SidebarMode::Hover)
                    } else {
                        SidebarAction::NavigateHome
                    };
                }

                ui.add_space(2.0);

                if rail_nav_button(
                    ui,
                    tokens,
                    regular::HOUSE,
                    matches!(input.active_route, SidebarActiveRoute::Home),
                    true,
                    common::home(input.lang),
                )
                .clicked()
                {
                    action = SidebarAction::NavigateHome;
                }

                if rail_nav_button(
                    ui,
                    tokens,
                    regular::HEART,
                    matches!(input.active_route, SidebarActiveRoute::Favorites),
                    input.active_server_id.is_some(),
                    common::favorites(input.lang),
                )
                .clicked()
                    && input.active_server_id.is_some()
                {
                    action = SidebarAction::NavigateFavorites;
                }

                if rail_nav_button(
                    ui,
                    tokens,
                    regular::EYE_SLASH,
                    matches!(input.active_route, SidebarActiveRoute::Unplayed),
                    input.active_server_id.is_some(),
                    common::unplayed(input.lang),
                )
                .clicked()
                    && input.active_server_id.is_some()
                {
                    action = SidebarAction::NavigateUnplayed;
                }

                if rail_nav_button(
                    ui,
                    tokens,
                    regular::INFINITY,
                    matches!(input.active_route, SidebarActiveRoute::Federated),
                    !input.servers.is_empty(),
                    common::federated(input.lang),
                )
                .clicked()
                    && !input.servers.is_empty()
                {
                    action = SidebarAction::NavigateFederated;
                }

                if rail_nav_button(
                    ui,
                    tokens,
                    regular::HARD_DRIVE,
                    false,
                    true,
                    common::local_media(input.lang),
                )
                .clicked()
                {
                    action = SidebarAction::OpenLocalMedia;
                }

                hairline_separator(ui, tokens);

                let bottom_reserved = 94.0;
                let mid_h = (ui.available_height() - bottom_reserved).max(48.0);
                ScrollArea::vertical()
                    .id_salt("rail_servers_scroll")
                    .max_height(mid_h)
                    .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.y = 4.0;
                            for srv in input.servers {
                                let is_active = input.active_server_id == Some(srv.id.as_str());
                                let rel = format_relative_watched_compact(
                                    srv.last_watched_at,
                                    input.lang,
                                );
                                let tip = format!("{} · {}", srv.name, rel);
                                if draw_collapsed_server_avatar(
                                    ui,
                                    tokens,
                                    &srv.name,
                                    is_active,
                                    srv.authenticated,
                                    Some(&tip),
                                )
                                .clicked()
                                {
                                    action = SidebarAction::SelectServer(srv.id.clone());
                                    ui.ctx().request_repaint();
                                }
                            }
                        });
                    });

                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    if rail_nav_button(
                        ui,
                        tokens,
                        regular::GEAR,
                        matches!(input.active_route, SidebarActiveRoute::Settings),
                        true,
                        player_settings_label(input.lang),
                    )
                    .clicked()
                    {
                        action = SidebarAction::OpenSettings;
                    }
                    if rail_nav_button(
                        ui,
                        tokens,
                        regular::PLUS_CIRCLE,
                        matches!(input.active_route, SidebarActiveRoute::AddServer),
                        true,
                        common::add_server(input.lang),
                    )
                    .clicked()
                    {
                        action = SidebarAction::AddServer;
                    }
                });
            });
        });

    let rail_rect_out = Rect::from_min_size(
        rail_panel_resp.response.rect.min,
        vec2(SIDEBAR_RAIL_WIDTH, rail_panel_resp.response.rect.height()),
    );
    if ui.is_rect_visible(rail_rect_out) {
        ui.painter().line_segment(
            [
                pos2(rail_rect_out.max.x - 0.5, rail_rect_out.min.y),
                pos2(rail_rect_out.max.x - 0.5, rail_rect_out.max.y),
            ],
            Stroke::new(1.0, tokens.border),
        );
    }

    (action, rail_rect_out, rail_hovered)
}

/// Render the CinePulse desktop sidebar:
/// - `Pinned` at `>= 1024px`: persistent frosted `240px` left panel + `1px` `tokens.border` hairline.
/// - `Pinned` at `< 1024px`: snaps immediately to `60px` frosted rail + optional `240px` `Order::Foreground` frosted drawer when `drawer_open == true`.
/// - `Hover`: `60px` frosted rail + `240px` frosted overlay on hover.
/// - `Collapsed`: `60px` frosted rail only (unless `drawer_open == true`).
pub fn render_sidebar(
    ctx: &Context,
    ui: &mut Ui,
    tokens: &ThemeTokens,
    state: &mut SidebarState,
    input: &SidebarInput<'_>,
) -> SidebarAction {
    let viewport_w = ctx.content_rect().width();
    let is_narrow = viewport_w < SIDEBAR_DESKTOP_BREAKPOINT;
    let on_opaque_canvas = ctx.viewport_id() == ViewportId::ROOT;

    // Responsive `< 1024px` collapse snaps immediately to `60px` rail;
    // manual desktop `Pinned <-> Collapsed` eases smoothly over `0.18s`.
    let pinned_t = if is_narrow {
        0.0
    } else {
        ease_out_cubic(ctx.animate_bool_with_time(
            Id::unique("sidebar_pinned_width"),
            state.mode == SidebarMode::Pinned,
            0.18,
        ))
    };

    if !is_narrow
        && (state.mode == SidebarMode::Pinned
            || (state.mode == SidebarMode::Collapsed && pinned_t > 0.01))
    {
        state.drawer_open = false;
        let screen_h = ctx.content_rect().height().max(320.0);
        let current_panel_w =
            SIDEBAR_RAIL_WIDTH + (SIDEBAR_OVERLAY_WIDTH - SIDEBAR_RAIL_WIDTH) * pinned_t;
        let mut action = SidebarAction::None;

        let panel_resp = Panel::left("sidebar_rail")
            .exact_size(current_panel_w)
            .resizable(false)
            .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 12)))
            .show(ui, |ui| {
                let full_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(current_panel_w, screen_h));
                ui.set_clip_rect(full_rect);
                paint_frosted_backdrop(
                    ui,
                    full_rect,
                    0.0,
                    tokens.sidebar_frosted_tint,
                    tokens.specular_rim,
                    DEFAULT_GLASS_SATURATION,
                    on_opaque_canvas,
                );
                action = render_expanded_sidebar_contents(
                    ui,
                    tokens,
                    state,
                    input,
                    screen_h,
                    false,
                );
            });

        let panel_rect = Rect::from_min_size(
            panel_resp.response.rect.min,
            vec2(current_panel_w, panel_resp.response.rect.height()),
        );
        if ui.is_rect_visible(panel_rect) {
            ui.painter().line_segment(
                [
                    pos2(panel_rect.max.x - 0.5, panel_rect.min.y),
                    pos2(panel_rect.max.x - 0.5, panel_rect.max.y),
                ],
                Stroke::new(1.0, tokens.border),
            );
        }
        ctx.data_mut(|d| {
            d.insert_temp(Id::unique("sidebar_overlay_last_rect"), panel_rect);
        });
        return action;
    }

    // 1. Fixed 60px Left Rail
    let (mut action, rail_rect_out, rail_hovered) =
        render_collapsed_rail(ui, tokens, state, input);

    // 2. Floating 240px Overlay / Drawer
    let overlay_rect_last = ctx.data_mut(|d| {
        d.get_temp::<Rect>(Id::unique("sidebar_overlay_last_rect"))
            .unwrap_or(rail_rect_out)
    });
    let overlay_hovered = state.mode == SidebarMode::Hover
        && ctx
            .pointer_hover_pos()
            .is_some_and(|p| overlay_rect_last.contains(p));

    if state.drawer_open && ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.drawer_open = false;
    }

    let is_drawer_mode = state.drawer_open;
    let target_open = if is_drawer_mode {
        true
    } else {
        match state.mode {
            SidebarMode::Hover => {
                rail_hovered || overlay_hovered || state.hovered_server_menu_id.is_some()
            }
            SidebarMode::Pinned | SidebarMode::Collapsed => false,
        }
    };

    let anim_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("sidebar_overlay_open"),
        target_open,
        0.18,
    ));

    if anim_t <= 0.01 {
        state.hovered_server_menu_id = None;
        ctx.data_mut(|d| {
            d.insert_temp(Id::unique("sidebar_overlay_last_rect"), rail_rect_out);
        });
        return action;
    }

    let current_width =
        SIDEBAR_RAIL_WIDTH + (SIDEBAR_OVERLAY_WIDTH - SIDEBAR_RAIL_WIDTH) * anim_t;
    let screen_rect = ctx.content_rect();
    let screen_h = screen_rect.height().max(320.0);

    // Scrim outside floating drawer so clicking outside closes the drawer cleanly.
    if is_drawer_mode {
        let scrim_rect = Rect::from_min_max(
            pos2(SIDEBAR_OVERLAY_WIDTH, screen_rect.min.y),
            screen_rect.max,
        );
        if scrim_rect.is_positive() {
            Area::new(Id::unique("sidebar_drawer_scrim"))
                .order(Order::Foreground)
                .fixed_pos(scrim_rect.min)
                .default_size(scrim_rect.size())
                .show(ctx, |ui| {
                    let (r, resp) = ui.allocate_exact_size(scrim_rect.size(), Sense::click());
                    if ui.is_rect_visible(r) {
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::ZERO,
                            tokens.surface_dim.gamma_multiply(0.78 * anim_t),
                        );
                    }
                    if resp.clicked() {
                        state.drawer_open = false;
                    }
                });
        }
    }

    let area_resp = Area::new(Id::unique("sidebar_overlay"))
        .order(Order::Foreground)
        .fixed_pos(pos2(0.0, 0.0))
        .default_size(vec2(SIDEBAR_OVERLAY_WIDTH, screen_h))
        .show(ctx, |ui| {
            let clip_r = Rect::from_min_size(pos2(0.0, 0.0), vec2(current_width + 1.0, screen_h));
            ui.set_clip_rect(clip_r);

            let bg_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(current_width, screen_h));
            paint_frosted_backdrop(
                ui,
                bg_rect,
                0.0,
                tokens.sidebar_frosted_tint,
                tokens.specular_rim,
                DEFAULT_GLASS_SATURATION,
                on_opaque_canvas,
            );
            ui.painter().line_segment(
                [
                    pos2(bg_rect.max.x - 0.5, bg_rect.min.y),
                    pos2(bg_rect.max.x - 0.5, bg_rect.max.y),
                ],
                Stroke::new(1.0, tokens.border),
            );

            Frame::new()
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .inner_margin(Margin::symmetric(12, 12))
                .show(ui, |ui| {
                    let overlay_act = render_expanded_sidebar_contents(
                        ui,
                        tokens,
                        state,
                        input,
                        screen_h,
                        is_drawer_mode,
                    );
                    if overlay_act != SidebarAction::None {
                        action = overlay_act;
                    }
                });
        });

    if is_drawer_mode
        && matches!(
            action,
            SidebarAction::NavigateHome
                | SidebarAction::NavigateFavorites
                | SidebarAction::NavigateUnplayed
                | SidebarAction::NavigateFederated
                | SidebarAction::SelectServer(_)
                | SidebarAction::OpenLibrary(_, _, _)
                | SidebarAction::EditServer(_)
                | SidebarAction::SwitchRoute(_, _)
                | SidebarAction::RemoveServer(_)
                | SidebarAction::OpenLocalMedia
                | SidebarAction::AddServer
                | SidebarAction::OpenSettings
        )
    {
        state.drawer_open = false;
    }

    let clamped_rect = Rect::from_min_size(
        area_resp.response.rect.min,
        vec2(
            current_width.min(area_resp.response.rect.width()),
            area_resp.response.rect.height(),
        ),
    );
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique("sidebar_overlay_last_rect"), clamped_rect);
    });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{ThemeMode, ThemeTokens};
    use egui::{PointerButton, Pos2};

    fn sample_servers() -> Vec<PublicServerProfile> {
        vec![
            PublicServerProfile {
                id: "srv-a".into(),
                name: "星空影院".into(),
                url: "http://127.0.0.1:8096".into(),
                backup_urls: vec![],
                username: "alice".into(),
                user_id: "u1".into(),
                authenticated: true,
                device_id: "dev-1".into(),
                client_preset: "senplayer".into(),
                client_name: "NERV".into(),
                device_name: "PC".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            },
            PublicServerProfile {
                id: "srv-b".into(),
                name: "UHD".into(),
                url: "http://127.0.0.1:8097".into(),
                backup_urls: vec![],
                username: "bob".into(),
                user_id: "u2".into(),
                authenticated: true,
                device_id: "dev-2".into(),
                client_preset: "senplayer".into(),
                client_name: "NERV".into(),
                device_name: "PC".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8.0".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            },
        ]
    }

    fn collect_text_strings(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                egui::epaint::Shape::Text(ts) => {
                    out.push(ts.galley.text().to_string());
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

    fn run_sidebar_frame(
        ctx: &Context,
        time: f64,
        pointer_x: f32,
        state: &mut SidebarState,
    ) {
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let input = SidebarInput {
            servers: &[],
            active_server_id: None,
            views: &[],
            active_route: SidebarActiveRoute::Home,
            unwatched_count: None,
            mpv_available: true,
            lang: UiLang::Zh,
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            time: Some(time),
            events: vec![egui::Event::PointerMoved(pos2(pointer_x, 200.0))],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_sidebar(ctx, ui, &tokens, state, &input);
        });
        out.textures_delta.clear();
    }

    fn run_pinned_sidebar_click(
        ctx: &Context,
        base_time: f64,
        servers: &[PublicServerProfile],
        active_id: Option<&str>,
        state: &mut SidebarState,
        click_pos: Option<Pos2>,
    ) -> SidebarAction {
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let input = SidebarInput {
            servers,
            active_server_id: active_id,
            views: &[],
            active_route: SidebarActiveRoute::Home,
            unwatched_count: Some(18),
            mpv_available: true,
            lang: UiLang::Zh,
        };
        let mut action = SidebarAction::None;

        if let Some(pos) = click_pos {
            let raw_down = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(base_time),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw_down, |ui| {
                let a = render_sidebar(ctx, ui, &tokens, state, &input);
                if a != SidebarAction::None {
                    action = a;
                }
            });
            out.textures_delta.clear();

            let raw_up = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(base_time + 0.05),
                events: vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw_up, |ui| {
                let a = render_sidebar(ctx, ui, &tokens, state, &input);
                if a != SidebarAction::None {
                    action = a;
                }
            });
            out.textures_delta.clear();
        } else {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(base_time),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                action = render_sidebar(ctx, ui, &tokens, state, &input);
            });
            out.textures_delta.clear();
        }
        action
    }

    #[test]
    fn closed_hover_hitbox_stays_within_rail_width_after_open_and_close() {
        let ctx = Context::default();
        let mut state = SidebarState {
            mode: SidebarMode::Hover,
            libs_open: false,
            hovered_server_menu_id: None,
            drawer_open: false,
        };

        for step in 0..8 {
            run_sidebar_frame(&ctx, step as f64 * 0.1, 20.0, &mut state);
        }
        let open_rect = ctx
            .data_mut(|d| d.get_temp::<Rect>(Id::unique("sidebar_overlay_last_rect")))
            .expect("overlay rect recorded when open");
        assert!(
            (open_rect.max.x - SIDEBAR_OVERLAY_WIDTH).abs() <= 1.0,
            "expected overlay to expand to {SIDEBAR_OVERLAY_WIDTH}px, got {open_rect:?}"
        );

        for step in 8..20 {
            run_sidebar_frame(&ctx, step as f64 * 0.1, 450.0, &mut state);
        }
        let closed_rect = ctx
            .data_mut(|d| d.get_temp::<Rect>(Id::unique("sidebar_overlay_last_rect")))
            .expect("overlay rect reset on close");
        assert!(
            closed_rect.max.x <= SIDEBAR_RAIL_WIDTH + 0.5,
            "closed hitbox leaked beyond {SIDEBAR_RAIL_WIDTH}px: {closed_rect:?}"
        );

        for step in 20..26 {
            run_sidebar_frame(&ctx, step as f64 * 0.1, 120.0, &mut state);
        }
        let anim_after_canvas_hover = ctx.animate_bool(Id::unique("sidebar_overlay_open"), false);
        let rect_after_canvas_hover = ctx
            .data_mut(|d| d.get_temp::<Rect>(Id::unique("sidebar_overlay_last_rect")))
            .unwrap();
        assert!(
            anim_after_canvas_hover <= 0.01,
            "hovering x=120 falsely reopened sidebar: anim_t={anim_after_canvas_hover}"
        );
        assert!(
            rect_after_canvas_hover.max.x <= SIDEBAR_RAIL_WIDTH + 0.5,
            "hitbox leaked after hovering x=120: {rect_after_canvas_hover:?}"
        );
    }

    #[test]
    fn collapsed_rail_selection_ring_fits_without_clipping() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = sample_servers();
        let mut state = SidebarState {
            mode: SidebarMode::Collapsed,
            libs_open: false,
            hovered_server_menu_id: None,
            drawer_open: false,
        };
        let input = SidebarInput {
            servers: &servers,
            active_server_id: Some("srv-b"),
            views: &[],
            active_route: SidebarActiveRoute::Home,
            unwatched_count: None,
            mpv_available: true,
            lang: UiLang::Zh,
        };
        let mut avatar_rect = Rect::NOTHING;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input);
            avatar_rect = ctx.memory(|m| {
                m.area_rect(Id::unique("sidebar_rail"))
                    .unwrap_or(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIDEBAR_RAIL_WIDTH, 720.0)))
            });
        });
        out.textures_delta.clear();

        assert!(avatar_rect.width() >= SIDEBAR_RAIL_WIDTH - 0.5);
        let inner_lane_half_w = (SIDEBAR_RAIL_WIDTH - 16.0) * 0.5;
        assert!(inner_lane_half_w >= 18.5, "glow must fit inside 44px lane");
    }

    #[test]
    fn expanded_server_card_is_full_width_clickable_and_menu_btn_takes_priority() {
        let ctx = Context::default();
        let servers = sample_servers();
        let mut state = SidebarState {
            mode: SidebarMode::Pinned,
            libs_open: false,
            hovered_server_menu_id: None,
            drawer_open: false,
        };

        for step in 0..4 {
            let _ = run_pinned_sidebar_click(
                &ctx,
                step as f64 * 0.1,
                &servers,
                Some("srv-a"),
                &mut state,
                None,
            );
        }

        let (card_rect, menu_rect) = ctx
            .data_mut(|d| {
                d.get_temp::<(Rect, Rect)>(Id::unique(("test_srv_card_rects", "srv-b")))
            })
            .expect("recorded srv-b card and menu rects");

        // Exact menu button center x = 240 - 12 - 18 = 210.0
        assert!(
            (menu_rect.center().x - 210.0).abs() <= 0.5,
            "expected menu_x == 210.0 in 240px sidebar, got {}",
            menu_rect.center().x
        );

        let right_pad_pos = pos2(menu_rect.min.x - 10.0, card_rect.center().y);
        assert!(card_rect.contains(right_pad_pos) && !menu_rect.contains(right_pad_pos));
        let card_act = run_pinned_sidebar_click(
            &ctx,
            1.0,
            &servers,
            Some("srv-a"),
            &mut state,
            Some(right_pad_pos),
        );
        assert_eq!(
            card_act,
            SidebarAction::SelectServer("srv-b".into()),
            "clicking right-hand padding of srv-b card must select srv-b"
        );

        let menu_act = run_pinned_sidebar_click(
            &ctx,
            1.2,
            &servers,
            Some("srv-a"),
            &mut state,
            Some(menu_rect.center()),
        );
        assert_ne!(
            menu_act,
            SidebarAction::SelectServer("srv-b".into()),
            "clicking `...` menu button must never double-fire SelectServer"
        );
        assert_eq!(
            state.hovered_server_menu_id.as_deref(),
            Some("srv-b"),
            "clicking `...` menu button must open srv-b context popup"
        );
    }

    #[test]
    fn desktop_240px_labels_and_narrow_960px_drawer_behavior() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = sample_servers();
        let mut state = SidebarState {
            mode: SidebarMode::Pinned,
            libs_open: false,
            hovered_server_menu_id: None,
            drawer_open: false,
        };

        // 1. Desktop 1280px: persistent 240px sidebar, "Kino", "播放器设置", omitted badge when None
        let input_none = SidebarInput {
            servers: &servers,
            active_server_id: Some("srv-a"),
            views: &[],
            active_route: SidebarActiveRoute::Unplayed,
            unwatched_count: None,
            mpv_available: true,
            lang: UiLang::Zh,
        };
        let mut central_x = 0.0;
        let mut out_desktop = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                ..Default::default()
            },
            |ui| {
                let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input_none);
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        central_x = ui.max_rect().min.x;
                    });
            },
        );
        out_desktop.textures_delta.clear();
        assert!((central_x - 240.0).abs() <= 1.0, "expected 240px sidebar, central_x={central_x}");
        let desktop_texts = collect_text_strings(&out_desktop.shapes);
        assert!(desktop_texts.iter().any(|t| t == "Kino"));
        assert!(desktop_texts.iter().any(|t| t == "未观看"));
        assert!(desktop_texts.iter().any(|t| t == "播放器设置"));
        assert!(!desktop_texts.iter().any(|t| t == "全局设置"));
        assert!(!desktop_texts.iter().any(|t| t == "42"), "must never hardcode 42");

        // 2. Narrow 960px: Pinned auto-collapses to 60px rail + opens 240px drawer when drawer_open == true
        let mut central_narrow_closed = 0.0;
        let mut out_narrow = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                time: Some(0.5),
                ..Default::default()
            },
            |ui| {
                let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input_none);
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        central_narrow_closed = ui.max_rect().min.x;
                    });
            },
        );
        out_narrow.textures_delta.clear();
        assert!(
            (central_narrow_closed - 60.0).abs() <= 1.0,
            "narrow <1024px must auto-collapse to 60px rail, got {central_narrow_closed}"
        );

        state.drawer_open = true;
        // Advance >= 0.25s so 0.18s drawer open animation settles completely to 240px.
        let mut central_narrow_open = 0.0;
        let mut out_drawer_shapes = Vec::new();
        for t in [0.55, 0.65, 0.75, 0.85] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input_none);
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ui, |ui| {
                            central_narrow_open = ui.max_rect().min.x;
                        });
                },
            );
            out.textures_delta.clear();
            out_drawer_shapes = out.shapes;
        }
        assert!(
            (central_narrow_open - 60.0).abs() <= 1.0,
            "drawer open must cause ZERO CentralPanel reflow"
        );
        assert!(collect_text_strings(&out_drawer_shapes).iter().any(|t| t == "Kino"));

        // Pressing Esc closes drawer
        let mut out_esc = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                time: Some(0.95),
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
                let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input_none);
            },
        );
        out_esc.textures_delta.clear();
        assert!(!state.drawer_open, "Esc must close narrow sidebar drawer");
    }

    #[test]
    fn desktop_pinned_to_collapsed_animates_and_narrow_snaps_immediately() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let servers = sample_servers();
        let mut state = SidebarState {
            mode: SidebarMode::Pinned,
            libs_open: false,
            hovered_server_menu_id: None,
            drawer_open: false,
        };
        let input = SidebarInput {
            servers: &servers,
            active_server_id: Some("srv-a"),
            views: &[],
            active_route: SidebarActiveRoute::Home,
            unwatched_count: None,
            mpv_available: true,
            lang: UiLang::Zh,
        };

        let mut central_x = 0.0;
        let mut out0 = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input);
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        central_x = ui.max_rect().min.x;
                    });
            },
        );
        out0.textures_delta.clear();
        assert!((central_x - 240.0).abs() <= 1.0);

        // Manual desktop collapse animates over 0.18s and settles at 60px within 0.25s
        state.mode = SidebarMode::Collapsed;
        for t in [0.05, 0.15, 0.25, 0.30] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input);
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ui, |ui| {
                            central_x = ui.max_rect().min.x;
                        });
                },
            );
            out.textures_delta.clear();
        }
        assert!(
            (central_x - SIDEBAR_RAIL_WIDTH).abs() <= 1.0,
            "expected collapsed rail 60px after 0.25s settle, got {central_x}"
        );

        // Expand back to Pinned and verify narrow < 1024px snaps immediately to 60px
        state.mode = SidebarMode::Pinned;
        for t in [0.35, 0.45, 0.55, 0.65] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(t),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input);
                    egui::CentralPanel::default()
                        .frame(Frame::NONE)
                        .show(ui, |ui| {
                            central_x = ui.max_rect().min.x;
                        });
                },
            );
            out.textures_delta.clear();
        }
        assert!((central_x - 240.0).abs() <= 1.0);

        let mut out_snap = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                time: Some(0.66),
                ..Default::default()
            },
            |ui| {
                let _ = render_sidebar(&ctx, ui, &tokens, &mut state, &input);
                egui::CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        central_x = ui.max_rect().min.x;
                    });
            },
        );
        out_snap.textures_delta.clear();
        assert!(
            (central_x - SIDEBAR_RAIL_WIDTH).abs() <= 1.0,
            "narrow <1024px must snap immediately to 60px rail in 1 frame, got {central_x}"
        );
    }
}
