use crate::core::subtitles::{RemoteSubtitleResult, SubtitleSearchRequest};
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::theme::{radii, typography, ThemeTokens};
use crate::ui::widgets::{
    ease_out_cubic, empty_state, frosted_dropdown_item, frosted_glass_frame,
    frosted_select_dropdown, hairline_separator, icon_circle_button, loading_spinner, pill_button,
    primary_cta_button, search_input_frame, tech_badge,
};
use egui::epaint::{CornerRadius, RectShape, Shape, Stroke, StrokeKind};
use egui::{
    Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout, Margin, Order,
    RichText, ScrollArea, Sense, TextEdit, Ui, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SubtitleDialogMode {
    #[default]
    Detail,
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleMountTarget {
    Primary,
    Secondary,
}

#[derive(Debug, Clone, Default)]
pub struct SubtitleSearchDialogState {
    pub open: bool,
    pub server_id: Option<String>,
    pub item: Option<Value>,
    pub mode: SubtitleDialogMode,
    pub query: String,
    pub language: String,
    pub provider: String, // "all" | "emby" | "opensubtitles"
    pub loading: bool,
    pub results: Vec<RemoteSubtitleResult>,
    pub error: Option<String>,
    pub downloading_key: Option<String>,
}

impl SubtitleSearchDialogState {
    pub fn open_for_item(
        &mut self,
        server_id: Option<String>,
        item: Value,
        mode: SubtitleDialogMode,
        preferred_language: &str,
    ) {
        let name = item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let orig = item
            .get("OriginalTitle")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let itype = item.get("Type").and_then(|v| v.as_str()).unwrap_or("");
        let init_q = if itype == "Episode" {
            if let Some(series) = item.get("SeriesName").and_then(|v| v.as_str()) {
                let s = item
                    .get("ParentIndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                let e = item
                    .get("IndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                format!("{series} S{s:02}E{e:02}")
            } else {
                name
            }
        } else if !orig.trim().is_empty() {
            orig
        } else {
            name
        };

        self.open = true;
        self.server_id = server_id.clone();
        self.item = Some(item);
        self.mode = mode;
        self.query = init_q;
        self.language = if preferred_language.trim().is_empty() {
            "zh,zho,chi,en".to_string()
        } else {
            preferred_language.trim().to_string()
        };
        self.provider = if server_id.is_some() {
            "all".to_string()
        } else {
            "opensubtitles".to_string()
        };
        self.loading = true;
        self.results.clear();
        self.error = None;
        self.downloading_key = None;
    }

    pub fn build_search_request(&self) -> SubtitleSearchRequest {
        let item_id = self
            .item
            .as_ref()
            .and_then(|it| it.get("Id"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let pids = self
            .item
            .as_ref()
            .and_then(|it| it.get("ProviderIds"))
            .and_then(|v| v.as_object());
        let tmdb_id = pids
            .and_then(|m| m.get("Tmdb").or_else(|| m.get("tmdb")))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let imdb_id = pids
            .and_then(|m| m.get("Imdb").or_else(|| m.get("imdb")))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let season = self
            .item
            .as_ref()
            .and_then(|it| it.get("ParentIndexNumber"))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);
        let episode = self
            .item
            .as_ref()
            .and_then(|it| it.get("IndexNumber"))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32);

        SubtitleSearchRequest {
            server_id: self.server_id.clone(),
            item_id,
            query: self.query.trim().to_string(),
            language: self.language.clone(),
            provider: self.provider.clone(),
            tmdb_id,
            imdb_id,
            season,
            episode,
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.loading = false;
        self.downloading_key = None;
    }
}

#[derive(Debug, Clone)]
pub enum SubtitleSearchDialogAction {
    None,
    Search(SubtitleSearchRequest),
    DownloadAndMount {
        sub: RemoteSubtitleResult,
        target: SubtitleMountTarget,
    },
    Close,
}

fn lang_options(lang: UiLang) -> [(&'static str, &'static str); 5] {
    [
        (
            "zh,zho,chi,en",
            tr(lang, "中英双语优先 (zh/chi/en)", "Chinese & English"),
        ),
        ("zh,zho,chi", tr(lang, "仅中文 (zh/chi)", "Chinese Only")),
        ("en,eng", tr(lang, "仅英文 (en)", "English Only")),
        ("ja,jpn", tr(lang, "仅日文 (ja)", "Japanese Only")),
        (
            "zh,zho,chi,en,ja,jpn",
            tr(lang, "全部常用语言", "All Common Languages"),
        ),
    ]
}

fn modal_bounds(screen: egui::Rect) -> (f32, f32) {
    let max_avail_w = (screen.width() - 32.0).max(280.0);
    let modal_w = max_avail_w.min(760.0);
    let modal_max_h = (screen.height() - 48.0).max(280.0);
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

fn render_sub_meta_badges(ui: &mut Ui, tokens: &ThemeTokens, sub: &RemoteSubtitleResult) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        if sub.provider == "emby" {
            mono_badge(ui, tokens, "EMBY", tokens.primary, tokens.active_bg);
        } else {
            mono_badge(
                ui,
                tokens,
                "OPENSUB",
                tokens.secondary,
                tokens.secondary.gamma_multiply(0.16),
            );
        }
        if !sub.language.is_empty() {
            mono_badge(
                ui,
                tokens,
                &sub.language.to_ascii_uppercase(),
                tokens.text,
                tokens.surface_highest.gamma_multiply(0.65),
            );
        }
        if !sub.format.is_empty() {
            tech_badge(ui, tokens, &sub.format.to_ascii_uppercase());
        }
        if sub.hearing_impaired == Some(true) {
            mono_badge(
                ui,
                tokens,
                "HI",
                tokens.warn,
                tokens.warn.gamma_multiply(0.16),
            );
        }
        if let Some(dc) = sub.download_count {
            tech_badge(ui, tokens, &format!("{dc}↓"));
        }
        if let Some(r) = sub.rating {
            mono_badge(
                ui,
                tokens,
                &format!("★ {r:.1}"),
                tokens.primary,
                tokens.surface_dim.gamma_multiply(0.85),
            );
        }
    });
}

pub fn render_subtitle_search_dialog(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SubtitleSearchDialogState,
) -> SubtitleSearchDialogAction {
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("sub_search_backdrop_fade"),
        state.open,
        0.15,
    ));
    if !state.open {
        return SubtitleSearchDialogAction::None;
    }

    let mut action = SubtitleSearchDialogAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return SubtitleSearchDialogAction::Close;
    }

    let screen = ctx.content_rect();
    let backdrop_alpha = (165.0 * fade_t).round().clamp(0.0, 255.0) as u8;
    Area::new(Id::unique("sub_search_backdrop"))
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
                action = SubtitleSearchDialogAction::Close;
            }
        });

    let (modal_w, modal_max_h) = modal_bounds(screen);
    let inner_w = (modal_w - 40.0).max(240.0);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    Area::new(Id::unique("sub_search_window"))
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
                                        RichText::new(regular::SUBTITLES)
                                            .size(16.0)
                                            .color(tokens.primary),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.set_max_width((inner_w - 86.0).max(140.0));
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.label(typography::headline_md(
                                    tr(lang, "远程字幕搜索与挂载", "Remote Subtitle Search"),
                                    tokens.text,
                                ));
                                let desc = match state.mode {
                                    SubtitleDialogMode::Detail => tr(
                                        lang,
                                        "搜索 Emby 远程字幕与 OpenSubtitles，下载后自动预选为主字幕或次字幕。",
                                        "Search Emby and OpenSubtitles; downloaded files can be pre-selected as primary or secondary subtitle.",
                                    ),
                                    SubtitleDialogMode::Player => tr(
                                        lang,
                                        "搜索远程字幕并实时下载挂载到当前内置 MPV 播放器。",
                                        "Search and mount remote subtitles directly into the active MPV player.",
                                    ),
                                };
                                ui.label(typography::body_sm(desc, tokens.muted));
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
                                    action = SubtitleSearchDialogAction::Close;
                                }
                            });
                        });

                        // Search Toolbar
                        let mut trigger_search = false;
                        let query_input_id = ui.make_persistent_id("sub_search_query_input");
                        let query_focused = ui.ctx().memory(|m| m.has_focus(query_input_id));
                        let opts = lang_options(lang);
                        let sel_label = opts
                            .iter()
                            .find(|(v, _)| *v == state.language)
                            .map(|(_, l)| *l)
                            .unwrap_or(&state.language)
                            .to_string();
                        let search_lbl = if state.loading {
                            tr(lang, "搜索中…", "Searching…")
                        } else {
                            tr(lang, "搜索字幕", "Search")
                        };

                        let dropdown_w = if inner_w >= 520.0 { 175.0 } else { 148.0 };
                        let search_btn_w = 98.0;
                        let compact_toolbar = inner_w < 500.0;
                        let is_loading = state.loading;

                        let render_query_box =
                            |ui: &mut Ui, box_w: f32, query: &mut String| -> bool {
                                let mut enter_hit = false;
                                ui.allocate_ui(vec2(box_w, 36.0), |ui| {
                                    search_input_frame(tokens, query_focused).show(ui, |ui| {
                                        ui.set_width((box_w - 24.0).max(80.0));
                                        let te_resp = ui.add(
                                            TextEdit::singleline(query)
                                                .id(query_input_id)
                                                .frame(Frame::NONE)
                                                .hint_text(tr(
                                                    lang,
                                                    "输入片名、番剧名或 S01E01…",
                                                    "Enter movie, series title, or S01E01…",
                                                ))
                                                .desired_width(f32::INFINITY),
                                        );
                                        if te_resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter))
                                        {
                                            enter_hit = true;
                                        }
                                    });
                                });
                                enter_hit
                            };

                        let render_lang_and_search =
                            |ui: &mut Ui, dd_w: f32, selected_lang: &mut String| -> bool {
                                let mut clicked = false;
                                frosted_select_dropdown(
                                    ui,
                                    "sub_search_lang",
                                    &sel_label,
                                    dd_w,
                                    34.0,
                                    tokens.mode.is_dark(),
                                    tokens,
                                    |ui| {
                                        for (val, lbl) in opts {
                                            if frosted_dropdown_item(
                                                ui,
                                                selected_lang == val,
                                                lbl,
                                                tokens,
                                            )
                                            .clicked()
                                            {
                                                *selected_lang = val.to_string();
                                            }
                                        }
                                    },
                                );
                                if ui
                                    .add_enabled_ui(!is_loading, |ui| {
                                        primary_cta_button(
                                            ui,
                                            tokens,
                                            Some(regular::MAGNIFYING_GLASS),
                                            search_lbl,
                                        )
                                    })
                                    .inner
                                    .clicked()
                                {
                                    clicked = true;
                                }
                                clicked
                            };

                        if compact_toolbar {
                            if render_query_box(ui, inner_w, &mut state.query) {
                                trigger_search = true;
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let dd_w = (inner_w - search_btn_w - 8.0).max(120.0);
                                if render_lang_and_search(ui, dd_w, &mut state.language) {
                                    trigger_search = true;
                                }
                            });
                        } else {
                            let query_w = (inner_w - dropdown_w - search_btn_w - 16.0).max(140.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if render_query_box(ui, query_w, &mut state.query) {
                                    trigger_search = true;
                                }
                                if render_lang_and_search(ui, dropdown_w, &mut state.language) {
                                    trigger_search = true;
                                }
                            });
                        }

                        // Provider tabs
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            let has_srv = state.server_id.is_some();
                            if ui
                                .add_enabled_ui(has_srv, |ui| {
                                    pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "全部来源", "All Sources"),
                                        state.provider == "all",
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                state.provider = "all".to_string();
                                trigger_search = true;
                            }
                            if ui
                                .add_enabled_ui(has_srv, |ui| {
                                    pill_button(
                                        ui,
                                        tokens,
                                        None,
                                        tr(lang, "Emby 远程字幕", "Emby Remote"),
                                        state.provider == "emby",
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                state.provider = "emby".to_string();
                                trigger_search = true;
                            }
                            if pill_button(
                                ui,
                                tokens,
                                None,
                                "OpenSubtitles",
                                state.provider == "opensubtitles",
                            )
                            .clicked()
                            {
                                state.provider = "opensubtitles".to_string();
                                trigger_search = true;
                            }
                        });

                        if trigger_search {
                            state.loading = true;
                            state.error = None;
                            action = SubtitleSearchDialogAction::Search(state.build_search_request());
                        }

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

                        // Results List
                        let overhead_h = if compact_toolbar { 260.0 } else { 220.0 };
                        let body_max_h = (modal_max_h - overhead_h).max(140.0);
                        ScrollArea::vertical()
                            .id_salt("sub_search_results")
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
                                                "正在搜索远程字幕源…",
                                                "Searching remote subtitle providers…",
                                            )),
                                        );
                                    });
                                    ui.add_space(36.0);
                                    return;
                                }

                                if state.results.is_empty() {
                                    empty_state(
                                        ui,
                                        tokens,
                                        regular::SUBTITLES,
                                        tr(lang, "未搜索到匹配字幕", "No Subtitles Found"),
                                        tr(
                                            lang,
                                            "可修改关键词、语言或切换 OpenSubtitles（需在设置中配置 API Key）",
                                            "Try another query, language, or configure an OpenSubtitles API key in Settings",
                                        ),
                                    );
                                    return;
                                }

                                let busy = state.downloading_key.is_some();
                                let rows = state.results.clone();
                                for sub in &rows {
                                    let key_pri = format!("{}:{}:primary", sub.provider, sub.id);
                                    let key_sec = format!("{}:{}:secondary", sub.provider, sub.id);
                                    let row_active = state.downloading_key.as_deref()
                                        == Some(key_pri.as_str())
                                        || state.downloading_key.as_deref()
                                            == Some(key_sec.as_str());

                                    let bg_idx = ui.painter().add(Shape::Noop);
                                    let row_resp = Frame::new()
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(radii::MD as u8))
                                        .inner_margin(Margin::symmetric(12, 10))
                                        .show(ui, |ui| {
                                            ui.set_width((inner_w - 24.0).max(160.0));
                                            let render_actions =
                                                |ui: &mut Ui,
                                                 state: &mut SubtitleSearchDialogState,
                                                 action: &mut SubtitleSearchDialogAction| {
                                                    let sec_lbl = if state
                                                        .downloading_key
                                                        .as_deref()
                                                        == Some(key_sec.as_str())
                                                    {
                                                        tr(lang, "下载中…", "Loading…")
                                                    } else {
                                                        tr(lang, "挂载为次字幕", "Set Secondary")
                                                    };
                                                    let sec_clicked = ui
                                                        .scope(|ui| {
                                                            let v = ui.visuals_mut();
                                                            v.widgets.hovered.weak_bg_fill =
                                                                tokens.surface_high;
                                                            v.widgets.hovered.bg_fill =
                                                                tokens.surface_high;
                                                            v.widgets.hovered.bg_stroke =
                                                                Stroke::new(1.5, tokens.primary);
                                                            ui.add_enabled(
                                                                !busy,
                                                                egui::Button::new(
                                                                    RichText::new(format!(
                                                                        "{}  {sec_lbl}",
                                                                        regular::DOWNLOAD_SIMPLE
                                                                    ))
                                                                    .size(11.5)
                                                                    .color(tokens.text),
                                                                )
                                                                .fill(tokens.surface_dim)
                                                                .stroke(Stroke::new(
                                                                    1.0,
                                                                    tokens.border,
                                                                ))
                                                                .corner_radius(CornerRadius::same(
                                                                    radii::DEFAULT as u8,
                                                                ))
                                                                .min_size(vec2(0.0, 30.0)),
                                                            )
                                                            .on_hover_cursor(
                                                                CursorIcon::PointingHand,
                                                            )
                                                            .clicked()
                                                        })
                                                        .inner;
                                                    if sec_clicked {
                                                        state.downloading_key =
                                                            Some(key_sec.clone());
                                                        state.error = None;
                                                        *action = SubtitleSearchDialogAction::DownloadAndMount {
                                                            sub: sub.clone(),
                                                            target: SubtitleMountTarget::Secondary,
                                                        };
                                                    }

                                                    let pri_lbl = if state
                                                        .downloading_key
                                                        .as_deref()
                                                        == Some(key_pri.as_str())
                                                    {
                                                        tr(lang, "下载中…", "Loading…")
                                                    } else {
                                                        tr(lang, "挂载为主字幕", "Set Primary")
                                                    };
                                                    let pri_clicked = ui
                                                        .scope(|ui| {
                                                            let v = ui.visuals_mut();
                                                            v.widgets.hovered.weak_bg_fill =
                                                                tokens.primary_hover;
                                                            v.widgets.hovered.bg_fill =
                                                                tokens.primary_hover;
                                                            v.widgets.hovered.bg_stroke =
                                                                Stroke::NONE;
                                                            ui.add_enabled(
                                                                !busy,
                                                                egui::Button::new(
                                                                    RichText::new(format!(
                                                                        "{}  {pri_lbl}",
                                                                        regular::DOWNLOAD_SIMPLE
                                                                    ))
                                                                    .size(11.5)
                                                                    .strong()
                                                                    .color(tokens.on_primary),
                                                                )
                                                                .fill(tokens.primary)
                                                                .stroke(Stroke::NONE)
                                                                .corner_radius(CornerRadius::same(
                                                                    radii::DEFAULT as u8,
                                                                ))
                                                                .min_size(vec2(0.0, 30.0)),
                                                            )
                                                            .on_hover_cursor(
                                                                CursorIcon::PointingHand,
                                                            )
                                                            .clicked()
                                                        })
                                                        .inner;
                                                    if pri_clicked {
                                                        state.downloading_key =
                                                            Some(key_pri.clone());
                                                        state.error = None;
                                                        *action = SubtitleSearchDialogAction::DownloadAndMount {
                                                            sub: sub.clone(),
                                                            target: SubtitleMountTarget::Primary,
                                                        };
                                                    }
                                                };

                                            if inner_w >= 540.0 {
                                                ui.horizontal(|ui| {
                                                    ui.vertical(|ui| {
                                                        ui.set_max_width(
                                                            (inner_w - 270.0).max(160.0),
                                                        );
                                                        ui.spacing_mut().item_spacing.y = 6.0;
                                                        render_sub_meta_badges(ui, tokens, sub);
                                                        ui.add(
                                                            egui::Label::new(
                                                                RichText::new(&sub.name)
                                                                    .size(13.0)
                                                                    .strong()
                                                                    .color(tokens.text),
                                                            )
                                                            .truncate(),
                                                        );
                                                    });

                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.spacing_mut().item_spacing.x = 6.0;
                                                            render_actions(ui, state, &mut action);
                                                        },
                                                    );
                                                });
                                            } else {
                                                ui.spacing_mut().item_spacing.y = 6.0;
                                                render_sub_meta_badges(ui, tokens, sub);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&sub.name)
                                                            .size(13.0)
                                                            .strong()
                                                            .color(tokens.text),
                                                    )
                                                    .truncate(),
                                                );
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                                    render_actions(ui, state, &mut action);
                                                });
                                            }
                                        });

                                    let row_rect = row_resp.response.rect;
                                    if row_rect.is_positive() && ui.is_rect_visible(row_rect) {
                                        let hovered =
                                            row_active || ui.rect_contains_pointer(row_rect);
                                        let hover_t = ease_out_cubic(
                                            ui.ctx().animate_bool_with_time(
                                                Id::unique((
                                                    "sub_row_hover",
                                                    &sub.provider,
                                                    &sub.id,
                                                )),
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

    fn sample_subtitles() -> Vec<RemoteSubtitleResult> {
        vec![
            RemoteSubtitleResult {
                id: "emby-sub-1".into(),
                provider: "emby".into(),
                name: "Arcane.S02E05.2160p.WEB-DL.zh-Hans.ass".into(),
                language: "zh".into(),
                format: "ass".into(),
                download_count: Some(1284),
                rating: Some(9.4),
                hearing_impaired: Some(false),
                file_id: None,
                download_url: None,
            },
            RemoteSubtitleResult {
                id: "os-sub-2".into(),
                provider: "opensubtitles".into(),
                name: "Arcane.S02E05.EN.HI.srt".into(),
                language: "en".into(),
                format: "srt".into(),
                download_count: Some(430),
                rating: Some(8.7),
                hearing_impaired: Some(true),
                file_id: Some(98765),
                download_url: None,
            },
        ]
    }

    #[test]
    fn subtitle_search_state_extracts_episode_and_provider_ids() {
        let mut state = SubtitleSearchDialogState::default();
        let item = json!({
            "Id": "ep-205",
            "Name": "The Blisters and the Bedrock",
            "Type": "Episode",
            "SeriesName": "Arcane",
            "ParentIndexNumber": 2,
            "IndexNumber": 5,
            "ProviderIds": {
                "Tmdb": "12345",
                "Imdb": "tt11126994"
            }
        });
        state.open_for_item(
            Some("srv-1".into()),
            item,
            SubtitleDialogMode::Player,
            "",
        );
        assert!(state.open);
        assert_eq!(state.query, "Arcane S02E05");
        assert_eq!(state.provider, "all");
        assert_eq!(state.language, "zh,zho,chi,en");

        let req = state.build_search_request();
        assert_eq!(req.server_id.as_deref(), Some("srv-1"));
        assert_eq!(req.item_id.as_deref(), Some("ep-205"));
        assert_eq!(req.tmdb_id.as_deref(), Some("12345"));
        assert_eq!(req.imdb_id.as_deref(), Some("tt11126994"));
        assert_eq!(req.season, Some(2));
        assert_eq!(req.episode, Some(5));
    }

    #[test]
    fn subtitle_search_dialog_renders_and_clamps_on_desktop_and_narrow_windows() {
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

            let mut state = SubtitleSearchDialogState {
                open: true,
                server_id: Some("srv-1".into()),
                item: None,
                mode: SubtitleDialogMode::Detail,
                query: "Arcane S02E05".into(),
                language: "zh,zho,chi,en".into(),
                provider: "all".into(),
                loading: false,
                results: sample_subtitles(),
                error: None,
                downloading_key: Some("emby:emby-sub-1:primary".into()),
            };

            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut act = SubtitleSearchDialogAction::None;
            let mut out = ctx.run_ui(raw, |ui| {
                act = render_subtitle_search_dialog(ui.ctx(), tokens, UiLang::Zh, &mut state);
            });
            out.textures_delta.clear();
            assert!(matches!(act, SubtitleSearchDialogAction::None));
            assert!(state.open);
        }
    }

    #[test]
    fn subtitle_search_dialog_escape_closes_and_clears_downloading() {
        let ctx = Context::default();
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = SubtitleSearchDialogState {
            open: true,
            loading: true,
            downloading_key: Some("emby:1:primary".into()),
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
        let mut act = SubtitleSearchDialogAction::None;
        let mut out = ctx.run_ui(raw, |ui| {
            act = render_subtitle_search_dialog(ui.ctx(), &dark, UiLang::En, &mut state);
        });
        out.textures_delta.clear();
        assert!(matches!(act, SubtitleSearchDialogAction::Close));
        assert!(!state.open);
        assert!(!state.loading);
        assert!(state.downloading_key.is_none());
    }
}
