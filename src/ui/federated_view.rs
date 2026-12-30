use crate::core::db::CatalogDb;
use crate::core::emby::{redact_urls_and_sensitive, FederatedHomeBundle, FederatedItem, SharedImageCache};
use crate::core::event_bus::CoreEventBus;
use crate::core::store::{ConfigStore, PublicServerProfile};
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::library_view::responsive_columns_for_width;
use crate::ui::poster_card::{
    card_height_for, render_poster_card, PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, empty_state, glass_card_frame, hairline_separator, icon_circle_button,
    loading_spinner, pill_button, primary_cta_button, render_horizontal_strip, search_input_frame,
};
use egui::epaint::{CornerRadius, Stroke, StrokeKind};
use egui::{
    Align, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, RichText,
    ScrollArea, Sense, TextEdit, Ui, pos2, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FederatedTab {
    #[default]
    Overview,
    Favorites,
    Search,
}

#[derive(Debug, Clone, Default)]
pub struct FederatedViewState {
    pub tab: FederatedTab,
    pub search_query: String,
    pub selected_server_filter: Option<String>,
    pub home_bundle: Option<FederatedHomeBundle>,
    pub favorites: Vec<FederatedItem>,
    pub search_results: Vec<FederatedItem>,
    pub loading: bool,
    pub scrolled: bool,
    pub pending_scroll_y: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FederatedAction {
    None,
    Refresh,
    RunSearch(String),
    OpenDetail {
        server_id: String,
        item_id: String,
        item: Option<Value>,
    },
    PlayItem {
        server_id: String,
        item_id: String,
    },
}

fn item_str<'a>(val: &'a Value, key: &str) -> &'a str {
    val.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

#[allow(clippy::too_many_arguments)]
fn request_fed_landscape(
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    item: &Value,
) -> Option<(egui::TextureId, [u32; 2])> {
    let iid = item_str(item, "Id");
    if iid.is_empty() {
        return None;
    }
    if let Some(tag) = item
        .get("BackdropImageTags")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
    {
        let qs = format!("tag={tag}&maxWidth=560&quality=88");
        return textures.request_emby_image(
            rt, bus, store, image_cache, db, server_id, iid, "Backdrop", &qs,
            TexturePriority::Visible,
        );
    }
    if let Some(tag) = item
        .get("ImageTags")
        .and_then(|v| v.get("Thumb"))
        .and_then(|v| v.as_str())
    {
        let qs = format!("tag={tag}&maxWidth=560&quality=88");
        return textures.request_emby_image(
            rt, bus, store, image_cache, db, server_id, iid, "Thumb", &qs,
            TexturePriority::Visible,
        );
    }
    let pri_tag = item
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let qs = if pri_tag.is_empty() {
        "maxWidth=560&quality=88".to_string()
    } else {
        format!("tag={pri_tag}&maxWidth=560&quality=88")
    };
    textures.request_emby_image(
        rt, bus, store, image_cache, db, server_id, iid, "Primary", &qs,
        TexturePriority::Visible,
    )
}

#[allow(clippy::too_many_arguments)]
fn request_fed_poster(
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    server_id: &str,
    item: &Value,
) -> Option<(egui::TextureId, [u32; 2])> {
    let iid = item_str(item, "Id");
    if iid.is_empty() {
        return None;
    }
    let pri_tag = item
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let qs = if pri_tag.is_empty() {
        "maxWidth=360&quality=88".to_string()
    } else {
        format!("tag={pri_tag}&maxWidth=360&quality=88")
    };
    textures.request_emby_image(
        rt, bus, store, image_cache, db, server_id, iid, "Primary", &qs,
        TexturePriority::Visible,
    )
}

fn filter_by_server<'a>(
    list: &'a [FederatedItem],
    filter: Option<&str>,
) -> Vec<&'a FederatedItem> {
    match filter {
        Some(sid) if !sid.is_empty() => list.iter().filter(|x| x.server_id == sid).collect(),
        _ => list.iter().collect(),
    }
}

fn render_section_header(ui: &mut Ui, tokens: &ThemeTokens, title: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        ui.label(typography::headline_md(title, tokens.text));
        Frame::new()
            .fill(tokens.surface_highest)
            .corner_radius(CornerRadius::same(radii::SM as u8))
            .inner_margin(Margin::symmetric(7, 2))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(count.to_string())
                        .font(FontId::new(11.0, FontFamily::Monospace))
                        .strong()
                        .color(tokens.muted),
                );
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn render_poster_grid(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    items: &[&FederatedItem],
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
    action: &mut FederatedAction,
) {
    let avail_w = ui.available_width().max(260.0);
    let cols = responsive_columns_for_width(avail_w);
    let gap = spacing::GUTTER_MD;
    let card_w = ((avail_w - gap * (cols.saturating_sub(1)) as f32) / cols as f32).max(110.0);

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 18.0;
        for chunk in items.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for fi in chunk {
                    let iid = item_str(&fi.item, "Id");
                    let tex = request_fed_poster(
                        textures,
                        rt,
                        bus,
                        store,
                        image_cache,
                        db,
                        &fi.server_id,
                        &fi.item,
                    );
                    let mut cfg = PosterCardConfig::new(
                        &fi.server_id,
                        &fi.item,
                        card_w,
                        PosterAspect::Portrait2x3,
                    );
                    cfg.server_badge = Some(&fi.server_name);
                    match render_poster_card(ui, tokens, lang, &cfg, tex) {
                        PosterCardAction::OpenDetail | PosterCardAction::OpenPerson => {
                            *action = FederatedAction::OpenDetail {
                                server_id: fi.server_id.clone(),
                                item_id: iid.to_string(),
                                item: Some(fi.item.clone()),
                            };
                        }
                        PosterCardAction::PlayNow => {
                            *action = FederatedAction::PlayItem {
                                server_id: fi.server_id.clone(),
                                item_id: iid.to_string(),
                            };
                        }
                        PosterCardAction::None => {}
                    }
                }
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub fn render_federated_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut FederatedViewState,
    servers: &[PublicServerProfile],
    topbar_collapsed: bool,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
) -> FederatedAction {
    let mut action = FederatedAction::None;
    let authed_servers: Vec<&PublicServerProfile> =
        servers.iter().filter(|s| s.authenticated).collect();

    let mut scroll_area = ScrollArea::vertical()
        .id_salt("federated_scroll")
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let scroll_out = scroll_area.show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin {
                    left: 24,
                    right: 24,
                    top: if topbar_collapsed { 18 } else { 58 },
                    bottom: 28,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;

                    // 1. Header
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        Frame::new()
                            .fill(tokens.active_bg)
                            .stroke(Stroke::new(1.0, tokens.primary.gamma_multiply(0.35)))
                            .corner_radius(CornerRadius::same(radii::MD as u8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(regular::INFINITY)
                                        .size(20.0)
                                        .color(tokens.primary),
                                );
                            });

                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(typography::headline_lg(common::federated(lang), tokens.text));
                            ui.label(typography::body_sm(
                                tr(
                                    lang,
                                    "聚合全部已登录 Emby 服务器的续播、追番、最新入库与收藏",
                                    "Aggregated Continue Watching, Next Up, Latest Releases, and Favorites across all Emby servers",
                                ),
                                tokens.muted,
                            ));
                        });

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            if pill_button(
                                ui,
                                tokens,
                                Some(regular::ARROWS_CLOCKWISE),
                                common::refresh(lang),
                                state.loading,
                            )
                            .clicked()
                                && !state.loading
                            {
                                action = FederatedAction::Refresh;
                            }

                            let conn_txt = match lang {
                                UiLang::Zh => format!("{} 台已连服务器", authed_servers.len()),
                                UiLang::En => format!("{} Connected", authed_servers.len()),
                            };
                            let dot_col = if authed_servers.is_empty() {
                                tokens.tertiary
                            } else {
                                tokens.success
                            };
                            Frame::new()
                                .fill(tokens.surface)
                                .stroke(Stroke::new(1.0, tokens.border))
                                .corner_radius(CornerRadius::same(radii::SM as u8))
                                .inner_margin(Margin::symmetric(9, 4))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        let (dot_rect, _) =
                                            ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                        if ui.is_rect_visible(dot_rect) {
                                            ui.painter().circle_filled(
                                                dot_rect.center(),
                                                3.5,
                                                dot_col,
                                            );
                                        }
                                        ui.label(
                                            RichText::new(&conn_txt)
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .strong()
                                                .color(tokens.muted),
                                        );
                                    });
                                });
                        });
                    });

                    // 2. Monochrome Search & Tab Container
                    let container_outer_w = ui.available_width().max(1.0);
                    let container_inner_w = (container_outer_w - 34.0).max(1.0);

                    glass_card_frame(tokens, radii::LG)
                        .inner_margin(Margin::symmetric(16, 14))
                        .show(ui, |ui| {
                            ui.set_width(container_inner_w);
                            ui.spacing_mut().item_spacing.y = 12.0;

                            // Search bar + Monochrome CTA button
                            let search_id = ui.make_persistent_id("federated_search_input");
                            let search_focused = ui.ctx().memory(|m| m.has_focus(search_id));
                            let btn_reserve = if lang == UiLang::Zh { 118.0 } else { 102.0 };
                            let input_outer_w = (container_inner_w - btn_reserve - 10.0).max(180.0);
                            let clear_reserve = if state.search_query.is_empty() { 0.0 } else { 30.0 };
                            let edit_w = (input_outer_w - 52.0 - clear_reserve).max(100.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;

                                search_input_frame(tokens, search_focused).show(ui, |ui| {
                                    ui.set_width((input_outer_w - 26.0).max(140.0));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(
                                            RichText::new(regular::MAGNIFYING_GLASS)
                                                .size(15.0)
                                                .color(if search_focused {
                                                    tokens.primary
                                                } else {
                                                    tokens.muted
                                                }),
                                        );

                                        let search_resp = ui.add(
                                            TextEdit::singleline(&mut state.search_query)
                                                .id(search_id)
                                                .frame(Frame::NONE)
                                                .font(FontId::proportional(13.5))
                                                .text_color(tokens.text)
                                                .desired_width(edit_w)
                                                .hint_text(tr(
                                                    lang,
                                                    "跨所有 Emby 服检索番剧、电影、演员…",
                                                    "Search movies, anime, cast across servers…",
                                                )),
                                        );
                                        let enter_pressed = search_resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter));
                                        if enter_pressed {
                                            let q = state.search_query.trim().to_string();
                                            if !q.is_empty() {
                                                state.tab = FederatedTab::Search;
                                                action = FederatedAction::RunSearch(q);
                                            }
                                        }

                                        if !state.search_query.is_empty()
                                            && icon_circle_button(
                                                ui,
                                                tokens,
                                                22.0,
                                                regular::X,
                                                false,
                                                Some(tr(lang, "清空搜索", "Clear")),
                                            )
                                            .clicked()
                                        {
                                            state.search_query.clear();
                                            state.search_results.clear();
                                            if state.tab == FederatedTab::Search {
                                                state.tab = FederatedTab::Overview;
                                            }
                                        }
                                    });
                                });

                                if primary_cta_button(
                                    ui,
                                    tokens,
                                    Some(regular::MAGNIFYING_GLASS),
                                    tr(lang, "跨服搜索", "Search"),
                                )
                                .clicked()
                                {
                                    let q = state.search_query.trim().to_string();
                                    if !q.is_empty() {
                                        state.tab = FederatedTab::Search;
                                        action = FederatedAction::RunSearch(q);
                                    }
                                }
                            });

                            // Tabs with smooth 0.15s active highlight lerp
                            let tab_filter_id = state.selected_server_filter.as_deref();
                            let fav_count = filter_by_server(&state.favorites, tab_filter_id).len();
                            let search_count =
                                filter_by_server(&state.search_results, tab_filter_id).len();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                let fav_label = match lang {
                                    UiLang::Zh => format!("跨服收藏 ({fav_count})"),
                                    UiLang::En => format!("Favorites ({fav_count})"),
                                };
                                let s_label = match lang {
                                    UiLang::Zh => format!("搜索结果 ({search_count})"),
                                    UiLang::En => format!("Search ({search_count})"),
                                };
                                let show_search_tab = !state.search_query.trim().is_empty()
                                    || !state.search_results.is_empty();

                                let mut tab_defs: Vec<(FederatedTab, &str, String)> = vec![
                                    (
                                        FederatedTab::Overview,
                                        regular::STACK,
                                        tr(lang, "聚合动态", "Overview").to_string(),
                                    ),
                                    (FederatedTab::Favorites, regular::HEART, fav_label),
                                ];
                                if show_search_tab {
                                    tab_defs.push((
                                        FederatedTab::Search,
                                        regular::MAGNIFYING_GLASS,
                                        s_label,
                                    ));
                                }

                                for (tab_id, icon, lbl) in tab_defs {
                                    let active = state.tab == tab_id;
                                    let active_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
                                        Id::unique(("fed_tab_pill", tab_id as u8)),
                                        active,
                                        0.15,
                                    ));
                                    let text = format!("{icon} {lbl}");
                                    let galley = ui.painter().layout_no_wrap(
                                        text.clone(),
                                        FontId::proportional(12.5),
                                        Color32::WHITE,
                                    );
                                    let w = galley.size().x + 22.0;
                                    let h = (galley.size().y + 10.0).max(30.0);
                                    let (rect, resp) =
                                        ui.allocate_exact_size(vec2(w, h), Sense::click());
                                    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
                                        resp.id.with("hover"),
                                        resp.hovered() || resp.has_focus(),
                                        0.12,
                                    ));
                                    if ui.is_rect_visible(rect) {
                                        let idle_bg = tokens
                                            .surface
                                            .lerp_to_gamma(tokens.surface_high, hover_t);
                                        let act_bg = tokens
                                            .primary
                                            .lerp_to_gamma(tokens.primary_hover, hover_t);
                                        let bg = idle_bg.lerp_to_gamma(act_bg, active_t);
                                        let border_col = tokens
                                            .border
                                            .lerp_to_gamma(tokens.border_strong, hover_t)
                                            .lerp_to_gamma(act_bg, active_t);
                                        let fg = tokens
                                            .text
                                            .lerp_to_gamma(tokens.on_primary, active_t);
                                        let p = ui.painter();
                                        p.rect(
                                            rect,
                                            CornerRadius::same(16),
                                            bg,
                                            Stroke::new(1.0, border_col),
                                            StrokeKind::Inside,
                                        );
                                        let fg_galley = p.layout_no_wrap(
                                            text,
                                            FontId::proportional(12.5),
                                            fg,
                                        );
                                        p.galley(
                                            pos2(
                                                rect.center().x - fg_galley.size().x * 0.5,
                                                rect.center().y - fg_galley.size().y * 0.5,
                                            ),
                                            fg_galley,
                                            fg,
                                        );
                                    }
                                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                        state.tab = tab_id;
                                    }
                                }
                            });

                            // Server Filter Pills
                            if authed_servers.len() > 1 {
                                hairline_separator(ui, tokens);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                    ui.label(
                                        RichText::new(tr(lang, "服务器筛选", "Servers"))
                                            .font(FontId::new(12.0, FontFamily::Monospace))
                                            .strong()
                                            .color(tokens.muted),
                                    );
                                    let all_active = state.selected_server_filter.is_none();
                                    if pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "全部服务器", "All Servers"),
                                        all_active,
                                    )
                                    .clicked()
                                    {
                                        state.selected_server_filter = None;
                                    }
                                    for srv in &authed_servers {
                                        let active = state.selected_server_filter.as_deref()
                                            == Some(srv.id.as_str());
                                        if pill_button(
                                            ui,
                                            tokens,
                                            Some(regular::DATABASE),
                                            &srv.name,
                                            active,
                                        )
                                        .clicked()
                                        {
                                            state.selected_server_filter = Some(srv.id.clone());
                                        }
                                    }
                                });
                            }
                        });

                    // 3. Partial Server Failure Warning Alert
                    if let Some(bundle) = &state.home_bundle {
                        if !bundle.errors.is_empty() {
                            let mut known_hosts_owned: Vec<String> = Vec::new();
                            for srv in servers {
                                for raw_url in std::iter::once(srv.url.as_str())
                                    .chain(std::iter::once(srv.proxy_url.as_str()))
                                    .chain(srv.backup_urls.iter().map(String::as_str))
                                {
                                    let trimmed = raw_url.trim();
                                    if trimmed.is_empty() {
                                        continue;
                                    }
                                    let parsed = if trimmed.contains("://") {
                                        url::Url::parse(trimmed)
                                    } else {
                                        url::Url::parse(&format!("http://{trimmed}")).or_else(
                                            |_| url::Url::parse(&format!("http://[{trimmed}]")),
                                        )
                                    };
                                    if let Ok(parsed) = parsed {
                                        if let Some(host) =
                                            parsed.host_str().filter(|h| !h.is_empty())
                                        {
                                            if let Some(port) = parsed.port() {
                                                known_hosts_owned.push(format!("{host}:{port}"));
                                            }
                                            known_hosts_owned.push(host.to_string());
                                            let bare_host =
                                                host.trim_start_matches('[').trim_end_matches(']');
                                            if bare_host != host && !bare_host.is_empty() {
                                                known_hosts_owned.push(bare_host.to_string());
                                            }
                                        }
                                    }
                                }
                            }
                            known_hosts_owned
                                .sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
                            known_hosts_owned.dedup();
                            let host_refs: Vec<&str> =
                                known_hosts_owned.iter().map(String::as_str).collect();

                            let banner_outer_w = ui.available_width().max(1.0);
                            // egui Frame::total_margin includes 2 * inner_margin (28.0) + 2 * stroke.width (2.0).
                            let banner_inner_w = (banner_outer_w - 30.0).max(1.0);
                            let max_badge_w = (banner_inner_w * 0.35)
                                .min((banner_inner_w - 56.0).max(16.0))
                                .max(16.0)
                                .min(banner_inner_w);

                            Frame::new()
                                .fill(tokens.warn.gamma_multiply(0.14))
                                .stroke(Stroke::new(1.0, tokens.warn.gamma_multiply(0.45)))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::symmetric(14, 10))
                                .show(ui, |ui| {
                                    ui.set_width(banner_inner_w);
                                    ui.set_max_width(banner_inner_w);
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(regular::WARNING)
                                                    .size(15.0)
                                                    .color(tokens.warn),
                                            );
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(tr(
                                                        lang,
                                                        "部分服务器响应异常（已展示其余可用站点内容）",
                                                        "Some servers failed to respond (showing available results)",
                                                    ))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(tokens.text),
                                                )
                                                .wrap(),
                                            );
                                        });
                                        for err in &bundle.errors {
                                            let safe_msg = redact_urls_and_sensitive(
                                                &err.message,
                                                &host_refs,
                                            );
                                            let single_line_msg =
                                                safe_msg.replace(['\r', '\n'], " ");
                                            let badge_label = if !err.server_name.trim().is_empty()
                                            {
                                                err.server_name.trim()
                                            } else {
                                                err.server_id.trim()
                                            };
                                            ui.horizontal(|ui| {
                                                if !badge_label.is_empty() {
                                                    let badge_resp = Frame::new()
                                                        .fill(tokens.well)
                                                        .corner_radius(CornerRadius::same(10))
                                                        .inner_margin(Margin::symmetric(7, 2))
                                                        .show(ui, |ui| {
                                                            ui.set_max_width(
                                                                (max_badge_w - 14.0).max(1.0),
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(badge_label)
                                                                        .size(10.5)
                                                                        .color(tokens.text),
                                                                )
                                                                .truncate(),
                                                            )
                                                        });
                                                    badge_resp
                                                        .response
                                                        .on_hover_text(badge_label);
                                                }

                                                let msg_w = ui.available_width().max(1.0);
                                                ui.allocate_ui_with_layout(
                                                    vec2(msg_w, 18.0),
                                                    Layout::left_to_right(Align::Center),
                                                    |ui| {
                                                        ui.set_max_width(msg_w);
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&single_line_msg)
                                                                    .size(11.5)
                                                                    .color(tokens.muted),
                                                            )
                                                            .truncate(),
                                                        )
                                                        .on_hover_text(&safe_msg);
                                                    },
                                                );
                                            });
                                        }
                                    });
                                });
                        }
                    }

                    // 4. Tab Panels
                    let filter_id = state.selected_server_filter.as_deref();
                    let filtered_favs = filter_by_server(&state.favorites, filter_id);
                    let filtered_search = filter_by_server(&state.search_results, filter_id);
                    match state.tab {
                        FederatedTab::Overview => {
                            if state.loading && state.home_bundle.is_none() {
                                ui.add_space(60.0);
                                ui.vertical_centered(|ui| {
                                    loading_spinner(
                                        ui,
                                        tokens,
                                        Some(tr(
                                            lang,
                                            "正在并发汇总所有 Emby 服务器数据…",
                                            "Aggregating media across all Emby servers…",
                                        )),
                                    );
                                });
                                return;
                            }

                            let Some(bundle) = &state.home_bundle else {
                                let empty_inner_w = (ui.available_width() - 34.0).max(1.0);
                                glass_card_frame(tokens, radii::LG)
                                    .inner_margin(Margin::symmetric(16, 14))
                                    .show(ui, |ui| {
                                        ui.set_width(empty_inner_w);
                                        empty_state(
                                            ui,
                                            tokens,
                                            regular::INFINITY,
                                            tr(lang, "暂无跨服聚合片单", "No Federated Media Found"),
                                            tr(
                                                lang,
                                                "请先至少连接一个已登录的 Emby 服务器。",
                                                "Connect at least one authenticated Emby server.",
                                            ),
                                        );
                                    });
                                return;
                            };

                            let resume = filter_by_server(&bundle.resume, filter_id);
                            let next_up = filter_by_server(&bundle.next_up, filter_id);
                            let latest = filter_by_server(&bundle.latest, filter_id);

                            if resume.is_empty() && next_up.is_empty() && latest.is_empty() {
                                let empty_inner_w = (ui.available_width() - 34.0).max(1.0);
                                glass_card_frame(tokens, radii::LG)
                                    .inner_margin(Margin::symmetric(16, 14))
                                    .show(ui, |ui| {
                                        ui.set_width(empty_inner_w);
                                        empty_state(
                                            ui,
                                            tokens,
                                            regular::INFINITY,
                                            tr(lang, "暂无跨服聚合片单", "No Federated Media Found"),
                                            tr(
                                                lang,
                                                "请切换服务器筛选条件或点击刷新聚合。",
                                                "Adjust the server filter or click Refresh.",
                                            ),
                                        );
                                    });
                                return;
                            }

                            if !resume.is_empty() {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    render_section_header(
                                        ui,
                                        tokens,
                                        tr(lang, "跨服继续观看", "Continue Watching"),
                                        resume.len(),
                                    );
                                    let cw = 264.0;
                                    let ch = card_height_for(cw, PosterAspect::Landscape16x9);
                                    render_horizontal_strip(
                                        ui,
                                        "fed_resume",
                                        resume.len(),
                                        cw,
                                        ch,
                                        spacing::GUTTER_MD,
                                        |ui, idx| {
                                            let fi = resume[idx];
                                            let iid = item_str(&fi.item, "Id");
                                            let tex = request_fed_landscape(
                                                textures,
                                                rt,
                                                bus,
                                                store,
                                                image_cache,
                                                db,
                                                &fi.server_id,
                                                &fi.item,
                                            );
                                            let mut cfg = PosterCardConfig::new(
                                                &fi.server_id,
                                                &fi.item,
                                                cw,
                                                PosterAspect::Landscape16x9,
                                            );
                                            cfg.server_badge = Some(&fi.server_name);
                                            match render_poster_card(ui, tokens, lang, &cfg, tex)
                                            {
                                                PosterCardAction::OpenDetail
                                                | PosterCardAction::OpenPerson => {
                                                    action = FederatedAction::OpenDetail {
                                                        server_id: fi.server_id.clone(),
                                                        item_id: iid.to_string(),
                                                        item: Some(fi.item.clone()),
                                                    };
                                                }
                                                PosterCardAction::PlayNow => {
                                                    action = FederatedAction::PlayItem {
                                                        server_id: fi.server_id.clone(),
                                                        item_id: iid.to_string(),
                                                    };
                                                }
                                                PosterCardAction::None => {}
                                            }
                                        },
                                    );
                                });
                            }

                            if !next_up.is_empty() {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 10.0;
                                    render_section_header(
                                        ui,
                                        tokens,
                                        tr(lang, "跨服追番", "Next Up"),
                                        next_up.len(),
                                    );
                                    let nw = 264.0;
                                    let nh = card_height_for(nw, PosterAspect::Landscape16x9);
                                    render_horizontal_strip(
                                        ui,
                                        "fed_next_up",
                                        next_up.len(),
                                        nw,
                                        nh,
                                        spacing::GUTTER_MD,
                                        |ui, idx| {
                                            let fi = next_up[idx];
                                            let iid = item_str(&fi.item, "Id");
                                            let tex = request_fed_landscape(
                                                textures,
                                                rt,
                                                bus,
                                                store,
                                                image_cache,
                                                db,
                                                &fi.server_id,
                                                &fi.item,
                                            );
                                            let mut cfg = PosterCardConfig::new(
                                                &fi.server_id,
                                                &fi.item,
                                                nw,
                                                PosterAspect::Landscape16x9,
                                            );
                                            cfg.server_badge = Some(&fi.server_name);
                                            match render_poster_card(ui, tokens, lang, &cfg, tex)
                                            {
                                                PosterCardAction::OpenDetail
                                                | PosterCardAction::OpenPerson => {
                                                    action = FederatedAction::OpenDetail {
                                                        server_id: fi.server_id.clone(),
                                                        item_id: iid.to_string(),
                                                        item: Some(fi.item.clone()),
                                                    };
                                                }
                                                PosterCardAction::PlayNow => {
                                                    action = FederatedAction::PlayItem {
                                                        server_id: fi.server_id.clone(),
                                                        item_id: iid.to_string(),
                                                    };
                                                }
                                                PosterCardAction::None => {}
                                            }
                                        },
                                    );
                                });
                            }

                            if !latest.is_empty() {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 12.0;
                                    render_section_header(
                                        ui,
                                        tokens,
                                        tr(lang, "跨服最新入库", "Latest Releases"),
                                        latest.len(),
                                    );
                                    render_poster_grid(
                                        ui,
                                        tokens,
                                        lang,
                                        &latest,
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        &mut action,
                                    );
                                });
                            }
                        }

                        FederatedTab::Favorites => {
                            if filtered_favs.is_empty() {
                                let empty_inner_w = (ui.available_width() - 34.0).max(1.0);
                                glass_card_frame(tokens, radii::LG)
                                    .inner_margin(Margin::symmetric(16, 14))
                                    .show(ui, |ui| {
                                        ui.set_width(empty_inner_w);
                                        empty_state(
                                            ui,
                                            tokens,
                                            regular::HEART,
                                            tr(lang, "暂无跨服收藏", "No Favorites Yet"),
                                            tr(
                                                lang,
                                                "在任意服务器影片详情页点击收藏后，将统一聚合显示在这里。",
                                                "Items marked as favorite on any connected server will appear here.",
                                            ),
                                        );
                                    });
                            } else {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 12.0;
                                    render_section_header(
                                        ui,
                                        tokens,
                                        tr(lang, "跨服收藏", "Favorites"),
                                        filtered_favs.len(),
                                    );
                                    render_poster_grid(
                                        ui,
                                        tokens,
                                        lang,
                                        &filtered_favs,
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        &mut action,
                                    );
                                });
                            }
                        }

                        FederatedTab::Search => {
                            if state.loading {
                                ui.add_space(50.0);
                                ui.vertical_centered(|ui| {
                                    loading_spinner(
                                        ui,
                                        tokens,
                                        Some(tr(
                                            lang,
                                            "正在跨服检索…",
                                            "Searching across servers…",
                                        )),
                                    );
                                });
                            } else if filtered_search.is_empty() {
                                let empty_inner_w = (ui.available_width() - 34.0).max(1.0);
                                glass_card_frame(tokens, radii::LG)
                                    .inner_margin(Margin::symmetric(16, 14))
                                    .show(ui, |ui| {
                                        ui.set_width(empty_inner_w);
                                        empty_state(
                                            ui,
                                            tokens,
                                            regular::MAGNIFYING_GLASS,
                                            tr(lang, "未找到跨服匹配结果", "No Matching Titles Found"),
                                            tr(
                                                lang,
                                                "尝试更换关键词或取消服务器筛选。",
                                                "Try a different keyword or reset the server filter.",
                                            ),
                                        );
                                    });
                            } else {
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 12.0;
                                    render_section_header(
                                        ui,
                                        tokens,
                                        tr(lang, "跨服搜索结果", "Search Results"),
                                        filtered_search.len(),
                                    );
                                    render_poster_grid(
                                        ui,
                                        tokens,
                                        lang,
                                        &filtered_search,
                                        textures,
                                        rt,
                                        bus,
                                        store,
                                        image_cache,
                                        db,
                                        &mut action,
                                    );
                                });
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
    use crate::core::emby::{FederatedServerError, ImageCache};
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use egui::epaint::Shape;
    use serde_json::json;
    use std::sync::Mutex;
    use uuid::Uuid;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(egui::Rect, String, egui::Color32)> {
        fn walk(shape: &Shape, out: &mut Vec<(egui::Rect, String, egui::Color32)>) {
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
                        .unwrap_or(egui::Color32::TRANSPARENT);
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

    fn collect_rect_shapes(
        shapes: &[egui::epaint::ClippedShape],
    ) -> Vec<(egui::Rect, egui::Color32, Stroke, CornerRadius)> {
        fn walk(shape: &Shape, out: &mut Vec<(egui::Rect, egui::Color32, Stroke, CornerRadius)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Rect(rs) => {
                    out.push((rs.rect, rs.fill, rs.stroke, rs.corner_radius));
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

    fn make_server(id: &str, name: &str, url: &str) -> PublicServerProfile {
        PublicServerProfile {
            id: id.into(),
            name: name.into(),
            url: url.into(),
            backup_urls: vec![],
            username: "tester".into(),
            user_id: "u1".into(),
            authenticated: true,
            device_id: "dev-1".into(),
            client_preset: "senplayer".into(),
            client_name: "SenPlayer".into(),
            device_name: "Windows".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        }
    }

    fn make_fed_item(server_id: &str, server_name: &str, id: &str, name: &str) -> FederatedItem {
        FederatedItem {
            server_id: server_id.into(),
            server_name: server_name.into(),
            item: json!({
                "Id": id,
                "Name": name,
                "Type": "Movie",
                "ProductionYear": 2024,
                "Genres": ["Sci-Fi"],
                "CommunityRating": 8.9
            }),
        }
    }

    #[test]
    fn federated_view_cinepulse_container_tabs_pills_and_responsive_cards() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("fed_ui_test_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
        let bus = CoreEventBus::noop();
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(64)));
        let mut textures = TextureCache::default();

        let servers = vec![
            make_server("srv-a", "Alpha Node", "http://127.0.0.1:8096"),
            make_server("srv-b", "Beta Node", "http://127.0.0.1:8097"),
        ];

        let mut state = FederatedViewState {
            tab: FederatedTab::Overview,
            home_bundle: Some(FederatedHomeBundle {
                resume: vec![],
                next_up: vec![],
                latest: vec![
                    make_fed_item("srv-a", "Alpha Node", "m1", "Dune Part Two"),
                    make_fed_item("srv-b", "Beta Node", "m2", "Blade Runner 2049"),
                ],
                errors: vec![],
            }),
            favorites: vec![make_fed_item("srv-b", "Beta Node", "f1", "Arrival")],
            ..Default::default()
        };

        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        let _ = render_federated_view(
                            ui,
                            &tokens,
                            UiLang::Zh,
                            &mut state,
                            &servers,
                            false,
                            &mut textures,
                            rt.handle(),
                            &bus,
                            &store,
                            &image_cache,
                            None,
                        );
                    });
            },
        );
        out.textures_delta.clear();

        let rects = collect_rect_shapes(&out.shapes);
        let texts = collect_text_shapes(&out.shapes);

        // #181920 search & tab container with 16px radius and 1px #2E303C border
        let has_cinepulse_container = rects.iter().any(|(r, fill, stroke, cr)| {
            *fill == tokens.rail_bg
                && *stroke == Stroke::new(1.0, tokens.border)
                && *cr == CornerRadius::same(16)
                && r.width() > 600.0
        });
        assert!(
            has_cinepulse_container,
            "search & tab container must use #181920 fill, 16px radius, and 1px #2E303C border"
        );

        // Active tab uses #FF6B1A fill with #1A0800 text
        let active_tab_text = texts
            .iter()
            .find(|(_, t, _)| t.contains("聚合动态"))
            .expect("Overview tab text must render");
        assert_eq!(
            active_tab_text.2, tokens.on_primary,
            "active tab text must use #1A0800 (on_primary)"
        );
        let has_active_tab_bg = rects.iter().any(|(r, fill, _, _)| {
            *fill == tokens.primary && r.contains(active_tab_text.0.center())
        });
        assert!(
            has_active_tab_bg,
            "active tab must render with #FF6B1A fill"
        );

        // Server filter pills render with #20222B when inactive
        let beta_pill_rect = texts
            .iter()
            .find(|(r, t, _)| t.contains("Beta Node") && t.len() > "Beta Node".len() && r.min.y > active_tab_text.0.max.y)
            .map(|(r, _, _)| *r)
            .expect("Beta Node server filter pill must render");
        let has_server_pill_bg = rects.iter().any(|(r, fill, stroke, _)| {
            *fill == tokens.surface
                && *stroke == Stroke::new(1.0, tokens.border)
                && r.contains(beta_pill_rect.center())
        });
        assert!(
            has_server_pill_bg,
            "inactive server filter pill must use #20222B fill with 1px #2E303C border"
        );

        // Poster cards in grid use 12px radius
        let has_12px_cards = rects
            .iter()
            .filter(|(_, _, stroke, cr)| {
                *cr == CornerRadius::same(12) && *stroke == Stroke::new(1.0, tokens.border)
            })
            .count();
        assert!(
            has_12px_cards >= 2,
            "expected at least 2 12px-rounded poster cards in grid"
        );

        // Responsive 6/5/4/3/2 column grid contract
        assert_eq!(responsive_columns_for_width(1300.0), 6);
        assert_eq!(responsive_columns_for_width(1050.0), 5);
        assert_eq!(responsive_columns_for_width(820.0), 4);
        assert_eq!(responsive_columns_for_width(600.0), 3);
        assert_eq!(responsive_columns_for_width(480.0), 2);

        // Server filter narrows results cleanly
        let filtered = filter_by_server(&state.home_bundle.as_ref().unwrap().latest, Some("srv-a"));
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].server_id, "srv-a");

        // Favorites tab & Light mode render cleanly
        state.tab = FederatedTab::Favorites;
        let light = ThemeTokens::for_mode(ThemeMode::Light);
        let mut out_fav = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1000.0, 720.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(light.canvas))
                    .show(ui, |ui| {
                        let _ = render_federated_view(
                            ui,
                            &light,
                            UiLang::En,
                            &mut state,
                            &servers,
                            true,
                            &mut textures,
                            rt.handle(),
                            &bus,
                            &store,
                            &image_cache,
                            None,
                        );
                    });
            },
        );
        out_fav.textures_delta.clear();
        let fav_texts = collect_text_shapes(&out_fav.shapes);
        assert!(
            fav_texts.iter().any(|(_, t, _)| t == "Arrival"),
            "Favorites tab must render filtered favorite card"
        );

        // Redacted alert banner never leaks hosts or tokens
        state.tab = FederatedTab::Overview;
        state.home_bundle.as_mut().unwrap().errors.push(FederatedServerError {
            server_id: "srv-a".into(),
            server_name: "Alpha Node".into(),
            message: "GET http://127.0.0.1:8096/emby/Items?api_key=secret_tok_99 failed".into(),
        });
        let mut out_err = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(960.0, 720.0),
                )),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        let _ = render_federated_view(
                            ui,
                            &tokens,
                            UiLang::En,
                            &mut state,
                            &servers,
                            false,
                            &mut textures,
                            rt.handle(),
                            &bus,
                            &store,
                            &image_cache,
                            None,
                        );
                    });
            },
        );
        out_err.textures_delta.clear();
        let err_texts = collect_text_shapes(&out_err.shapes);
        for (_, t, _) in &err_texts {
            assert!(!t.contains("127.0.0.1:8096"), "host leaked: {t}");
            assert!(!t.contains("secret_tok_99"), "token leaked: {t}");
        }
        assert!(
            err_texts.iter().any(|(_, t, _)| t.contains("<redacted-host>")),
            "redacted placeholder must appear in alert banner"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
