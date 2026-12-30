use crate::core::emby::{OtherSourceMatch, OtherSourcesQuery};
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::theme::{radii, typography, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, empty_state, frosted_glass_frame, hairline_separator, icon_circle_button,
    loading_spinner, primary_cta_button, tech_badge,
};
use egui::epaint::{CornerRadius, RectShape, Shape, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Order,
    RichText, ScrollArea, Sense, Ui, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct OtherSourcesDialogState {
    pub open: bool,
    pub query: Option<OtherSourcesQuery>,
    pub query_subtitle: String,
    pub loading: bool,
    pub matches: Vec<OtherSourceMatch>,
    pub error: Option<String>,
}

impl OtherSourcesDialogState {
    pub fn open_with_query(&mut self, query: OtherSourcesQuery) {
        self.query_subtitle = if query.item_type.as_deref() == Some("Episode")
            && query.series_name.is_some()
        {
            format!(
                "{} · S{:02}E{:02}",
                query.series_name.as_deref().unwrap_or(""),
                query.parent_index_number.unwrap_or(1),
                query.index_number.unwrap_or(1)
            )
        } else if let Some(y) = query.year {
            format!("{} · {y}", query.title)
        } else {
            query.title.clone()
        };
        self.query = Some(query);
        self.open = true;
        self.loading = true;
        self.matches.clear();
        self.error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.loading = false;
    }
}

#[derive(Debug, Clone)]
pub enum OtherSourcesDialogAction {
    None,
    Refresh,
    SelectSource {
        match_item: OtherSourceMatch,
        media_source_id: Option<String>,
    },
    Close,
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= GB {
        format!("{:.2} GB", bytes as f64 / GB)
    } else {
        format!("{:.0} MB", bytes as f64 / MB)
    }
}

fn format_source_badges(src: &Value) -> Vec<(String, bool)> {
    let mut badges = Vec::new();
    if let Some(container) = src.get("Container").and_then(|v| v.as_str()) {
        if !container.trim().is_empty() {
            badges.push((container.to_ascii_uppercase(), false));
        }
    }
    if let Some(streams) = src.get("MediaStreams").and_then(|v| v.as_array()) {
        if let Some(video) = streams
            .iter()
            .find(|s| s.get("Type").and_then(|v| v.as_str()) == Some("Video"))
        {
            let w = video.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
            let h = video.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
            if w >= 3800 || h >= 2000 {
                badges.push(("4K".to_string(), true));
            } else if h > 0 {
                badges.push((format!("{h}P"), true));
            }
            if let Some(codec) = video.get("Codec").and_then(|v| v.as_str()) {
                if !codec.trim().is_empty() {
                    badges.push((codec.to_ascii_uppercase(), false));
                }
            }
        }
    }
    if let Some(br) = src.get("Bitrate").and_then(|v| v.as_u64()) {
        if br > 0 {
            badges.push((format!("{:.1} Mbps", br as f64 / 1_000_000.0), false));
        }
    }
    if let Some(sz) = src.get("Size").and_then(|v| v.as_u64()) {
        let s = format_bytes_human(sz);
        if !s.is_empty() {
            badges.push((s, false));
        }
    }
    badges
}

fn modal_bounds(screen: egui::Rect) -> (f32, f32) {
    let max_avail_w = (screen.width() - 32.0).max(280.0);
    let modal_w = max_avail_w.min(680.0);
    let modal_max_h = (screen.height() - 48.0).max(260.0);
    (modal_w, modal_max_h)
}

fn mono_badge(ui: &mut Ui, _tokens: &ThemeTokens, text: &str, color: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .strong()
                        .color(color),
                )
                .extend(),
            );
        });
}

fn render_source_badges(ui: &mut Ui, tokens: &ThemeTokens, badges: &[(String, bool)]) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        for (b, is_accent) in badges {
            if *is_accent {
                mono_badge(ui, tokens, b, tokens.primary, tokens.active_bg);
            } else {
                tech_badge(ui, tokens, b);
            }
        }
    });
}

pub fn render_other_sources_dialog(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut OtherSourcesDialogState,
) -> OtherSourcesDialogAction {
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("other_sources_backdrop_fade"),
        state.open,
        0.15,
    ));
    if !state.open {
        return OtherSourcesDialogAction::None;
    }

    let mut action = OtherSourcesDialogAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return OtherSourcesDialogAction::Close;
    }

    let screen = ctx.content_rect();
    let backdrop_alpha = (165.0 * fade_t).round().clamp(0.0, 255.0) as u8;
    Area::new(Id::unique("other_sources_backdrop"))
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
                action = OtherSourcesDialogAction::Close;
            }
        });

    let (modal_w, modal_max_h) = modal_bounds(screen);
    let inner_w = (modal_w - 40.0).max(240.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    Area::new(Id::unique("other_sources_window"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                radii::XL,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| {
                        ui.set_width(inner_w);
                        ui.set_max_height(modal_max_h);
                        ui.spacing_mut().item_spacing.y = 12.0;

                        // Header
                        ui.horizontal(|ui| {
                            Frame::new()
                                .fill(tokens.active_bg)
                                .stroke(Stroke::new(1.0, tokens.primary.gamma_multiply(0.45)))
                                .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
                                .inner_margin(Margin::same(7))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(regular::GLOBE)
                                            .size(16.0)
                                            .color(tokens.primary),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.set_max_width((inner_w - 170.0).max(120.0));
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(typography::headline_md(
                                    tr(lang, "搜索其他服务器播放源", "Other Server Sources"),
                                    tokens.text,
                                ));
                                let sub_lbl = match lang {
                                    UiLang::Zh => format!("当前目标：{}", state.query_subtitle),
                                    UiLang::En => format!("Target: {}", state.query_subtitle),
                                };
                                ui.add(
                                    egui::Label::new(typography::body_sm(sub_lbl, tokens.muted))
                                        .truncate(),
                                );
                            });

                            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if icon_circle_button(
                                    ui,
                                    tokens,
                                    28.0,
                                    regular::X,
                                    false,
                                    Some(common::close(lang)),
                                )
                                .clicked()
                                {
                                    state.close();
                                    action = OtherSourcesDialogAction::Close;
                                }

                                let refresh_clicked = ui
                                    .scope(|ui| {
                                        let v = ui.visuals_mut();
                                        v.widgets.hovered.weak_bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_stroke =
                                            Stroke::new(1.5, tokens.primary);
                                        ui.add_enabled(
                                            !state.loading,
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "{}  {}",
                                                    regular::ARROWS_CLOCKWISE,
                                                    tr(lang, "重新搜索", "Refresh")
                                                ))
                                                .size(12.0)
                                                .color(tokens.text),
                                            )
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(
                                                radii::DEFAULT as u8,
                                            ))
                                            .min_size(vec2(0.0, 28.0)),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    })
                                    .inner;
                                if refresh_clicked {
                                    state.loading = true;
                                    state.error = None;
                                    action = OtherSourcesDialogAction::Refresh;
                                }
                            });
                        });

                        if let Some(ref err) = state.error {
                            Frame::new()
                                .fill(tokens.danger.gamma_multiply(0.14))
                                .stroke(Stroke::new(1.0, tokens.danger.gamma_multiply(0.5)))
                                .corner_radius(CornerRadius::same(radii::MD as u8))
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(err)
                                            .size(12.0)
                                            .color(tokens.danger_text),
                                    );
                                });
                        }

                        hairline_separator(ui, tokens);

                        let body_max_h = (modal_max_h - 120.0).max(150.0);
                        ScrollArea::vertical()
                            .id_salt("other_sources_scroll")
                            .max_height(body_max_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                if state.loading {
                                    ui.add_space(36.0);
                                    ui.centered_and_justified(|ui| {
                                        loading_spinner(
                                            ui,
                                            tokens,
                                            Some(tr(
                                                lang,
                                                "正在检索其他已连接服务器片源…",
                                                "Searching other connected servers…",
                                            )),
                                        );
                                    });
                                    ui.add_space(36.0);
                                    return;
                                }

                                if state.matches.is_empty() {
                                    empty_state(
                                        ui,
                                        tokens,
                                        regular::HARD_DRIVES,
                                        tr(
                                            lang,
                                            "暂未在其他服务器找到匹配片源",
                                            "No Sources Found on Other Servers",
                                        ),
                                        tr(
                                            lang,
                                            "可尝试添加更多 Emby 服务器，或确认目标服务器已完成登录认证。",
                                            "Add more Emby servers or ensure your servers are signed in.",
                                        ),
                                    );
                                    return;
                                }

                                let matches_snapshot = state.matches.clone();
                                for (idx, m) in matches_snapshot.iter().enumerate() {
                                    if idx > 0 {
                                        ui.add_space(6.0);
                                        hairline_separator(ui, tokens);
                                        ui.add_space(8.0);
                                    }

                                    let (reason_lbl, reason_bg, reason_fg) =
                                        match m.match_reason.as_str() {
                                            "provider_id" => (
                                                "PROVIDER ID",
                                                tokens.success.gamma_multiply(0.16),
                                                tokens.success,
                                            ),
                                            "exact_title" => (
                                                tr(lang, "精确匹配", "EXACT MATCH"),
                                                tokens.active_bg,
                                                tokens.primary,
                                            ),
                                            _ => (
                                                tr(lang, "模糊匹配", "FUZZY MATCH"),
                                                tokens.warn.gamma_multiply(0.16),
                                                tokens.warn,
                                            ),
                                        };

                                    let item_name = m
                                        .item
                                        .get("Name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("Untitled");
                                    let item_type = m
                                        .item
                                        .get("Type")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("");
                                    let display_name = if item_type == "Episode" {
                                        let series = m
                                            .item
                                            .get("SeriesName")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("");
                                        let s = m
                                            .item
                                            .get("ParentIndexNumber")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(1);
                                        let e = m
                                            .item
                                            .get("IndexNumber")
                                            .and_then(|v| v.as_u64())
                                            .unwrap_or(1);
                                        if series.is_empty() {
                                            format!("S{s:02}E{e:02} {item_name}")
                                        } else {
                                            format!("{series} · S{s:02}E{e:02} {item_name}")
                                        }
                                    } else {
                                        item_name.to_string()
                                    };

                                    let sources: Vec<Value> = if !m.sources.is_empty() {
                                        m.sources.clone()
                                    } else {
                                        m.item
                                            .get("MediaSources")
                                            .and_then(|v| v.as_array())
                                            .cloned()
                                            .unwrap_or_default()
                                    };

                                    let render_match_header = |ui: &mut Ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                                            mono_badge(
                                                ui,
                                                tokens,
                                                &format!(
                                                    "{}  {}",
                                                    regular::HARD_DRIVES,
                                                    m.server_name
                                                ),
                                                tokens.secondary,
                                                tokens.secondary.gamma_multiply(0.16),
                                            );
                                            mono_badge(ui, tokens, reason_lbl, reason_fg, reason_bg);
                                            if let Some(y) = m
                                                .item
                                                .get("ProductionYear")
                                                .and_then(|v| v.as_u64())
                                            {
                                                tech_badge(ui, tokens, &y.to_string());
                                            }
                                        });
                                        ui.add_space(2.0);
                                        ui.label(
                                            RichText::new(&display_name)
                                                .size(14.0)
                                                .strong()
                                                .color(tokens.text),
                                        );
                                    };

                                    if sources.is_empty() {
                                        let bg_idx = ui.painter().add(Shape::Noop);
                                        let card_resp = Frame::new()
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::same(12))
                                            .show(ui, |ui| {
                                                ui.set_width((inner_w - 24.0).max(160.0));
                                                if inner_w >= 430.0 {
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.set_max_width(
                                                                (inner_w - 156.0).max(140.0),
                                                            );
                                                            render_match_header(ui);
                                                        });
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if primary_cta_button(
                                                                    ui,
                                                                    tokens,
                                                                    Some(regular::PLAY),
                                                                    tr(
                                                                        lang,
                                                                        "切换播放",
                                                                        "Play Here",
                                                                    ),
                                                                )
                                                                .clicked()
                                                                {
                                                                    state.close();
                                                                    action =
                                                                        OtherSourcesDialogAction::SelectSource {
                                                                            match_item: m.clone(),
                                                                            media_source_id: None,
                                                                        };
                                                                }
                                                            },
                                                        );
                                                    });
                                                } else {
                                                    render_match_header(ui);
                                                    ui.add_space(6.0);
                                                    if primary_cta_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::PLAY),
                                                        tr(lang, "切换播放", "Play Here"),
                                                    )
                                                    .clicked()
                                                    {
                                                        state.close();
                                                        action =
                                                            OtherSourcesDialogAction::SelectSource {
                                                                match_item: m.clone(),
                                                                media_source_id: None,
                                                            };
                                                    }
                                                }
                                            });
                                        let card_rect = card_resp.response.rect;
                                        if card_rect.is_positive() && ui.is_rect_visible(card_rect) {
                                            let hovered = ui.rect_contains_pointer(card_rect);
                                            let hover_t = ease_out_cubic(
                                                ui.ctx().animate_bool_with_time(
                                                    Id::unique(("other_src_card_hover", idx)),
                                                    hovered,
                                                    0.14,
                                                ),
                                            );
                                            ui.painter().set(
                                                bg_idx,
                                                Shape::Rect(RectShape::new(
                                                    card_rect,
                                                    CornerRadius::same(radii::MD as u8),
                                                    tokens.surface.lerp_to_gamma(
                                                        tokens.surface_high,
                                                        hover_t,
                                                    ),
                                                    Stroke::new(
                                                        1.0 + 0.5 * hover_t,
                                                        tokens.border.lerp_to_gamma(
                                                            tokens.primary,
                                                            hover_t,
                                                        ),
                                                    ),
                                                    StrokeKind::Inside,
                                                )),
                                            );
                                        }
                                    } else {
                                        render_match_header(ui);
                                        ui.add_space(6.0);
                                    }

                                    for src in &sources {
                                        let msid = src
                                            .get("Id")
                                            .and_then(|v| v.as_str())
                                            .map(|s| s.to_string());
                                        let src_name = src
                                            .get("Name")
                                            .or_else(|| src.get("Container"))
                                            .and_then(|v| v.as_str())
                                            .unwrap_or(tr(lang, "直连片源", "Direct Source"));
                                        let hover_id = Id::unique((
                                            "other_src_row_hover",
                                            idx,
                                            msid.as_deref().unwrap_or(src_name),
                                        ));
                                        let badges = format_source_badges(src);

                                        let bg_idx = ui.painter().add(Shape::Noop);
                                        let row_resp = Frame::new()
                                            .fill(Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::symmetric(12, 10))
                                            .show(ui, |ui| {
                                                ui.set_width((inner_w - 24.0).max(160.0));
                                                if inner_w >= 430.0 {
                                                    ui.horizontal(|ui| {
                                                        ui.vertical(|ui| {
                                                            ui.set_max_width(
                                                                (inner_w - 160.0).max(140.0),
                                                            );
                                                            ui.spacing_mut().item_spacing.y = 6.0;
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(format!(
                                                                        "{}  {src_name}",
                                                                        regular::FILM_STRIP
                                                                    ))
                                                                    .size(13.0)
                                                                    .strong()
                                                                    .color(tokens.text),
                                                                )
                                                                .truncate(),
                                                            );
                                                            render_source_badges(
                                                                ui, tokens, &badges,
                                                            );
                                                        });

                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                if primary_cta_button(
                                                                    ui,
                                                                    tokens,
                                                                    Some(regular::PLAY),
                                                                    tr(
                                                                        lang,
                                                                        "切换播放",
                                                                        "Play Here",
                                                                    ),
                                                                )
                                                                .clicked()
                                                                {
                                                                    state.close();
                                                                    action =
                                                                        OtherSourcesDialogAction::SelectSource {
                                                                            match_item: m.clone(),
                                                                            media_source_id: msid,
                                                                        };
                                                                }
                                                            },
                                                        );
                                                    });
                                                } else {
                                                    ui.spacing_mut().item_spacing.y = 6.0;
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(format!(
                                                                "{}  {src_name}",
                                                                regular::FILM_STRIP
                                                            ))
                                                            .size(13.0)
                                                            .strong()
                                                            .color(tokens.text),
                                                        )
                                                        .truncate(),
                                                    );
                                                    render_source_badges(ui, tokens, &badges);
                                                    if primary_cta_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::PLAY),
                                                        tr(lang, "切换播放", "Play Here"),
                                                    )
                                                    .clicked()
                                                    {
                                                        state.close();
                                                        action =
                                                            OtherSourcesDialogAction::SelectSource {
                                                                match_item: m.clone(),
                                                                media_source_id: msid,
                                                            };
                                                    }
                                                }
                                            });
                                        let row_rect = row_resp.response.rect;
                                        if row_rect.is_positive() && ui.is_rect_visible(row_rect) {
                                            let hovered = ui.rect_contains_pointer(row_rect);
                                            let hover_t = ease_out_cubic(
                                                ui.ctx().animate_bool_with_time(
                                                    hover_id,
                                                    hovered,
                                                    0.14,
                                                ),
                                            );
                                            ui.painter().set(
                                                bg_idx,
                                                Shape::Rect(RectShape::new(
                                                    row_rect,
                                                    CornerRadius::same(radii::MD as u8),
                                                    tokens.surface.lerp_to_gamma(
                                                        tokens.surface_high,
                                                        hover_t,
                                                    ),
                                                    Stroke::new(
                                                        1.0 + 0.5 * hover_t,
                                                        tokens.border.lerp_to_gamma(
                                                            tokens.primary,
                                                            hover_t,
                                                        ),
                                                    ),
                                                    StrokeKind::Inside,
                                                )),
                                            );
                                        }
                                        ui.add_space(6.0);
                                    }
                                }
                            });
                    });
                },
            );
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::ThemeMode;
    use egui::{pos2, Context, Event, Rect};
    use serde_json::json;

    #[test]
    fn other_sources_formatting_and_query_subtitle() {
        assert_eq!(format_bytes_human(0), "");
        assert_eq!(format_bytes_human(512 * 1024 * 1024), "512 MB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GB");

        let src = json!({
            "Container": "mkv",
            "Bitrate": 24_500_000u64,
            "Size": 19_327_352_832u64,
            "MediaStreams": [
                { "Type": "Video", "Width": 3840, "Height": 2160, "Codec": "hevc" }
            ]
        });
        let badges = format_source_badges(&src);
        assert!(badges.contains(&("MKV".to_string(), false)));
        assert!(badges.contains(&("4K".to_string(), true)));
        assert!(badges.contains(&("HEVC".to_string(), false)));
        assert!(badges.contains(&("24.5 Mbps".to_string(), false)));
        assert!(badges.contains(&("18.00 GB".to_string(), false)));

        let mut state = OtherSourcesDialogState::default();
        state.open_with_query(OtherSourcesQuery {
            exclude_server_id: None,
            item_id: Some("ep1".into()),
            title: "Episode 5".into(),
            original_title: None,
            year: Some(2024),
            item_type: Some("Episode".into()),
            series_name: Some("Arcane".into()),
            parent_index_number: Some(2),
            index_number: Some(5),
            provider_ids: None,
        });
        assert_eq!(state.query_subtitle, "Arcane · S02E05");
        assert!(state.open);
        assert!(state.loading);
    }

    #[test]
    fn other_sources_dialog_renders_and_clamps_on_desktop_and_narrow_windows() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);

        let sample_match = OtherSourceMatch {
            server_id: "srv-2".into(),
            server_name: "Backup Emby".into(),
            item: json!({
                "Id": "m2",
                "Name": "Dune: Part Two",
                "Type": "Movie",
                "ProductionYear": 2024
            }),
            match_reason: "provider_id".into(),
            sources: vec![json!({
                "Id": "src-4k",
                "Name": "Dune.Part.Two.2024.2160p.REMUX.mkv",
                "Container": "mkv",
                "Bitrate": 62_400_000u64,
                "Size": 64_424_509_440u64,
                "MediaStreams": [
                    { "Type": "Video", "Width": 3840, "Height": 2160, "Codec": "hevc" }
                ]
            })],
        };

        for (w, h, tokens) in [
            (1280.0, 720.0, &dark),
            (360.0, 480.0, &dark),
            (840.0, 600.0, &light),
        ] {
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h));
            let (modal_w, modal_max_h) = modal_bounds(screen);
            assert!(modal_w <= screen.width(), "modal_w {modal_w} exceeded {w}");
            assert!(
                modal_max_h <= screen.height(),
                "modal_max_h {modal_max_h} exceeded {h}"
            );

            let mut state = OtherSourcesDialogState {
                open: true,
                query: None,
                query_subtitle: "Dune: Part Two · 2024".into(),
                loading: false,
                matches: vec![sample_match.clone()],
                error: None,
            };

            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut act = OtherSourcesDialogAction::None;
            let mut out = ctx.run_ui(raw, |ui| {
                act = render_other_sources_dialog(ui.ctx(), tokens, UiLang::Zh, &mut state);
            });
            out.textures_delta.clear();
            assert!(matches!(act, OtherSourcesDialogAction::None));
            assert!(state.open);
        }
    }

    #[test]
    fn other_sources_dialog_escape_closes() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = OtherSourcesDialogState {
            open: true,
            loading: true,
            ..Default::default()
        };

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut act = OtherSourcesDialogAction::None;
        let mut out = ctx.run_ui(raw, |ui| {
            act = render_other_sources_dialog(ui.ctx(), &dark, UiLang::En, &mut state);
        });
        out.textures_delta.clear();
        assert!(matches!(act, OtherSourcesDialogAction::Close));
        assert!(!state.open);
        assert!(!state.loading);
    }
}
