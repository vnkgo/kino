use crate::core::mpv_engine::resolve_clean_sub_font;
use crate::core::store::PlayerSettings;
use crate::ui::i18n::{tr, UiLang};
use crate::ui::theme::{radii, typography, ThemeTokens};
use crate::ui::widgets::{
    cinepulse_switch, ease_out_cubic, frosted_glass_frame, hairline_separator, icon_circle_button,
    pill_button,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Area, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Order, Pos2,
    Rect, RichText, ScrollArea, Slider, Ui, pos2, vec2,
};
use egui_phosphor::regular;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoControlsTab {
    #[default]
    QualityAnime4k,
    ColorEq,
    Geometry,
    Subtitles,
}

#[derive(Debug, Clone, Default)]
pub struct VideoControlsState {
    pub open: bool,
    pub active_tab: VideoControlsTab,
}

#[derive(Debug, Clone)]
pub enum VideoControlsAction {
    None,
    Close,
    UpdateSettings(PlayerSettings),
    ApplyAnime4k(String),
    ApplyToneMapping(String),
    ApplyDeband(bool),
    ApplyHdrPassthrough(bool),
    ApplyEq {
        brightness: i32,
        contrast: i32,
        saturation: i32,
        gamma: i32,
    },
    ApplyGeometry {
        aspect: String,
        zoom: f64,
        rotate: i32,
    },
    ApplyPrimarySubStyle,
}

struct PresetEntry {
    value: &'static str,
    zh_label: &'static str,
    en_label: &'static str,
    zh_desc: &'static str,
    en_desc: &'static str,
}

const ANIME4K_PRESETS: &[PresetEntry] = &[
    PresetEntry {
        value: "off",
        zh_label: "关闭 Anime4K",
        en_label: "Anime4K Off",
        zh_desc: "原片直出（电影/写实片源）",
        en_desc: "Original source output (live-action)",
    },
    PresetEntry {
        value: "mode_a",
        zh_label: "Mode A (Fast)",
        en_label: "Mode A (Fast)",
        zh_desc: "重建+锐化+去模糊 · 1080p 番剧",
        en_desc: "Restore + upscale + deblur (1080p)",
    },
    PresetEntry {
        value: "mode_b",
        zh_label: "Mode B (Fast)",
        en_label: "Mode B (Fast)",
        zh_desc: "轻量降噪+平滑放大 · 720p 压制片",
        en_desc: "Soft restore + upscale (720p)",
    },
    PresetEntry {
        value: "mode_c",
        zh_label: "Mode C (Fast)",
        en_label: "Mode C (Fast)",
        zh_desc: "轻量纯超分 · 高码率 BDRip",
        en_desc: "Clean upscale + denoise (BDRip)",
    },
    PresetEntry {
        value: "mode_aa",
        zh_label: "Mode A+A (Fast)",
        en_label: "Mode A+A (Fast)",
        zh_desc: "双倍线条重绘，线条最锐利",
        en_desc: "Double line restoration, sharpest",
    },
    PresetEntry {
        value: "mode_bb",
        zh_label: "Mode B+B (Fast)",
        en_label: "Mode B+B (Fast)",
        zh_desc: "双倍降噪平滑，抑制锯齿噪点",
        en_desc: "Double soft restore, anti-aliasing",
    },
    PresetEntry {
        value: "mode_ca",
        zh_label: "Mode C+A (Fast)",
        en_label: "Mode C+A (Fast)",
        zh_desc: "超分后再线条恢复，均衡推荐",
        en_desc: "Upscale then restore lines, balanced",
    },
    PresetEntry {
        value: "mode_a_hq",
        zh_label: "Mode A (HQ · VL)",
        en_label: "Mode A (HQ · VL)",
        zh_desc: "高质量 VL 着色器（建议独显）",
        en_desc: "High-quality VL shaders (discrete GPU)",
    },
    PresetEntry {
        value: "mode_b_hq",
        zh_label: "Mode B (HQ · VL)",
        en_label: "Mode B (HQ · VL)",
        zh_desc: "高质量降噪 VL 超分（建议独显）",
        en_desc: "High-quality soft VL shaders",
    },
    PresetEntry {
        value: "mode_c_hq",
        zh_label: "Mode C (HQ · VL)",
        en_label: "Mode C (HQ · VL)",
        zh_desc: "高质量纯粹 VL 超分（建议独显）",
        en_desc: "High-quality denoise VL upscale",
    },
];

const TONE_MAPPING_OPTIONS: &[(&str, &str, &str)] = &[
    ("bt.2446a", "BT.2446a（推荐·自然高光）", "BT.2446a (Recommended)"),
    ("mobius", "Mobius（柔和对比）", "Mobius (Smooth Contrast)"),
    ("reinhard", "Reinhard（亮度优先）", "Reinhard (Brightness)"),
    ("hable", "Hable（电影感曲线）", "Hable (Filmic Curve)"),
    ("clip", "Clip（硬裁切）", "Clip (Hard Clip)"),
];

const SUB_FONT_OPTIONS: &[(&str, &str, &str)] = &[
    ("auto", "自动优选（MiSans / 防黑边穿模）", "Auto Clean CJK Font (MiSans)"),
    ("MiSans Medium", "小米 MiSans Medium（推荐）", "MiSans Medium"),
    ("Noto Sans SC Medium", "思源黑体中等 (Noto Sans SC)", "Noto Sans SC Medium"),
    ("SimHei", "黑体（系统内置）", "SimHei (Built-in Windows)"),
    ("STXihei", "华文细黑 (STXihei)", "STXihei"),
    ("YouYuan", "幼圆 (YouYuan)", "YouYuan"),
    ("KaiTi", "楷体 (KaiTi)", "KaiTi"),
    ("Microsoft YaHei", "微软雅黑（锁定粗体防穿模）", "Microsoft YaHei Bold"),
];

const SUB_ASS_OVERRIDE_OPTIONS: &[(&str, &str, &str)] = &[
    ("no", "保留原始特效排版", "Preserve Original ASS"),
    ("clean_font", "防穿模净字模式（推荐）", "Clean Font Only (Fix Overlap)"),
    ("scale", "按比例缩放字号", "Scale ASS Font Size"),
    ("force", "强制覆盖全部样式", "Force Custom Style"),
    ("strip", "剥离全部特效标签", "Strip All ASS Tags"),
];

fn apply_cinepulse_slider_visuals(ui: &mut Ui, tokens: &ThemeTokens) {
    let v = ui.visuals_mut();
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

fn render_solid_primary_badge(ui: &mut Ui, tokens: &ThemeTokens, text: &str) {
    Frame::new()
        .fill(tokens.primary)
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(FontId::new(11.0, FontFamily::Monospace))
                        .strong()
                        .color(tokens.on_primary),
                )
                .extend(),
            );
        });
}

fn render_selectable_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    title: &str,
    desc: &str,
    selected: bool,
) -> bool {
    let w = ui.available_width();
    let h = if desc.is_empty() { 30.0 } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), egui::Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("vc_row_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let liquid_glass = tokens.mode.is_dark() && tokens.glass_strong_tint.a() < 220;
        let bg = if selected {
            tokens.surface_high
        } else {
            tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t)
        };
        let border = if liquid_glass {
            if selected {
                Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 64))
            } else {
                Stroke::NONE
            }
        } else if selected {
            Stroke::new(1.0, tokens.primary)
        } else {
            Stroke::new(1.0, tokens.border.lerp_to_gamma(tokens.border_strong, hover_t))
        };
        p.rect(
            rect,
            CornerRadius::same(radii::DEFAULT as u8),
            bg,
            border,
            StrokeKind::Inside,
        );

        let text_x = rect.min.x + 10.0;
        let max_text_w = (rect.width() - 36.0).max(40.0);
        if desc.is_empty() {
            let mut job = egui::text::LayoutJob::simple_singleline(
                title.to_string(),
                FontId::proportional(12.0),
                if selected { tokens.primary } else { tokens.text },
            );
            job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
            let galley = p.layout_job(job);
            p.galley(
                pos2(text_x, rect.center().y - galley.size().y * 0.5),
                galley,
                tokens.text,
            );
        } else {
            let mut title_job = egui::text::LayoutJob::simple_singleline(
                title.to_string(),
                FontId::proportional(12.0),
                if selected { tokens.primary } else { tokens.text },
            );
            title_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
            let title_galley = p.layout_job(title_job);
            p.galley(
                pos2(text_x, rect.min.y + 6.0),
                title_galley,
                tokens.text,
            );

            let mut desc_job = egui::text::LayoutJob::simple_singleline(
                desc.to_string(),
                FontId::proportional(10.5),
                tokens.muted,
            );
            desc_job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
            let desc_galley = p.layout_job(desc_job);
            p.galley(
                pos2(text_x, rect.min.y + 23.0),
                desc_galley,
                tokens.muted,
            );
        }

        if selected {
            p.text(
                pos2(rect.max.x - 14.0, rect.center().y),
                egui::Align2::CENTER_CENTER,
                regular::CHECK,
                FontId::proportional(13.0),
                tokens.primary,
            );
        }
    }

    resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn render_video_controls_popover(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    state: &mut VideoControlsState,
    anchor_pos: Pos2,
) -> VideoControlsAction {
    render_video_controls_popover_in_rect(
        ctx,
        tokens,
        lang,
        settings,
        state,
        anchor_pos,
        ctx.content_rect(),
    )
}

pub fn render_video_controls_popover_in_rect(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    state: &mut VideoControlsState,
    anchor_pos: Pos2,
    available_rect: Rect,
) -> VideoControlsAction {
    let open_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("video_controls_open_anim"),
        state.open,
        0.14,
    ));
    if !state.open {
        ctx.data_mut(|d| {
            d.remove::<u64>(Id::unique("video_controls_opened_frame"));
        });
        return VideoControlsAction::None;
    }

    let current_frame = ctx.cumulative_pass_nr();
    let opened_frame = ctx.data_mut(|d| {
        *d.get_temp_mut_or_insert_with(Id::unique("video_controls_opened_frame"), || current_frame)
    });
    let just_opened = current_frame <= opened_frame.saturating_add(1);

    let mut action = VideoControlsAction::None;
    let screen = ctx.content_rect();
    let bounds = available_rect.intersect(screen);
    let bounds = if bounds.is_positive() { bounds } else { screen };

    let pop_w = 396.0_f32.min((bounds.width() - 16.0).max(260.0));
    let scroll_max_h = (bounds.height() - 140.0).clamp(160.0, 330.0);
    let pop_h_est = scroll_max_h + 118.0;
    let max_x = (bounds.max.x - pop_w - 8.0).max(bounds.min.x + 8.0);
    let max_y = (bounds.max.y - pop_h_est - 8.0).max(bounds.min.y + 8.0);
    let clamped_x = anchor_pos.x.clamp(bounds.min.x + 8.0, max_x);
    let clamped_y = (anchor_pos.y - pop_h_est).clamp(bounds.min.y + 8.0, max_y);

    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && open_t >= 0.99;
    let area_resp = Area::new(Id::unique("video_controls_popover_area"))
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
                        apply_cinepulse_slider_visuals(ui, tokens);

                        // Header + Close
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(regular::SLIDERS_HORIZONTAL)
                                    .size(16.0)
                                    .color(tokens.primary),
                            );
                            ui.label(typography::title_md(
                                tr(lang, "画质与字幕调节", "Video & Subtitle Controls"),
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
                                    action = VideoControlsAction::Close;
                                }
                            });
                        });

                        // 4 Tabs
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            let tabs = [
                                (VideoControlsTab::QualityAnime4k, regular::SPARKLE, "Anime4K"),
                                (
                                    VideoControlsTab::ColorEq,
                                    regular::PALETTE,
                                    tr(lang, "色彩", "Color EQ"),
                                ),
                                (
                                    VideoControlsTab::Geometry,
                                    regular::FRAME_CORNERS,
                                    tr(lang, "比例", "Geometry"),
                                ),
                                (
                                    VideoControlsTab::Subtitles,
                                    regular::SUBTITLES,
                                    tr(lang, "主字幕", "Subtitles"),
                                ),
                            ];
                            for (tab, icon, label) in tabs {
                                if pill_button(
                                    ui,
                                    tokens,
                                    Some(icon),
                                    label,
                                    state.active_tab == tab,
                                )
                                .clicked()
                                {
                                    state.active_tab = tab;
                                }
                            }
                        });

                        hairline_separator(ui, tokens);

                        ScrollArea::vertical()
                            .id_salt(("video_controls_tab_scroll", state.active_tab as u8))
                            .max_height(scroll_max_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 8.0;
                                match state.active_tab {
                                    VideoControlsTab::QualityAnime4k => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "Anime4K v4.0.1 着色器 (16 GLSL)",
                                                    "Anime4K v4.0.1 Shaders (16 GLSL)",
                                                ))
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if pill_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::ARROWS_COUNTER_CLOCKWISE),
                                                        tr(lang, "重置", "Reset"),
                                                        false,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.anime4k_preset = "off".to_string();
                                                        settings.tone_mapping =
                                                            "bt.2446a".to_string();
                                                        settings.hdr_passthrough = false;
                                                        settings.deband = true;
                                                        action =
                                                            VideoControlsAction::UpdateSettings(
                                                                settings.clone(),
                                                            );
                                                    }
                                                },
                                            );
                                        });

                                        for p in ANIME4K_PRESETS {
                                            let label = match lang {
                                                UiLang::Zh => p.zh_label,
                                                UiLang::En => p.en_label,
                                            };
                                            let desc = match lang {
                                                UiLang::Zh => p.zh_desc,
                                                UiLang::En => p.en_desc,
                                            };
                                            if render_selectable_row(
                                                ui,
                                                tokens,
                                                label,
                                                desc,
                                                settings.anime4k_preset == p.value,
                                            ) {
                                                settings.anime4k_preset = p.value.to_string();
                                                action = VideoControlsAction::ApplyAnime4k(
                                                    p.value.to_string(),
                                                );
                                            }
                                        }

                                        hairline_separator(ui, tokens);

                                        ui.label(
                                            RichText::new(tr(
                                                lang,
                                                "HDR 色调映射曲线",
                                                "HDR Tone Mapping",
                                            ))
                                            .size(12.5)
                                            .strong()
                                            .color(tokens.text),
                                        );
                                        for (val, zh, en) in TONE_MAPPING_OPTIONS {
                                            if render_selectable_row(
                                                ui,
                                                tokens,
                                                tr(lang, zh, en),
                                                "",
                                                settings.tone_mapping == *val,
                                            ) {
                                                settings.tone_mapping = (*val).to_string();
                                                action = VideoControlsAction::ApplyToneMapping(
                                                    (*val).to_string(),
                                                );
                                            }
                                        }

                                        hairline_separator(ui, tokens);

                                        Frame::new()
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::symmetric(12, 10))
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 8.0;

                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "系统 HDR 色域直通",
                                                            "HDR Passthrough",
                                                        ))
                                                        .size(12.5)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if cinepulse_switch(
                                                                ui,
                                                                tokens,
                                                                "vc_hdr_passthrough",
                                                                &mut settings.hdr_passthrough,
                                                            ) {
                                                                action =
                                                                    VideoControlsAction::ApplyHdrPassthrough(
                                                                        settings.hdr_passthrough,
                                                                    );
                                                            }
                                                        },
                                                    );
                                                });

                                                hairline_separator(ui, tokens);

                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "动漫去色带",
                                                            "Deband",
                                                        ))
                                                        .size(12.5)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if cinepulse_switch(
                                                                ui,
                                                                tokens,
                                                                "vc_deband",
                                                                &mut settings.deband,
                                                            ) {
                                                                action =
                                                                    VideoControlsAction::ApplyDeband(
                                                                        settings.deband,
                                                                    );
                                                            }
                                                        },
                                                    );
                                                });
                                            });
                                    }

                                    VideoControlsTab::ColorEq => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "实时色彩均衡器",
                                                    "Live Color Equalizer",
                                                ))
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if pill_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::ARROWS_COUNTER_CLOCKWISE),
                                                        tr(lang, "归零", "Reset"),
                                                        false,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.brightness = 0;
                                                        settings.contrast = 0;
                                                        settings.saturation = 0;
                                                        settings.gamma = 0;
                                                        action = VideoControlsAction::ApplyEq {
                                                            brightness: 0,
                                                            contrast: 0,
                                                            saturation: 0,
                                                            gamma: 0,
                                                        };
                                                    }
                                                },
                                            );
                                        });

                                        Frame::new()
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::same(12))
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 8.0;
                                                let mut eq_changed = false;
                                                let sliders: [(&str, &mut i32); 4] = [
                                                    (
                                                        tr(lang, "亮度", "Brightness"),
                                                        &mut settings.brightness,
                                                    ),
                                                    (
                                                        tr(lang, "对比度", "Contrast"),
                                                        &mut settings.contrast,
                                                    ),
                                                    (
                                                        tr(lang, "饱和度", "Saturation"),
                                                        &mut settings.saturation,
                                                    ),
                                                    (
                                                        tr(lang, "伽马", "Gamma"),
                                                        &mut settings.gamma,
                                                    ),
                                                ];
                                                for (label, val_ref) in sliders {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            RichText::new(label)
                                                                .size(12.0)
                                                                .color(tokens.text),
                                                        );
                                                        ui.with_layout(
                                                            Layout::right_to_left(Align::Center),
                                                            |ui| {
                                                                let s = if *val_ref > 0 {
                                                                    format!("+{}", *val_ref)
                                                                } else {
                                                                    format!("{}", *val_ref)
                                                                };
                                                                ui.label(typography::label_sm(
                                                                    s,
                                                                    tokens.primary,
                                                                ));
                                                            },
                                                        );
                                                    });
                                                    if ui
                                                        .add_sized(
                                                            vec2(ui.available_width(), 20.0),
                                                            Slider::new(val_ref, -50..=50)
                                                                .step_by(1.0)
                                                                .trailing_fill(true)
                                                                .show_value(false),
                                                        )
                                                        .changed()
                                                    {
                                                        eq_changed = true;
                                                    }
                                                }
                                                if eq_changed {
                                                    action = VideoControlsAction::ApplyEq {
                                                        brightness: settings.brightness,
                                                        contrast: settings.contrast,
                                                        saturation: settings.saturation,
                                                        gamma: settings.gamma,
                                                    };
                                                }
                                            });
                                    }

                                    VideoControlsTab::Geometry => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "画面比例",
                                                    "Aspect Ratio",
                                                ))
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if pill_button(
                                                        ui,
                                                        tokens,
                                                        Some(regular::ARROWS_COUNTER_CLOCKWISE),
                                                        tr(lang, "恢复默认", "Default"),
                                                        false,
                                                    )
                                                    .clicked()
                                                    {
                                                        settings.aspect_mode = "auto".to_string();
                                                        settings.video_zoom = 0.0;
                                                        settings.video_rotate = 0;
                                                        action =
                                                            VideoControlsAction::ApplyGeometry {
                                                                aspect: "auto".to_string(),
                                                                zoom: 0.0,
                                                                rotate: 0,
                                                            };
                                                    }
                                                },
                                            );
                                        });

                                        let mut geom_changed = false;
                                        ui.horizontal_wrapped(|ui| {
                                            for (mode, lbl) in [
                                                ("auto", tr(lang, "原比例", "Auto")),
                                                ("16:9", "16:9"),
                                                ("21:9", "21:9"),
                                                ("4:3", "4:3"),
                                                ("fill", tr(lang, "铺满", "Fill")),
                                            ] {
                                                if pill_button(
                                                    ui,
                                                    tokens,
                                                    None,
                                                    lbl,
                                                    settings.aspect_mode == mode,
                                                )
                                                .clicked()
                                                {
                                                    settings.aspect_mode = mode.to_string();
                                                    geom_changed = true;
                                                }
                                            }
                                        });

                                        Frame::new()
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::same(12))
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 8.0;
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "画面缩放",
                                                            "Video Zoom",
                                                        ))
                                                        .size(12.0)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            let z = settings.video_zoom;
                                                            ui.label(typography::label_sm(
                                                                format!(
                                                                    "{}{:.2}",
                                                                    if z >= 0.0 { "+" } else { "" },
                                                                    z
                                                                ),
                                                                tokens.primary,
                                                            ));
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add_sized(
                                                        vec2(ui.available_width(), 20.0),
                                                        Slider::new(
                                                            &mut settings.video_zoom,
                                                            -0.5..=1.5,
                                                        )
                                                        .step_by(0.05)
                                                        .trailing_fill(true)
                                                        .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    settings.video_zoom =
                                                        (settings.video_zoom * 100.0).round()
                                                            / 100.0;
                                                    geom_changed = true;
                                                }
                                            });

                                        ui.label(
                                            RichText::new(tr(lang, "画面旋转", "Rotation"))
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text),
                                        );
                                        ui.horizontal(|ui| {
                                            for deg in [0_i32, 90, 180, 270] {
                                                if pill_button(
                                                    ui,
                                                    tokens,
                                                    None,
                                                    &format!("{deg}°"),
                                                    settings.video_rotate == deg,
                                                )
                                                .clicked()
                                                {
                                                    settings.video_rotate = deg;
                                                    geom_changed = true;
                                                }
                                            }
                                        });

                                        if geom_changed {
                                            action = VideoControlsAction::ApplyGeometry {
                                                aspect: settings.aspect_mode.clone(),
                                                zoom: settings.video_zoom,
                                                rotate: settings.video_rotate,
                                            };
                                        }
                                    }

                                    VideoControlsTab::Subtitles => {
                                        let mut sub_changed = false;
                                        let (resolved_font, forced_bold) =
                                            resolve_clean_sub_font(&settings.sub_font);

                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(
                                                    lang,
                                                    "主字幕字体（防穿模）",
                                                    "Primary Font (Anti-Overlap)",
                                                ))
                                                .size(12.5)
                                                .strong()
                                                .color(tokens.text),
                                            );
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    render_solid_primary_badge(
                                                        ui,
                                                        tokens,
                                                        &resolved_font,
                                                    );
                                                },
                                            );
                                        });

                                        for (val, zh, en) in SUB_FONT_OPTIONS {
                                            let cur = if settings.sub_font.trim().is_empty() {
                                                "auto"
                                            } else {
                                                settings.sub_font.as_str()
                                            };
                                            if render_selectable_row(
                                                ui,
                                                tokens,
                                                tr(lang, zh, en),
                                                "",
                                                cur == *val,
                                            ) {
                                                settings.sub_font = (*val).to_string();
                                                if *val == "Microsoft YaHei" {
                                                    settings.sub_bold = true;
                                                }
                                                sub_changed = true;
                                            }
                                        }

                                        hairline_separator(ui, tokens);

                                        ui.label(
                                            RichText::new(tr(
                                                lang,
                                                "ASS 样式与防穿模覆盖",
                                                "Primary ASS Style Override",
                                            ))
                                            .size(12.5)
                                            .strong()
                                            .color(tokens.text),
                                        );
                                        for (val, zh, en) in SUB_ASS_OVERRIDE_OPTIONS {
                                            let cur =
                                                if settings.sub_ass_override.trim().is_empty() {
                                                    "no"
                                                } else {
                                                    settings.sub_ass_override.as_str()
                                                };
                                            if render_selectable_row(
                                                ui,
                                                tokens,
                                                tr(lang, zh, en),
                                                "",
                                                cur == *val,
                                            ) {
                                                settings.sub_ass_override = (*val).to_string();
                                                sub_changed = true;
                                            }
                                        }

                                        hairline_separator(ui, tokens);

                                        Frame::new()
                                            .fill(tokens.surface)
                                            .stroke(Stroke::new(1.0, tokens.border))
                                            .corner_radius(CornerRadius::same(radii::MD as u8))
                                            .inner_margin(Margin::same(12))
                                            .show(ui, |ui| {
                                                ui.spacing_mut().item_spacing.y = 8.0;

                                                let locked_bold = forced_bold == Some(true);
                                                let mut effective_bold =
                                                    locked_bold || settings.sub_bold;
                                                ui.horizontal(|ui| {
                                                    ui.vertical(|ui| {
                                                        ui.spacing_mut().item_spacing.y = 1.0;
                                                        ui.label(
                                                            RichText::new(tr(
                                                                lang,
                                                                "字幕粗体",
                                                                "Bold Subtitles",
                                                            ))
                                                            .size(12.0)
                                                            .color(tokens.text),
                                                        );
                                                        if locked_bold {
                                                            ui.label(
                                                                RichText::new(tr(
                                                                    lang,
                                                                    "微软雅黑已锁定粗体",
                                                                    "YaHei locks Bold",
                                                                ))
                                                                .size(10.5)
                                                                .color(tokens.muted),
                                                            );
                                                        }
                                                    });
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .add_enabled_ui(!locked_bold, |ui| {
                                                                    cinepulse_switch(
                                                                        ui,
                                                                        tokens,
                                                                        "vc_sub_bold",
                                                                        &mut effective_bold,
                                                                    )
                                                                })
                                                                .inner
                                                            {
                                                                settings.sub_bold = effective_bold;
                                                                sub_changed = true;
                                                            }
                                                        },
                                                    );
                                                });

                                                hairline_separator(ui, tokens);

                                                // Font Size
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "主字幕字号 (720p)",
                                                            "Font Size (720p Ref)",
                                                        ))
                                                        .size(12.0)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(typography::label_sm(
                                                                format!(
                                                                    "{}",
                                                                    settings.sub_font_size
                                                                ),
                                                                tokens.primary,
                                                            ));
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add_sized(
                                                        vec2(ui.available_width(), 20.0),
                                                        Slider::new(
                                                            &mut settings.sub_font_size,
                                                            24..=96,
                                                        )
                                                        .step_by(2.0)
                                                        .trailing_fill(true)
                                                        .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    sub_changed = true;
                                                }

                                                // Position
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "主字幕垂直位置",
                                                            "Vertical Position",
                                                        ))
                                                        .size(12.0)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(typography::label_sm(
                                                                format!("{}%", settings.sub_pos),
                                                                tokens.primary,
                                                            ));
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add_sized(
                                                        vec2(ui.available_width(), 20.0),
                                                        Slider::new(&mut settings.sub_pos, 50..=100)
                                                            .step_by(1.0)
                                                            .trailing_fill(true)
                                                            .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    sub_changed = true;
                                                }

                                                // Border Size
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "外描边粗细",
                                                            "Outline Width",
                                                        ))
                                                        .size(12.0)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(typography::label_sm(
                                                                format!(
                                                                    "{:.1}",
                                                                    settings.sub_border_size
                                                                ),
                                                                tokens.primary,
                                                            ));
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add_sized(
                                                        vec2(ui.available_width(), 20.0),
                                                        Slider::new(
                                                            &mut settings.sub_border_size,
                                                            0.0..=6.0,
                                                        )
                                                        .step_by(0.2)
                                                        .trailing_fill(true)
                                                        .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    settings.sub_border_size =
                                                        (settings.sub_border_size * 10.0).round()
                                                            / 10.0;
                                                    sub_changed = true;
                                                }

                                                // Shadow Offset
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(
                                                            lang,
                                                            "阴影偏移",
                                                            "Shadow Offset",
                                                        ))
                                                        .size(12.0)
                                                        .color(tokens.text),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(typography::label_sm(
                                                                format!(
                                                                    "{:.1}",
                                                                    settings.sub_shadow_offset
                                                                ),
                                                                tokens.primary,
                                                            ));
                                                        },
                                                    );
                                                });
                                                if ui
                                                    .add_sized(
                                                        vec2(ui.available_width(), 20.0),
                                                        Slider::new(
                                                            &mut settings.sub_shadow_offset,
                                                            0.0..=4.0,
                                                        )
                                                        .step_by(0.2)
                                                        .trailing_fill(true)
                                                        .show_value(false),
                                                    )
                                                    .changed()
                                                {
                                                    settings.sub_shadow_offset =
                                                        (settings.sub_shadow_offset * 10.0).round()
                                                            / 10.0;
                                                    sub_changed = true;
                                                }
                                            });

                                        if sub_changed {
                                            action = VideoControlsAction::ApplyPrimarySubStyle;
                                        }
                                    }
                                }
                            });
                    });
                },
            );
        });

    if matches!(action, VideoControlsAction::None) {
        let esc = ctx.input(|i| i.key_pressed(Key::Escape));
        if esc || (!just_opened && area_resp.response.clicked_elsewhere()) {
            action = VideoControlsAction::Close;
        }
    }

    if matches!(action, VideoControlsAction::Close) {
        state.open = false;
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::Shape;

    fn has_callback(shape: &Shape) -> bool {
        match shape {
            Shape::Callback(_) => true,
            Shape::Vec(v) => v.iter().any(has_callback),
            _ => false,
        }
    }

    fn collect_text_bounds(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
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

    #[test]
    fn closed_popover_returns_none_and_renders_nothing() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        let mut state = VideoControlsState::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut action = VideoControlsAction::Close;
        let mut out = ctx.run_ui(raw, |_| {
            action = render_video_controls_popover(
                &ctx,
                &tokens,
                UiLang::Zh,
                &mut settings,
                &mut state,
                pos2(900.0, 620.0),
            );
        });
        out.textures_delta.clear();
        assert!(matches!(action, VideoControlsAction::None));
        assert!(out.shapes.is_empty());
    }

    #[test]
    fn all_tabs_render_and_clamp_inside_available_rect() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut settings = PlayerSettings::default();
        // Reserve 332px on the right (simulating open 320px episode drawer)
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let available_rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0 - 332.0, 720.0));

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            for tab in [
                VideoControlsTab::QualityAnime4k,
                VideoControlsTab::ColorEq,
                VideoControlsTab::Geometry,
                VideoControlsTab::Subtitles,
            ] {
                let mut state = VideoControlsState {
                    open: true,
                    active_tab: tab,
                };
                for step in 0..2 {
                    let raw = egui::RawInput {
                        screen_rect: Some(screen),
                        time: Some(step as f64 * 0.05),
                        ..Default::default()
                    };
                    let mut out = ctx.run_ui(raw, |_| {
                        let _ = render_video_controls_popover_in_rect(
                            &ctx,
                            &tokens,
                            UiLang::Zh,
                            &mut settings,
                            &mut state,
                            pos2(1150.0, 640.0),
                            available_rect,
                        );
                    });
                    out.textures_delta.clear();

                    if step == 1 {
                        let texts = collect_text_bounds(&out.shapes);
                        assert!(
                            texts.iter().any(|(_, t)| t.contains("画质与字幕调节")),
                            "header must render on tab {tab:?}"
                        );
                        for (rect, txt) in &texts {
                            if txt.is_empty() || !rect.is_finite() {
                                continue;
                            }
                            assert!(
                                rect.max.x <= available_rect.max.x + 1.0,
                                "text '{txt}' overflowed right_limit ({}): {rect:?}",
                                available_rect.max.x
                            );
                            assert!(
                                rect.max.y <= available_rect.max.y + 1.0,
                                "text '{txt}' overflowed bottom ({}): {rect:?}",
                                available_rect.max.y
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn secondary_viewport_skips_gl_blur_callback() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        let mut state = VideoControlsState {
            open: true,
            active_tab: VideoControlsTab::QualityAnime4k,
        };
        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay_test");
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            secondary_vp,
            egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                focused: Some(true),
                ..Default::default()
            },
        );
        let mut sec_shapes = Vec::new();
        for step in 0..2 {
            let raw = egui::RawInput {
                viewport_id: secondary_vp,
                viewports: viewports.clone(),
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(step as f64 * 0.05),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |_| {
                let _ = render_video_controls_popover(
                    &ctx,
                    &tokens,
                    UiLang::En,
                    &mut settings,
                    &mut state,
                    pos2(700.0, 600.0),
                );
            });
            out.textures_delta.clear();
            sec_shapes = out.shapes;
        }
        assert!(
            collect_text_bounds(&sec_shapes)
                .iter()
                .any(|(_, t)| t.contains("Video & Subtitle Controls")),
            "secondary viewport must render header text"
        );
        assert!(
            !sec_shapes.iter().any(|cs| has_callback(&cs.shape)),
            "secondary non-ROOT viewport must fall back cleanly without GL PaintCallback"
        );
    }
}
