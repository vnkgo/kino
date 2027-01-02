use crate::core::emby::{redact_sensitive, LineLatencyResult};
use crate::core::store::PublicServerProfile;
use crate::ui::i18n::{tr, UiLang};
use crate::ui::theme::{radii, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, frosted_glass_frame, hairline_separator, icon_circle_button, paint_icon,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Order,
    Pos2, Rect, RichText, ScrollArea, Sense, Spinner, Ui, pos2, vec2,
};
use egui_phosphor::regular;
use std::collections::HashSet;

#[derive(Debug, Clone, Default)]
pub struct RouteSwitchState {
    pub open: bool,
    pub testing: bool,
    pub results: Vec<LineLatencyResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteSwitchAction {
    None,
    Close,
    TestLines(String),
    SwitchRoute {
        server_id: String,
        url: String,
    },
}

#[derive(Debug, Clone)]
struct RouteLineEntry {
    url: String,
    is_current: bool,
}

pub fn normalize_url_key(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_ascii_lowercase()
}

pub fn display_host(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("HTTPS://"))
        .or_else(|| trimmed.strip_prefix("HTTP://"))
        .unwrap_or(trimmed);
    stripped.trim_end_matches('/').to_string()
}

fn collect_route_lines(server: &PublicServerProfile) -> Vec<RouteLineEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let primary_key = normalize_url_key(&server.url);
    if !server.url.trim().is_empty() {
        seen.insert(primary_key.clone());
        out.push(RouteLineEntry {
            url: server.url.trim().to_string(),
            is_current: true,
        });
    }
    for b in &server.backup_urls {
        let trimmed = b.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = normalize_url_key(trimmed);
        if seen.insert(key.clone()) {
            out.push(RouteLineEntry {
                url: trimmed.to_string(),
                is_current: key == primary_key,
            });
        }
    }
    out
}

pub fn render_route_switch_popover(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut RouteSwitchState,
    server: &PublicServerProfile,
    anchor_pos: Pos2,
) -> RouteSwitchAction {
    let open_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("route_switch_open_anim"),
        state.open,
        0.14,
    ));
    if !state.open {
        ctx.data_mut(|d| {
            d.remove::<u64>(Id::unique("route_switch_opened_frame"));
        });
        return RouteSwitchAction::None;
    }

    let current_frame = ctx.cumulative_pass_nr();
    let opened_frame = ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with(Id::unique("route_switch_opened_frame"), || current_frame)
    });
    let just_opened = current_frame <= opened_frame.saturating_add(1);

    let mut action = RouteSwitchAction::None;
    let lines = collect_route_lines(server);

    let content_rect = ctx.content_rect();
    let pop_w = 336.0_f32.min((content_rect.width() - 16.0).max(260.0));
    let clamped_x = anchor_pos.x.clamp(
        content_rect.min.x + 8.0,
        (content_rect.max.x - pop_w - 8.0).max(content_rect.min.x + 8.0),
    );
    let clamped_y = anchor_pos.y.clamp(
        content_rect.min.y + 8.0,
        (content_rect.max.y - 180.0).max(content_rect.min.y + 8.0),
    );

    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && open_t >= 0.99;
    let area_resp = Area::new(Id::unique("route_switch_popover_area"))
        .order(Order::Foreground)
        .fixed_pos(pos2(clamped_x, clamped_y))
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
                        ui.set_width((pop_w - 32.0).max(220.0));
                        ui.spacing_mut().item_spacing.y = 8.0;

                        // Header row: server title + route count + Ping + Close
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} · {}",
                                            server.name,
                                            tr(lang, "线路切换", "Route Switcher")
                                        ))
                                        .size(13.5)
                                        .strong()
                                        .color(tokens.text),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let (dot_r, _) = ui
                                        .allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                                    ui.painter().circle_filled(
                                        dot_r.center(),
                                        3.0,
                                        tokens.secondary,
                                    );
                                    let sub_txt = match lang {
                                        UiLang::Zh => format!("共 {} 条可用线路", lines.len()),
                                        UiLang::En => format!("{} available routes", lines.len()),
                                    };
                                    ui.label(
                                        RichText::new(sub_txt)
                                            .size(11.0)
                                            .color(tokens.muted),
                                    );
                                });
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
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
                                    action = RouteSwitchAction::Close;
                                }

                                let ping_btn = ui
                                    .scope(|ui| {
                                        let v = ui.visuals_mut();
                                        v.widgets.hovered.bg_fill = tokens.surface_high;
                                        v.widgets.hovered.weak_bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_stroke =
                                            Stroke::new(1.0, tokens.border_strong);
                                        ui.add_enabled(
                                            !state.testing,
                                            egui::Button::new(
                                                RichText::new(if state.testing {
                                                    tr(lang, "测速中…", "Pinging…").to_string()
                                                } else {
                                                    format!(
                                                        "{}  {}",
                                                        regular::ACTIVITY,
                                                        tr(lang, "测速", "Ping")
                                                    )
                                                })
                                                .size(11.5)
                                                .color(tokens.text),
                                            )
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(14))
                                            .min_size(vec2(66.0, 26.0)),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                    })
                                    .inner;
                                if state.testing {
                                    ui.add(Spinner::new().size(13.0).color(tokens.secondary));
                                }
                                if ping_btn.clicked() {
                                    state.testing = true;
                                    action = RouteSwitchAction::TestLines(server.id.clone());
                                }
                            });
                        });

                        hairline_separator(ui, tokens);

                        ScrollArea::vertical()
                            .id_salt("route_switch_lines_scroll")
                            .max_height(240.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 6.0;
                                for line in &lines {
                                    let line_key = normalize_url_key(&line.url);
                                    let latency = state
                                        .results
                                        .iter()
                                        .find(|r| normalize_url_key(&r.url) == line_key);
                                    if render_route_row(ui, tokens, lang, line, latency) {
                                        if line.is_current {
                                            action = RouteSwitchAction::Close;
                                        } else {
                                            action = RouteSwitchAction::SwitchRoute {
                                                server_id: server.id.clone(),
                                                url: line.url.clone(),
                                            };
                                        }
                                    }
                                }
                            });
                    });
                },
            );
        });

    if action == RouteSwitchAction::None {
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        if esc || (!just_opened && area_resp.response.clicked_elsewhere()) {
            action = RouteSwitchAction::Close;
        }
    }

    if matches!(
        action,
        RouteSwitchAction::Close | RouteSwitchAction::SwitchRoute { .. }
    ) {
        state.open = false;
    }

    action
}

fn render_latency_chip(ui: &mut Ui, accent: Color32, text: &str) {
    Frame::new()
        .fill(accent.gamma_multiply(0.16))
        .stroke(Stroke::new(1.0, accent.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (dot_r, _) = ui.allocate_exact_size(vec2(5.0, 5.0), Sense::hover());
                ui.painter().circle_filled(dot_r.center(), 2.5, accent);
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(FontId::new(10.5, FontFamily::Monospace))
                            .strong()
                            .color(accent),
                    )
                    .extend(),
                );
            });
        });
}

fn render_route_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    line: &RouteLineEntry,
    latency: Option<&LineLatencyResult>,
) -> bool {
    let w = ui.available_width();
    let row_h = if line.is_current { 46.0 } else { 38.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("route_row_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let liquid_glass = tokens.mode.is_dark() && tokens.glass_strong_tint.a() < 220;
        let bg = if line.is_current {
            tokens.surface_high
        } else {
            tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t)
        };
        let border = if liquid_glass {
            if line.is_current {
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 64))
            } else {
                Stroke::NONE
            }
        } else if line.is_current {
            Stroke::new(1.0, tokens.primary)
        } else {
            Stroke::new(1.0, tokens.border.lerp_to_gamma(tokens.border_strong, hover_t))
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            bg,
            border,
            StrokeKind::Inside,
        );

        let mut text_x = rect.min.x + 10.0;
        if line.is_current {
            paint_icon(
                ui,
                pos2(rect.min.x + 16.0, rect.min.y + 14.0),
                regular::CHECK,
                13.0,
                tokens.primary,
            );
            text_x = rect.min.x + 28.0;
        }

        let host_label = display_host(&line.url);
        let right_reserve = if latency.is_some() { 90.0 } else { 14.0 };
        let max_text_w = (rect.max.x - text_x - right_reserve).max(40.0);
        let host_y = if line.is_current {
            rect.min.y + 14.0
        } else {
            rect.center().y
        };

        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_size(
                    pos2(text_x, host_y - 8.0),
                    vec2(max_text_w, 16.0),
                ))
                .layout(Layout::left_to_right(Align::Center)),
        );
        child_ui.add(
            egui::Label::new(
                RichText::new(host_label)
                    .font(FontId::new(11.5, FontFamily::Monospace))
                    .color(tokens.text),
            )
            .truncate()
            .selectable(false),
        );

        if line.is_current {
            ui.painter().text(
                pos2(text_x, rect.min.y + 32.0),
                egui::Align2::LEFT_CENTER,
                tr(lang, "当前线路", "Current route"),
                FontId::proportional(10.5),
                tokens.primary,
            );
        }

        if let Some(lat) = latency {
            let pill_rect = Rect::from_min_size(
                pos2(rect.max.x - 84.0, rect.center().y - 11.0),
                vec2(76.0, 22.0),
            );
            let mut badge_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(pill_rect)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            if lat.ok {
                let accent = if lat.latency_ms < 180 {
                    tokens.secondary
                } else {
                    tokens.warn
                };
                render_latency_chip(&mut badge_ui, accent, &format!("{} ms", lat.latency_ms));
            } else {
                let err_txt = lat
                    .error
                    .as_deref()
                    .map(redact_sensitive)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| tr(lang, "失败", "Err").to_string());
                let short: String = err_txt.chars().take(10).collect();
                render_latency_chip(&mut badge_ui, tokens.danger, &short);
            }
        }
    }

    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::Shape;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String, Color32)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String, Color32)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Text(ts) => {
                    let col = ts
                        .override_text_color
                        .or_else(|| ts.galley.job.sections.first().map(|s| s.format.color))
                        .unwrap_or(Color32::TRANSPARENT);
                    out.push((ts.visual_bounding_rect(), ts.galley.text().to_string(), col));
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
    fn normalize_and_display_host_strip_scheme_and_slashes() {
        assert_eq!(
            normalize_url_key("  HTTPS://Demo.Local:8096/ "),
            "https://demo.local:8096"
        );
        assert_eq!(display_host("https://edge1.example.test:8920/"), "edge1.example.test:8920");
        assert_eq!(display_host("http://127.0.0.1:8096/"), "127.0.0.1:8096");
    }

    #[test]
    fn route_switch_popover_renders_latency_and_redacts_errors() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);

        let server = PublicServerProfile {
            id: "srv-1".into(),
            name: "Home NAS".into(),
            url: "https://primary.example.test:8920".into(),
            backup_urls: vec![
                "https://backup.example.test:8920".into(),
                "http://bad.example.test:8096".into(),
            ],
            username: "viewer".into(),
            user_id: "u1".into(),
            authenticated: true,
            device_id: "d1".into(),
            client_preset: "senplayer".into(),
            client_name: "NERV".into(),
            device_name: "PC".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        };

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut state = RouteSwitchState {
                open: true,
                testing: false,
                results: vec![
                    LineLatencyResult {
                        url: "https://primary.example.test:8920".into(),
                        latency_ms: 42,
                        ok: true,
                        error: None,
                    },
                    LineLatencyResult {
                        url: "https://backup.example.test:8920".into(),
                        latency_ms: 260,
                        ok: true,
                        error: None,
                    },
                    LineLatencyResult {
                        url: "http://bad.example.test:8096".into(),
                        latency_ms: 0,
                        ok: false,
                        error: Some("Token=secret_tok_99".into()),
                    },
                ],
            };

            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |_| {
                    let _ = render_route_switch_popover(
                        &ctx,
                        &tokens,
                        UiLang::Zh,
                        &mut state,
                        &server,
                        pos2(1100.0, 56.0),
                    );
                });
                out.textures_delta.clear();
                if step == 1 {
                    let texts = collect_text_shapes(&out.shapes);
                    let fast_col = texts
                        .iter()
                        .find(|(_, t, _)| t == "42 ms")
                        .map(|(_, _, c)| *c)
                        .expect("42 ms pill rendered");
                    assert_eq!(fast_col, tokens.secondary);
                    assert!(texts.iter().any(|(_, t, _)| t == "260 ms"));
                    assert!(!texts.iter().any(|(_, t, _)| t.contains("secret_tok_99")));
                }
            }
        }

        // Secondary viewport skips GL callback
        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay_route");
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
        let mut state = RouteSwitchState {
            open: true,
            ..Default::default()
        };
        let mut sec_shapes = Vec::new();
        for step in 0..2 {
            let raw_sec = egui::RawInput {
                viewport_id: secondary_vp,
                viewports: viewports.clone(),
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(step as f64 * 0.05),
                ..Default::default()
            };
            let mut out_sec = ctx.run_ui(raw_sec, |_| {
                let _ = render_route_switch_popover(
                    &ctx,
                    &tokens,
                    UiLang::En,
                    &mut state,
                    &server,
                    pos2(900.0, 56.0),
                );
            });
            out_sec.textures_delta.clear();
            sec_shapes = out_sec.shapes;
        }
        assert!(
            !collect_text_shapes(&sec_shapes).is_empty(),
            "secondary viewport must actually render route popover text"
        );
        assert!(!sec_shapes.iter().any(|cs| has_callback(&cs.shape)));
    }
}
