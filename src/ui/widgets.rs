pub use crate::ui::glass_blur::paint_ambient_backdrop;
use crate::ui::glass_blur::{build_frosted_backdrop_shapes, DEFAULT_GLASS_SATURATION};
use crate::ui::i18n::{tr, UiLang};
use crate::ui::theme::{radii, ThemeMode, ThemeTokens};
use egui::epaint::{CornerRadius, Shape, Stroke, StrokeKind};
use egui::{
    pos2, vec2, Align, Align2, Area, Color32, CursorIcon, FontFamily, FontId, Frame, IdSalt,
    InnerResponse, Key, Layout, Margin, Order, Pos2, Rect, Response, RichText, ScrollArea, Sense,
    Spinner, Ui, Vec2,
};
use egui_phosphor::regular;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[inline]
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

#[inline]
pub fn icon_text(glyph: &str, size: f32, color: Color32) -> RichText {
    RichText::new(glyph).size(size).color(color)
}

#[inline]
pub fn paint_icon(ui: &Ui, pos: Pos2, glyph: &str, size: f32, color: Color32) {
    ui.painter()
        .text(pos, Align2::CENTER_CENTER, glyph, FontId::proportional(size), color);
}

/// Paint Kino's crisp half-leaf brand mark (cached once per `egui::Context` as a GPU texture).
pub fn paint_brand_leaf_mark(ui: &Ui, rect: Rect, tint: Color32) {
    if !rect.is_positive() || !ui.is_rect_visible(rect) {
        return;
    }
    let id = egui::Id::unique("kino_brand_leaf_mark_tex");
    let cached = ui.ctx().data(|d| d.get_temp::<egui::TextureHandle>(id));
    let tex_opt = if cached.is_some() {
        cached
    } else {
        let png_bytes = include_bytes!("../../assets/leaf_mark.png");
        image::load_from_memory(png_bytes).ok().map(|img| {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let color_img =
                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            let handle = ui.ctx().load_texture(
                "kino_brand_leaf_mark",
                color_img,
                egui::TextureOptions::LINEAR,
            );
            ui.ctx().data_mut(|d| d.insert_temp(id, handle.clone()));
            handle
        })
    };

    if let Some(tex) = tex_opt {
        ui.painter().image(
            tex.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            tint,
        );
    } else {
        paint_icon(ui, rect.center(), regular::PLAY_CIRCLE, rect.height() * 0.65, tint);
    }
}

#[inline]
pub fn glass_frame(tokens: &ThemeTokens, rounding: f32) -> Frame {
    Frame::new()
        .fill(tokens.glass)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8))
}

#[inline]
pub fn glass_strong_frame(tokens: &ThemeTokens, rounding: f32) -> Frame {
    Frame::new()
        .fill(tokens.glass_strong)
        .stroke(Stroke::new(1.0, tokens.border_strong))
        .corner_radius(CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8))
}

/// Monochrome grouped surface card (`#121215` in dark, `#FAFAFC` in light, `1px` border).
#[inline]
pub fn glass_card_frame(tokens: &ThemeTokens, rounding: f32) -> Frame {
    Frame::new()
        .fill(tokens.rail_bg)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8))
}

/// Monochrome search input container (`8px` radius, `1.5px` `tokens.primary` border when focused).
#[inline]
pub fn search_input_frame(tokens: &ThemeTokens, focused: bool) -> Frame {
    Frame::new()
        .fill(tokens.surface)
        .stroke(if focused {
            Stroke::new(1.5, tokens.primary)
        } else {
            Stroke::new(1.0, tokens.border)
        })
        .corner_radius(CornerRadius::same(radii::DEFAULT as u8))
        .inner_margin(Margin::symmetric(12, 8))
}

/// Paint a crisp `1.5px` monochrome focus/hover ring inside `rect`.
#[inline]
pub fn paint_focus_ring(ui: &Ui, rect: Rect, rounding: f32, tokens: &ThemeTokens) {
    if rect.is_positive() && ui.is_rect_visible(rect) {
        let cr = CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8);
        ui.painter()
            .rect_stroke(rect, cr, Stroke::new(1.5, tokens.primary), StrokeKind::Inside);
    }
}

pub fn pill_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: Option<&str>,
    label: &str,
    active: bool,
) -> Response {
    let mut text = String::new();
    if let Some(ic) = icon {
        text.push_str(ic);
        if !label.is_empty() {
            text.push(' ');
        }
    }
    text.push_str(label);

    let enabled = ui.is_enabled();
    let pad_x = ui.spacing().button_padding.x.max(10.0);
    let galley_measure = ui
        .painter()
        .layout_no_wrap(text.clone(), FontId::proportional(12.5), Color32::WHITE);
    let natural_w = galley_measure.size().x + pad_x * 2.0;
    let w = if ui.layout().main_justify {
        ui.available_width().max(natural_w)
    } else {
        natural_w
    };
    let h = (galley_measure.size().y + 10.0).max(30.0);

    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("pill_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let (bg, border, fg) = if !enabled {
            if tokens.mode.is_dark() {
                (
                    Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
                    Color32::from_rgb(113, 113, 122),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(0, 0, 0, 14),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 12)),
                    Color32::from_rgb(142, 142, 147),
                )
            }
        } else if active {
            (
                tokens.primary.lerp_to_gamma(tokens.primary_hover, hover_t),
                Stroke::NONE,
                tokens.on_primary,
            )
        } else {
            (
                tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t),
                Stroke::new(1.0, tokens.border.lerp_to_gamma(tokens.border_strong, hover_t)),
                tokens.text,
            )
        };

        let mut p = ui.painter().clone();
        if !enabled {
            p.set_opacity(1.0);
        }
        p.rect(rect, CornerRadius::same(16), bg, border, StrokeKind::Inside);
        let fg_galley = p.layout_no_wrap(text, FontId::proportional(12.5), fg);
        let text_pos = pos2(
            rect.center().x - fg_galley.size().x * 0.5,
            rect.center().y - fg_galley.size().y * 0.5,
        );
        p.galley(text_pos, fg_galley, fg);
    }

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn render_primary_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: Option<&str>,
    label: &str,
    rounding: u8,
    min_h: f32,
) -> Response {
    let mut text = String::new();
    if let Some(ic) = icon {
        text.push_str(ic);
        if !label.is_empty() {
            text.push(' ');
        }
    }
    text.push_str(label);

    let enabled = ui.is_enabled();
    let pad_x = ui.spacing().button_padding.x.max(12.0);
    let galley_measure = ui
        .painter()
        .layout_no_wrap(text.clone(), FontId::proportional(13.0), Color32::WHITE);
    let natural_w = galley_measure.size().x + pad_x * 2.0;
    let w = if ui.layout().main_justify {
        ui.available_width().max(natural_w)
    } else {
        natural_w
    };
    let h = (galley_measure.size().y + 12.0).max(min_h);

    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("primary_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let (bg, border, fg) = if !enabled {
            if tokens.mode.is_dark() {
                (
                    Color32::from_rgba_unmultiplied(255, 255, 255, 31),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
                    Color32::from_rgb(113, 113, 122),
                )
            } else {
                (
                    Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 15)),
                    Color32::from_rgb(142, 142, 147),
                )
            }
        } else {
            (
                tokens.primary.lerp_to_gamma(tokens.primary_hover, hover_t),
                Stroke::NONE,
                tokens.on_primary,
            )
        };

        let mut p = ui.painter().clone();
        if !enabled {
            p.set_opacity(1.0);
        }
        p.rect(
            rect,
            CornerRadius::same(rounding),
            bg,
            border,
            StrokeKind::Inside,
        );
        let fg_galley = p.layout_no_wrap(text, FontId::proportional(13.0), fg);
        let text_pos = pos2(
            rect.center().x - fg_galley.size().x * 0.5,
            rect.center().y - fg_galley.size().y * 0.5,
        );
        p.galley(text_pos, fg_galley, fg);
    }

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Monochrome rectangular primary CTA button (`8px` radius).
pub fn primary_cta_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: Option<&str>,
    label: &str,
) -> Response {
    render_primary_button(ui, tokens, icon, label, radii::DEFAULT as u8, 34.0)
}

/// Monochrome full-pill primary button (`18px` radius).
pub fn primary_pill_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: Option<&str>,
    label: &str,
) -> Response {
    render_primary_button(ui, tokens, icon, label, 18, 36.0)
}

pub fn icon_circle_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    diameter: f32,
    glyph: &str,
    active: bool,
    tooltip: Option<&str>,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(diameter, diameter), Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && (resp.hovered() || resp.has_focus());
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("icon_circle_hover"),
        hovered,
        0.12,
    ));

    let bg = if active {
        tokens.active_bg
    } else {
        tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t)
    };
    let border = if active {
        tokens.primary
    } else {
        tokens.border.lerp_to_gamma(tokens.border_strong, hover_t)
    };
    let fg = if active {
        tokens.primary
    } else {
        tokens.muted.lerp_to_gamma(tokens.text, hover_t)
    };

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.circle(rect.center(), diameter * 0.5, bg, Stroke::new(1.0, border));
        paint_icon(ui, rect.center(), glyph, diameter * 0.46, fg);
    }

    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

/// Pure `[ 中 | EN ]` segmented control (`72×32`, exact self-measured allocation).
/// Returns `Some(new_lang)` when user switches language.
pub fn segmented_lang_control(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
) -> Option<UiLang> {
    const TOTAL_W: f32 = 72.0;
    const TOTAL_H: f32 = 32.0;
    const PAD: f32 = 3.0;
    const GAP: f32 = 2.0;
    const SEG_W: f32 = 32.0;
    const SEG_H: f32 = TOTAL_H - PAD * 2.0; // 26.0

    let (rect, _) = ui.allocate_exact_size(vec2(TOTAL_W, TOTAL_H), Sense::hover());
    let mut switched = None;

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(16),
            tokens.capsule_tint,
            Stroke::new(1.0, tokens.border),
            StrokeKind::Inside,
        );
    }

    let is_dark = tokens.mode.is_dark();
    let active_rim = if is_dark {
        tokens.border_strong
    } else {
        tokens.primary.gamma_multiply(0.35)
    };
    let active_fg = if is_dark {
        tokens.text
    } else {
        tokens.primary
    };

    for (idx, (candidate, label)) in [(UiLang::Zh, "中"), (UiLang::En, "EN")].into_iter().enumerate() {
        let x0 = rect.min.x + PAD + idx as f32 * (SEG_W + GAP);
        let seg_rect = Rect::from_min_size(pos2(x0, rect.min.y + PAD), vec2(SEG_W, SEG_H));
        let seg_id = ui.make_persistent_id(("segmented_lang_item", idx));
        let resp = ui
            .interact(seg_rect, seg_id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let selected = lang == candidate;

        if ui.is_rect_visible(seg_rect) {
            let p = ui.painter();
            if selected {
                p.rect(
                    seg_rect,
                    CornerRadius::same(13),
                    tokens.lang_active_pill,
                    Stroke::new(1.0, active_rim),
                    StrokeKind::Inside,
                );
            } else if resp.hovered() {
                p.rect_filled(seg_rect, CornerRadius::same(13), tokens.hover_bg);
            }

            let fg = if selected {
                active_fg
            } else if resp.hovered() {
                tokens.text
            } else {
                tokens.muted
            };
            p.text(
                seg_rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.0),
                fg,
            );
        }

        if resp.clicked() && !selected {
            switched = Some(candidate);
        }
    }

    switched
}

/// Animated monochrome Sun/Moon pill switch (`54×28`).
/// Returns `true` when clicked.
pub fn theme_toggle_switch(ui: &mut Ui, tokens: &ThemeTokens, mode: ThemeMode) -> bool {
    const W: f32 = 54.0;
    const H: f32 = 28.0;

    let (rect, resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    let is_dark = mode.is_dark();
    let t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        ui.make_persistent_id("uiverse_theme_toggle_switch"),
        is_dark,
        0.22,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let light_track = Color32::WHITE;
        let dark_track = Color32::from_rgb(28, 28, 32); // #1C1C20
        let track_bg = light_track.lerp_to_gamma(dark_track, t);

        let light_border = Color32::from_rgba_unmultiplied(0, 0, 0, 30);
        let dark_border = Color32::from_rgb(42, 42, 48); // #2A2A30
        let border_col = if resp.hovered() {
            tokens.border_strong
        } else {
            light_border.lerp_to_gamma(dark_border, t)
        };

        p.rect(
            rect,
            CornerRadius::same(14),
            track_bg,
            Stroke::new(1.0, border_col),
            StrokeKind::Inside,
        );

        // Moon icon on the left (visible in dark mode)
        let moon_alpha = ((t - 0.15) / 0.85).clamp(0.0, 1.0);
        if moon_alpha > 0.01 {
            let moon_col = Color32::from_rgb(245, 245, 247).gamma_multiply(moon_alpha);
            paint_icon(
                ui,
                pos2(rect.min.x + 14.5, rect.center().y),
                regular::MOON,
                13.5,
                moon_col,
            );
        }

        // Sun icon on the right (visible in light mode)
        let sun_alpha = ((0.85 - t) / 0.85).clamp(0.0, 1.0);
        if sun_alpha > 0.01 {
            let sun_col = Color32::from_rgb(29, 29, 31).gamma_multiply(sun_alpha);
            paint_icon(
                ui,
                pos2(rect.max.x - 14.5, rect.center().y),
                regular::SUN,
                13.5,
                sun_col,
            );
        }

        // Animated circular knob with monochrome ring
        let knob_x = egui::lerp((rect.min.x + 14.0)..=(rect.max.x - 14.0), t);
        let knob_center = pos2(knob_x, rect.center().y);
        let ring_col = Color32::from_rgb(29, 29, 31)
            .lerp_to_gamma(Color32::from_rgb(245, 245, 247), t);
        let inner_col = Color32::from_rgb(229, 229, 234)
            .lerp_to_gamma(Color32::from_rgb(52, 52, 59), t);

        p.circle_filled(knob_center, 9.4, ring_col);
        p.circle_filled(knob_center, 6.0, inner_col);
    }

    resp.clicked()
}

/// Monochrome `44×24px` pill toggle switch.
/// Mutates `checked` on click and returns `true` when toggled.
pub fn cinepulse_switch(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: impl Hash,
    checked: &mut bool,
) -> bool {
    const W: f32 = 44.0;
    const H: f32 = 24.0;

    let mut hasher = DefaultHasher::new();
    id_salt.hash(&mut hasher);
    let anim_id = ui.make_persistent_id(("cinepulse_switch", hasher.finish()));

    let (rect, resp) = ui.allocate_exact_size(vec2(W, H), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let clicked = resp.clicked();
    if clicked {
        *checked = !*checked;
    }

    let t = ease_out_cubic(ui.ctx().animate_bool_with_time(anim_id, *checked, 0.15));
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        anim_id.with("hover"),
        resp.hovered(),
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let on_track = tokens.primary.lerp_to_gamma(tokens.primary_hover, hover_t);
        let off_track = tokens.surface_highest.lerp_to_gamma(tokens.surface_high, hover_t);
        let track_bg = off_track.lerp_to_gamma(on_track, t);

        let border_stroke = if *checked {
            Stroke::NONE
        } else {
            Stroke::new(
                1.0,
                tokens.border.lerp_to_gamma(tokens.border_strong, hover_t),
            )
        };

        p.rect(
            rect,
            CornerRadius::same(12),
            track_bg,
            border_stroke,
            StrokeKind::Inside,
        );

        let knob_x = egui::lerp((rect.min.x + 12.0)..=(rect.max.x - 12.0), t);
        let off_knob = if tokens.mode.is_dark() {
            tokens.text
        } else {
            Color32::WHITE
        };
        let knob_col = off_knob.lerp_to_gamma(tokens.on_primary, t);
        p.circle_filled(pos2(knob_x, rect.center().y), 9.0, knob_col);
    }

    clicked
}

/// Monochrome `6px` rounded `Source Code Pro` technical badge (`4K`, `HDR10`, `S02E05`, etc.).
pub fn tech_badge(ui: &mut Ui, tokens: &ThemeTokens, text: &str) {
    let bg = if tokens.mode.is_dark() {
        Color32::from_rgba_unmultiplied(14, 14, 18, 217)
    } else {
        tokens.capsule_tint
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(text)
                        .font(FontId::new(11.5, FontFamily::Monospace))
                        .strong()
                        .color(tokens.text),
                )
                .extend(),
            );
        });
}

/// Monochrome `6px` rounded `Source Code Pro` rating badge.
pub fn rating_badge(ui: &mut Ui, tokens: &ThemeTokens, rating: f32) {
    let bg = if tokens.mode.is_dark() {
        Color32::from_rgba_unmultiplied(14, 14, 18, 217)
    } else {
        tokens.capsule_tint
    };
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                ui.add(
                    egui::Label::new(RichText::new("★").size(11.5).color(tokens.primary)).extend(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("{rating:.1}"))
                            .font(FontId::new(11.5, FontFamily::Monospace))
                            .strong()
                            .color(tokens.text),
                    )
                    .extend(),
                );
            });
        });
}

pub fn badge_pill(ui: &mut Ui, bg: Color32, fg: Color32, text: &str) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).size(10.5).color(fg)).extend());
        });
}

pub fn loading_spinner(ui: &mut Ui, tokens: &ThemeTokens, label: Option<&str>) {
    ui.horizontal(|ui| {
        ui.add(Spinner::new().size(16.0).color(tokens.primary));
        if let Some(txt) = label {
            ui.label(RichText::new(txt).size(12.5).color(tokens.muted));
        }
    });
}

pub fn shimmer_rect(ui: &mut Ui, tokens: &ThemeTokens, rect: Rect, rounding: f32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let t = ui.input(|i| i.time) as f32;
    let pulse = 0.5 + 0.5 * (t * 3.0).sin();
    let c = tokens.poster_placeholder_top.lerp_to_gamma(
        tokens.poster_placeholder_bottom,
        0.35 + pulse * 0.45,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(rounding.round().clamp(0.0, 255.0) as u8), c);
}

pub fn empty_state(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: &str,
    title: &str,
    subtitle: &str,
) {
    ui.vertical_centered(|ui| {
        ui.add_space(36.0);
        ui.label(icon_text(icon, 36.0, tokens.muted));
        ui.add_space(10.0);
        ui.label(RichText::new(title).size(16.0).strong().color(tokens.text));
        if !subtitle.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(subtitle).size(12.5).color(tokens.muted));
        }
        ui.add_space(36.0);
    });
}

pub fn toast_banner(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    message: &str,
    is_error: bool,
) -> bool {
    let mut dismissed = false;
    let accent = if is_error { tokens.danger } else { tokens.success };
    let icon = if is_error {
        regular::WARNING
    } else {
        regular::CHECK_CIRCLE
    };

    Frame::new()
        .fill(tokens.glass_strong)
        .stroke(Stroke::new(1.0, accent.gamma_multiply(0.55)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(icon_text(icon, 15.0, accent));
                ui.label(RichText::new(message).size(12.5).color(tokens.text));
                ui.add_space(6.0);
                let close_btn = ui
                    .add(
                        egui::Button::new(icon_text(regular::X, 12.0, tokens.muted))
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .min_size(vec2(20.0, 20.0)),
                    )
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tr(lang, "关闭提示", "Dismiss"));
                if close_btn.clicked() {
                    dismissed = true;
                }
            });
        });

    dismissed
}

/// Horizontal scrollable strip with viewport visibility check so offscreen cards
/// neither build widgets nor trigger texture decode requests.
pub fn render_horizontal_strip<F>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    item_count: usize,
    card_width: f32,
    card_height: f32,
    spacing: f32,
    mut render_item: F,
) where
    F: FnMut(&mut Ui, usize),
{
    if item_count == 0 {
        return;
    }
    let total_w = item_count as f32 * card_width + (item_count.saturating_sub(1)) as f32 * spacing;
    let strip_h = card_height + 6.0;

    ScrollArea::horizontal()
        .id_salt(id_salt)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
        .show_viewport(ui, |ui, viewport| {
            let (strip_rect, _) = ui.allocate_exact_size(vec2(total_w, strip_h), Sense::hover());
            let mut idx = 0usize;
            while idx < item_count {
                let x = strip_rect.min.x + idx as f32 * (card_width + spacing);
                let card_rect = Rect::from_min_size(
                    egui::pos2(x, strip_rect.min.y),
                    vec2(card_width, card_height),
                );
                // Keep 1-card buffer outside viewport for smooth horizontal fling.
                let rel_x0 = x - strip_rect.min.x;
                let rel_x1 = rel_x0 + card_width;
                let vis_min = viewport.min.x - card_width - spacing;
                let vis_max = viewport.max.x + card_width + spacing;
                if rel_x1 >= vis_min && rel_x0 <= vis_max {
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(card_rect)
                            .id_salt(IdSalt::new(("hstrip_item", idx)))
                            .layout(Layout::top_down(Align::Min)),
                    );
                    render_item(&mut child, idx);
                }
                idx += 1;
            }
        });
}

/// Helper to draw a subtle single-line divider.
pub fn hairline_separator(ui: &mut Ui, tokens: &ThemeTokens) {
    let avail = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail, 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().line_segment(
            [rect.left_center(), rect.right_center()],
            Stroke::new(1.0, tokens.border),
        );
    }
}

/// Frosted glass container that paints GPU `backdrop-filter` blur strictly behind `add_contents`
/// (with graceful fallback when `!on_opaque_canvas`), plus a subtle `1px` border.
pub fn frosted_glass_frame<R>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    rounding: f32,
    tint_override: Option<Color32>,
    on_opaque_canvas: bool,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<R> {
    let r_u8 = rounding.round().clamp(0.0, 255.0) as u8;
    let bg_idx = ui.painter().add(Shape::Noop);

    let inner = Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(r_u8))
        .show(ui, add_contents);

    let rect = inner.response.rect;
    if rect.is_positive() && ui.is_rect_visible(rect) {
        let tint = tint_override.unwrap_or(tokens.glass_strong_tint);
        let mut shapes = build_frosted_backdrop_shapes(
            ui,
            rect,
            rounding,
            tint,
            24.0,
            tokens.specular_rim,
            DEFAULT_GLASS_SATURATION,
            on_opaque_canvas,
        );
        shapes.push(Shape::rect_stroke(
            rect,
            CornerRadius::same(r_u8),
            Stroke::new(1.0, tokens.border),
            StrokeKind::Inside,
        ));
        ui.painter().set(bg_idx, Shape::Vec(shapes));
    }

    inner
}

/// Selectable menu row with `regular::CHECK` on the active item for use inside [`frosted_select_dropdown`].
pub fn frosted_dropdown_item(
    ui: &mut Ui,
    selected: bool,
    label: &str,
    tokens: &ThemeTokens,
) -> Response {
    let avail_w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(avail_w, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if selected {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            p.rect_filled(rect, CornerRadius::same(8), bg);
        }

        if selected {
            paint_icon(
                ui,
                pos2(rect.min.x + 14.0, rect.center().y),
                regular::CHECK,
                13.0,
                tokens.primary,
            );
        }

        let max_text_w = (rect.width() - 36.0).max(20.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            FontId::proportional(12.5),
            if selected || resp.hovered() {
                tokens.text
            } else {
                tokens.muted
            },
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let galley = p.layout_job(job);
        let text_pos = pos2(
            rect.min.x + 26.0,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, tokens.text);
    }

    resp
}

/// Borderless translucent dropdown trigger with thin `regular::CARET_DOWN` chevron (`⌄`)
/// and frosted `Order::Foreground` popup menu (replaces `egui::ComboBox` solid `▾` triangles).
#[allow(clippy::too_many_arguments)]
pub fn frosted_select_dropdown(
    ui: &mut Ui,
    id_salt: impl Hash,
    selected_label: &str,
    width: f32,
    height: f32,
    dark_glass: bool,
    tokens: &ThemeTokens,
    build_menu: impl FnOnce(&mut Ui),
) {
    let w = width.max(48.0);
    let h = height.max(24.0);
    let (rect, trigger_resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let trigger_resp = trigger_resp.on_hover_cursor(CursorIcon::PointingHand);

    let mut hasher = DefaultHasher::new();
    id_salt.hash(&mut hasher);
    let base_id = ui.make_persistent_id(("frosted_select_dropdown", hasher.finish()));
    let open_id = base_id.with("dropdown_open");
    let opened_frame_id = base_id.with("dropdown_opened_frame");
    let height_id = base_id.with("dropdown_last_h");
    let current_frame = ui.ctx().cumulative_pass_nr();

    let mut is_open = ui
        .ctx()
        .data_mut(|d| d.get_temp::<bool>(open_id).unwrap_or(false));

    if trigger_resp.clicked() {
        is_open = !is_open;
        ui.ctx().data_mut(|d| {
            d.insert_temp(open_id, is_open);
            if is_open {
                d.insert_temp(opened_frame_id, current_frame);
            } else {
                d.remove::<u64>(opened_frame_id);
            }
        });
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hovered = trigger_resp.hovered() || is_open;
        let (bg, border_col, fg, chevron_col) = if dark_glass {
            (
                if hovered {
                    Color32::from_rgba_unmultiplied(38, 38, 43, 236)
                } else {
                    Color32::from_rgba_unmultiplied(28, 28, 32, 224)
                },
                Color32::from_rgba_unmultiplied(255, 255, 255, if is_open { 48 } else { 20 }),
                Color32::from_rgb(245, 245, 247),
                Color32::from_rgba_unmultiplied(245, 245, 247, 192),
            )
        } else {
            (
                if hovered {
                    tokens.hover_bg
                } else {
                    tokens.well
                },
                if is_open {
                    tokens.primary.gamma_multiply(0.55)
                } else {
                    tokens.border
                },
                tokens.text,
                tokens.muted,
            )
        };

        p.rect(
            rect,
            CornerRadius::same(8),
            bg,
            Stroke::new(1.0, border_col),
            StrokeKind::Inside,
        );

        let max_text_w = (rect.width() - 36.0).max(16.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            selected_label.to_string(),
            FontId::proportional(12.0),
            fg,
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_text_w);
        let galley = p.layout_job(job);
        let text_pos = pos2(
            rect.min.x + 10.0,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, fg);

        paint_icon(
            ui,
            pos2(rect.max.x - 14.0, rect.center().y),
            regular::CARET_DOWN,
            12.5,
            chevron_col,
        );
    }

    if !is_open {
        return;
    }

    if ui.ctx().input(|i| i.key_pressed(Key::Escape)) {
        ui.ctx().data_mut(|d| {
            d.insert_temp(open_id, false);
            d.remove::<u64>(opened_frame_id);
        });
        return;
    }

    let opened_frame = ui
        .ctx()
        .data_mut(|d| d.get_temp::<u64>(opened_frame_id));
    let just_opened = opened_frame == Some(current_frame);

    let screen_rect = ui.ctx().content_rect();
    let popup_w = w
        .max(200.0)
        .min((screen_rect.width() - 16.0).max(120.0));
    let est_h = ui
        .ctx()
        .data_mut(|d| d.get_temp::<f32>(height_id).unwrap_or(180.0))
        .clamp(48.0, 276.0);

    let space_below = screen_rect.max.y - (rect.max.y + 4.0) - 8.0;
    let space_above = (rect.min.y - 4.0) - screen_rect.min.y - 8.0;
    let flip_up = space_below < est_h && space_above > space_below;

    let raw_y = if flip_up {
        rect.min.y - 4.0 - est_h
    } else {
        rect.max.y + 4.0
    };
    let max_x = (screen_rect.max.x - popup_w - 8.0).max(screen_rect.min.x + 8.0);
    let max_y = (screen_rect.max.y - est_h - 8.0).max(screen_rect.min.y + 8.0);
    let popup_x = rect.min.x.clamp(screen_rect.min.x + 8.0, max_x);
    let popup_y = raw_y.clamp(screen_rect.min.y + 8.0, max_y);

    let on_opaque_canvas = ui.ctx().viewport_id() == egui::ViewportId::ROOT;
    let mut menu_content_rect = Rect::NOTHING;
    let area_resp = Area::new(base_id.with("popup_area"))
        .order(Order::Foreground)
        .fixed_pos(pos2(popup_x, popup_y))
        .show(ui.ctx(), |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                12.0,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                        ui.set_width((popup_w - 12.0).max(100.0));
                        {
                            let v = ui.visuals_mut();
                            v.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                            v.widgets.inactive.bg_fill = Color32::TRANSPARENT;
                            v.widgets.inactive.bg_stroke = Stroke::NONE;
                            v.widgets.hovered.weak_bg_fill = tokens.hover_bg;
                            v.widgets.hovered.bg_fill = tokens.hover_bg;
                            v.widgets.hovered.bg_stroke = Stroke::NONE;
                            v.widgets.active.weak_bg_fill = tokens.active_bg;
                            v.widgets.active.bg_fill = tokens.active_bg;
                            v.selection.bg_fill = tokens.active_bg;
                        }
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ScrollArea::vertical()
                            .id_salt(base_id.with("popup_scroll"))
                            .max_height(260.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                let inner_resp = ui.vertical(|ui| {
                                    build_menu(ui);
                                });
                                menu_content_rect = inner_resp.response.rect;
                            });
                    });
                },
            );
        });

    let popup_rect = area_resp.response.rect;
    let actual_h = popup_rect.height();
    ui.ctx()
        .data_mut(|d| d.insert_temp(height_id, actual_h));
    if just_opened && (actual_h - est_h).abs() > 2.0 {
        ui.ctx().request_repaint();
    }

    if !just_opened {
        let pointer_pos = ui
            .ctx()
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
        let outside_pressed = ui.ctx().input(|i| i.pointer.any_pressed())
            && pointer_pos
                .map(|p| !rect.contains(p) && !popup_rect.contains(p))
                .unwrap_or(false);
        let item_clicked = ui.ctx().input(|i| i.pointer.primary_clicked())
            && pointer_pos
                .map(|p| {
                    let scrollbar_margin = if popup_rect.width() > 28.0 { 12.0 } else { 0.0 };
                    let clickable_menu = Rect::from_min_max(
                        menu_content_rect.min,
                        pos2(
                            (popup_rect.max.x - scrollbar_margin).max(menu_content_rect.min.x),
                            menu_content_rect.max.y,
                        ),
                    );
                    clickable_menu.is_positive() && clickable_menu.contains(p)
                })
                .unwrap_or(false);

        if outside_pressed || item_clicked {
            ui.ctx().data_mut(|d| {
                d.insert_temp(open_id, false);
                d.remove::<u64>(opened_frame_id);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Context;

    #[test]
    fn segmented_lang_and_theme_toggle_stay_within_allocated_widths() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };

        let mut lang_rect = Rect::NOTHING;
        let mut toggle_rect = Rect::NOTHING;
        let mut horiz_lang_rect = Rect::NOTHING;
        let mut horiz_toggle_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            ui.vertical(|ui| {
                lang_rect = ui
                    .allocate_ui(vec2(200.0, 60.0), |ui| {
                        let _ = segmented_lang_control(ui, &dark, UiLang::Zh);
                        ui.min_rect()
                    })
                    .inner;

                toggle_rect = ui
                    .allocate_ui(vec2(200.0, 60.0), |ui| {
                        let _ = theme_toggle_switch(ui, &light, ThemeMode::Light);
                        ui.min_rect()
                    })
                    .inner;

                ui.horizontal(|ui| {
                    horiz_lang_rect = ui
                        .scope(|ui| {
                            let _ = segmented_lang_control(ui, &dark, UiLang::En);
                        })
                        .response
                        .rect;
                    horiz_toggle_rect = ui
                        .scope(|ui| {
                            let _ = theme_toggle_switch(ui, &dark, ThemeMode::Dark);
                        })
                        .response
                        .rect;
                });
            });
        });
        out.textures_delta.clear();

        assert!(
            (lang_rect.width() - 72.0).abs() <= 0.1,
            "segmented_lang_control must allocate exact 72px width, got {}",
            lang_rect.width()
        );
        assert!(
            (lang_rect.height() - 32.0).abs() <= 0.1,
            "segmented_lang_control height must be 32px, got {}",
            lang_rect.height()
        );
        assert!(
            (toggle_rect.width() - 54.0).abs() <= 0.1,
            "theme_toggle_switch must allocate exact 54px width, got {}",
            toggle_rect.width()
        );
        assert!(
            (toggle_rect.height() - 28.0).abs() <= 0.1,
            "theme_toggle_switch height must be 28px, got {}",
            toggle_rect.height()
        );
        assert!(
            horiz_lang_rect.max.x <= horiz_toggle_rect.min.x,
            "segmented_lang_control ({horiz_lang_rect:?}) must not collide with theme_toggle_switch ({horiz_toggle_rect:?})"
        );
        assert!(horiz_lang_rect.width() <= 72.1);
        assert!(horiz_toggle_rect.width() <= 54.1);
    }

    #[test]
    fn frosted_glass_frame_and_dropdown_render_cleanly_headless() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))),
            ..Default::default()
        };

        let mut frame_rect = Rect::NOTHING;
        let mut out = ctx.run_ui(raw, |ui| {
            let inner = frosted_glass_frame(
                ui,
                &tokens,
                16.0,
                Some(tokens.hero_glass_card_tint),
                false,
                |ui| {
                    frosted_select_dropdown(
                        ui,
                        "test_dropdown",
                        "Option A",
                        240.0,
                        32.0,
                        true,
                        &tokens,
                        |ui| {
                            let _ = frosted_dropdown_item(ui, true, "Option A", &tokens);
                            let _ = frosted_dropdown_item(ui, false, "Option B", &tokens);
                        },
                    );
                },
            );
            frame_rect = inner.response.rect;
        });
        out.textures_delta.clear();

        assert!(frame_rect.width() >= 240.0);
        assert!(frame_rect.height() >= 32.0);
    }

    #[test]
    fn frosted_select_dropdown_secondary_viewport_skips_gl_callback() {
        fn has_callback(shape: &Shape) -> bool {
            match shape {
                Shape::Callback(_) => true,
                Shape::Vec(v) => v.iter().any(has_callback),
                _ => false,
            }
        }

        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let secondary_vp = egui::ViewportId::from_hash_of("secondary_theater_overlay");

        let run_vp = |time: f64, events: Vec<egui::Event>| {
            let mut trig = Rect::NOTHING;
            let mut viewports = egui::ViewportIdMap::default();
            viewports.insert(
                secondary_vp,
                egui::ViewportInfo {
                    parent: Some(egui::ViewportId::ROOT),
                    focused: Some(true),
                    ..Default::default()
                },
            );
            let raw = egui::RawInput {
                viewport_id: secondary_vp,
                viewports,
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 768.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                Area::new(egui::Id::unique("sec_vp_dd_host"))
                    .constrain(false)
                    .fixed_pos(pos2(100.0, 100.0))
                    .show(ui.ctx(), |ui| {
                        frosted_select_dropdown(
                            ui,
                            "sec_vp_dropdown",
                            "Option A",
                            200.0,
                            32.0,
                            true,
                            &tokens,
                            |ui| {
                                let _ = frosted_dropdown_item(ui, true, "Option A", &tokens);
                                let _ = frosted_dropdown_item(ui, false, "Option B", &tokens);
                            },
                        );
                        trig = ui.min_rect();
                    });
            });
            out.textures_delta.clear();
            (trig, out.shapes)
        };

        let _ = run_vp(0.0, vec![]);
        let (trig_rect, _) = run_vp(0.05, vec![]);
        let click_pos = trig_rect.center();
        for (dt, pressed) in [(0.10, true), (0.15, false)] {
            let _ = run_vp(
                dt,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        fn has_text(shape: &Shape, needle: &str) -> bool {
            match shape {
                Shape::Text(ts) => ts.galley.text() == needle,
                Shape::Vec(v) => v.iter().any(|s| has_text(s, needle)),
                _ => false,
            }
        }

        let (_, shapes) = run_vp(0.20, vec![]);
        assert!(
            shapes.iter().any(|cs| has_text(&cs.shape, "Option B")),
            "secondary viewport dropdown popup must still open and render items"
        );
        assert!(
            !shapes.iter().any(|cs| has_callback(&cs.shape)),
            "secondary non-ROOT viewport must fall back to vector shapes instead of emitting GL PaintCallback"
        );
    }

    #[test]
    fn cinepulse_switch_badges_and_frames_render_and_toggle() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut checked = false;

        let run_frame = |time: f64, events: Vec<egui::Event>, checked_ref: &mut bool| {
            let mut r = Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                glass_card_frame(&dark, radii::LG).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        r = ui
                            .scope(|ui| {
                                let _ = cinepulse_switch(ui, &dark, "test_sw", checked_ref);
                            })
                            .response
                            .rect;
                        tech_badge(ui, &dark, "4K DV");
                        rating_badge(ui, &dark, 9.4);
                        let _ = primary_cta_button(ui, &dark, None, "Play");
                        let _ = primary_pill_button(ui, &dark, None, "Resume");
                        let _ = pill_button(ui, &dark, None, "Filter", true);
                    });
                    search_input_frame(&dark, true).show(ui, |ui| {
                        ui.label("Search");
                    });
                    paint_focus_ring(ui, ui.min_rect(), radii::MD, &dark);
                });
            });
            out.textures_delta.clear();
            r
        };

        let sw_rect = run_frame(0.0, vec![], &mut checked);
        assert!((sw_rect.width() - 44.0).abs() <= 0.5);
        assert!((sw_rect.height() - 24.0).abs() <= 0.5);
        assert!(!checked);

        let click_pos = sw_rect.center();
        for (dt, pressed) in [(0.05, true), (0.10, false)] {
            let _ = run_frame(
                dt,
                vec![
                    egui::Event::PointerMoved(click_pos),
                    egui::Event::PointerButton {
                        pos: click_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut checked,
            );
        }
        assert!(checked, "cinepulse_switch must toggle on click");
    }

    #[test]
    fn easing_helpers_and_disabled_primary_button_contrast() {
        assert_eq!(ease_out_cubic(-0.5), 0.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(1.5), 1.0);

        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);

        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let light = ThemeTokens::for_mode(ThemeMode::Light);

        for (tokens, expected_fill, expected_border) in [
            (
                &dark,
                Color32::from_rgba_unmultiplied(255, 255, 255, 31),
                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
            ),
            (
                &light,
                Color32::from_rgba_unmultiplied(0, 0, 0, 20),
                Color32::from_rgba_unmultiplied(0, 0, 0, 15),
            ),
        ] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                    ..Default::default()
                },
                |ui| {
                    let resp = ui
                        .add_enabled_ui(false, |ui| {
                            primary_pill_button(ui, tokens, None, "Disabled CTA")
                        })
                        .inner;
                    assert!(!resp.clicked());
                },
            );
            out.textures_delta.clear();
            let has_expected_fill_and_border = out.shapes.iter().any(|cs| {
                matches!(
                    &cs.shape,
                    Shape::Rect(r) if r.fill == expected_fill
                        && r.stroke == Stroke::new(1.0, expected_border)
                )
            });
            assert!(
                has_expected_fill_and_border,
                "disabled primary CTA must use crisp monochrome fill and border"
            );
        }
    }
}
