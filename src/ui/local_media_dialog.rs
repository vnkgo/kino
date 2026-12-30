use crate::core::local_media::LocalMediaInspection;
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::theme::{radii, typography, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, frosted_glass_frame, hairline_separator, icon_circle_button,
    primary_cta_button, search_input_frame, tech_badge,
};
use egui::epaint::{CornerRadius, RectShape, Shape, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Order,
    RichText, ScrollArea, Sense, TextEdit, Ui, vec2,
};
use egui_phosphor::regular;

#[derive(Debug, Clone, Default)]
pub struct LocalMediaDialogState {
    pub open: bool,
    pub path_input: String,
    pub picking: Option<&'static str>, // "file" | "folder"
    pub inspecting: bool,
    pub launching: bool,
    pub inspection: Option<LocalMediaInspection>,
    pub error: Option<String>,
}

impl LocalMediaDialogState {
    pub fn open_dialog(&mut self) {
        self.open = true;
        self.error = None;
        self.picking = None;
        self.inspecting = false;
        self.launching = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.error = None;
        self.picking = None;
        self.inspecting = false;
        self.launching = false;
    }
}

#[derive(Debug, Clone)]
pub enum LocalMediaDialogAction {
    None,
    PickFile,
    PickFolder,
    InspectPath(String),
    PlayNow(LocalMediaInspection),
    PlayFromPath(String),
    Close,
}

fn kind_label(kind: &str, lang: UiLang) -> (&'static str, &'static str, &'static str) {
    match kind {
        "bluray_bdmv" => (
            regular::DISC,
            "BDMV",
            tr(lang, "蓝光原盘目录 (BDMV)", "Blu-ray Disc Folder (BDMV)"),
        ),
        "bluray_iso" => (
            regular::DISC,
            "ISO",
            tr(lang, "蓝光原盘镜像 (.iso)", "Blu-ray Disc Image (.iso)"),
        ),
        _ => (
            regular::FILM_STRIP,
            "FILE",
            tr(lang, "本地 / 网络视频文件", "Local / Network Video File"),
        ),
    }
}

fn modal_bounds(screen: egui::Rect) -> (f32, f32) {
    let max_avail_w = (screen.width() - 32.0).max(280.0);
    let modal_w = max_avail_w.min(560.0);
    let modal_max_h = (screen.height() - 48.0).max(240.0);
    (modal_w, modal_max_h)
}

fn accent_mono_badge(ui: &mut Ui, _tokens: &ThemeTokens, text: &str, color: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.45)))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(8, 2))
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

fn picker_tile(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: &str,
    title: &str,
    spec_tag: &str,
    active: bool,
    enabled: bool,
    width: f32,
) -> egui::Response {
    let w = width.max(120.0);
    let h = 56.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    let hovered = enabled && resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("picker_tile_hover"),
        hovered,
        0.14,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if active {
            tokens.surface_high
        } else {
            tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t)
        };
        let border = if active {
            Stroke::new(2.0, tokens.primary)
        } else {
            Stroke::new(
                1.0 + 0.5 * hover_t,
                tokens.border.lerp_to_gamma(tokens.primary, hover_t),
            )
        };
        p.rect(
            rect,
            CornerRadius::same(radii::MD as u8),
            bg,
            border,
            StrokeKind::Inside,
        );

        let icon_box = egui::Rect::from_min_size(
            egui::pos2(rect.min.x + 12.0, rect.center().y - 16.0),
            vec2(32.0, 32.0),
        );
        p.rect(
            icon_box,
            CornerRadius::same(radii::DEFAULT as u8),
            if active || hovered {
                tokens.active_bg
            } else {
                tokens.well
            },
            Stroke::new(
                1.0,
                if active || hovered {
                    tokens.primary.gamma_multiply(0.55)
                } else {
                    tokens.border
                },
            ),
            StrokeKind::Inside,
        );
        p.text(
            icon_box.center(),
            egui::Align2::CENTER_CENTER,
            icon,
            FontId::proportional(16.0),
            if active || hovered {
                tokens.primary
            } else {
                tokens.text
            },
        );

        let text_x = icon_box.max.x + 10.0;
        let max_text_w = (rect.max.x - text_x - 10.0).max(40.0);
        let mut title_job = egui::text::LayoutJob::simple_singleline(
            title.to_string(),
            FontId::proportional(13.0),
            if enabled { tokens.text } else { tokens.muted },
        );
        title_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let title_galley = p.layout_job(title_job);
        p.galley(
            egui::pos2(text_x, rect.min.y + 10.0),
            title_galley,
            tokens.text,
        );

        let mut tag_job = egui::text::LayoutJob::simple_singleline(
            spec_tag.to_string(),
            FontId::new(11.0, FontFamily::Monospace),
            if active || hovered {
                tokens.primary
            } else {
                tokens.muted
            },
        );
        tag_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let tag_galley = p.layout_job(tag_job);
        p.galley(
            egui::pos2(text_x, rect.min.y + 30.0),
            tag_galley,
            tokens.muted,
        );
    }

    resp
}

pub fn render_local_media_dialog(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut LocalMediaDialogState,
) -> LocalMediaDialogAction {
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("local_media_backdrop_fade"),
        state.open,
        0.15,
    ));
    if !state.open {
        return LocalMediaDialogAction::None;
    }

    let mut action = LocalMediaDialogAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return LocalMediaDialogAction::Close;
    }

    let screen = ctx.content_rect();
    let backdrop_alpha = (165.0 * fade_t).round().clamp(0.0, 255.0) as u8;
    Area::new(Id::unique("local_media_backdrop"))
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
                action = LocalMediaDialogAction::Close;
            }
        });

    let (modal_w, modal_max_h) = modal_bounds(screen);
    let inner_w = (modal_w - 40.0).max(240.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    Area::new(Id::unique("local_media_window"))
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
                                        RichText::new(regular::HARD_DRIVE)
                                            .size(16.0)
                                            .color(tokens.primary),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(typography::headline_md(
                                    tr(
                                        lang,
                                        "打开本地 / NAS 影片与蓝光原盘",
                                        "Open Local / NAS Video & Blu-ray Disc",
                                    ),
                                    tokens.text,
                                ));
                                ui.label(typography::body_sm(
                                    tr(
                                        lang,
                                        "支持本地与局域网 SMB 视频文件、BDMV 原盘目录及 .iso 镜像免转码直出播放。",
                                        "Play local or LAN SMB video files, BDMV folders, and .iso Blu-ray images directly via built-in MPV.",
                                    ),
                                    tokens.muted,
                                ));
                            });
                            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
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
                                    action = LocalMediaDialogAction::Close;
                                }
                            });
                        });

                        let scroll_max_h = (modal_max_h - 132.0).max(120.0);
                        ScrollArea::vertical()
                            .id_salt("local_media_scroll")
                            .max_height(scroll_max_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(inner_w);
                                ui.spacing_mut().item_spacing.y = 12.0;

                                // Quick Picker Tiles
                                let busy =
                                    state.picking.is_some() || state.inspecting || state.launching;
                                let pick_file_lbl = if state.picking == Some("file") {
                                    tr(lang, "正在选择文件…", "Choosing file…")
                                } else {
                                    tr(lang, "选择视频 / .iso 镜像文件", "Choose Video / .iso File")
                                };
                                let pick_dir_lbl = if state.picking == Some("folder") {
                                    tr(lang, "正在选择目录…", "Choosing folder…")
                                } else {
                                    tr(lang, "选择 BDMV 蓝光原盘目录", "Choose BDMV Disc Folder")
                                };

                                if inner_w >= 430.0 {
                                    let tile_w = (inner_w - 10.0) * 0.5;
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 10.0;
                                        if picker_tile(
                                            ui,
                                            tokens,
                                            regular::FILM_STRIP,
                                            pick_file_lbl,
                                            "MKV · MP4 · ISO",
                                            state.picking == Some("file"),
                                            !busy,
                                            tile_w,
                                        )
                                        .clicked()
                                            && !busy
                                        {
                                            state.picking = Some("file");
                                            state.error = None;
                                            action = LocalMediaDialogAction::PickFile;
                                        }
                                        if picker_tile(
                                            ui,
                                            tokens,
                                            regular::FOLDER_OPEN,
                                            pick_dir_lbl,
                                            "BDMV · STREAM",
                                            state.picking == Some("folder"),
                                            !busy,
                                            tile_w,
                                        )
                                        .clicked()
                                            && !busy
                                        {
                                            state.picking = Some("folder");
                                            state.error = None;
                                            action = LocalMediaDialogAction::PickFolder;
                                        }
                                    });
                                } else {
                                    if picker_tile(
                                        ui,
                                        tokens,
                                        regular::FILM_STRIP,
                                        pick_file_lbl,
                                        "MKV · MP4 · ISO",
                                        state.picking == Some("file"),
                                        !busy,
                                        inner_w,
                                    )
                                    .clicked()
                                        && !busy
                                    {
                                        state.picking = Some("file");
                                        state.error = None;
                                        action = LocalMediaDialogAction::PickFile;
                                    }
                                    if picker_tile(
                                        ui,
                                        tokens,
                                        regular::FOLDER_OPEN,
                                        pick_dir_lbl,
                                        "BDMV · STREAM",
                                        state.picking == Some("folder"),
                                        !busy,
                                        inner_w,
                                    )
                                    .clicked()
                                        && !busy
                                    {
                                        state.picking = Some("folder");
                                        state.error = None;
                                        action = LocalMediaDialogAction::PickFolder;
                                    }
                                }

                                hairline_separator(ui, tokens);

                                // Manual Path + Inspect
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "本地路径或局域网 SMB 共享路径",
                                        "Local Path or LAN SMB UNC Path",
                                    ))
                                    .size(12.5)
                                    .strong()
                                    .color(tokens.text),
                                );

                                let input_id = ui.make_persistent_id("local_media_path_input");
                                let input_focused = ui.ctx().memory(|m| m.has_focus(input_id));
                                let trimmed = state.path_input.trim().to_string();
                                let inspect_lbl = if state.inspecting {
                                    tr(lang, "识别中…", "Inspecting…")
                                } else {
                                    tr(lang, "识别路径", "Inspect")
                                };
                                let inspect_btn_w = 96.0;
                                let stack_input = inner_w < 360.0;
                                let input_frame_w = if stack_input {
                                    inner_w
                                } else {
                                    (inner_w - inspect_btn_w - 8.0).max(140.0)
                                };

                                let mut submitted = false;
                                let mut clicked_inspect = false;
                                let inspect_enabled = !state.inspecting && !trimmed.is_empty();

                                let render_input = |ui: &mut Ui,
                                                    frame_w: f32,
                                                    st: &mut LocalMediaDialogState|
                                 -> bool {
                                    let mut enter_submit = false;
                                    ui.allocate_ui(vec2(frame_w, 36.0), |ui| {
                                        search_input_frame(tokens, input_focused).show(ui, |ui| {
                                            ui.set_width((frame_w - 24.0).max(80.0));
                                            let te_resp = ui.add(
                                                TextEdit::singleline(&mut st.path_input)
                                                    .id(input_id)
                                                    .frame(Frame::NONE)
                                                    .font(egui::TextStyle::Monospace)
                                                    .hint_text(tr(
                                                        lang,
                                                        "例如 D:\\Movies\\Movie.mkv 或 \\\\192.168.1.20\\Media\\BDMV",
                                                        "e.g. D:\\Movies\\Movie.mkv or \\\\192.168.1.20\\Media\\BDMV",
                                                    ))
                                                    .desired_width(f32::INFINITY),
                                            );
                                            if te_resp.changed() {
                                                st.inspection = None;
                                                st.error = None;
                                            }
                                            if te_resp.lost_focus()
                                                && ui.input(|i| i.key_pressed(Key::Enter))
                                                && !st.path_input.trim().is_empty()
                                            {
                                                enter_submit = true;
                                            }
                                        });
                                    });
                                    enter_submit
                                };

                                let render_inspect_btn = |ui: &mut Ui, btn_w: f32| -> bool {
                                    ui.scope(|ui| {
                                        let v = ui.visuals_mut();
                                        v.widgets.hovered.weak_bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_stroke =
                                            Stroke::new(1.5, tokens.primary);
                                        v.widgets.active.weak_bg_fill = tokens.surface_high;
                                        v.widgets.active.bg_fill = tokens.surface_high;
                                        ui.add_enabled(
                                            inspect_enabled,
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "{}  {inspect_lbl}",
                                                    regular::MAGNIFYING_GLASS
                                                ))
                                                .size(12.5)
                                                .color(tokens.text),
                                            )
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(
                                                radii::DEFAULT as u8,
                                            ))
                                            .min_size(vec2(btn_w, 34.0)),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    })
                                    .inner
                                };

                                if stack_input {
                                    submitted = render_input(ui, input_frame_w, state);
                                    clicked_inspect = render_inspect_btn(ui, inner_w);
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        submitted = render_input(ui, input_frame_w, state);
                                        clicked_inspect = render_inspect_btn(ui, inspect_btn_w);
                                    });
                                }

                                if (clicked_inspect || submitted) && !trimmed.is_empty() {
                                    state.inspecting = true;
                                    state.error = None;
                                    action = LocalMediaDialogAction::InspectPath(trimmed);
                                }

                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "提示：也可以直接将视频文件、.iso 镜像或 BDMV 文件夹拖入主窗口立即播放。",
                                        "Tip: You can also drag and drop video files, .iso images, or BDMV folders directly onto the window.",
                                    ))
                                    .size(11.5)
                                    .color(tokens.muted),
                                );

                                if let Some(ref err) = state.error {
                                    Frame::new()
                                        .fill(tokens.danger.gamma_multiply(0.14))
                                        .stroke(Stroke::new(
                                            1.0,
                                            tokens.danger.gamma_multiply(0.5),
                                        ))
                                        .corner_radius(CornerRadius::same(radii::MD as u8))
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(regular::WARNING)
                                                        .size(15.0)
                                                        .color(tokens.danger),
                                                );
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "路径识别失败",
                                                            "Path Inspection Failed",
                                                        ))
                                                        .size(12.5)
                                                        .strong()
                                                        .color(tokens.text),
                                                    );
                                                    ui.label(
                                                        RichText::new(err)
                                                            .size(11.5)
                                                            .color(tokens.danger_text),
                                                    );
                                                });
                                            });
                                        });
                                }

                                if let Some(ref info) = state.inspection {
                                    let (k_glyph, k_tag, k_lbl) = kind_label(&info.kind, lang);
                                    let bg_idx = ui.painter().add(Shape::Noop);
                                    let card_resp = Frame::new()
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(radii::MD as u8))
                                        .inner_margin(Margin::same(14))
                                        .show(ui, |ui| {
                                            ui.set_width((inner_w - 28.0).max(160.0));
                                            ui.spacing_mut().item_spacing.y = 6.0;
                                            ui.horizontal_wrapped(|ui| {
                                                accent_mono_badge(
                                                    ui,
                                                    tokens,
                                                    &format!("{k_glyph}  {k_tag}"),
                                                    tokens.primary,
                                                    tokens.active_bg,
                                                );
                                                tech_badge(ui, tokens, k_lbl);
                                                if info.is_smb {
                                                    accent_mono_badge(
                                                        ui,
                                                        tokens,
                                                        &format!(
                                                            "{}  {}",
                                                            regular::NETWORK,
                                                            tr(lang, "LAN SMB", "LAN SMB")
                                                        ),
                                                        tokens.secondary,
                                                        tokens.secondary.gamma_multiply(0.16),
                                                    );
                                                }
                                            });
                                            ui.label(
                                                RichText::new(&info.title)
                                                    .size(14.0)
                                                    .strong()
                                                    .color(tokens.text),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}{}",
                                                    tr(lang, "播放目标：", "MPV Target: "),
                                                    info.mpv_url
                                                ))
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(tokens.muted),
                                            );
                                            if let Some(ref bd) = info.bluray_device {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{}{}",
                                                        tr(lang, "原盘设备：", "Blu-ray Device: "),
                                                        bd
                                                    ))
                                                    .font(FontId::new(11.5, FontFamily::Monospace))
                                                    .color(tokens.primary),
                                                );
                                            }
                                        });
                                    let card_rect = card_resp.response.rect;
                                    if card_rect.is_positive() && ui.is_rect_visible(card_rect) {
                                        let hovered = ui.rect_contains_pointer(card_rect);
                                        ui.painter().set(
                                            bg_idx,
                                            Shape::Rect(RectShape::new(
                                                card_rect,
                                                CornerRadius::same(radii::MD as u8),
                                                if hovered {
                                                    tokens.surface_high
                                                } else {
                                                    tokens.surface
                                                },
                                                if hovered {
                                                    Stroke::new(2.0, tokens.primary)
                                                } else {
                                                    Stroke::new(
                                                        1.0,
                                                        tokens.primary.gamma_multiply(0.5),
                                                    )
                                                },
                                                StrokeKind::Inside,
                                            )),
                                        );
                                    }
                                }
                            });

                        hairline_separator(ui, tokens);

                        // Footer
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let can_play = !state.launching
                                    && !state.inspecting
                                    && (state.inspection.is_some()
                                        || !state.path_input.trim().is_empty());
                                let play_lbl = if state.launching {
                                    tr(lang, "正在启动…", "Launching…")
                                } else {
                                    tr(lang, "立即直出播放", "Play Now")
                                };
                                if ui
                                    .add_enabled_ui(can_play, |ui| {
                                        primary_cta_button(ui, tokens, Some(regular::PLAY), play_lbl)
                                    })
                                    .inner
                                    .clicked()
                                {
                                    state.launching = true;
                                    state.error = None;
                                    if let Some(ref insp) = state.inspection {
                                        action = LocalMediaDialogAction::PlayNow(insp.clone());
                                    } else {
                                        action = LocalMediaDialogAction::PlayFromPath(
                                            state.path_input.trim().to_string(),
                                        );
                                    }
                                }

                                let cancel_clicked = ui
                                    .scope(|ui| {
                                        let v = ui.visuals_mut();
                                        v.widgets.hovered.weak_bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_fill = tokens.surface_high;
                                        v.widgets.hovered.bg_stroke =
                                            Stroke::new(1.0, tokens.border_strong);
                                        ui.add(
                                            egui::Button::new(
                                                RichText::new(common::cancel(lang))
                                                    .size(13.0)
                                                    .color(tokens.muted),
                                            )
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(
                                                radii::DEFAULT as u8,
                                            ))
                                            .min_size(vec2(72.0, 34.0)),
                                        )
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                    })
                                    .inner;
                                if cancel_clicked {
                                    state.close();
                                    action = LocalMediaDialogAction::Close;
                                }
                            });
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

    fn sample_bdmv_inspection() -> LocalMediaInspection {
        LocalMediaInspection {
            kind: "bluray_bdmv".to_string(),
            mpv_url: r"bd://\\192.168.1.20\Media\Movie\BDMV".to_string(),
            bluray_device: Some(r"\\192.168.1.20\Media\Movie".to_string()),
            title: "Cyberpunk Edgerunners Disc 1".to_string(),
            normalized_path: r"\\192.168.1.20\Media\Movie\BDMV".to_string(),
            is_smb: true,
        }
    }

    #[test]
    fn local_media_dialog_renders_and_clamps_on_desktop_and_narrow_windows() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);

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

            let mut state = LocalMediaDialogState::default();
            state.open_dialog();
            state.path_input = r"\\192.168.1.20\Media\Movie\BDMV".to_string();
            state.inspection = Some(sample_bdmv_inspection());

            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut act = LocalMediaDialogAction::None;
            let mut out = ctx.run_ui(raw, |ui| {
                act = render_local_media_dialog(ui.ctx(), tokens, UiLang::Zh, &mut state);
            });
            out.textures_delta.clear();
            assert!(matches!(act, LocalMediaDialogAction::None));
            assert!(state.open);
        }
    }

    #[test]
    fn local_media_dialog_escape_closes_and_resets_transient_flags() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = LocalMediaDialogState {
            open: true,
            path_input: "D:\\Movie.iso".to_string(),
            picking: Some("file"),
            inspecting: true,
            launching: true,
            inspection: None,
            error: Some("bad path".to_string()),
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
        let mut act = LocalMediaDialogAction::None;
        let mut out = ctx.run_ui(raw, |ui| {
            act = render_local_media_dialog(ui.ctx(), &dark, UiLang::En, &mut state);
        });
        out.textures_delta.clear();
        assert!(matches!(act, LocalMediaDialogAction::Close));
        assert!(!state.open);
        assert!(state.picking.is_none());
        assert!(!state.inspecting);
        assert!(!state.launching);
        assert!(state.error.is_none());
    }
}
