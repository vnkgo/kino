use crate::core::event_bus::CoreEventBus;
use crate::core::thumbnails::ThumbnailManager;
use crate::ui::texture_cache::{cover_uv_rect, TextureCache};
use crate::ui::theme::{radii, ThemeTokens};
use crate::ui::widgets::{ease_out_cubic, frosted_glass_frame, shimmer_rect};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Area, FontFamily, FontId, Frame, Id, Image, Layout, Margin, Order, Rect, RichText,
    Spinner, pos2, vec2,
};
use std::sync::Arc;
use std::time::Duration;

const PREVIEW_W: f32 = 192.0;
const PREVIEW_H: f32 = 108.0;

#[derive(Debug, Clone)]
pub struct SeekPreviewState {
    pub session_key: Option<String>,
    pub mode: String,
    pub debounce_ms: u32,
    pub hover_time_sec: Option<f64>,
    pub hover_screen_x: f32,
    pub last_request_ms: u64,
    pub last_requested_sec: f64,
}

impl Default for SeekPreviewState {
    fn default() -> Self {
        Self {
            session_key: None,
            mode: "none".to_string(),
            debounce_ms: 300,
            hover_time_sec: None,
            hover_screen_x: 0.0,
            last_request_ms: 0,
            last_requested_sec: 0.0,
        }
    }
}

pub fn format_hms(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "00:00:00".to_string();
    }
    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

pub fn render_seek_preview_popover(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    timeline_rect: Rect,
    state: &mut SeekPreviewState,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    thumbnails: &Arc<ThumbnailManager>,
    debounce_ms: u32,
) {
    let hover_active = state.hover_time_sec.is_some();
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("seek_preview_fade_anim"),
        hover_active,
        0.12,
    ));
    let Some(raw_hover_sec) = state.hover_time_sec else {
        return;
    };
    let hover_sec = raw_hover_sec.max(0.0);
    let now_ms = (ctx.input(|i| i.time).max(0.0) * 1000.0) as u64;
    let mode_norm = state.mode.trim().to_ascii_lowercase();
    let effective_debounce = if state.debounce_ms > 0 {
        state.debounce_ms.max(50) as u64
    } else if debounce_ms > 0 {
        debounce_ms.max(50) as u64
    } else {
        300
    };

    let active_session = if mode_norm == "none" || mode_norm.is_empty() {
        None
    } else {
        state
            .session_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };

    let mut preview_tex: Option<(egui::TextureId, [u32; 2], Option<Rect>)> = None;
    let mut is_loading = false;

    if let Some(skey) = active_session {
        let exact_key = TextureCache::seek_frame_key(skey, hover_sec);
        if let Some((tid, size)) = textures.get_with_size(&exact_key) {
            preview_tex = Some((tid, size, textures.get_crop_uv(&exact_key)));
        } else {
            let instant_mode = mode_norm == "trickplay" || mode_norm == "bif";
            let elapsed_ms = now_ms.saturating_sub(state.last_request_ms);
            let moved_far = (hover_sec - state.last_requested_sec).abs() >= 0.1;

            if instant_mode || state.last_request_ms == 0 || elapsed_ms >= effective_debounce {
                if let Some((tid, size, crop)) =
                    textures.request_seek_frame(rt, bus, thumbnails, skey, hover_sec)
                {
                    preview_tex = Some((tid, size, crop));
                } else {
                    is_loading = textures.is_pending(&exact_key);
                }
                if moved_far || state.last_request_ms == 0 {
                    state.last_request_ms = now_ms;
                    state.last_requested_sec = hover_sec;
                }
            } else {
                is_loading = true;
                let wait_ms = effective_debounce.saturating_sub(elapsed_ms).clamp(16, 500);
                ctx.request_repaint_after(Duration::from_millis(wait_ms));
            }

            // Fallback to the last requested cached frame while scrubbing so the card stays stable
            if preview_tex.is_none() && (hover_sec - state.last_requested_sec).abs() < 4.0 {
                let prev_key = TextureCache::seek_frame_key(skey, state.last_requested_sec);
                if let Some((tid, size)) = textures.get_with_size(&prev_key) {
                    preview_tex = Some((tid, size, textures.get_crop_uv(&prev_key)));
                }
            }
        }
    }

    let show_card = active_session.is_some() && (preview_tex.is_some() || is_loading);
    let card_total_w = if show_card { PREVIEW_W + 12.0 } else { 98.0 };
    let card_total_h = if show_card { PREVIEW_H + 38.0 } else { 30.0 };

    let content_rect = ctx.content_rect();
    let min_x = (timeline_rect.min.x + 4.0).max(content_rect.min.x + 6.0);
    let max_x = (timeline_rect.max.x - card_total_w - 4.0)
        .min(content_rect.max.x - card_total_w - 6.0)
        .max(min_x);
    let pos_x = (state.hover_screen_x - card_total_w * 0.5).clamp(min_x, max_x);
    let pos_y = (timeline_rect.min.y - card_total_h - 10.0).max(content_rect.min.y + 8.0);

    let time_label = format_hms(hover_sec);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;

    Area::new(Id::unique("seek_preview_popover_area"))
        .order(Order::Tooltip)
        .interactable(false)
        .fixed_pos(pos2(pos_x, pos_y))
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            if show_card {
                frosted_glass_frame(
                    ui,
                    tokens,
                    radii::LG,
                    Some(tokens.glass_strong_tint),
                    on_opaque_canvas,
                    |ui| {
                        Frame::new().inner_margin(Margin::same(6)).show(ui, |ui| {
                            ui.set_width(PREVIEW_W);
                            ui.spacing_mut().item_spacing.y = 6.0;

                            let (thumb_rect, _) = ui.allocate_exact_size(
                                vec2(PREVIEW_W, PREVIEW_H),
                                egui::Sense::hover(),
                            );

                            if let Some((tex_id, tex_size, crop_uv)) = preview_tex {
                                let uv = crop_uv.unwrap_or_else(|| {
                                    cover_uv_rect(tex_size, vec2(PREVIEW_W, PREVIEW_H))
                                });
                                Image::from_texture((tex_id, vec2(PREVIEW_W, PREVIEW_H)))
                                    .uv(uv)
                                    .corner_radius(CornerRadius::same(radii::MD as u8))
                                    .paint_at(ui, thumb_rect);
                                ui.painter().rect_stroke(
                                    thumb_rect,
                                    CornerRadius::same(radii::MD as u8),
                                    Stroke::new(1.0, tokens.border),
                                    StrokeKind::Inside,
                                );
                            } else {
                                shimmer_rect(ui, tokens, thumb_rect, radii::MD);
                                ui.painter().rect_stroke(
                                    thumb_rect,
                                    CornerRadius::same(radii::MD as u8),
                                    Stroke::new(1.0, tokens.border),
                                    StrokeKind::Inside,
                                );
                                let mut spin_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(thumb_rect)
                                        .layout(Layout::centered_and_justified(
                                            egui::Direction::TopDown,
                                        )),
                                );
                                spin_ui.add(Spinner::new().size(18.0).color(tokens.primary));
                            }

                            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                                let liquid_glass =
                                    tokens.mode.is_dark() && tokens.glass_strong_tint.a() < 220;
                                Frame::new()
                                    .fill(if liquid_glass {
                                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 20)
                                    } else {
                                        tokens.surface
                                    })
                                    .stroke(if liquid_glass {
                                        Stroke::NONE
                                    } else {
                                        Stroke::new(1.0, tokens.border)
                                    })
                                    .corner_radius(CornerRadius::same(10))
                                    .inner_margin(Margin::symmetric(10, 3))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            let (dot_r, _) = ui.allocate_exact_size(
                                                vec2(6.0, 6.0),
                                                egui::Sense::hover(),
                                            );
                                            ui.painter().circle_filled(
                                                dot_r.center(),
                                                3.0,
                                                tokens.primary,
                                            );
                                            ui.label(
                                                RichText::new(&time_label)
                                                    .font(FontId::new(
                                                        11.5,
                                                        FontFamily::Monospace,
                                                    ))
                                                    .strong()
                                                    .color(tokens.text),
                                            );
                                        });
                                    });
                            });
                        });
                    },
                );
            } else {
                frosted_glass_frame(
                    ui,
                    tokens,
                    radii::LG,
                    Some(tokens.glass_strong_tint),
                    on_opaque_canvas,
                    |ui| {
                        Frame::new()
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let (dot_r, _) =
                                        ui.allocate_exact_size(vec2(6.0, 6.0), egui::Sense::hover());
                                    ui.painter().circle_filled(
                                        dot_r.center(),
                                        3.0,
                                        tokens.primary,
                                    );
                                    ui.label(
                                        RichText::new(&time_label)
                                            .font(FontId::new(11.5, FontFamily::Monospace))
                                            .strong()
                                            .color(tokens.text),
                                    );
                                });
                            });
                    },
                );
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::Shape;
    use uuid::Uuid;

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

    fn has_callback(shape: &Shape) -> bool {
        match shape {
            Shape::Callback(_) => true,
            Shape::Vec(v) => v.iter().any(has_callback),
            _ => false,
        }
    }

    #[test]
    fn format_hms_handles_edge_cases() {
        assert_eq!(format_hms(-5.0), "00:00:00");
        assert_eq!(format_hms(f64::NAN), "00:00:00");
        assert_eq!(format_hms(0.0), "00:00:00");
        assert_eq!(format_hms(65.9), "00:01:05");
        assert_eq!(format_hms(3661.0), "01:01:01");
    }

    #[test]
    fn seek_preview_popover_renders_timestamp_pill_and_clamps_inside_timeline() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("seek_prev_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();

        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let timeline_rect = Rect::from_min_max(pos2(20.0, 650.0), pos2(1260.0, 668.0));

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut state = SeekPreviewState {
                hover_time_sec: Some(1164.0),
                hover_screen_x: 1255.0,
                ..Default::default()
            };
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |_| {
                    render_seek_preview_popover(
                        &ctx,
                        &tokens,
                        timeline_rect,
                        &mut state,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &thumbnails,
                        300,
                    );
                });
                out.textures_delta.clear();

                if step == 1 {
                    let texts = collect_text_bounds(&out.shapes);
                    let ts_rect = texts
                        .iter()
                        .find(|(_, t)| t == "00:19:24")
                        .map(|(r, _)| *r)
                        .expect("timestamp pill must render");
                    assert!(
                        ts_rect.max.x <= timeline_rect.max.x && ts_rect.min.x >= timeline_rect.min.x,
                        "seek preview clamped inside timeline: {ts_rect:?}"
                    );
                }
            }
        }

        // Secondary viewport skips GL callback
        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay_seek");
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
        let mut state = SeekPreviewState {
            hover_time_sec: Some(90.0),
            hover_screen_x: 500.0,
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
                render_seek_preview_popover(
                    &ctx,
                    &tokens,
                    timeline_rect,
                    &mut state,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &thumbnails,
                    300,
                );
            });
            out_sec.textures_delta.clear();
            sec_shapes = out_sec.shapes;
        }
        assert!(
            collect_text_bounds(&sec_shapes)
                .iter()
                .any(|(_, t)| t == "00:01:30"),
            "secondary viewport must render seek timestamp pill"
        );
        assert!(!sec_shapes.iter().any(|cs| has_callback(&cs.shape)));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
