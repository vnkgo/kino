use crate::core::db::{CatalogDb, CatalogSyncStatus};
use crate::core::emby::SharedImageCache;
use crate::core::event_bus::CoreEventBus;
use crate::core::store::ConfigStore;
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::poster_card::{
    card_height_for, render_poster_card, PosterAspect, PosterCardAction, PosterCardConfig,
};
use crate::ui::texture_cache::{TextureCache, TexturePriority};
use crate::ui::theme::{radii, spacing, typography, ThemeTokens};
use crate::ui::widgets::{
    empty_state, frosted_dropdown_item, frosted_select_dropdown, glass_card_frame, loading_spinner,
    pill_button, search_input_frame, toast_banner,
};
use chrono::Datelike;
use egui::epaint::{CornerRadius, Stroke};
use egui::{
    Align, Color32, CursorIcon, FontFamily, FontId, Frame, IdSalt, Key, Layout, Margin, Rect,
    RichText, ScrollArea, Sense, TextEdit, Ui, UiBuilder, pos2, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LibraryFilterMode {
    #[default]
    All,
    Unplayed,
    Favorites,
    BoxSets,
}

impl LibraryFilterMode {
    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::All => common::all(lang),
            Self::Unplayed => common::unplayed(lang),
            Self::Favorites => tr(lang, "收藏", "Favorites"),
            Self::BoxSets => common::collections(lang),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LibraryServerScope {
    #[default]
    Single,
    AllServers,
}

impl LibraryServerScope {
    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::Single => tr(lang, "当前服务器", "Current Server"),
            Self::AllServers => tr(lang, "全部 Emby 服务器", "All Emby Servers"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LibraryTypeFilter {
    #[default]
    All,
    Movie,
    Series,
    Anime,
    BoxSets,
}

impl LibraryTypeFilter {
    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::All => common::all(lang),
            Self::Movie => tr(lang, "电影", "Movies"),
            Self::Series => tr(lang, "剧集", "Series"),
            Self::Anime => tr(lang, "动画", "Anime"),
            Self::BoxSets => common::collections(lang),
        }
    }

    pub fn as_emby_include_types(self) -> Option<&'static str> {
        match self {
            Self::All => None,
            Self::Movie => Some("Movie"),
            Self::Series => Some("Series"),
            Self::Anime => Some("Series,Movie"),
            Self::BoxSets => Some("BoxSet"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LibraryQualityFilter {
    #[default]
    All,
    Uhd4kDv,
    Uhd4kHdr,
    Fhd1080p,
}

impl LibraryQualityFilter {
    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::All => tr(lang, "全部画质", "All Quality"),
            Self::Uhd4kDv => "4K DV",
            Self::Uhd4kHdr => "4K HDR",
            Self::Fhd1080p => "1080P",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LibrarySortBy {
    BestMatch,
    #[default]
    DateCreated,
    CommunityRating,
    PremiereDate,
    SortName,
}

impl LibrarySortBy {
    pub fn as_emby_sort_by(self) -> &'static str {
        match self {
            Self::BestMatch => "",
            Self::DateCreated => "DateCreated,SortName",
            Self::CommunityRating => "CommunityRating,SortName",
            Self::PremiereDate => "PremiereDate,SortName",
            Self::SortName => "SortName",
        }
    }

    pub fn sort_order(self) -> &'static str {
        match self {
            Self::SortName => "Ascending",
            _ => "Descending",
        }
    }

    pub fn label(self, lang: UiLang) -> &'static str {
        match self {
            Self::BestMatch => tr(lang, "综合匹配", "Best Match"),
            Self::DateCreated => tr(lang, "最新入库", "Date Added"),
            Self::CommunityRating => tr(lang, "评分最高", "Top Rated"),
            Self::PremiereDate => tr(lang, "上映时间", "Release Date"),
            Self::SortName => tr(lang, "名称 A → Z", "Name A → Z"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LibraryViewState {
    pub server_id: String,
    pub server_scope: LibraryServerScope,
    pub available_servers: Vec<(String, String)>,
    pub library_id: Option<String>,
    pub library_name: String,
    pub filter_mode: LibraryFilterMode,
    pub media_type_filter: LibraryTypeFilter,
    pub quality_filter: LibraryQualityFilter,
    pub search_matrix_mode: bool,
    pub genre: Option<String>,
    pub year: Option<String>,
    pub sort_by: LibrarySortBy,
    pub genres: Vec<String>,
    pub items: Vec<Value>,
    pub total_count: usize,
    pub loading: bool,
    pub loading_more: bool,
    pub offline: bool,
    pub cache_exhausted: bool,
    pub search_term: Option<String>,
    pub favorites_only: bool,
    pub error: Option<String>,
    pub scrolled: bool,
    pub pending_scroll_y: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LibraryAction {
    None,
    OpenDetail {
        server_id: String,
        item_id: String,
        item: Option<Value>,
    },
    PlayItem {
        server_id: String,
        item_id: String,
    },
    QueryChanged,
    LoadMore {
        offset: usize,
    },
    IncrementalSync,
}

#[inline]
pub fn responsive_columns_for_width(avail_w: f32) -> usize {
    if avail_w < 560.0 {
        2
    } else if avail_w < 760.0 {
        3
    } else if avail_w < 1000.0 {
        4
    } else if avail_w < 1240.0 {
        5
    } else {
        6
    }
}

fn item_str<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn contains_anime_marker(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("anime")
        || lower.contains("animation")
        || raw.contains("动画")
        || raw.contains("动漫")
        || raw.contains("番剧")
}

fn item_is_anime(item: &Value) -> bool {
    if let Some(genres) = item.get("Genres").and_then(|v| v.as_array()) {
        if genres
            .iter()
            .filter_map(|v| v.as_str())
            .any(contains_anime_marker)
        {
            return true;
        }
    }
    if let Some(genre_items) = item.get("GenreItems").and_then(|v| v.as_array()) {
        if genre_items
            .iter()
            .filter_map(|g| g.get("Name").and_then(|v| v.as_str()))
            .any(contains_anime_marker)
        {
            return true;
        }
    }
    if let Some(tags) = item.get("Tags").and_then(|v| v.as_array()) {
        if tags
            .iter()
            .filter_map(|v| v.as_str())
            .any(contains_anime_marker)
        {
            return true;
        }
    }
    if contains_anime_marker(item_str(item, "_libraryName"))
        || contains_anime_marker(item_str(item, "Path"))
    {
        return true;
    }
    false
}

#[derive(Debug, Default)]
struct ItemQualityFlags {
    has_4k: bool,
    has_1080p: bool,
    has_dv: bool,
    has_hdr: bool,
}

fn inspect_stream_quality(st: &Value, flags: &mut ItemQualityFlags, saw_video_dims: &mut bool) {
    let st_type = st.get("Type").and_then(|v| v.as_str()).unwrap_or("");
    if !st_type.eq_ignore_ascii_case("Video") {
        return;
    }
    let width = st.get("Width").and_then(|v| v.as_u64()).unwrap_or(0);
    let height = st.get("Height").and_then(|v| v.as_u64()).unwrap_or(0);
    if width > 0 || height > 0 {
        *saw_video_dims = true;
    }
    if width >= 3500 || height >= 2000 {
        flags.has_4k = true;
    } else if (1800..3500).contains(&width) || (width == 0 && (1000..2000).contains(&height)) {
        flags.has_1080p = true;
    }

    let range = st
        .get("VideoRange")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let range_type = st
        .get("VideoRangeType")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let display = st
        .get("DisplayTitle")
        .or_else(|| st.get("Title"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if range_type.contains("dovi")
        || range_type.contains("dolby")
        || range.contains("dolby")
        || range.contains("dovi")
        || display.contains("dolby vision")
        || display.contains("dovi")
    {
        flags.has_dv = true;
    } else if range_type.contains("hdr")
        || range.contains("hdr")
        || range_type.contains("hlg")
        || range_type.contains("pq")
        || display.contains("hdr")
    {
        flags.has_hdr = true;
    }
}

fn inspect_item_quality(item: &Value) -> ItemQualityFlags {
    let mut flags = ItemQualityFlags::default();
    let mut saw_video_dims = false;

    if let Some(streams) = item.get("MediaStreams").and_then(|v| v.as_array()) {
        for st in streams {
            inspect_stream_quality(st, &mut flags, &mut saw_video_dims);
        }
    }

    if let Some(sources) = item.get("MediaSources").and_then(|v| v.as_array()) {
        for src in sources {
            if let Some(streams) = src.get("MediaStreams").and_then(|v| v.as_array()) {
                for st in streams {
                    inspect_stream_quality(st, &mut flags, &mut saw_video_dims);
                }
            }
        }
        if !saw_video_dims {
            for src in sources {
                let text = format!(
                    "{} {}",
                    src.get("Name").and_then(|v| v.as_str()).unwrap_or(""),
                    src.get("Path").and_then(|v| v.as_str()).unwrap_or("")
                )
                .to_ascii_lowercase();
                if text.contains("2160p") || text.contains("4k") || text.contains("uhd") {
                    flags.has_4k = true;
                } else if text.contains("1080p") || text.contains("fhd") {
                    flags.has_1080p = true;
                }
                if text.contains("dovi") || text.contains("dolby vision") || text.contains("dv.") {
                    flags.has_dv = true;
                } else if text.contains("hdr10") || text.contains("hdr") {
                    flags.has_hdr = true;
                }
            }
        }
    }

    flags
}

/// Client-side metadata filter matching `LibraryTypeFilter` (`Movie`, `Series`, `Anime`, `BoxSets`)
/// and `LibraryQualityFilter` (`4K DV`, `4K HDR`, `1080P`) over Emby item DTOs.
pub fn matches_quality_and_type(
    item: &Value,
    type_filter: LibraryTypeFilter,
    quality_filter: LibraryQualityFilter,
) -> bool {
    let itype = item_str(item, "Type");
    let type_ok = match type_filter {
        LibraryTypeFilter::All => true,
        LibraryTypeFilter::Movie => itype.eq_ignore_ascii_case("Movie"),
        LibraryTypeFilter::Series => itype.eq_ignore_ascii_case("Series"),
        LibraryTypeFilter::BoxSets => itype.eq_ignore_ascii_case("BoxSet"),
        LibraryTypeFilter::Anime => !itype.eq_ignore_ascii_case("BoxSet") && item_is_anime(item),
    };
    if !type_ok {
        return false;
    }

    match quality_filter {
        LibraryQualityFilter::All => true,
        LibraryQualityFilter::Uhd4kDv => {
            let q = inspect_item_quality(item);
            q.has_dv && (q.has_4k || !q.has_1080p)
        }
        LibraryQualityFilter::Uhd4kHdr => {
            let q = inspect_item_quality(item);
            q.has_hdr && !q.has_dv && (q.has_4k || !q.has_1080p)
        }
        LibraryQualityFilter::Fhd1080p => {
            let q = inspect_item_quality(item);
            q.has_1080p && !q.has_4k && !q.has_dv && !q.has_hdr
        }
    }
}

fn has_active_filters(state: &LibraryViewState) -> bool {
    state
        .search_term
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false)
        || state.media_type_filter != LibraryTypeFilter::All
        || state.quality_filter != LibraryQualityFilter::All
        || (!state.favorites_only && state.filter_mode != LibraryFilterMode::All)
        || state.genre.is_some()
        || state.year.is_some()
}

pub fn render_library_view(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut LibraryViewState,
    sync_progress: Option<&CatalogSyncStatus>,
    topbar_collapsed: bool,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    store: &Arc<ConfigStore>,
    image_cache: &SharedImageCache,
    db: Option<&Arc<CatalogDb>>,
) -> LibraryAction {
    let mut action = LibraryAction::None;

    let mut scroll_area = ScrollArea::vertical()
        .id_salt((
            "library_virtual_grid",
            &state.server_id,
            state.library_id.as_deref().unwrap_or("all"),
        ))
        .auto_shrink([false, false]);
    if let Some(y) = state.pending_scroll_y.take() {
        scroll_area = scroll_area.vertical_scroll_offset(y);
    }

    let scroll_out = scroll_area.show_viewport(ui, |ui, viewport| {
        let content_origin_y = ui.min_rect().min.y;
        let mut rendered_range = 0usize..0usize;
        let mut trigger_row_count = 0usize;

        Frame::new()
            .inner_margin(Margin {
                left: spacing::PAGE_MARGIN as i8,
                right: spacing::PAGE_MARGIN as i8,
                top: if topbar_collapsed { 22 } else { 62 },
                bottom: spacing::PAGE_MARGIN as i8,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;
                let narrow = ui.available_width() < 900.0;

                // 1. Header (`搜索与筛选` or Library Title `36px` bold + right-aligned `server_scope` dropdown)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, spacing::GUTTER_SM);

                    let has_search = state
                        .search_term
                        .as_deref()
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false);
                    let heading = if state.search_matrix_mode
                        || (state.library_id.is_none()
                            && state.library_name.is_empty()
                            && !state.favorites_only)
                        || has_search
                    {
                        tr(lang, "搜索与筛选", "Search & Filter").to_string()
                    } else if state.filter_mode == LibraryFilterMode::BoxSets
                        && !state.library_name.is_empty()
                    {
                        format!("{} · {}", state.library_name, common::collections(lang))
                    } else if !state.library_name.is_empty() {
                        state.library_name.clone()
                    } else if state.favorites_only {
                        tr(lang, "我的收藏", "Favorites").to_string()
                    } else if state.filter_mode == LibraryFilterMode::Unplayed {
                        tr(lang, "未观看", "Unplayed").to_string()
                    } else {
                        tr(lang, "搜索与筛选", "Search & Filter").to_string()
                    };

                    ui.label(typography::display_lg(heading, narrow, tokens.text));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let scope_label = match state.server_scope {
                            LibraryServerScope::AllServers => {
                                LibraryServerScope::AllServers.label(lang).to_string()
                            }
                            LibraryServerScope::Single => state
                                .available_servers
                                .iter()
                                .find(|(id, _)| id == &state.server_id)
                                .map(|(_, name)| name.clone())
                                .filter(|n| !n.is_empty())
                                .unwrap_or_else(|| {
                                    LibraryServerScope::Single.label(lang).to_string()
                                }),
                        };

                        frosted_select_dropdown(
                            ui,
                            "lib_server_scope",
                            &scope_label,
                            if narrow { 176.0 } else { 212.0 },
                            34.0,
                            false,
                            tokens,
                            |ui| {
                                let all_selected =
                                    state.server_scope == LibraryServerScope::AllServers;
                                if frosted_dropdown_item(
                                    ui,
                                    all_selected,
                                    LibraryServerScope::AllServers.label(lang),
                                    tokens,
                                )
                                .clicked()
                                    && !all_selected
                                {
                                    state.server_scope = LibraryServerScope::AllServers;
                                    state.library_id = None;
                                    action = LibraryAction::QueryChanged;
                                }

                                if state.available_servers.is_empty() {
                                    let single_selected =
                                        state.server_scope == LibraryServerScope::Single;
                                    if frosted_dropdown_item(
                                        ui,
                                        single_selected,
                                        LibraryServerScope::Single.label(lang),
                                        tokens,
                                    )
                                    .clicked()
                                        && !single_selected
                                    {
                                        state.server_scope = LibraryServerScope::Single;
                                        action = LibraryAction::QueryChanged;
                                    }
                                } else {
                                    for (srv_id, srv_name) in state.available_servers.clone() {
                                        let selected = state.server_scope
                                            == LibraryServerScope::Single
                                            && state.server_id == srv_id;
                                        if frosted_dropdown_item(ui, selected, &srv_name, tokens)
                                            .clicked()
                                            && !selected
                                        {
                                            let server_changed = state.server_id != srv_id;
                                            state.server_scope = LibraryServerScope::Single;
                                            state.server_id = srv_id;
                                            if server_changed {
                                                state.library_id = None;
                                            }
                                            action = LibraryAction::QueryChanged;
                                        }
                                    }
                                }
                            },
                        );
                    });
                });

                // 2. Full-Width Search Input (`#20222B`, `8px` radius, `#FF6B1A` focus border) + Hot Search Chips
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = spacing::GUTTER_SM;

                    let search_base_id = ui.make_persistent_id((
                        "library_matrix_search",
                        &state.server_id,
                        state.library_id.as_deref().unwrap_or("all"),
                    ));
                    let input_id = search_base_id.with("input");
                    let debounce_id = search_base_id.with("debounce_ts");
                    let focused = ui.ctx().memory(|m| m.has_focus(input_id));
                    let mut query_buf = state.search_term.clone().unwrap_or_default();

                    search_input_frame(tokens, focused).show(ui, |ui| {
                        ui.set_width(ui.available_width().max(200.0));
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = spacing::GUTTER_SM;
                            ui.label(RichText::new(regular::MAGNIFYING_GLASS).size(16.0).color(
                                if focused {
                                    tokens.primary
                                } else {
                                    tokens.muted
                                },
                            ));

                            let clear_reserve = if query_buf.is_empty() { 4.0 } else { 28.0 };
                            let edit_w = (ui.available_width() - clear_reserve).max(120.0);
                            let edit_resp = ui.add_sized(
                                vec2(edit_w, 22.0),
                                TextEdit::singleline(&mut query_buf)
                                    .id(input_id)
                                    .frame(Frame::NONE)
                                    .font(FontId::proportional(14.0))
                                    .text_color(tokens.text)
                                    .hint_text(
                                        RichText::new(tr(
                                            lang,
                                            "搜索电影、剧集、导演、演员或格式（如：科幻、4K、诺兰）…",
                                            "Search movies, series, cast, or format (e.g. Sci-Fi, 4K)…",
                                        ))
                                        .size(14.0)
                                        .color(tokens.muted),
                                    ),
                            );

                            let now = ui.input(|i| i.time);
                            if edit_resp.changed() {
                                state.search_term = if query_buf.is_empty() {
                                    None
                                } else {
                                    Some(query_buf.clone())
                                };
                                ui.ctx().data_mut(|d| d.insert_temp(debounce_id, now));
                            }

                            let enter_pressed = (edit_resp.lost_focus() || edit_resp.has_focus())
                                && ui.input(|i| i.key_pressed(Key::Enter));
                            if enter_pressed {
                                ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                                action = LibraryAction::QueryChanged;
                            } else if let Some(last_edit) =
                                ui.ctx().data_mut(|d| d.get_temp::<f64>(debounce_id))
                            {
                                if now - last_edit >= 0.35 {
                                    ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                                    action = LibraryAction::QueryChanged;
                                } else {
                                    ui.ctx().request_repaint_after(Duration::from_millis(120));
                                }
                            }

                            if !query_buf.is_empty() {
                                let clear_btn = ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(regular::X)
                                                .size(13.0)
                                                .color(tokens.muted),
                                        )
                                        .fill(Color32::TRANSPARENT)
                                        .stroke(Stroke::NONE)
                                        .min_size(vec2(22.0, 22.0)),
                                    )
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(tr(lang, "清空搜索", "Clear search"));
                                if clear_btn.clicked() {
                                    state.search_term = None;
                                    ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                                    action = LibraryAction::QueryChanged;
                                }
                            }
                        });
                    });

                    // Hot Search Quick Chips
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, 6.0);
                        ui.label(typography::label_sm(
                            tr(lang, "热门搜索：", "Hot:"),
                            tokens.muted,
                        ));

                        let sci_fi = tr(lang, "科幻", "Sci-Fi");
                        let sci_fi_active = state
                            .search_term
                            .as_deref()
                            .map(|s| s.trim().eq_ignore_ascii_case(sci_fi))
                            .unwrap_or(false);
                        if pill_button(ui, tokens, None, sci_fi, sci_fi_active).clicked() {
                            state.search_term = if sci_fi_active {
                                None
                            } else {
                                Some(sci_fi.to_string())
                            };
                            ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                            action = LibraryAction::QueryChanged;
                        }

                        let dv_active = state.quality_filter == LibraryQualityFilter::Uhd4kDv;
                        if pill_button(ui, tokens, None, "Dolby Vision", dv_active).clicked() {
                            state.quality_filter = if dv_active {
                                LibraryQualityFilter::All
                            } else {
                                LibraryQualityFilter::Uhd4kDv
                            };
                        }

                        let anime_label = tr(lang, "动画", "Anime");
                        let anime_active = state.media_type_filter == LibraryTypeFilter::Anime;
                        if pill_button(ui, tokens, None, anime_label, anime_active).clicked() {
                            let prev_type = state.media_type_filter;
                            let prev_mode = state.filter_mode;
                            state.media_type_filter = if anime_active {
                                LibraryTypeFilter::All
                            } else {
                                LibraryTypeFilter::Anime
                            };
                            if prev_mode == LibraryFilterMode::BoxSets {
                                state.filter_mode = LibraryFilterMode::All;
                            }
                            if matches!(
                                prev_type,
                                LibraryTypeFilter::Movie
                                    | LibraryTypeFilter::Series
                                    | LibraryTypeFilter::BoxSets
                            ) || prev_mode == LibraryFilterMode::BoxSets
                            {
                                action = LibraryAction::QueryChanged;
                            }
                        }

                        let four_k_active = state
                            .search_term
                            .as_deref()
                            .map(|s| s.trim().eq_ignore_ascii_case("4K"))
                            .unwrap_or(false);
                        if pill_button(ui, tokens, None, "4K", four_k_active).clicked() {
                            state.search_term = if four_k_active {
                                None
                            } else {
                                Some("4K".to_string())
                            };
                            ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                            action = LibraryAction::QueryChanged;
                        }

                        let nolan = tr(lang, "诺兰", "Nolan");
                        let nolan_active = state
                            .search_term
                            .as_deref()
                            .map(|s| s.trim().eq_ignore_ascii_case(nolan))
                            .unwrap_or(false);
                        if pill_button(ui, tokens, None, nolan, nolan_active).clicked() {
                            state.search_term = if nolan_active {
                                None
                            } else {
                                Some(nolan.to_string())
                            };
                            ui.ctx().data_mut(|d| d.remove::<f64>(debounce_id));
                            action = LibraryAction::QueryChanged;
                        }
                    });
                });

                // 3. Multi-Dimensional Filter Matrix Card (`#181920`, `16px` radius, `1px` `#2E303C` border)
                glass_card_frame(tokens, radii::LG)
                    .inner_margin(Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().max(240.0));
                        ui.spacing_mut().item_spacing.y = 12.0;

                        // Row 1: 类型 (`全部`, `电影`, `剧集`, `动画`, `合集`, `未观看`, `收藏`)
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, 6.0);
                            ui.add_sized(
                                vec2(44.0, 28.0),
                                egui::Label::new(typography::label_sm(
                                    tr(lang, "类型", "Type"),
                                    tokens.muted,
                                )),
                            );

                            let all_type_active = state.media_type_filter == LibraryTypeFilter::All
                                && (state.favorites_only
                                    || state.filter_mode == LibraryFilterMode::All);
                            if pill_button(ui, tokens, None, common::all(lang), all_type_active)
                                .clicked()
                                && !all_type_active
                            {
                                let had_boxset = state.filter_mode == LibraryFilterMode::BoxSets;
                                let need_fetch = state.media_type_filter
                                    != LibraryTypeFilter::All
                                    || (!state.favorites_only
                                        && state.filter_mode != LibraryFilterMode::All);
                                state.media_type_filter = LibraryTypeFilter::All;
                                if !state.favorites_only {
                                    state.filter_mode = LibraryFilterMode::All;
                                }
                                if need_fetch && (had_boxset || state.media_type_filter == LibraryTypeFilter::All) {
                                    action = LibraryAction::QueryChanged;
                                }
                            }

                            for tf in [
                                LibraryTypeFilter::Movie,
                                LibraryTypeFilter::Series,
                                LibraryTypeFilter::Anime,
                                LibraryTypeFilter::BoxSets,
                            ] {
                                let icon = if tf == LibraryTypeFilter::BoxSets {
                                    Some(regular::FOLDER)
                                } else {
                                    None
                                };
                                let active = state.media_type_filter == tf
                                    || (tf == LibraryTypeFilter::BoxSets
                                        && state.filter_mode == LibraryFilterMode::BoxSets);
                                if pill_button(ui, tokens, icon, tf.label(lang), active).clicked()
                                    && !active
                                {
                                    let prev_type = state.media_type_filter;
                                    let prev_mode = state.filter_mode;
                                    state.media_type_filter = tf;
                                    if tf == LibraryTypeFilter::BoxSets {
                                        state.filter_mode = LibraryFilterMode::BoxSets;
                                        action = LibraryAction::QueryChanged;
                                    } else {
                                        if state.filter_mode == LibraryFilterMode::BoxSets {
                                            state.filter_mode = LibraryFilterMode::All;
                                        }
                                        if tf == LibraryTypeFilter::Anime {
                                            if matches!(
                                                prev_type,
                                                LibraryTypeFilter::Movie
                                                    | LibraryTypeFilter::Series
                                                    | LibraryTypeFilter::BoxSets
                                            ) || prev_mode == LibraryFilterMode::BoxSets
                                            {
                                                action = LibraryAction::QueryChanged;
                                            }
                                        } else {
                                            action = LibraryAction::QueryChanged;
                                        }
                                    }
                                }
                            }

                            let unplayed_active =
                                state.filter_mode == LibraryFilterMode::Unplayed;
                            if pill_button(
                                ui,
                                tokens,
                                None,
                                LibraryFilterMode::Unplayed.label(lang),
                                unplayed_active,
                            )
                            .clicked()
                            {
                                if state.media_type_filter == LibraryTypeFilter::BoxSets {
                                    state.media_type_filter = LibraryTypeFilter::All;
                                }
                                state.filter_mode = if unplayed_active {
                                    LibraryFilterMode::All
                                } else {
                                    LibraryFilterMode::Unplayed
                                };
                                action = LibraryAction::QueryChanged;
                            }

                            if !state.favorites_only {
                                let fav_active =
                                    state.filter_mode == LibraryFilterMode::Favorites;
                                if pill_button(
                                    ui,
                                    tokens,
                                    None,
                                    LibraryFilterMode::Favorites.label(lang),
                                    fav_active,
                                )
                                .clicked()
                                {
                                    if state.media_type_filter == LibraryTypeFilter::BoxSets {
                                        state.media_type_filter = LibraryTypeFilter::All;
                                    }
                                    state.filter_mode = if fav_active {
                                        LibraryFilterMode::All
                                    } else {
                                        LibraryFilterMode::Favorites
                                    };
                                    action = LibraryAction::QueryChanged;
                                }
                            } else {
                                let _ = pill_button(
                                    ui,
                                    tokens,
                                    Some(regular::HEART),
                                    LibraryFilterMode::Favorites.label(lang),
                                    true,
                                );
                            }
                        });

                        // Row 2: 画质 (`全部画质`, `4K DV`, `4K HDR`, `1080P` — immediate client-side filter)
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, 6.0);
                            ui.add_sized(
                                vec2(44.0, 28.0),
                                egui::Label::new(typography::label_sm(
                                    tr(lang, "画质", "Quality"),
                                    tokens.muted,
                                )),
                            );

                            for qf in [
                                LibraryQualityFilter::All,
                                LibraryQualityFilter::Uhd4kDv,
                                LibraryQualityFilter::Uhd4kHdr,
                                LibraryQualityFilter::Fhd1080p,
                            ] {
                                let active = state.quality_filter == qf;
                                if pill_button(ui, tokens, None, qf.label(lang), active).clicked()
                                    && !active
                                {
                                    state.quality_filter = qf;
                                }
                            }
                        });

                        // Row 3: 流派 + Year & Sort + Incremental Sync
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, 6.0);
                            ui.add_sized(
                                vec2(44.0, 28.0),
                                egui::Label::new(typography::label_sm(
                                    tr(lang, "流派", "Genre"),
                                    tokens.muted,
                                )),
                            );

                            let all_genre_active = state.genre.is_none();
                            if pill_button(
                                ui,
                                tokens,
                                None,
                                tr(lang, "全部流派", "All Genres"),
                                all_genre_active,
                            )
                            .clicked()
                                && !all_genre_active
                            {
                                state.genre = None;
                                action = LibraryAction::QueryChanged;
                            }

                            let quick_genres: Vec<String> =
                                state.genres.iter().take(6).cloned().collect();
                            for g in &quick_genres {
                                let selected = state.genre.as_deref() == Some(g.as_str());
                                if pill_button(ui, tokens, None, g, selected).clicked() {
                                    state.genre = if selected { None } else { Some(g.clone()) };
                                    action = LibraryAction::QueryChanged;
                                }
                            }

                            if let Some(ref active_g) = state.genre {
                                if !quick_genres.iter().any(|g| g == active_g) {
                                    if pill_button(ui, tokens, None, active_g, true).clicked() {
                                        state.genre = None;
                                        action = LibraryAction::QueryChanged;
                                    }
                                }
                            }

                            if state.genres.len() > 6 {
                                let more_label = format!(
                                    "{}  {}",
                                    regular::FUNNEL,
                                    state
                                        .genre
                                        .as_deref()
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| tr(lang, "更多流派", "More Genres"))
                                );
                                frosted_select_dropdown(
                                    ui,
                                    ("lib_genre", &state.server_id, state.library_id.as_deref()),
                                    &more_label,
                                    132.0,
                                    30.0,
                                    false,
                                    tokens,
                                    |ui| {
                                        if frosted_dropdown_item(
                                            ui,
                                            state.genre.is_none(),
                                            tr(lang, "全部流派", "All Genres"),
                                            tokens,
                                        )
                                        .clicked()
                                            && state.genre.is_some()
                                        {
                                            state.genre = None;
                                            action = LibraryAction::QueryChanged;
                                        }
                                        for g in &state.genres {
                                            let selected =
                                                state.genre.as_deref() == Some(g.as_str());
                                            if frosted_dropdown_item(ui, selected, g, tokens)
                                                .clicked()
                                                && !selected
                                            {
                                                state.genre = Some(g.clone());
                                                action = LibraryAction::QueryChanged;
                                            }
                                        }
                                    },
                                );
                            }

                            // Year dropdown (1980..=current)
                            let cur_year = chrono::Utc::now().year();
                            let year_label = state
                                .year
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| tr(lang, "全部年份", "All Years"));
                            let year_btn_label = format!("{}  {}", regular::CALENDAR, year_label);
                            frosted_select_dropdown(
                                ui,
                                ("lib_year", &state.server_id, state.library_id.as_deref()),
                                &year_btn_label,
                                114.0,
                                30.0,
                                false,
                                tokens,
                                |ui| {
                                    if frosted_dropdown_item(
                                        ui,
                                        state.year.is_none(),
                                        tr(lang, "全部年份", "All Years"),
                                        tokens,
                                    )
                                    .clicked()
                                        && state.year.is_some()
                                    {
                                        state.year = None;
                                        action = LibraryAction::QueryChanged;
                                    }
                                    for y in (1980..=cur_year).rev() {
                                        let ys = y.to_string();
                                        let selected = state.year.as_deref() == Some(ys.as_str());
                                        if frosted_dropdown_item(ui, selected, &ys, tokens)
                                            .clicked()
                                            && !selected
                                        {
                                            state.year = Some(ys);
                                            action = LibraryAction::QueryChanged;
                                        }
                                    }
                                },
                            );

                            // Sort dropdown (`综合匹配` / `最新入库` / `评分最高` / `上映时间` / `名称 A → Z`)
                            let sort_btn_label = format!(
                                "{}  {}",
                                regular::SORT_ASCENDING,
                                state.sort_by.label(lang)
                            );
                            frosted_select_dropdown(
                                ui,
                                ("lib_sort", &state.server_id, state.library_id.as_deref()),
                                &sort_btn_label,
                                136.0,
                                30.0,
                                false,
                                tokens,
                                |ui| {
                                    for sort_opt in [
                                        LibrarySortBy::BestMatch,
                                        LibrarySortBy::DateCreated,
                                        LibrarySortBy::CommunityRating,
                                        LibrarySortBy::PremiereDate,
                                        LibrarySortBy::SortName,
                                    ] {
                                        let selected = state.sort_by == sort_opt;
                                        if frosted_dropdown_item(
                                            ui,
                                            selected,
                                            sort_opt.label(lang),
                                            tokens,
                                        )
                                        .clicked()
                                            && !selected
                                        {
                                            state.sort_by = sort_opt;
                                            action = LibraryAction::QueryChanged;
                                        }
                                    }
                                },
                            );

                            // Incremental Sync button
                            let is_syncing = sync_progress.map(|s| s.running).unwrap_or(false);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let sync_label = if is_syncing {
                                    tr(lang, "同步中", "Syncing")
                                } else {
                                    tr(lang, "增量同步", "Sync Cache")
                                };
                                if pill_button(
                                    ui,
                                    tokens,
                                    Some(regular::ARROWS_CLOCKWISE),
                                    sync_label,
                                    is_syncing,
                                )
                                .clicked()
                                    && !is_syncing
                                {
                                    action = LibraryAction::IncrementalSync;
                                }
                            });
                        });
                    });

                // 4. Offline & Error Banners
                if state.offline {
                    Frame::new()
                        .fill(tokens.warn.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, tokens.warn.gamma_multiply(0.45)))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(regular::WIFI_SLASH)
                                        .size(15.0)
                                        .color(tokens.warn),
                                );
                                ui.label(
                                    RichText::new(tr(
                                        lang,
                                        "当前处于离线模式，正在浏览本地缓存片库海报墙。",
                                        "Offline mode: browsing locally cached library catalog.",
                                    ))
                                    .size(12.0)
                                    .color(tokens.text),
                                );
                            });
                        });
                }

                if let Some(err) = state.error.clone() {
                    if toast_banner(ui, tokens, lang, &err, true) {
                        state.error = None;
                    }
                }

                // Client-side filtered view of loaded items
                let filtered_count = state
                    .items
                    .iter()
                    .filter(|item| {
                        matches_quality_and_type(
                            item,
                            state.media_type_filter,
                            state.quality_filter,
                        )
                    })
                    .count();

                let client_narrowed = state.quality_filter != LibraryQualityFilter::All
                    || state.media_type_filter != LibraryTypeFilter::All;
                let displayed_count = if client_narrowed {
                    filtered_count
                } else {
                    state.total_count.max(filtered_count)
                };

                // 5. Results Header (`筛选结果` + `Source Code Pro` tabular count badge + `重置筛选` button)
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(spacing::GUTTER_SM, 6.0);
                    ui.label(typography::headline_md(
                        tr(lang, "筛选结果", "Results"),
                        tokens.text,
                    ));

                    let count_text = match lang {
                        UiLang::Zh => format!("{displayed_count} 部影片"),
                        UiLang::En => format!("{displayed_count} Titles"),
                    };
                    Frame::new()
                        .fill(tokens.surface_high)
                        .stroke(Stroke::new(1.0, tokens.border))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(count_text)
                                        .font(FontId::new(12.0, FontFamily::Monospace))
                                        .strong()
                                        .color(tokens.muted),
                                )
                                .extend(),
                            );
                        });

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dirty = has_active_filters(state);
                        if pill_button(
                            ui,
                            tokens,
                            Some(regular::ARROW_COUNTER_CLOCKWISE),
                            tr(lang, "重置筛选", "Reset Filters"),
                            false,
                        )
                        .clicked()
                            && dirty
                        {
                            let need_requery = state
                                .search_term
                                .as_deref()
                                .map(|s| !s.trim().is_empty())
                                .unwrap_or(false)
                                || state.media_type_filter != LibraryTypeFilter::All
                                || (!state.favorites_only
                                    && state.filter_mode != LibraryFilterMode::All)
                                || state.genre.is_some()
                                || state.year.is_some();

                            state.search_term = None;
                            state.media_type_filter = LibraryTypeFilter::All;
                            state.quality_filter = LibraryQualityFilter::All;
                            if !state.favorites_only {
                                state.filter_mode = LibraryFilterMode::All;
                            }
                            state.genre = None;
                            state.year = None;
                            if need_requery {
                                action = LibraryAction::QueryChanged;
                            }
                        }
                    });
                });

                // 6. Body: Loading / Empty / Viewport-Virtualized 6-Column Grid
                if state.loading && state.items.is_empty() {
                    ui.add_space(70.0);
                    ui.vertical_centered(|ui| {
                        loading_spinner(
                            ui,
                            tokens,
                            Some(tr(lang, "正在加载媒体库…", "Loading library…")),
                        );
                    });
                    return;
                }

                let filtered_indices: Vec<usize> = state
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        matches_quality_and_type(
                            item,
                            state.media_type_filter,
                            state.quality_filter,
                        )
                    })
                    .map(|(i, _)| i)
                    .collect();

                if filtered_indices.is_empty() {
                    glass_card_frame(tokens, radii::LG)
                        .inner_margin(Margin::symmetric(24, 18))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width().max(240.0));
                            empty_state(
                                ui,
                                tokens,
                                regular::FILM_STRIP,
                                tr(lang, "未找到匹配的媒体内容", "No Matching Titles"),
                                tr(
                                    lang,
                                    "请尝试更换搜索关键词或重置筛选条件。",
                                    "Try adjusting filters, search query, or resetting filters.",
                                ),
                            );
                        });
                    return;
                }

                let avail_w = ui.available_width().max(260.0);
                let columns = responsive_columns_for_width(avail_w);
                let spacing = spacing::GUTTER_MD;
                let card_width =
                    ((avail_w - spacing * (columns.saturating_sub(1)) as f32) / columns as f32)
                        .max(110.0);
                let row_height = card_height_for(card_width, PosterAspect::Portrait2x3) + 18.0;
                let row_count = filtered_indices.len().div_ceil(columns);
                trigger_row_count = row_count;

                let grid_start_y = (ui.cursor().min.y - content_origin_y).max(0.0);
                let vis_min_y = (viewport.min.y - grid_start_y - row_height).max(0.0);
                let vis_max_y = (viewport.max.y - grid_start_y + row_height).max(0.0);
                let first_row = ((vis_min_y / row_height).floor() as usize).min(row_count);
                let last_row =
                    ((vis_max_y / row_height).ceil() as usize).clamp(first_row, row_count);
                rendered_range = first_row..last_row;

                let (grid_rect, _) = ui.allocate_exact_size(
                    vec2(avail_w, row_count as f32 * row_height),
                    Sense::hover(),
                );

                for row_idx in first_row..last_row {
                    let start = row_idx * columns;
                    let end = (start + columns).min(filtered_indices.len());
                    let row_rect = Rect::from_min_size(
                        pos2(grid_rect.min.x, grid_rect.min.y + row_idx as f32 * row_height),
                        vec2(avail_w, row_height),
                    );

                    let mut row_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(row_rect)
                            .id_salt(IdSalt::new(("lib_row", row_idx)))
                            .layout(Layout::left_to_right(Align::Min)),
                    );
                    row_ui.spacing_mut().item_spacing.x = spacing;

                    for &item_idx in &filtered_indices[start..end] {
                        let item = &state.items[item_idx];
                        let iid = item_str(item, "Id");
                        let item_sid = {
                            let tagged = item_str(item, "_serverId");
                            if tagged.is_empty() {
                                state.server_id.as_str()
                            } else {
                                tagged
                            }
                        };
                        let tag = item
                            .get("ImageTags")
                            .and_then(|v| v.get("Primary"))
                            .and_then(|v| v.as_str());
                        let qs = match tag {
                            Some(t) if !t.is_empty() => {
                                format!("tag={t}&maxWidth=360&quality=88")
                            }
                            _ => "maxWidth=360&quality=88".to_string(),
                        };
                        let tex = textures.request_emby_image(
                            rt,
                            bus,
                            store,
                            image_cache,
                            db,
                            item_sid,
                            iid,
                            "Primary",
                            &qs,
                            TexturePriority::Visible,
                        );

                        let cfg = PosterCardConfig::new(
                            item_sid,
                            item,
                            card_width,
                            PosterAspect::Portrait2x3,
                        );
                        match render_poster_card(&mut row_ui, tokens, lang, &cfg, tex) {
                            PosterCardAction::OpenDetail | PosterCardAction::OpenPerson => {
                                action = LibraryAction::OpenDetail {
                                    server_id: item_sid.to_string(),
                                    item_id: iid.to_string(),
                                    item: Some(item.clone()),
                                };
                            }
                            PosterCardAction::PlayNow => {
                                action = LibraryAction::PlayItem {
                                    server_id: item_sid.to_string(),
                                    item_id: iid.to_string(),
                                };
                            }
                            PosterCardAction::None => {}
                        }
                    }
                }

                if state.loading_more {
                    ui.add_space(10.0);
                    ui.vertical_centered(|ui| {
                        loading_spinner(
                            ui,
                            tokens,
                            Some(tr(lang, "正在加载更多…", "Loading more…")),
                        );
                    });
                }
            });

        (rendered_range, trigger_row_count)
    });

    state.scrolled = scroll_out.state.clamped_offset().y > 16.0;
    let (rendered_range, row_count) = scroll_out.inner;
    if action == LibraryAction::None
        && row_count > 0
        && rendered_range.end >= row_count.saturating_sub(3)
        && state.items.len() < state.total_count
        && !state.loading
        && !state.loading_more
        && !(state.offline && state.cache_exhausted)
    {
        action = LibraryAction::LoadMore {
            offset: state.items.len(),
        };
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn responsive_columns_match_cinepulse_breakpoints() {
        assert_eq!(responsive_columns_for_width(320.0), 2);
        assert_eq!(responsive_columns_for_width(559.0), 2);
        assert_eq!(responsive_columns_for_width(560.0), 3);
        assert_eq!(responsive_columns_for_width(759.0), 3);
        assert_eq!(responsive_columns_for_width(760.0), 4);
        assert_eq!(responsive_columns_for_width(999.0), 4);
        assert_eq!(responsive_columns_for_width(1000.0), 5);
        assert_eq!(responsive_columns_for_width(1239.0), 5);
        assert_eq!(responsive_columns_for_width(1240.0), 6);
        assert_eq!(responsive_columns_for_width(1440.0), 6);
    }

    #[test]
    fn matches_quality_and_type_handles_dv_hdr_1080p_and_anime() {
        let movie_4k_dv = json!({
            "Id": "m-dv",
            "Name": "Interstellar",
            "Type": "Movie",
            "Genres": ["科幻", "冒险"],
            "MediaSources": [{
                "MediaStreams": [{
                    "Type": "Video",
                    "Width": 3840,
                    "Height": 2160,
                    "VideoRange": "HDR",
                    "VideoRangeType": "DOVI"
                }]
            }]
        });

        let movie_4k_hdr = json!({
            "Id": "m-hdr",
            "Name": "Blade Runner 2049",
            "Type": "Movie",
            "Genres": ["科幻", "悬疑"],
            "MediaSources": [{
                "MediaStreams": [{
                    "Type": "Video",
                    "Width": 3840,
                    "Height": 2160,
                    "VideoRange": "HDR",
                    "VideoRangeType": "HDR10"
                }]
            }]
        });

        let anime_1080p = json!({
            "Id": "a-fhd",
            "Name": "Frieren",
            "Type": "Series",
            "Genres": ["动画", "奇幻"],
            "MediaSources": [{
                "MediaStreams": [{
                    "Type": "Video",
                    "Width": 1920,
                    "Height": 1080,
                    "VideoRange": "SDR",
                    "VideoRangeType": "SDR"
                }]
            }]
        });

        let anime_mov_en = json!({
            "Id": "a-mov",
            "Name": "Spirited Away",
            "Type": "Movie",
            "Genres": ["Animation", "Fantasy"],
            "MediaStreams": [{
                "Type": "Video",
                "Width": 1920,
                "Height": 1080
            }]
        });

        let boxset = json!({
            "Id": "bs-1",
            "Name": "Nolan Collection",
            "Type": "BoxSet"
        });

        assert!(matches_quality_and_type(
            &movie_4k_dv,
            LibraryTypeFilter::Movie,
            LibraryQualityFilter::Uhd4kDv
        ));
        assert!(!matches_quality_and_type(
            &movie_4k_dv,
            LibraryTypeFilter::Movie,
            LibraryQualityFilter::Uhd4kHdr
        ));
        assert!(!matches_quality_and_type(
            &movie_4k_dv,
            LibraryTypeFilter::Movie,
            LibraryQualityFilter::Fhd1080p
        ));

        assert!(matches_quality_and_type(
            &movie_4k_hdr,
            LibraryTypeFilter::All,
            LibraryQualityFilter::Uhd4kHdr
        ));
        assert!(!matches_quality_and_type(
            &movie_4k_hdr,
            LibraryTypeFilter::All,
            LibraryQualityFilter::Uhd4kDv
        ));

        assert!(matches_quality_and_type(
            &anime_1080p,
            LibraryTypeFilter::Series,
            LibraryQualityFilter::Fhd1080p
        ));
        assert!(matches_quality_and_type(
            &anime_1080p,
            LibraryTypeFilter::Anime,
            LibraryQualityFilter::Fhd1080p
        ));
        assert!(!matches_quality_and_type(
            &anime_1080p,
            LibraryTypeFilter::Movie,
            LibraryQualityFilter::Fhd1080p
        ));
        assert!(!matches_quality_and_type(
            &anime_1080p,
            LibraryTypeFilter::Anime,
            LibraryQualityFilter::Uhd4kDv
        ));

        assert!(matches_quality_and_type(
            &anime_mov_en,
            LibraryTypeFilter::Anime,
            LibraryQualityFilter::Fhd1080p
        ));
        assert!(!matches_quality_and_type(
            &movie_4k_dv,
            LibraryTypeFilter::Anime,
            LibraryQualityFilter::All
        ));

        assert!(matches_quality_and_type(
            &boxset,
            LibraryTypeFilter::BoxSets,
            LibraryQualityFilter::All
        ));
        assert!(!matches_quality_and_type(
            &boxset,
            LibraryTypeFilter::Anime,
            LibraryQualityFilter::All
        ));
    }

    #[test]
    fn render_library_view_matrix_and_quality_filter_headless() {
        let tmp = std::env::temp_dir().join(format!(
            "lib_view_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let store = Arc::new(ConfigStore::load_from_dir(tmp.clone()));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (bus, _rx) = CoreEventBus::new();
        let image_cache: SharedImageCache =
            Arc::new(std::sync::Mutex::new(crate::core::emby::ImageCache::new(16)));
        let mut textures = TextureCache::new(4 * 1024 * 1024, 32);
        let tokens = ThemeTokens::for_mode(crate::ui::theme::ThemeMode::Dark);
        let ctx = egui::Context::default();

        let mut state = LibraryViewState {
            server_id: "srv-1".into(),
            server_scope: LibraryServerScope::AllServers,
            available_servers: vec![
                ("srv-1".into(), "Home NAS".into()),
                ("srv-2".into(), "4K 原盘库".into()),
            ],
            search_matrix_mode: true,
            genres: vec!["科幻".into(), "剧情".into(), "奇幻".into()],
            items: vec![
                json!({
                    "Id": "m-1",
                    "Name": "星际穿越",
                    "Type": "Movie",
                    "ProductionYear": 2014,
                    "Genres": ["科幻"],
                    "CommunityRating": 9.4,
                    "MediaSources": [{
                        "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "DOVI" }]
                    }]
                }),
                json!({
                    "Id": "m-2",
                    "Name": "银翼杀手 2049",
                    "Type": "Movie",
                    "ProductionYear": 2017,
                    "Genres": ["科幻"],
                    "CommunityRating": 8.5,
                    "MediaSources": [{
                        "MediaStreams": [{ "Type": "Video", "Width": 3840, "VideoRangeType": "HDR10" }]
                    }]
                }),
                json!({
                    "Id": "m-3",
                    "Name": "葬送的芙莉莲",
                    "Type": "Series",
                    "ProductionYear": 2023,
                    "Genres": ["动画", "奇幻"],
                    "CommunityRating": 9.5,
                    "MediaSources": [{
                        "MediaStreams": [{ "Type": "Video", "Width": 1920, "VideoRangeType": "SDR" }]
                    }]
                }),
            ],
            total_count: 3,
            ..Default::default()
        };

        for width in [1400.0_f32, 840.0_f32] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 900.0))),
                    ..Default::default()
                },
                |ui| {
                    let act = render_library_view(
                        ui,
                        &tokens,
                        UiLang::Zh,
                        &mut state,
                        None,
                        false,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &store,
                        &image_cache,
                        None,
                    );
                    assert_eq!(act, LibraryAction::None);
                },
            );
            out.textures_delta.clear();

            let has_matrix_card = out.shapes.iter().any(|cs| {
                matches!(
                    &cs.shape,
                    egui::epaint::Shape::Rect(r)
                        if r.fill == tokens.rail_bg
                            && r.corner_radius == CornerRadius::same(16)
                            && r.stroke == Stroke::new(1.0, tokens.border)
                )
            });
            assert!(
                has_matrix_card,
                "width={width}: filter matrix card must use #181920, 16px radius, 1px #2E303C border"
            );

            let has_search_box = out.shapes.iter().any(|cs| {
                matches!(
                    &cs.shape,
                    egui::epaint::Shape::Rect(r)
                        if r.fill == tokens.surface
                            && r.corner_radius == CornerRadius::same(8)
                )
            });
            assert!(
                has_search_box,
                "width={width}: search box must use #20222B and 8px radius"
            );
        }

        // Verify client-side quality filter narrows visible count badge to 1 item
        state.quality_filter = LibraryQualityFilter::Uhd4kDv;
        let mut out_dv = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let act = render_library_view(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    &mut state,
                    None,
                    false,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &store,
                    &image_cache,
                    None,
                );
                assert_eq!(act, LibraryAction::None);
            },
        );
        out_dv.textures_delta.clear();

        fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_string()),
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        collect_texts(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for cs in &out_dv.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(texts.iter().any(|t| t == "搜索与筛选"));
        assert!(texts.iter().any(|t| t == "筛选结果"));
        assert!(texts.iter().any(|t| t == "1 部影片"));
        assert!(texts.iter().any(|t| t == "星际穿越"));
        assert!(!texts.iter().any(|t| t == "银翼杀手 2049"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
