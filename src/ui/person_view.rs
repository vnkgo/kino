use crate::core::db::CatalogDb;
use crate::core::emby::{EmbyPersonDetailBundle, SharedImageCache};
use crate::core::event_bus::CoreEventBus;
use crate::core::store::ConfigStore;
use crate::ui::i18n::{tr, UiLang};
use crate::ui::library_view::responsive_columns_for_width;
use crate::ui::poster_card::{
    card_height_for, render_poster_card, PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{cover_uv_rect, TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    empty_state, glass_card_frame, loading_spinner, paint_icon, pill_button,
};
use egui::epaint::{CornerRadius, Stroke};
use egui::{
    Align, FontFamily, FontId, Frame, IdSalt, Image, Label, Layout, Margin, Rect, RichText,
    ScrollArea, Sense, Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct PersonViewState {
    pub server_id: String,
    pub person_id: String,
    pub person_name: String,
    pub bundle: Option<EmbyPersonDetailBundle>,
    pub loading: bool,
    pub scrolled: bool,
    pub pending_scroll_y: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PersonAction {
    None,
    Back,
    OpenDetail {
        server_id: String,
        item_id: String,
        item: Option<Value>,
    },
}

fn item_str<'a>(val: &'a Value, key: &str) -> &'a str {
    val.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn render_credits_pill(ui: &mut Ui, tokens: &ThemeTokens, text: &str) {
    Frame::new()
        .fill(tokens.primary)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(text)
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .strong()
                        .color(tokens.on_primary),
                )
                .extend(),
            );
        });
}

fn render_count_chip(ui: &mut Ui, tokens: &ThemeTokens, text: &str) {
    Frame::new()
        .fill(tokens.surface)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(radii::SM as u8))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.add(
                Label::new(
                    RichText::new(text)
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .strong()
                        .color(tokens.muted),
                )
                .extend(),
            );
        });
}

fn paint_person_avatar(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    avatar_tex: Option<(egui::TextureId, [u32; 2])>,
) {
    let av_size = vec2(124.0, 124.0);
    let (av_rect, _) = ui.allocate_exact_size(av_size, Sense::hover());
    if let Some((tid, tsz)) = avatar_tex {
        Image::from_texture((tid, av_size))
            .uv(cover_uv_rect(tsz, av_size))
            .corner_radius(CornerRadius::same(62))
            .paint_at(ui, av_rect);
    } else {
        ui.painter()
            .circle_filled(av_rect.center(), 62.0, tokens.well);
        paint_icon(ui, av_rect.center(), regular::USER, 44.0, tokens.muted);
    }
    ui.painter()
        .circle_stroke(av_rect.center(), 62.0, Stroke::new(1.0, tokens.border));
}

fn build_person_meta_line(person: &Value) -> Option<String> {
    let mut parts = Vec::new();
    let birth = item_str(person, "PremiereDate");
    if let Some(ymd) = birth.get(..10) {
        parts.push(ymd.to_string());
    }
    if let Some(locs) = person.get("ProductionLocations").and_then(|v| v.as_array()) {
        for loc in locs {
            if let Some(s) = loc.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_string());
                    break;
                }
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

fn render_person_bio_details(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    person: &Value,
    display_name: &str,
    credit_count: usize,
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = spacing::GUTTER_SM;

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(typography::headline_lg(display_name, tokens.text));

            let credits_txt = match lang {
                UiLang::Zh => format!("参演 / 制作 {credit_count} 部作品"),
                UiLang::En => format!("{credit_count} Credits"),
            };
            render_credits_pill(ui, tokens, &credits_txt);
        });

        if let Some(meta) = build_person_meta_line(person) {
            ui.label(typography::label_sm(meta, tokens.muted));
        }

        let bio = item_str(person, "Overview").trim();
        if !bio.is_empty() {
            ui.label(typography::body_md(bio, tokens.muted));
        } else {
            ui.label(
                RichText::new(tr(
                    lang,
                    "暂无该演职员的详细简介。",
                    "No biography available.",
                ))
                .size(13.0)
                .color(tokens.tertiary),
            );
        }
    });
}

fn render_person_header_card(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    person: &Value,
    display_name: &str,
    credit_count: usize,
    avatar_tex: Option<(egui::TextureId, [u32; 2])>,
) {
    let compact = ui.available_width() < 620.0;
    let pad = if compact { 16 } else { 24 };

    glass_card_frame(tokens, radii::LG)
        .inner_margin(Margin::same(pad))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if compact {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                    ui.horizontal(|ui| {
                        let pad_x = ((ui.available_width() - 124.0) * 0.5).max(0.0);
                        ui.add_space(pad_x);
                        paint_person_avatar(ui, tokens, avatar_tex);
                    });
                    render_person_bio_details(ui, tokens, lang, person, display_name, credit_count);
                });
            } else {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing::GUTTER_LG;
                    paint_person_avatar(ui, tokens, avatar_tex);
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        render_person_bio_details(
                            ui,
                            tokens,
                            lang,
                            person,
                            display_name,
                            credit_count,
                        );
                    });
                });
            }
        });
}

pub fn render_person_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut PersonViewState,
    topbar_collapsed: bool,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
) -> PersonAction {
    let mut action = PersonAction::None;

    let mut scroll_area = ScrollArea::vertical()
        .id_salt(("person_scroll", &state.server_id, &state.person_id))
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let scroll_out = scroll_area.show_viewport(ui, |ui, viewport| {
        let content_origin_y = ui.min_rect().min.y;
        let margin_h = spacing::PAGE_MARGIN as i8;

        Frame::new()
            .inner_margin(Margin {
                left: margin_h,
                right: margin_h,
                top: if topbar_collapsed { 18 } else { 64 },
                bottom: 28,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing::GUTTER_LG;

                if pill_button(
                    ui,
                    tokens,
                    Some(regular::ARROW_LEFT),
                    tr(lang, "返回上一页", "Back"),
                    false,
                )
                .clicked()
                {
                    action = PersonAction::Back;
                }

                if state.loading && state.bundle.is_none() {
                    ui.add_space(48.0);
                    glass_card_frame(tokens, radii::LG)
                        .inner_margin(Margin::same(32))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.vertical_centered(|ui| {
                                let msg = match lang {
                                    UiLang::Zh => {
                                        format!("正在加载演职员「{}」作品表…", state.person_name)
                                    }
                                    UiLang::En => {
                                        format!("Loading credits for {}…", state.person_name)
                                    }
                                };
                                loading_spinner(ui, tokens, Some(&msg));
                            });
                        });
                    return;
                }

                let Some(bundle) = &state.bundle else {
                    glass_card_frame(tokens, radii::LG)
                        .inner_margin(Margin::same(24))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            empty_state(
                                ui,
                                tokens,
                                regular::USER,
                                tr(lang, "未能加载演职员信息", "Failed to load person details"),
                                tr(
                                    lang,
                                    "请检查服务器连接或返回重试。",
                                    "Check your connection or go back and try again.",
                                ),
                            );
                        });
                    return;
                };

                let person = &bundle.person;
                let items = &bundle.items;
                let display_name = {
                    let n = item_str(person, "Name");
                    if n.is_empty() {
                        state.person_name.as_str()
                    } else {
                        n
                    }
                };
                let pid = {
                    let id = item_str(person, "Id");
                    if id.is_empty() {
                        state.person_id.as_str()
                    } else {
                        id
                    }
                };
                let pri_tag = person
                    .get("ImageTags")
                    .and_then(|v| v.get("Primary"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let qs = if pri_tag.is_empty() {
                    "maxWidth=420&quality=88".to_string()
                } else {
                    format!("tag={pri_tag}&maxWidth=420&quality=88")
                };
                let avatar_tex = textures.request_emby_image(
                    rt,
                    bus,
                    store,
                    image_cache,
                    db,
                    &state.server_id,
                    pid,
                    "Primary",
                    &qs,
                    TexturePriority::Immediate,
                );

                // CinePulse Bio Header Card (#181920, 16px radius, 1px #2E303C border)
                render_person_header_card(
                    ui,
                    tokens,
                    lang,
                    person,
                    display_name,
                    items.len(),
                    avatar_tex,
                );

                // Filmography section header
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = spacing::GUTTER_SM;
                    ui.label(
                        RichText::new(regular::FILM_STRIP)
                            .size(18.0)
                            .color(tokens.primary),
                    );
                    ui.label(typography::headline_md(
                        tr(lang, "相关影视作品", "Filmography"),
                        tokens.text,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let count_txt = match lang {
                            UiLang::Zh => format!("{} 部", items.len()),
                            UiLang::En => format!("{} Titles", items.len()),
                        };
                        render_count_chip(ui, tokens, &count_txt);
                    });
                });

                if items.is_empty() {
                    glass_card_frame(tokens, radii::LG)
                        .inner_margin(Margin::same(24))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            empty_state(
                                ui,
                                tokens,
                                regular::FILM_STRIP,
                                tr(lang, "暂无站内参演作品", "No Matching Titles"),
                                tr(
                                    lang,
                                    "当前 Emby 服务器媒体库中未收录更多关联影片。",
                                    "No titles for this person were found on the current Emby server.",
                                ),
                            );
                        });
                    return;
                }

                let avail_w = ui.available_width().max(260.0);
                let cols = responsive_columns_for_width(avail_w);
                let col_spacing = spacing::GUTTER_MD;
                let card_w =
                    ((avail_w - col_spacing * (cols.saturating_sub(1)) as f32) / cols as f32)
                        .max(110.0);
                let row_h = card_height_for(card_w, PosterAspect::Portrait2x3) + 18.0;
                let row_count = items.len().div_ceil(cols);

                let grid_start_y = (ui.cursor().min.y - content_origin_y).max(0.0);
                let vis_min_y = (viewport.min.y - grid_start_y - row_h).max(0.0);
                let vis_max_y = (viewport.max.y - grid_start_y + row_h).max(0.0);
                let first_row = ((vis_min_y / row_h).floor() as usize).min(row_count);
                let last_row = ((vis_max_y / row_h).ceil() as usize).clamp(first_row, row_count);

                let (grid_rect, _) = ui.allocate_exact_size(
                    vec2(avail_w, row_count as f32 * row_h),
                    Sense::hover(),
                );

                for row_idx in first_row..last_row {
                    let start = row_idx * cols;
                    let end = (start + cols).min(items.len());
                    let row_rect = Rect::from_min_size(
                        pos2(grid_rect.min.x, grid_rect.min.y + row_idx as f32 * row_h),
                        vec2(avail_w, row_h),
                    );

                    let mut row_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .id_salt(IdSalt::new(("person_row", row_idx)))
                            .layout(Layout::left_to_right(Align::Min)),
                    );
                    row_ui.spacing_mut().item_spacing.x = col_spacing;

                    for item in &items[start..end] {
                        let iid = item_str(item, "Id");
                        let ptag = item
                            .get("ImageTags")
                            .and_then(|v| v.get("Primary"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        let qs = if ptag.is_empty() {
                            "maxWidth=360&quality=88".to_string()
                        } else {
                            format!("tag={ptag}&maxWidth=360&quality=88")
                        };
                        let tex = textures.request_emby_image(
                            rt,
                            bus,
                            store,
                            image_cache,
                            db,
                            &state.server_id,
                            iid,
                            "Primary",
                            &qs,
                            TexturePriority::Visible,
                        );
                        let mut cfg = PosterCardConfig::new(
                            &state.server_id,
                            item,
                            card_w,
                            PosterAspect::Portrait2x3,
                        );
                        cfg.quick_play_enabled = false;
                        if render_poster_card(&mut row_ui, tokens, lang, &cfg, tex)
                            != PosterCardAction::None
                        {
                            action = PersonAction::OpenDetail {
                                server_id: state.server_id.clone(),
                                item_id: iid.to_string(),
                                item: Some(item.clone()),
                            };
                        }
                    }
                }
            });
    });

    state.scrolled = scroll_out.state.clamped_offset().y > 16.0;
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::emby::ImageCache;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::{Shape, TextShape};
    use egui::Context;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Mutex;

    struct TempTestDir(PathBuf);

    impl TempTestDir {
        fn new() -> Self {
            let path = std::env::temp_dir()
                .join(format!("nerv-person-view-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }
    }

    impl Drop for TempTestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn make_test_deps() -> (
        TempTestDir,
        tokio::runtime::Runtime,
        CoreEventBus,
        Arc<ConfigStore>,
        SharedImageCache,
        TextureCache,
    ) {
        let dir = TempTestDir::new();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("rt");
        let store = Arc::new(ConfigStore::load_from_dir(dir.0.clone()));
        let bus = CoreEventBus::noop();
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::default()));
        let textures = TextureCache::default();
        (dir, rt, bus, store, image_cache, textures)
    }

    fn sample_bundle(count: usize) -> EmbyPersonDetailBundle {
        let items = (0..count)
            .map(|i| {
                json!({
                    "Id": format!("item-{i}"),
                    "Name": format!("Movie {i}"),
                    "Type": "Movie",
                    "ProductionYear": 2024,
                    "CommunityRating": 8.9,
                    "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
                })
            })
            .collect();
        EmbyPersonDetailBundle {
            person: json!({
                "Id": "person-42",
                "Name": "Denis Villeneuve",
                "Overview": "Canadian filmmaker known for Dune and Blade Runner 2049.",
                "PremiereDate": "1967-10-03T00:00:00.0000000Z",
                "ProductionLocations": ["Becancour, Quebec, Canada"]
            }),
            items,
        }
    }

    fn collect_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Color32)> {
        fn walk(shape: &Shape, out: &mut Vec<(String, egui::Color32)>) {
            match shape {
                Shape::Text(TextShape {
                    galley,
                    override_text_color,
                    ..
                }) => {
                    let col = override_text_color.unwrap_or_else(|| {
                        galley
                            .job
                            .sections
                            .first()
                            .map(|s| s.format.color)
                            .unwrap_or(egui::Color32::TRANSPARENT)
                    });
                    out.push((galley.text().to_string(), col));
                }
                Shape::Vec(children) => {
                    for c in children {
                        walk(c, out);
                    }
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
    fn person_view_renders_obsidian_bio_card_credits_pill_and_poster_grid() {
        let (_dir, rt, bus, store, image_cache, mut textures) = make_test_deps();
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        let mut state = PersonViewState {
            server_id: "srv-1".into(),
            person_id: "person-42".into(),
            person_name: "Denis Villeneuve".into(),
            bundle: Some(sample_bundle(12)),
            loading: false,
            scrolled: false,
            pending_scroll_y: None,
        };

        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                let act = render_person_view(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    &mut state,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
                assert_eq!(act, PersonAction::None);
            },
        );
        out.textures_delta.clear();

        let has_bio_card = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r)
                    if r.fill == tokens.rail_bg
                        && r.corner_radius == CornerRadius::same(16)
                        && r.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(
            has_bio_card,
            "bio header card must use #181920 fill, 16px radius, and 1px #2E303C border"
        );

        let has_124px_avatar = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Circle(c)
                    if (c.radius - 62.0).abs() < 0.2
                        && c.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(
            has_124px_avatar,
            "circular 124px avatar must have #2E303C border"
        );

        let has_credits_pill_bg = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r)
                    if r.fill == tokens.primary
                        && r.corner_radius == CornerRadius::same(12)
            )
        });
        assert!(
            has_credits_pill_bg,
            "credits pill must use #FF6B1A fill"
        );

        let texts = collect_texts(&out.shapes);
        assert!(
            texts
                .iter()
                .any(|(t, col)| t.contains("12 部作品") && *col == tokens.on_primary),
            "credits pill must render #1A0800 text"
        );

        let has_12px_poster = out.shapes.iter().any(|cs| {
            matches!(
                &cs.shape,
                Shape::Rect(r)
                    if r.corner_radius == CornerRadius::same(12)
                        && r.stroke == Stroke::new(1.0, tokens.border)
            )
        });
        assert!(
            has_12px_poster,
            "filmography grid must render 12px-rounded poster cards"
        );
    }

    #[test]
    fn person_view_supports_narrow_layout_and_back_and_detail_actions() {
        let (_dir, rt, bus, store, image_cache, mut textures) = make_test_deps();
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        let mut state = PersonViewState {
            server_id: "srv-1".into(),
            person_id: "person-42".into(),
            person_name: "Denis Villeneuve".into(),
            bundle: Some(sample_bundle(3)),
            loading: false,
            scrolled: false,
            pending_scroll_y: None,
        };

        // Narrow 520px viewport should stack header cleanly without negative/collapsed widths
        let mut narrow_action = PersonAction::None;
        let mut out_narrow = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(520.0, 700.0))),
                ..Default::default()
            },
            |ui| {
                narrow_action = render_person_view(
                    ui,
                    &tokens,
                    UiLang::En,
                    &mut state,
                    true,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out_narrow.textures_delta.clear();
        assert_eq!(narrow_action, PersonAction::None);
        let texts = collect_texts(&out_narrow.shapes);
        assert!(texts.iter().any(|(t, _)| t.contains("3 Credits")));
        assert!(texts.iter().any(|(t, _)| t.contains("3 Titles")));

        // Click Back button (at top-left margin: x~60, y~33 when topbar_collapsed=true)
        let mut back_action = PersonAction::None;
        let mut out_back = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 720.0))),
                events: vec![
                    egui::Event::PointerMoved(pos2(60.0, 32.0)),
                    egui::Event::PointerButton {
                        pos: pos2(60.0, 32.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: pos2(60.0, 32.0),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                back_action = render_person_view(
                    ui,
                    &tokens,
                    UiLang::En,
                    &mut state,
                    true,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
            },
        );
        out_back.textures_delta.clear();
        assert_eq!(back_action, PersonAction::Back);
    }

    #[test]
    fn person_view_loading_and_empty_states_render_cleanly() {
        let (_dir, rt, bus, store, image_cache, mut textures) = make_test_deps();
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        let mut loading_state = PersonViewState {
            server_id: "srv-1".into(),
            person_id: "p-1".into(),
            person_name: "Test Person".into(),
            bundle: None,
            loading: true,
            scrolled: false,
            pending_scroll_y: None,
        };
        let mut out_loading = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                ..Default::default()
            },
            |ui| {
                let act = render_person_view(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    &mut loading_state,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
                assert_eq!(act, PersonAction::None);
            },
        );
        out_loading.textures_delta.clear();
        let texts = collect_texts(&out_loading.shapes);
        assert!(texts.iter().any(|(t, _)| t.contains("Test Person")));

        let mut empty_bundle_state = PersonViewState {
            server_id: "srv-1".into(),
            person_id: "p-1".into(),
            person_name: "Test Person".into(),
            bundle: Some(EmbyPersonDetailBundle {
                person: json!({ "Id": "p-1", "Name": "Test Person" }),
                items: vec![],
            }),
            loading: false,
            scrolled: false,
            pending_scroll_y: None,
        };
        let mut out_empty = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 620.0))),
                ..Default::default()
            },
            |ui| {
                let act = render_person_view(
                    ui,
                    &tokens,
                    UiLang::En,
                    &mut empty_bundle_state,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
                assert_eq!(act, PersonAction::None);
            },
        );
        out_empty.textures_delta.clear();
        let empty_texts = collect_texts(&out_empty.shapes);
        assert!(empty_texts.iter().any(|(t, _)| t.contains("No Matching Titles")));
    }
}
