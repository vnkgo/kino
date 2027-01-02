use crate::core::danmaku::{
    self, DanmakuAnimeMatch, DanmakuItem,
};
use crate::core::db::{
    CachedHomePayload, CatalogDb, CatalogSyncStatus, PosterCacheStats,
};
use crate::core::emby::{
    self, normalize_base_url, redact_sensitive, EmbyPersonDetailBundle, ExternalSubtitleSpec,
    FederatedHomeBundle, FederatedItem, ImageCache, LibraryQuery, LineLatencyResult,
    MediaSegment, NextEpisodePreloadCache, OtherSourceMatch, OtherSourcesQuery, PlaybackPlan,
    PlaybackProgressPayload, PublicServerInfo, SharedImageCache, SyncManager,
};
use crate::core::event_bus::{CoreActionResult, CoreEvent, CoreEventBus};
use crate::core::http_pool::HttpPool;
use crate::core::local_media::{self, LocalMediaInspection};
use crate::core::mpv_engine::{
    self, clear_disk_cache, get_disk_cache_stats, launch_external_player, resolve_clean_sub_font,
    DiskCacheStats, ExternalPlayerRequest, MpvEngine, MpvPlayRequest,
    SecondarySubRequest, SubtitleStyleRequest, TrackSelectionSpec,
};
use crate::core::store::{
    ConfigStore, NativeUiPrefs, PlayerSettings, PublicServerProfile,
    PublicSubtitleSearchConfig, PublicTraktStatus, PublicWebDavConfig, SeriesPlaybackPrefs,
    ServerProfile,
};
use crate::core::stream_proxy::StreamProxyManager;
use crate::core::subtitles::{
    self, DownloadedSubtitleResult, RemoteSubtitleResult, SubtitleDownloadRequest,
    SubtitleSearchRequest,
};
use crate::core::sync::{
    self, RecordWatchProgressInput, TraktDeviceCodeResponse, TraktDevicePollResponse,
    TraktScrobbleRequest, TraktSyncHistoryResult, WebDavBackupEntry, WebDavBackupResult,
    WebDavRestoreResult, WebDavTestResult,
};
use crate::core::thumbnails::{PrepareSeekPreviewRequest, SeekPreviewPlan, ThumbnailManager};
use crate::test_driver::{
    PendingTestAction, SanitizedTestState, TestActionPayload, TestDriverHandle, TestHwndRects,
    TestMpvState,
};
use crate::ui::command_search::{render_command_search, CommandSearchAction, CommandSearchState};
use crate::ui::danmaku_layer::DanmakuAction;
use crate::ui::detail_view::{render_detail_view, DetailAction, DetailViewState};
use crate::ui::federated_view::{
    render_federated_view, FederatedAction, FederatedTab, FederatedViewState,
};
use crate::ui::fonts;
use crate::ui::glass_blur::{destroy_gl_resources, paint_ambient_backdrop};
use crate::ui::home_view::{
    render_home_view, render_onboarding_welcome, HomeAction, HomeViewState,
};
use crate::ui::i18n::{common, tr, UiLang};
use crate::ui::library_view::{
    render_library_view, LibraryAction, LibraryFilterMode, LibraryServerScope, LibrarySortBy,
    LibraryViewState,
};
use crate::ui::local_media_dialog::{
    render_local_media_dialog, LocalMediaDialogAction, LocalMediaDialogState,
};
use crate::ui::other_sources_dialog::{
    render_other_sources_dialog, OtherSourcesDialogAction, OtherSourcesDialogState,
};
use crate::ui::person_view::{render_person_view, PersonAction, PersonViewState};
use crate::ui::route_switch_popover::{
    normalize_url_key, render_route_switch_popover, RouteSwitchAction, RouteSwitchState,
};
use crate::ui::server_dialog::{
    render_add_server_page, render_server_dialog, BoundServerAction, BoundServerItem,
    ServerAuthTab, ServerDialogAction, ServerDialogState, ServerSaveRequest,
};
use crate::ui::settings_sheet::{
    render_settings_page, render_settings_sheet, SaveTraktConfigRequest, SettingsSheetAction,
    SettingsSheetState, SettingsTab,
};
use crate::ui::sidebar::{
    render_sidebar, SidebarAction, SidebarActiveRoute, SidebarInput, SidebarMode, SidebarState,
};
use crate::ui::subtitle_search_dialog::{
    render_subtitle_search_dialog, SubtitleDialogMode, SubtitleMountTarget,
    SubtitleSearchDialogAction, SubtitleSearchDialogState,
};
use crate::ui::texture_cache::{PendingTextureUpload, TextureCache, DEFAULT_MAX_UPLOADS_PER_FRAME};
use crate::ui::theater_player::{
    handle_theater_hotkeys, render_theater_overlay, TheaterAction, TheaterPlayerState,
    TheaterPopover,
};
use crate::ui::theme::{apply_egui_style, ThemeMode, ThemeTokens};
use crate::ui::topbar::{render_topbar, TopbarAction, TopbarNavTab, TopbarState};
use crate::ui::widgets::toast_banner;
use crate::win32::{overlay_sync, window_chrome};
use eframe::glow::HasContext as _;
use egui::{pos2, vec2, Align2, Area, CentralPanel, Color32, Frame, Id, Key, Order, Pos2, ViewportCommand, ViewportId};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppRoute {
    Home,
    Federated,
    Library {
        server_id: String,
        library_id: String,
        library_name: String,
    },
    Favorites {
        server_id: String,
    },
    Unplayed {
        server_id: String,
    },
    Search {
        server_id: String,
        query: String,
    },
    Detail {
        server_id: String,
        item_id: String,
    },
    Person {
        server_id: String,
        person_id: String,
        person_name: String,
    },
    Settings,
    AddServer,
}

impl AppRoute {
    fn tag_name(&self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Federated => "federated",
            Self::Library { .. } => "library",
            Self::Favorites { .. } => "favorites",
            Self::Unplayed { .. } => "unplayed",
            Self::Search { .. } => "search",
            Self::Detail { .. } => "detail",
            Self::Person { .. } => "person",
            Self::Settings => "settings",
            Self::AddServer => "add_server",
        }
    }
}

#[derive(Debug, Clone)]
struct ToastEntry {
    message: String,
    is_error: bool,
    created_at: Instant,
}

#[derive(Debug, Clone)]
struct ActivePlaybackContext {
    server_id: Option<String>,
    item: Value,
    media_source_id: String,
    play_session_id: String,
    stream_url: String,
    #[allow(dead_code)]
    resolved_headers_stripped: bool,
    bluray_device: Option<String>,
    #[allow(dead_code)]
    start_seconds: f64,
    last_progress_report_at: Instant,
    trakt_started: bool,
    last_trakt_pause: Option<bool>,
    preloaded_next_ep_id: Option<String>,
    applied_series_prefs: bool,
    explicit_track_selection: bool,
    mpv_loaded: bool,
    expected_external_subs: usize,
    pre_downloaded_subtitles: Vec<DownloadedSubtitleResult>,
    loop_file: bool,
}

#[derive(Debug, Clone, Default)]
struct AllServersPaginationState {
    offsets: HashMap<String, u32>,
    exhausted: HashSet<String>,
}

impl AllServersPaginationState {
    fn reset(&mut self) {
        self.offsets.clear();
        self.exhausted.clear();
    }

    fn next_cursor_for(&self, server_id: &str) -> Option<u32> {
        if self.exhausted.contains(server_id) {
            None
        } else {
            Some(*self.offsets.get(server_id).unwrap_or(&0))
        }
    }

    fn apply_page_result(
        &mut self,
        server_id: &str,
        page_limit: u32,
        raw_count: usize,
        ok: bool,
    ) {
        if !ok {
            self.exhausted.insert(server_id.to_string());
            return;
        }
        let next_off = self
            .offsets
            .get(server_id)
            .copied()
            .unwrap_or(0)
            .saturating_add(raw_count as u32);
        self.offsets.insert(server_id.to_string(), next_off);
        if raw_count == 0 || (raw_count as u32) < page_limit {
            self.exhausted.insert(server_id.to_string());
        }
    }

    fn all_exhausted<'a>(&self, server_ids: impl IntoIterator<Item = &'a str>) -> bool {
        let mut any = false;
        for sid in server_ids {
            any = true;
            if !self.exhausted.contains(sid) {
                return false;
            }
        }
        let _ = any;
        true
    }
}

fn should_handle_theater_hotkeys(
    theater_active: bool,
    subtitle_dialog_open: bool,
    other_sources_open: bool,
    local_media_open: bool,
    settings_open: bool,
    command_search_open: bool,
    server_dialog_open: bool,
) -> bool {
    theater_active
        && !(subtitle_dialog_open
            || other_sources_open
            || local_media_open
            || settings_open
            || command_search_open
            || server_dialog_open)
}

#[derive(Debug, Clone, Default)]
struct PendingPlayOptions {
    media_source_id: Option<String>,
    audio_index: Option<i64>,
    primary_sub_index: Option<i64>,
    secondary_sub_index: Option<i64>,
    start_seconds: Option<f64>,
    force_popout: Option<bool>,
    explicit_track_selection: bool,
    episodes: Vec<Value>,
    seasons: Vec<Value>,
    selected_season_id: Option<String>,
    preserve_episodes_drawer: bool,
    pre_downloaded_subtitles: Vec<DownloadedSubtitleResult>,
    loop_file: bool,
}

pub struct NervCinemaApp {
    rt: Arc<tokio::runtime::Runtime>,
    bus: CoreEventBus,
    rx: mpsc::UnboundedReceiver<CoreEvent>,
    store: Arc<ConfigStore>,
    catalog_db: Option<Arc<CatalogDb>>,
    image_cache: SharedImageCache,
    preload_cache: Arc<NextEpisodePreloadCache>,
    sync_manager: Arc<SyncManager>,
    stream_proxy: Arc<StreamProxyManager>,
    thumbnails: Arc<ThumbnailManager>,
    mpv: Arc<MpvEngine>,
    textures: TextureCache,
    pending_uploads: VecDeque<PendingTextureUpload>,
    test_driver: TestDriverHandle,
    egui_ctx: egui::Context,

    prefs: NativeUiPrefs,
    lang: UiLang,
    theme: ThemeMode,

    servers: Vec<PublicServerProfile>,
    active_server_id: Option<String>,
    settings: PlayerSettings,
    series_prefs: HashMap<String, SeriesPlaybackPrefs>,
    trakt_status: PublicTraktStatus,
    webdav_config: PublicWebDavConfig,
    watch_sync_count: usize,

    mpv_available: bool,
    resolved_sub_font: String,
    transparency_supported: bool,

    main_hwnd: Option<isize>,
    chrome_installed: bool,
    overlay_hwnd: Option<isize>,
    is_maximized: bool,

    route_stack: Vec<AppRoute>,
    sidebar_state: SidebarState,
    topbar_route_switch: RouteSwitchState,
    topbar_route_anchor: Pos2,
    topbar_utility_open: bool,

    home_bundle: Option<CachedHomePayload>,
    home_loading: bool,
    home_offline: bool,
    home_gen: u64,
    library_gen: u64,
    detail_gen: u64,
    person_gen: u64,
    federated_gen: u64,
    cmd_search_gen: u64,
    other_sources_gen: u64,
    playback_gen: u64,

    sync_progress: Option<CatalogSyncStatus>,
    active_ping_ms: Option<u32>,
    probing_latency: bool,
    test_ping_override: Option<u32>,
    test_ping_locked: bool,
    server_select_gen: u64,
    server_select_gen_atomic: Arc<AtomicU64>,
    views: Vec<Value>,
    unwatched_count: Option<usize>,

    home_view: HomeViewState,
    library_view: LibraryViewState,
    detail_view: DetailViewState,
    person_view: PersonViewState,
    federated_view: FederatedViewState,

    server_dialog: ServerDialogState,
    add_server_page: ServerDialogState,
    all_server_pagination: AllServersPaginationState,
    command_search: CommandSearchState,
    local_media_dialog: LocalMediaDialogState,
    other_sources_dialog: OtherSourcesDialogState,
    subtitle_search_dialog: SubtitleSearchDialogState,
    settings_sheet: SettingsSheetState,

    theater: TheaterPlayerState,
    playback_ctx: Option<ActivePlaybackContext>,
    pre_downloaded_detail_subs: Vec<DownloadedSubtitleResult>,
    playback_switching: bool,

    toasts: Vec<ToastEntry>,
    frame_count: u64,
    working_set_trim_count: u8,
    working_set_trim_due: Option<Instant>,
    pending_overlay_screenshot: Option<tokio::sync::oneshot::Sender<Arc<egui::ColorImage>>>,
}

fn should_force_popout_for_transparency(
    transparency_supported: bool,
    can_use_inprocess_libmpv: bool,
    inprocess_libmpv_active: bool,
) -> bool {
    !transparency_supported && !can_use_inprocess_libmpv && !inprocess_libmpv_active
}

fn compute_clear_color(
    theater_active: bool,
    embedded: bool,
    inprocess_libmpv_active: bool,
    theme: ThemeMode,
) -> [f32; 4] {
    if theater_active && embedded {
        if inprocess_libmpv_active {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    } else {
        ThemeTokens::for_mode(theme)
            .canvas
            .to_normalized_gamma_f32()
    }
}

fn detect_gl_alpha_support(gl: &eframe::glow::Context) -> bool {
    unsafe {
        for _ in 0..8 {
            if gl.get_error() == eframe::glow::NO_ERROR {
                break;
            }
        }
        let mut alpha = gl.get_framebuffer_attachment_parameter_i32(
            eframe::glow::FRAMEBUFFER,
            eframe::glow::BACK_LEFT,
            eframe::glow::FRAMEBUFFER_ATTACHMENT_ALPHA_SIZE,
        );
        let mut err = gl.get_error();
        if err != eframe::glow::NO_ERROR {
            for _ in 0..8 {
                if gl.get_error() == eframe::glow::NO_ERROR {
                    break;
                }
            }
            alpha = gl.get_framebuffer_attachment_parameter_i32(
                eframe::glow::FRAMEBUFFER,
                eframe::glow::BACK,
                eframe::glow::FRAMEBUFFER_ATTACHMENT_ALPHA_SIZE,
            );
            err = gl.get_error();
        }
        for _ in 0..8 {
            if gl.get_error() == eframe::glow::NO_ERROR {
                break;
            }
        }
        if err == eframe::glow::NO_ERROR {
            alpha > 0
        } else {
            // Core profile / driver quirk where attachment query is rejected; main.rs requested
            // `with_transparent(true)`, so defer to DWM composition availability.
            true
        }
    }
}

impl NervCinemaApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        fonts::install_fonts(&cc.egui_ctx);

        let gl_alpha_ok = cc.gl.as_deref().map(detect_gl_alpha_support).unwrap_or(false);
        let transparency_supported = overlay_sync::check_transparency_support(gl_alpha_ok);

        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .expect("build tokio runtime"),
        );

        let (bus, rx) = CoreEventBus::new();
        bus.set_egui_ctx(cc.egui_ctx.clone());

        let store = Arc::new(ConfigStore::load());
        let config_dir = store.config_dir();
        let catalog_db = CatalogDb::open(&config_dir).ok().map(Arc::new);
        let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new_tier1()));
        let preload_cache = Arc::new(NextEpisodePreloadCache::default());
        let sync_manager = Arc::new(SyncManager::default());
        let stream_proxy = Arc::new(StreamProxyManager::default());
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(config_dir.clone()));
        let mpv = Arc::new(MpvEngine::default());
        mpv.set_egui_ctx(cc.egui_ctx.clone());
        let can_inprocess_libmpv = mpv.can_use_inprocess_libmpv();
        if should_force_popout_for_transparency(transparency_supported, can_inprocess_libmpv, false)
        {
            eprintln!(
                "[nerv-cinema] OpenGL RGBA or DWM composition unavailable; falling back to popout MPV mode"
            );
        }

        let prefs = store.load_native_ui_prefs();
        let lang = UiLang::from_pref_str(&prefs.ui_lang);
        let theme = ThemeMode::from_pref_str(&prefs.theme);
        apply_egui_style(&cc.egui_ctx, theme);

        let (servers, active_server_id, settings, series_prefs, trakt_status, webdav_config, sub_cfg) = {
            let cfg = store.inner.lock().unwrap();
            let srvs: Vec<PublicServerProfile> =
                cfg.servers.iter().map(PublicServerProfile::from).collect();
            let active_id = cfg
                .active_server_id
                .clone()
                .filter(|id| srvs.iter().any(|s| &s.id == id))
                .or_else(|| srvs.first().map(|s| s.id.clone()));
            let mut ps = cfg.player_settings.clone().clamped();
            if should_force_popout_for_transparency(
                transparency_supported,
                can_inprocess_libmpv,
                false,
            ) {
                ps.popout_mpv = true;
            }
            let mut merged_series = cfg.series_prefs.clone();
            for (sid, sec) in &cfg.series_intro_skip {
                merged_series
                    .entry(sid.clone())
                    .or_default()
                    .intro_skip_sec
                    .get_or_insert(*sec);
            }
            (
                srvs,
                active_id,
                ps,
                merged_series,
                PublicTraktStatus::from(&cfg.trakt_config),
                PublicWebDavConfig::from(&cfg.webdav_config),
                PublicSubtitleSearchConfig::from(&cfg.subtitle_search_config),
            )
        };

        let watch_sync_count = sync::load_watch_sync_state(&config_dir).entries.len();
        let mpv_available = MpvEngine::find_mpv_binary().is_ok() || can_inprocess_libmpv;
        let (resolved_sub_font, _) = resolve_clean_sub_font(&settings.sub_font);

        let mut settings_sheet = SettingsSheetState::default();
        settings_sheet.sync_from_public_configs(
            sub_cfg,
            trakt_status.clone(),
            webdav_config.clone(),
            watch_sync_count,
        );
        settings_sheet.sync_player_settings(&settings, &resolved_sub_font);

        let mut sidebar_state = SidebarState::default();
        sidebar_state.mode = SidebarMode::from_pref_str(&prefs.sidebar_mode);

        let available_servers: Vec<(String, String)> = servers
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        let active_username = active_server_id
            .as_deref()
            .and_then(|aid| servers.iter().find(|s| s.id == aid))
            .map(|s| s.username.trim().to_string())
            .filter(|u| !u.is_empty());
        let mut home_view = HomeViewState::default();
        home_view.active_username = active_username;
        let mut library_view = LibraryViewState::default();
        library_view.available_servers = available_servers;

        let test_driver = TestDriverHandle::new();
        test_driver.set_egui_ctx(cc.egui_ctx.clone());
        test_driver.maybe_start(rt.handle());

        let mut app = Self {
            rt,
            bus,
            rx,
            store,
            catalog_db,
            image_cache,
            preload_cache,
            sync_manager,
            stream_proxy,
            thumbnails,
            mpv,
            textures: TextureCache::new(64 * 1024 * 1024, 180),
            pending_uploads: VecDeque::new(),
            test_driver,
            egui_ctx: cc.egui_ctx.clone(),
            prefs,
            lang,
            theme,
            servers,
            active_server_id: active_server_id.clone(),
            settings,
            series_prefs,
            trakt_status,
            webdav_config,
            watch_sync_count,
            mpv_available,
            resolved_sub_font,
            transparency_supported,
            main_hwnd: None,
            chrome_installed: false,
            overlay_hwnd: None,
            is_maximized: false,
            route_stack: vec![AppRoute::Home],
            sidebar_state,
            topbar_route_switch: RouteSwitchState::default(),
            topbar_route_anchor: pos2(90.0, 48.0),
            topbar_utility_open: false,
            home_bundle: None,
            home_loading: false,
            home_offline: false,
            home_gen: 0,
            library_gen: 0,
            detail_gen: 0,
            person_gen: 0,
            federated_gen: 0,
            cmd_search_gen: 0,
            other_sources_gen: 0,
            playback_gen: 0,
            sync_progress: None,
            active_ping_ms: None,
            probing_latency: false,
            test_ping_override: None,
            test_ping_locked: false,
            server_select_gen: 0,
            server_select_gen_atomic: Arc::new(AtomicU64::new(0)),
            views: Vec::new(),
            unwatched_count: None,
            home_view,
            library_view,
            detail_view: DetailViewState::default(),
            person_view: PersonViewState::default(),
            federated_view: FederatedViewState::default(),
            server_dialog: ServerDialogState::default(),
            add_server_page: ServerDialogState::default(),
            all_server_pagination: AllServersPaginationState::default(),
            command_search: CommandSearchState::default(),
            local_media_dialog: LocalMediaDialogState::default(),
            other_sources_dialog: OtherSourcesDialogState::default(),
            subtitle_search_dialog: SubtitleSearchDialogState::default(),
            settings_sheet,
            theater: TheaterPlayerState::default(),
            playback_ctx: None,
            pre_downloaded_detail_subs: Vec::new(),
            playback_switching: false,
            toasts: Vec::new(),
            frame_count: 0,
            working_set_trim_count: 0,
            working_set_trim_due: Some(Instant::now() + Duration::from_millis(800)),
            pending_overlay_screenshot: None,
        };

        if let Some(sid) = active_server_id {
            app.load_home_for_server(&sid, false);
            app.probe_server_latency(&sid);
            app.refresh_unwatched_count(&sid);
        }

        app
    }

    fn current_route(&self) -> &AppRoute {
        self.route_stack.last().unwrap_or(&AppRoute::Home)
    }

    fn active_server(&self) -> Option<&PublicServerProfile> {
        let sid = self.active_server_id.as_deref()?;
        self.servers.iter().find(|s| s.id == sid)
    }

    fn push_toast(&mut self, message: impl Into<String>, is_error: bool) {
        self.toasts.push(ToastEntry {
            message: redact_sensitive(&message.into()),
            is_error,
            created_at: Instant::now(),
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    fn save_ui_prefs_async(&self) {
        let store = self.store.clone();
        let prefs = self.prefs.clone();
        self.rt.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || store.save_native_ui_prefs(&prefs)).await;
        });
    }

    fn set_lang(&mut self, next: UiLang) {
        if self.lang != next {
            self.lang = next;
            self.prefs.ui_lang = next.as_pref_str().to_string();
            self.save_ui_prefs_async();
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, next: ThemeMode) {
        if self.theme != next {
            self.theme = next;
            self.prefs.theme = next.as_pref_str().to_string();
            apply_egui_style(ctx, next);
            self.save_ui_prefs_async();
        }
    }

    fn set_topbar_collapsed(&mut self, collapsed: bool) {
        if self.prefs.topbar_collapsed != collapsed {
            self.prefs.topbar_collapsed = collapsed;
            self.save_ui_prefs_async();
        }
    }

    fn set_sidebar_mode(&mut self, mode: SidebarMode) {
        if self.sidebar_state.mode != mode {
            self.sidebar_state.mode = mode;
            self.prefs.sidebar_mode = mode.as_pref_str().to_string();
            self.save_ui_prefs_async();
        }
    }

    fn save_player_settings(&mut self, mut next: PlayerSettings) {
        next.clamp_in_place();
        let sub_style_changed = next.sub_font != self.settings.sub_font
            || next.sub_bold != self.settings.sub_bold
            || (next.sub_border_size - self.settings.sub_border_size).abs() > 0.01
            || (next.sub_shadow_offset - self.settings.sub_shadow_offset).abs() > 0.01
            || next.sub_ass_override != self.settings.sub_ass_override;

        self.settings = next.clone();
        let store = self.store.clone();
        let bus = self.bus.clone();
        let mpv = self.mpv.clone();
        let to_save = next.clone();
        self.rt.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(mut cfg) = store.inner.lock() {
                    cfg.player_settings = to_save;
                    let _ = store.save_locked(&cfg);
                }
            })
            .await;
            if sub_style_changed {
                if let Ok(res) = mpv.apply_subtitle_style(&SubtitleStyleRequest {
                    sub_font: next.sub_font,
                    sub_bold: next.sub_bold,
                    sub_border_size: next.sub_border_size,
                    sub_shadow_offset: next.sub_shadow_offset,
                    sub_ass_override: next.sub_ass_override,
                }) {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: "sub_style_resolved".into(),
                        payload: json!({ "resolvedFont": res.resolved_font }),
                        error: None,
                    }));
                }
            }
        });
    }

    fn save_series_prefs(&mut self, series_id: &str, patch: SeriesPlaybackPrefs) {
        let entry = self.series_prefs.entry(series_id.to_string()).or_default();
        if patch.intro_skip_sec.is_some() {
            entry.intro_skip_sec = patch.intro_skip_sec;
        }
        if patch.outro_skip_sec.is_some() {
            entry.outro_skip_sec = patch.outro_skip_sec;
        }
        if patch.preferred_audio_lang.is_some() {
            entry.preferred_audio_lang = patch.preferred_audio_lang;
        }
        if patch.preferred_audio_title.is_some() {
            entry.preferred_audio_title = patch.preferred_audio_title;
        }
        if patch.preferred_sub_lang.is_some() {
            entry.preferred_sub_lang = patch.preferred_sub_lang;
        }
        if patch.preferred_sub_title.is_some() {
            entry.preferred_sub_title = patch.preferred_sub_title;
        }
        if patch.sub_disabled.is_some() {
            entry.sub_disabled = patch.sub_disabled;
        }
        let full_pref = entry.clone();
        let sid_owned = series_id.to_string();
        let store = self.store.clone();
        self.rt.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(mut cfg) = store.inner.lock() {
                    if let Some(sec) = full_pref.intro_skip_sec {
                        cfg.series_intro_skip.insert(sid_owned.clone(), sec);
                    }
                    cfg.series_prefs.insert(sid_owned, full_pref);
                    let _ = store.save_locked(&cfg);
                }
            })
            .await;
        });
    }

    fn push_route(&mut self, next: AppRoute) {
        if self.route_stack.len() >= 16 {
            self.route_stack.remove(0);
        }
        self.route_stack.push(next);
    }

    fn replace_root_route(&mut self, next: AppRoute) {
        self.route_stack = vec![next];
    }

    fn go_back(&mut self) {
        if self.route_stack.len() > 1 {
            self.route_stack.pop();
        } else {
            self.route_stack = vec![AppRoute::Home];
        }
    }

    fn navigate_to_item(&mut self, server_id: &str, item: &Value) {
        let item_id = item
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if item_id.is_empty() {
            return;
        }
        let itype = item.get("Type").and_then(|v| v.as_str()).unwrap_or("");
        if itype == "Episode" && item.get("SeriesId").and_then(|v| v.as_str()).is_some() {
            self.start_emby_playback(server_id, &item_id, PendingPlayOptions::default());
            return;
        }
        self.open_detail(server_id, &item_id, Some(item.clone()));
    }

    fn available_servers_list(&self) -> Vec<(String, String)> {
        self.servers
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect()
    }

    fn sync_home_username(&mut self) {
        self.home_view.active_username = self
            .active_server()
            .map(|s| s.username.trim().to_string())
            .filter(|u| !u.is_empty());
    }

    fn sync_settings_state_for_view(&mut self) {
        let (sub_cfg, trakt, webdav) = {
            let cfg = self.store.inner.lock().unwrap();
            (
                PublicSubtitleSearchConfig::from(&cfg.subtitle_search_config),
                PublicTraktStatus::from(&cfg.trakt_config),
                PublicWebDavConfig::from(&cfg.webdav_config),
            )
        };
        self.settings_sheet
            .sync_from_public_configs(sub_cfg, trakt, webdav, self.watch_sync_count);
        self.settings_sheet
            .sync_player_settings(&self.settings, &self.resolved_sub_font);
        self.dispatch_refresh_settings_stats();
    }

    fn open_settings_page(&mut self, tab: Option<SettingsTab>) {
        self.settings_sheet.close();
        if let Some(t) = tab {
            self.settings_sheet.active_tab = t;
        }
        self.sync_settings_state_for_view();
        self.replace_root_route(AppRoute::Settings);
    }

    fn open_add_server_page(&mut self) {
        self.add_server_page = ServerDialogState::default();
        self.add_server_page.prepare_add_page();
        self.replace_root_route(AppRoute::AddServer);
    }

    fn has_open_modal_dialog(&self) -> bool {
        !should_handle_theater_hotkeys(
            true,
            self.subtitle_search_dialog.open,
            self.other_sources_dialog.open,
            self.local_media_dialog.open,
            self.settings_sheet.open,
            self.command_search.open,
            self.server_dialog.open,
        )
    }

    fn open_unplayed(&mut self, server_id: &str) {
        let available_servers = self.available_servers_list();
        self.library_view = LibraryViewState {
            server_id: server_id.to_string(),
            server_scope: LibraryServerScope::Single,
            available_servers,
            library_id: None,
            library_name: tr(self.lang, "未观看", "Unplayed").to_string(),
            filter_mode: LibraryFilterMode::Unplayed,
            search_matrix_mode: false,
            favorites_only: false,
            search_term: None,
            loading: true,
            ..Default::default()
        };
        self.replace_root_route(AppRoute::Unplayed {
            server_id: server_id.to_string(),
        });
        self.fetch_library_genres();
        self.fetch_library_items(0, false);
    }

    fn open_search_matrix(&mut self, server_id: &str, query: String) {
        let trimmed = query.trim().to_string();
        let search_term = (!trimmed.is_empty()).then(|| trimmed.clone());
        let available_servers = self.available_servers_list();
        self.library_view = LibraryViewState {
            server_id: server_id.to_string(),
            server_scope: LibraryServerScope::Single,
            available_servers,
            library_id: None,
            library_name: tr(self.lang, "搜索与筛选", "Search & Filter").to_string(),
            filter_mode: LibraryFilterMode::All,
            search_matrix_mode: true,
            favorites_only: false,
            search_term,
            loading: true,
            ..Default::default()
        };
        self.push_route(AppRoute::Search {
            server_id: server_id.to_string(),
            query: trimmed,
        });
        self.fetch_library_genres();
        self.fetch_library_items(0, false);
    }

    fn open_library(
        &mut self,
        server_id: &str,
        library_id: Option<String>,
        library_name: String,
        favorites_only: bool,
        search_term: Option<String>,
    ) {
        let search_matrix_mode = search_term.is_some();
        let available_servers = self.available_servers_list();
        self.library_view = LibraryViewState {
            server_id: server_id.to_string(),
            server_scope: LibraryServerScope::Single,
            available_servers,
            library_id: library_id.clone(),
            library_name: library_name.clone(),
            filter_mode: if favorites_only {
                LibraryFilterMode::Favorites
            } else {
                LibraryFilterMode::All
            },
            search_matrix_mode,
            favorites_only,
            search_term: search_term.clone(),
            loading: true,
            ..Default::default()
        };

        let route = if favorites_only {
            AppRoute::Favorites {
                server_id: server_id.to_string(),
            }
        } else if let Some(q) = search_term {
            AppRoute::Search {
                server_id: server_id.to_string(),
                query: q,
            }
        } else {
            AppRoute::Library {
                server_id: server_id.to_string(),
                library_id: library_id.unwrap_or_default(),
                library_name,
            }
        };

        if matches!(route, AppRoute::Favorites { .. }) {
            self.replace_root_route(route);
        } else {
            self.push_route(route);
        }

        self.fetch_library_genres();
        self.fetch_library_items(0, false);
    }

    fn open_detail(&mut self, server_id: &str, item_id: &str, preview_item: Option<Value>) {
        self.pre_downloaded_detail_subs.clear();
        self.detail_view = DetailViewState {
            server_id: server_id.to_string(),
            item_id: item_id.to_string(),
            item: preview_item.clone(),
            loading: preview_item.is_none(),
            ..Default::default()
        };
        self.push_route(AppRoute::Detail {
            server_id: server_id.to_string(),
            item_id: item_id.to_string(),
        });
        self.fetch_detail(server_id, item_id);
    }

    fn open_person(&mut self, server_id: &str, person_id: &str, person_name: &str) {
        self.person_view = PersonViewState {
            server_id: server_id.to_string(),
            person_id: person_id.to_string(),
            person_name: person_name.to_string(),
            bundle: None,
            loading: true,
            scrolled: false,
            pending_scroll_y: None,
        };
        self.push_route(AppRoute::Person {
            server_id: server_id.to_string(),
            person_id: person_id.to_string(),
            person_name: person_name.to_string(),
        });
        self.fetch_person(server_id, person_id);
    }

    fn open_federated(&mut self) {
        self.replace_root_route(AppRoute::Federated);
        if self.federated_view.home_bundle.is_none() {
            self.fetch_federated_home();
        }
    }

    // ==================== Async Network / DB Dispatchers ====================

    fn probe_server_latency(&mut self, server_id: &str) {
        self.probing_latency = true;
        let sid = server_id.to_string();
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "latency_probed".into(),
                    payload: json!({ "serverId": sid, "results": [] }),
                    error: None,
                }));
                return;
            };
            let res = emby::test_server_lines(&srv).await.unwrap_or_default();
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "latency_probed".into(),
                payload: json!({ "serverId": sid, "results": res }),
                error: None,
            }));
        });
    }

    fn load_home_for_server(&mut self, server_id: &str, preserve_existing: bool) {
        self.home_gen = self.home_gen.wrapping_add(1);
        let gen = self.home_gen;
        if !preserve_existing {
            self.home_bundle = None;
            self.views.clear();
            self.sync_progress = None;
        }
        self.home_loading = true;
        self.home_offline = false;

        let sid = server_id.to_string();
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let bus = self.bus.clone();
        let sync_mgr = self.sync_manager.clone();
        let throttle_ms = self.settings.sync_throttle_ms;

        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                bus.emit(CoreEvent::ActionResult(CoreActionResult::HomeLoaded {
                    server_id: sid,
                    bundle: Value::Null,
                    from_cache: false,
                    error: Some("Server not found".into()),
                }));
                return;
            };

            if let Some(ref cdb) = db {
                let st = sync_mgr.get_sync_status(Some(cdb.as_ref()), &sid);
                bus.emit(CoreEvent::CatalogSyncProgress(st));

                let db_c = cdb.clone();
                let sid_c = sid.clone();
                if let Ok(Ok(Some(cached))) =
                    tokio::task::spawn_blocking(move || db_c.get_home_cached(&sid_c)).await
                {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: format!("home_cache:{gen}"),
                        payload: json!({
                            "serverId": sid,
                            "bundle": cached.bundle,
                            "updatedAtMs": cached.updated_at_ms,
                        }),
                        error: None,
                    }));
                }
            }

            let online_res = match db.as_deref() {
                Some(cdb) => emby::get_home_bundle_and_persist(&srv, cdb).await,
                None => emby::get_home_bundle(&srv).await,
            };

            match online_res {
                Ok(bundle) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::HomeLoaded {
                        server_id: sid.clone(),
                        bundle,
                        from_cache: false,
                        error: None,
                    }));
                    if let Some(cdb) = db {
                        let _ = sync_mgr
                            .sync_library_incremental_with_bus(&srv, &cdb, None, false, throttle_ms, &bus)
                            .await;
                    }
                }
                Err(err) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::HomeLoaded {
                        server_id: sid,
                        bundle: Value::Null,
                        from_cache: false,
                        error: Some(err),
                    }));
                }
            }
        });
    }

    fn build_library_query(&self, start_index: usize) -> LibraryQuery {
        let st = &self.library_view;
        let include_item_types = if st.filter_mode == LibraryFilterMode::BoxSets {
            Some("BoxSet".to_string())
        } else {
            st.media_type_filter
                .as_emby_include_types()
                .map(str::to_string)
        };
        let filters = if st.favorites_only || st.filter_mode == LibraryFilterMode::Favorites {
            Some("IsFavorite".to_string())
        } else if st.filter_mode == LibraryFilterMode::Unplayed {
            Some("IsUnplayed".to_string())
        } else {
            None
        };
        let sort_by = st.sort_by.as_emby_sort_by().trim().to_string();
        LibraryQuery {
            parent_id: st.library_id.clone().filter(|s| !s.trim().is_empty()),
            search_term: st.search_term.clone().filter(|s| !s.trim().is_empty()),
            include_item_types,
            sort_by: (!sort_by.is_empty()).then_some(sort_by),
            sort_order: Some(st.sort_by.sort_order().to_string()),
            genres: st.genre.clone(),
            filters,
            years: st.year.clone(),
            person_ids: None,
            recursive: Some(true),
            start_index: Some(start_index as u32),
            limit: Some(60),
        }
    }

    fn refresh_unwatched_count(&self, server_id: &str) {
        let sid = server_id.to_string();
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let q = LibraryQuery {
                include_item_types: Some("Movie,Series".to_string()),
                filters: Some("IsUnplayed".to_string()),
                recursive: Some(true),
                start_index: Some(0),
                limit: Some(1),
                ..Default::default()
            };
            if let Some(ref cdb) = db {
                let db_c = cdb.clone();
                let sid_c = sid.clone();
                let q_c = q.clone();
                if let Ok(Ok(cached)) =
                    tokio::task::spawn_blocking(move || db_c.query_items_cached(&sid_c, &q_c))
                        .await
                {
                    if cached.synced_count > 0 {
                        bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "unwatched_count".into(),
                            payload: json!({
                                "serverId": sid,
                                "count": cached.total_record_count.max(0),
                            }),
                            error: None,
                        }));
                    }
                }
            }
            if let Ok(srv) = store.get_server(&sid) {
                if let Ok(val) = emby::get_items(&srv, &q).await {
                    if let Some(total) = val.get("TotalRecordCount").and_then(|v| v.as_u64()) {
                        bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "unwatched_count".into(),
                            payload: json!({
                                "serverId": sid,
                                "count": total,
                            }),
                            error: None,
                        }));
                    }
                }
            }
        });
    }

    fn fetch_library_genres(&self) {
        let scope = self.library_view.server_scope;
        let sid = self.library_view.server_id.clone();
        let pid = self.library_view.library_id.clone();
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            if scope == LibraryServerScope::AllServers {
                let servers: Vec<ServerProfile> = store
                    .inner
                    .lock()
                    .map(|c| {
                        c.servers
                            .iter()
                            .filter(|s| !s.access_token.trim().is_empty() && !s.user_id.trim().is_empty())
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let mut set = tokio::task::JoinSet::new();
                for srv in servers {
                    set.spawn(async move { emby::get_genres(&srv, None).await.unwrap_or_default() });
                }
                let mut merged = Vec::new();
                while let Some(res) = set.join_next().await {
                    if let Ok(g) = res {
                        merged.extend(g);
                    }
                }
                merged.sort();
                merged.dedup();
                bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "library_genres".into(),
                    payload: json!({ "serverId": "__all__", "genres": merged }),
                    error: None,
                }));
                return;
            }
            if let Some(ref cdb) = db {
                let db_c = cdb.clone();
                let sid_c = sid.clone();
                let pid_c = pid.clone();
                if let Ok(Ok(cached_g)) = tokio::task::spawn_blocking(move || {
                    db_c.get_genres_cached(&sid_c, pid_c.as_deref())
                })
                .await
                {
                    if !cached_g.is_empty() {
                        bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "library_genres".into(),
                            payload: json!({ "serverId": sid, "genres": cached_g }),
                            error: None,
                        }));
                    }
                }
            }
            if let Ok(srv) = store.get_server(&sid) {
                if let Ok(g) = emby::get_genres(&srv, pid.as_deref()).await {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: "library_genres".into(),
                        payload: json!({ "serverId": sid, "genres": g }),
                        error: None,
                    }));
                }
            }
        });
    }

    fn sort_merged_library_items(items: &mut [Value], sort_by: LibrarySortBy) {
        let sort_key = |v: &Value| -> String {
            v.get("SortName")
                .or_else(|| v.get("Name"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        };
        fn date_created(v: &Value) -> &str {
            v.get("DateCreated").and_then(|x| x.as_str()).unwrap_or("")
        }
        let premiere_key = |v: &Value| -> String {
            v.get("PremiereDate")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
                .or_else(|| {
                    v.get("ProductionYear")
                        .and_then(|x| x.as_u64())
                        .map(|y| format!("{y:04}-01-01"))
                })
                .unwrap_or_default()
        };
        let rating = |v: &Value| -> f64 {
            v.get("CommunityRating")
                .and_then(|x| x.as_f64())
                .unwrap_or(-1.0)
        };

        items.sort_by(|a, b| match sort_by {
            LibrarySortBy::SortName => sort_key(a).cmp(&sort_key(b)),
            LibrarySortBy::CommunityRating => rating(b)
                .partial_cmp(&rating(a))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| sort_key(a).cmp(&sort_key(b))),
            LibrarySortBy::PremiereDate => premiere_key(b)
                .cmp(&premiere_key(a))
                .then_with(|| sort_key(a).cmp(&sort_key(b))),
            LibrarySortBy::DateCreated | LibrarySortBy::BestMatch => date_created(b)
                .cmp(date_created(a))
                .then_with(|| sort_key(a).cmp(&sort_key(b))),
        });
    }

    fn fetch_library_items(&mut self, offset: usize, append: bool) {
        self.library_gen = self.library_gen.wrapping_add(1);
        let gen = self.library_gen;
        if append {
            self.library_view.loading_more = true;
        } else {
            self.library_view.loading = true;
            self.library_view.cache_exhausted = false;
        }
        let scope = self.library_view.server_scope;
        let sort_by = self.library_view.sort_by;
        let sid = self.library_view.server_id.clone();
        let q = self.build_library_query(offset);
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let bus = self.bus.clone();

        if scope == LibraryServerScope::AllServers {
            const ALL_SERVERS_PAGE_LIMIT: u32 = 40;
            if !append {
                self.all_server_pagination.reset();
            }
            let pagination_snapshot = self.all_server_pagination.clone();
            self.rt.spawn(async move {
                let servers: Vec<ServerProfile> = store
                    .inner
                    .lock()
                    .map(|c| {
                        c.servers
                            .iter()
                            .filter(|s| {
                                !s.access_token.trim().is_empty() && !s.user_id.trim().is_empty()
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                if servers.is_empty() {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                        request_tag: format!("lib:{gen}:err"),
                        server_id: "__all__".into(),
                        payload: Value::Null,
                        from_cache: false,
                        error: Some("No authenticated servers".into()),
                    }));
                    return;
                }

                let active_targets: Vec<(usize, ServerProfile, u32)> = servers
                    .into_iter()
                    .enumerate()
                    .filter_map(|(idx, srv)| {
                        pagination_snapshot
                            .next_cursor_for(&srv.id)
                            .map(|cursor| (idx, srv, cursor))
                    })
                    .collect();

                if active_targets.is_empty() {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                        request_tag: format!(
                            "lib:{gen}:{}",
                            if append { "append" } else { "replace" }
                        ),
                        server_id: "__all__".into(),
                        payload: json!({
                            "Items": [],
                            "TotalRecordCount": 0,
                            "perServerPages": [],
                        }),
                        from_cache: false,
                        error: None,
                    }));
                    return;
                }

                let mut set = tokio::task::JoinSet::new();
                for (idx, srv, srv_cursor) in active_targets {
                    let mut srv_q = q.clone();
                    srv_q.parent_id = None;
                    srv_q.start_index = Some(srv_cursor);
                    srv_q.limit = Some(ALL_SERVERS_PAGE_LIMIT);
                    set.spawn(async move {
                        let res = emby::get_items(&srv, &srv_q).await;
                        (idx, srv.id, srv.name, res)
                    });
                }

                let mut per_server = Vec::new();
                while let Some(joined) = set.join_next().await {
                    if let Ok(entry) = joined {
                        per_server.push(entry);
                    }
                }
                per_server.sort_by_key(|(idx, _, _, _)| *idx);

                let mut merged = Vec::new();
                let mut total_count = 0usize;
                let mut any_ok = false;
                let mut first_err: Option<String> = None;
                let mut per_server_pages = Vec::new();

                for (_, srv_id, srv_name, res) in per_server {
                    match res {
                        Ok(val) => {
                            any_ok = true;
                            let arr = val
                                .get("Items")
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            let raw_count = arr.len();
                            let cnt = val
                                .get("TotalRecordCount")
                                .and_then(|v| v.as_u64())
                                .map(|n| n as usize)
                                .unwrap_or(raw_count);
                            total_count = total_count.saturating_add(cnt);
                            per_server_pages.push(json!({
                                "serverId": srv_id,
                                "rawCount": raw_count,
                                "ok": true,
                            }));
                            for mut item in arr {
                                if let Some(obj) = item.as_object_mut() {
                                    obj.insert("_serverId".into(), json!(srv_id));
                                    obj.insert("_serverName".into(), json!(srv_name));
                                }
                                merged.push(item);
                            }
                        }
                        Err(e) => {
                            per_server_pages.push(json!({
                                "serverId": srv_id,
                                "rawCount": 0,
                                "ok": false,
                            }));
                            if first_err.is_none() {
                                first_err = Some(emby::redact_urls_and_sensitive(&e, &[]));
                            }
                        }
                    }
                }

                if !any_ok {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                        request_tag: format!("lib:{gen}:err"),
                        server_id: "__all__".into(),
                        payload: Value::Null,
                        from_cache: false,
                        error: first_err,
                    }));
                    return;
                }

                Self::sort_merged_library_items(&mut merged, sort_by);
                bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                    request_tag: format!(
                        "lib:{gen}:{}",
                        if append { "append" } else { "replace" }
                    ),
                    server_id: "__all__".into(),
                    payload: json!({
                        "Items": merged,
                        "TotalRecordCount": total_count,
                        "perServerPages": per_server_pages,
                        "partialError": first_err,
                    }),
                    from_cache: false,
                    error: None,
                }));
            });
            return;
        }

        self.rt.spawn(async move {
            if !append {
                if let Some(ref cdb) = db {
                    let db_c = cdb.clone();
                    let sid_c = sid.clone();
                    let q_c = q.clone();
                    if let Ok(Ok(cached)) =
                        tokio::task::spawn_blocking(move || db_c.query_items_cached(&sid_c, &q_c))
                            .await
                    {
                        if !cached.items.is_empty() {
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                                request_tag: format!("lib:{gen}:cache"),
                                server_id: sid.clone(),
                                payload: serde_json::to_value(&cached).unwrap_or(Value::Null),
                                from_cache: true,
                                error: None,
                            }));
                        }
                    }
                }
            }

            let Ok(srv) = store.get_server(&sid) else {
                bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                    request_tag: format!("lib:{gen}:err"),
                    server_id: sid,
                    payload: Value::Null,
                    from_cache: false,
                    error: Some("Server not found".into()),
                }));
                return;
            };
            let res = match db.as_deref() {
                Some(cdb) => emby::get_items_and_persist(&srv, &q, cdb).await,
                None => emby::get_items(&srv, &q).await,
            };

            match res {
                Ok(val) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                        request_tag: format!(
                            "lib:{gen}:{}",
                            if append { "append" } else { "replace" }
                        ),
                        server_id: sid,
                        payload: val,
                        from_cache: false,
                        error: None,
                    }));
                }
                Err(err) => {
                    if let Some(ref cdb) = db {
                        let db_c = cdb.clone();
                        let sid_c = sid.clone();
                        let q_c = q.clone();
                        if let Ok(Ok(cached)) = tokio::task::spawn_blocking(move || {
                            db_c.query_items_cached(&sid_c, &q_c)
                        })
                        .await
                        {
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                                request_tag: format!(
                                    "lib:{gen}:offline_{}",
                                    if append { "append" } else { "replace" }
                                ),
                                server_id: sid,
                                payload: serde_json::to_value(&cached).unwrap_or(Value::Null),
                                from_cache: true,
                                error: Some(err),
                            }));
                            return;
                        }
                    }
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::ItemsLoaded {
                        request_tag: format!("lib:{gen}:err"),
                        server_id: sid,
                        payload: Value::Null,
                        from_cache: false,
                        error: Some(err),
                    }));
                }
            }
        });
    }

    fn fetch_detail(&mut self, server_id: &str, item_id: &str) {
        self.detail_gen = self.detail_gen.wrapping_add(1);
        let gen = self.detail_gen;
        let sid = server_id.to_string();
        let iid = item_id.to_string();
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let bus = self.bus.clone();

        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                bus.emit(CoreEvent::ActionResult(CoreActionResult::DetailLoaded {
                    server_id: sid,
                    item_id: iid,
                    detail: None,
                    error: Some("Server not found".into()),
                }));
                return;
            };
            let detail_res = match db.as_deref() {
                Some(cdb) => emby::get_item_detail_with_fallback(&srv, &iid, cdb).await,
                None => emby::get_item_detail(&srv, &iid).await,
            };

            let Ok(mut detail) = detail_res else {
                bus.emit(CoreEvent::ActionResult(CoreActionResult::DetailLoaded {
                    server_id: sid,
                    item_id: iid,
                    detail: None,
                    error: detail_res.err(),
                }));
                return;
            };

            let itype = detail
                .pointer("/item/Type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();

            // Fetch episodes (Series/Episode) or BoxSet children + media segments
            if itype == "BoxSet" {
                let q = LibraryQuery {
                    parent_id: Some(iid.clone()),
                    recursive: Some(false),
                    limit: Some(100),
                    ..Default::default()
                };
                if let Ok(children) = emby::get_items(&srv, &q).await {
                    if let Some(obj) = detail.as_object_mut() {
                        obj.insert(
                            "boxsetChildren".into(),
                            children.get("Items").cloned().unwrap_or(json!([])),
                        );
                    }
                }
            } else if itype == "Series" || itype == "Episode" {
                let series_id = if itype == "Series" {
                    iid.clone()
                } else {
                    detail
                        .pointer("/item/SeriesId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                };
                let first_season_id = detail
                    .pointer("/item/SeasonId")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        detail
                            .pointer("/seasons/0/Id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                    });
                if !series_id.is_empty() {
                    if let Ok(ep_val) =
                        emby::get_episodes(&srv, &series_id, first_season_id.as_deref()).await
                    {
                        if let Some(obj) = detail.as_object_mut() {
                            obj.insert(
                                "episodes".into(),
                                ep_val.get("Items").cloned().unwrap_or(json!([])),
                            );
                            if let Some(sid_sel) = first_season_id {
                                obj.insert("selectedSeasonId".into(), json!(sid_sel));
                            }
                        }
                    }
                }
            }

            if let Ok(segs) = emby::get_media_segments(&srv, &iid).await {
                if let Some(obj) = detail.as_object_mut() {
                    obj.insert("mediaSegments".into(), json!(segs));
                }
            }

            if let Some(obj) = detail.as_object_mut() {
                obj.insert("detailGen".into(), json!(gen));
            }

            bus.emit(CoreEvent::ActionResult(CoreActionResult::DetailLoaded {
                server_id: sid,
                item_id: iid,
                detail: Some(detail),
                error: None,
            }));
        });
    }

    fn fetch_detail_season(&mut self, server_id: &str, series_id: &str, season_id: &str) {
        let sid = server_id.to_string();
        let ser_id = series_id.to_string();
        let sea_id = season_id.to_string();
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                return;
            };
            let res = emby::get_episodes(&srv, &ser_id, Some(&sea_id)).await;
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "detail_season_episodes".into(),
                payload: json!({
                    "serverId": sid,
                    "seasonId": sea_id,
                    "items": res.as_ref().ok().and_then(|v| v.get("Items")).cloned().unwrap_or(json!([])),
                }),
                error: res.err(),
            }));
        });
    }

    fn fetch_person(&mut self, server_id: &str, person_id: &str) {
        self.person_gen = self.person_gen.wrapping_add(1);
        let gen = self.person_gen;
        let sid = server_id.to_string();
        let pid = person_id.to_string();
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                return;
            };
            match emby::get_person(&srv, &pid).await {
                Ok(bundle) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: format!("person:{gen}"),
                        payload: json!({ "serverId": sid, "personId": pid, "bundle": bundle }),
                        error: None,
                    }));
                }
                Err(e) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: format!("person:{gen}"),
                        payload: Value::Null,
                        error: Some(e),
                    }));
                }
            }
        });
    }

    fn fetch_federated_home(&mut self) {
        self.federated_gen = self.federated_gen.wrapping_add(1);
        let gen = self.federated_gen;
        self.federated_view.loading = true;
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let servers = store
                .inner
                .lock()
                .map(|c| c.servers.clone())
                .unwrap_or_default();
            let (home, favs) = tokio::join!(
                emby::federated_home(&servers),
                emby::federated_favorites(&servers, 24),
            );
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: format!("fed_home:{gen}"),
                payload: json!({ "home": home, "favorites": favs }),
                error: None,
            }));
        });
    }

    fn fetch_federated_search(&mut self, query: &str) {
        self.federated_gen = self.federated_gen.wrapping_add(1);
        let gen = self.federated_gen;
        self.federated_view.loading = true;
        let q = query.trim().to_string();
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let servers = store
                .inner
                .lock()
                .map(|c| c.servers.clone())
                .unwrap_or_default();
            let res = emby::federated_search(&servers, &q, 24).await;
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: format!("fed_search:{gen}"),
                payload: json!({ "results": res }),
                error: None,
            }));
        });
    }

    // ==================== Playback Lifecycle ====================

    fn resolve_track_specs_from_detail(
        item: &Value,
        opts: &PendingPlayOptions,
    ) -> (Option<TrackSelectionSpec>, Option<TrackSelectionSpec>, Option<TrackSelectionSpec>) {
        let sources = item
            .get("MediaSources")
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        let source = opts
            .media_source_id
            .as_deref()
            .and_then(|id| sources.iter().find(|s| s.get("Id").and_then(|v| v.as_str()) == Some(id)))
            .or_else(|| sources.first());
        let streams = source
            .and_then(|s| s.get("MediaStreams"))
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);

        let make_audio_spec = |idx: i64| -> TrackSelectionSpec {
            let mut ordinal = 0u32;
            let mut matched = None;
            for st in streams {
                if st.get("Type").and_then(|v| v.as_str()) == Some("Audio") {
                    ordinal += 1;
                    if st.get("Index").and_then(|v| v.as_i64()) == Some(idx) {
                        matched = Some((ordinal, st));
                        break;
                    }
                }
            }
            if let Some((ord, st)) = matched {
                TrackSelectionSpec {
                    mode: "embedded".into(),
                    emby_stream_index: Some(idx),
                    ordinal: Some(ord),
                    language: st.get("Language").and_then(|v| v.as_str()).map(|s| s.to_string()),
                    title: st
                        .get("DisplayTitle")
                        .or_else(|| st.get("Title"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    url: None,
                }
            } else {
                TrackSelectionSpec {
                    mode: "embedded".into(),
                    emby_stream_index: Some(idx),
                    ..Default::default()
                }
            }
        };

        let make_sub_spec = |idx: i64| -> TrackSelectionSpec {
            if idx < 0 {
                return TrackSelectionSpec {
                    mode: "none".into(),
                    ..Default::default()
                };
            }
            if let Some((idx_dl, dl)) = opts
                .pre_downloaded_subtitles
                .iter()
                .enumerate()
                .find(|(i, _)| (9000 + *i as i64) == idx)
            {
                let _ = idx_dl;
                return TrackSelectionSpec {
                    mode: "external".into(),
                    emby_stream_index: Some(idx),
                    title: Some(dl.file_name.clone()),
                    url: Some(dl.local_path.clone()),
                    ..Default::default()
                };
            }
            let mut embedded_ord = 0u32;
            for st in streams {
                if st.get("Type").and_then(|v| v.as_str()) != Some("Subtitle") {
                    continue;
                }
                let is_ext = st.get("IsExternal").and_then(|v| v.as_bool()).unwrap_or(false)
                    || st.get("DeliveryMethod").and_then(|v| v.as_str()) == Some("External");
                if !is_ext {
                    embedded_ord += 1;
                }
                if st.get("Index").and_then(|v| v.as_i64()) == Some(idx) {
                    return TrackSelectionSpec {
                        mode: if is_ext { "external" } else { "embedded" }.into(),
                        emby_stream_index: Some(idx),
                        ordinal: if is_ext { None } else { Some(embedded_ord) },
                        language: st.get("Language").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        title: st
                            .get("DisplayTitle")
                            .or_else(|| st.get("Title"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string()),
                        url: None,
                    };
                }
            }
            TrackSelectionSpec {
                mode: "embedded".into(),
                emby_stream_index: Some(idx),
                ..Default::default()
            }
        };

        (
            opts.audio_index.map(make_audio_spec),
            opts.primary_sub_index.map(make_sub_spec),
            opts.secondary_sub_index.map(make_sub_spec),
        )
    }

    fn fetch_theater_season_episodes(&mut self, season_id: &str) {
        self.theater.episodes_drawer_open = true;
        let sid = self
            .playback_ctx
            .as_ref()
            .and_then(|c| c.server_id.clone())
            .or_else(|| (!self.theater.server_id.is_empty()).then(|| self.theater.server_id.clone()));
        let Some(sid) = sid else {
            return;
        };
        let series_id = self.theater.series_id.clone();
        if series_id.is_empty() {
            return;
        }
        let sea_id = season_id.to_string();
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                return;
            };
            let res = emby::get_episodes(&srv, &series_id, Some(&sea_id)).await;
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "theater_season_episodes".into(),
                payload: json!({
                    "seriesId": series_id,
                    "seasonId": sea_id,
                    "items": res.as_ref().ok().and_then(|v| v.get("Items")).cloned().unwrap_or(json!([])),
                }),
                error: res.err(),
            }));
        });
    }

    fn start_emby_playback(
        &mut self,
        server_id: &str,
        item_id: &str,
        opts: PendingPlayOptions,
    ) {
        self.playback_gen = self.playback_gen.wrapping_add(1);
        self.playback_switching = self.theater.active;
        let gen = self.playback_gen;
        let sid = server_id.to_string();
        let iid = item_id.to_string();
        let store = self.store.clone();
        let preload_cache = self.preload_cache.clone();
        let mpv = self.mpv.clone();
        let stream_proxy = self.stream_proxy.clone();
        let thumbnails = self.thumbnails.clone();
        let bus = self.bus.clone();
        let main_hwnd = self.main_hwnd;
        let mut settings = self.settings.clone();
        if should_force_popout_for_transparency(
            self.transparency_supported,
            self.mpv.can_use_inprocess_libmpv(),
            self.mpv.is_inprocess_libmpv_active(),
        ) {
            settings.popout_mpv = true;
        }
        let embedded = !(opts.force_popout.unwrap_or(settings.popout_mpv));

        self.push_toast(
            tr(
                self.lang,
                "正在解析媒体直链并启动内置 MPV…",
                "Preparing direct stream & launching MPV…",
            ),
            false,
        );

        self.rt.spawn(async move {
            let Ok(srv) = store.get_server(&sid) else {
                bus.emit(CoreEvent::Toast {
                    message: "Server not found".into(),
                    is_error: true,
                });
                return;
            };

            let detail_val = match emby::get_item_detail(&srv, &iid).await {
                Ok(v) => v,
                Err(e) => {
                    bus.emit(CoreEvent::Toast {
                        message: e,
                        is_error: true,
                    });
                    return;
                }
            };
            let item_val = detail_val
                .get("item")
                .cloned()
                .unwrap_or_else(|| detail_val.clone());
            let seasons = if opts.seasons.is_empty() {
                detail_val
                    .get("seasons")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default()
            } else {
                opts.seasons.clone()
            };

            let itype = item_val.get("Type").and_then(|v| v.as_str()).unwrap_or("");
            if itype == "Series" {
                let series_id = iid.clone();
                if let Ok(ep_val) = emby::get_episodes(&srv, &series_id, None).await {
                    let eps = ep_val
                        .get("Items")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let next_ep = eps
                        .iter()
                        .find(|e| {
                            !e.pointer("/UserData/Played")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false)
                        })
                        .or_else(|| eps.first())
                        .cloned();
                    if let Some(ep) = next_ep {
                        let ep_id = ep
                            .get("Id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        if !ep_id.is_empty() {
                            let ep_season_id = ep
                                .get("SeasonId")
                                .and_then(|v| v.as_str())
                                .map(str::to_string)
                                .or_else(|| {
                                    seasons
                                        .first()
                                        .and_then(|s| s.get("Id"))
                                        .and_then(|v| v.as_str())
                                        .map(str::to_string)
                                });
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: format!("redirect_play_episode:{gen}"),
                                payload: json!({
                                    "serverId": sid,
                                    "itemId": ep_id,
                                    "episodes": eps,
                                    "seasons": seasons,
                                    "selectedSeasonId": ep_season_id,
                                    "preserveEpisodesDrawer": opts.preserve_episodes_drawer,
                                    "loopFile": opts.loop_file,
                                    "startSeconds": opts.start_seconds,
                                }),
                                error: None,
                            }));
                            return;
                        }
                    }
                }
            }

            let selected_season_id = opts
                .selected_season_id
                .clone()
                .or_else(|| {
                    item_val
                        .get("SeasonId")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                })
                .or_else(|| {
                    seasons
                        .first()
                        .and_then(|s| s.get("Id"))
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                });

            let mut episodes = opts.episodes.clone();
            if episodes.is_empty() && itype == "Episode" {
                if let Some(series_id) = item_val.get("SeriesId").and_then(|v| v.as_str()) {
                    if let Ok(ep_val) =
                        emby::get_episodes(&srv, series_id, selected_season_id.as_deref()).await
                    {
                        episodes = ep_val
                            .get("Items")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                    }
                }
            }

            let start_sec = opts.start_seconds.unwrap_or_else(|| {
                item_val
                    .pointer("/UserData/PlaybackPositionTicks")
                    .and_then(|v| v.as_f64())
                    .map(|t| (t / 10_000_000.0).max(0.0))
                    .unwrap_or(0.0)
            });
            let start_ticks = (start_sec * 10_000_000.0).floor() as i64;

            let cached_plan =
                preload_cache.get_plan(&sid, &srv.url, &iid, opts.media_source_id.as_deref());
            let plan_res = if let Some(p) = cached_plan {
                Ok(p)
            } else {
                emby::get_playback_plan(&srv, &iid, opts.media_source_id.as_deref(), start_ticks)
                    .await
            };

            let plan = match plan_res {
                Ok(p) => p,
                Err(e) => {
                    bus.emit(CoreEvent::Toast {
                        message: e,
                        is_error: true,
                    });
                    return;
                }
            };

            let segs = if let Some(s) = preload_cache.get_segments(&sid, &srv.url, &iid) {
                s
            } else {
                emby::get_media_segments(&srv, &iid)
                    .await
                    .unwrap_or_default()
            };

            let Some(picked) = opts
                .media_source_id
                .as_deref()
                .and_then(|msid| plan.sources.iter().find(|s| s.media_source_id == msid))
                .or_else(|| plan.sources.first())
                .cloned()
            else {
                bus.emit(CoreEvent::Toast {
                    message: "No playable media source".into(),
                    is_error: true,
                });
                return;
            };

            let mut ext_subs = picked.external_subtitles.clone();
            for (idx, dl) in opts.pre_downloaded_subtitles.iter().enumerate() {
                let exists = ext_subs
                    .iter()
                    .any(|s| s.url.trim().eq_ignore_ascii_case(dl.local_path.trim()));
                if !exists {
                    ext_subs.push(ExternalSubtitleSpec {
                        index: 9000 + idx as i64,
                        language: String::new(),
                        display_title: dl.file_name.clone(),
                        codec: dl.format.clone(),
                        url: dl.local_path.clone(),
                        is_default: false,
                        is_forced: false,
                    });
                }
            }

            let (audio_sel, mut pri_sub_sel, mut sec_sub_sel) =
                Self::resolve_track_specs_from_detail(&item_val, &opts);

            for spec_opt in [&mut pri_sub_sel, &mut sec_sub_sel] {
                if let Some(spec) = spec_opt.as_mut() {
                    if spec.mode == "external" && spec.url.is_none() {
                        if let Some(eidx) = spec.emby_stream_index {
                            if let Some(found) = ext_subs.iter().find(|s| s.index == eidx) {
                                spec.url = Some(found.url.clone());
                            }
                        }
                    }
                }
            }

            let name = item_val
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("Media");
            let title = if itype == "Episode" {
                let sn = item_val
                    .get("SeriesName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let s = item_val
                    .get("ParentIndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                let e = item_val
                    .get("IndexNumber")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1);
                if sn.is_empty() {
                    format!("S{s:02}E{e:02} {name}")
                } else {
                    format!("{sn} · S{s:02}E{e:02} {name}")
                }
            } else {
                name.to_string()
            };

            let req = MpvPlayRequest {
                url: picked.stream_url.clone(),
                title: title.clone(),
                start_seconds: start_sec,
                embedded,
                loop_file: opts.loop_file,
                external_subtitles: ext_subs.clone(),
                resolved_headers_stripped: picked.resolved_headers_stripped,
                anime4k_preset: Some(settings.anime4k_preset.clone()),
                tone_mapping: Some(settings.tone_mapping.clone()),
                aspect_mode: Some(settings.aspect_mode.clone()),
                video_zoom: Some(settings.video_zoom),
                video_rotate: Some(settings.video_rotate),
                sub_font_size: Some(settings.sub_font_size),
                sub_pos: Some(settings.sub_pos),
                sub_font: Some(settings.sub_font.clone()),
                sub_bold: Some(settings.sub_bold),
                sub_border_size: Some(settings.sub_border_size),
                sub_shadow_offset: Some(settings.sub_shadow_offset),
                sub_ass_override: Some(settings.sub_ass_override.clone()),
                brightness: Some(settings.brightness),
                contrast: Some(settings.contrast),
                saturation: Some(settings.saturation),
                gamma: Some(settings.gamma),
                audio_selection: audio_sel,
                primary_sub_selection: pri_sub_sel,
                secondary_sub_selection: sec_sub_sel.clone(),
                secondary_sub_pos: Some(settings.secondary_sub_pos),
                secondary_sub_visibility: Some(
                    sec_sub_sel
                        .as_ref()
                        .map(|s| s.mode != "none")
                        .unwrap_or(false)
                        || settings.secondary_sub_enabled,
                ),
                secondary_sub_delay: Some(0.0),
                secondary_sub_font_size: Some(settings.secondary_sub_font_size),
                secondary_sub_ass_override: Some(settings.secondary_sub_ass_override.clone()),
                disk_cache_enabled: Some(settings.disk_cache_enabled),
                disk_cache_dir: Some(settings.disk_cache_dir.clone()),
                disk_cache_max_mb: Some(settings.disk_cache_max_mb),
                bluray_device: None,
            };

            if let Err(e) = mpv
                .start_and_play_with_proxy(
                    main_hwnd,
                    None,
                    Some(bus.clone()),
                    Some(&srv),
                    &settings,
                    req,
                    Some(&stream_proxy),
                )
                .await
            {
                bus.emit(CoreEvent::Toast {
                    message: e,
                    is_error: true,
                });
                return;
            }

            let dur_hint = item_val
                .get("RunTimeTicks")
                .and_then(|v| v.as_f64())
                .map(|t| t / 10_000_000.0)
                .filter(|&d| d > 0.0);
            let trickplay = item_val
                .get("MediaSources")
                .and_then(|v| v.as_array())
                .and_then(|arr| {
                    arr.iter().find(|s| {
                        s.get("Id").and_then(|v| v.as_str())
                            == Some(picked.media_source_id.as_str())
                    })
                })
                .and_then(|s| s.get("Trickplay").cloned())
                .or_else(|| item_val.get("Trickplay").cloned());

            let seek_plan = thumbnails
                .prepare_seek_preview(
                    &store,
                    PrepareSeekPreviewRequest {
                        server_id: Some(sid.clone()),
                        item_id: Some(iid.clone()),
                        media_source_id: Some(picked.media_source_id.clone()),
                        stream_url: Some(picked.stream_url.clone()),
                        duration_sec: dur_hint,
                        resolved_headers_stripped: Some(picked.resolved_headers_stripped),
                        trickplay,
                        bluray_device: None,
                    },
                )
                .await
                .ok();

            let _ = emby::report_playback(
                &srv,
                &PlaybackProgressPayload {
                    event: "start".into(),
                    item_id: iid.clone(),
                    media_source_id: picked.media_source_id.clone(),
                    play_session_id: picked.play_session_id.clone(),
                    position_ticks: start_ticks,
                    is_paused: false,
                    volume_level: settings.default_volume.round() as i32,
                },
            )
            .await;

            let _ = sync::record_watch_progress(
                &store,
                Self::make_watch_input(&sid, &item_val, start_sec),
            );

            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: format!("playback_started:{gen}"),
                payload: json!({
                    "serverId": sid,
                    "item": item_val,
                    "title": title,
                    "plan": plan,
                    "mediaSourceId": picked.media_source_id,
                    "playSessionId": picked.play_session_id,
                    "streamUrl": picked.stream_url,
                    "resolvedHeadersStripped": picked.resolved_headers_stripped,
                    "startSeconds": start_sec,
                    "embedded": embedded,
                    "episodes": episodes,
                    "seasons": seasons,
                    "selectedSeasonId": selected_season_id,
                    "preserveEpisodesDrawer": opts.preserve_episodes_drawer,
                    "segments": segs,
                    "seekPlan": seek_plan,
                    "expectedExtSubs": ext_subs.len(),
                    "explicitTrackSelection": opts.explicit_track_selection,
                    "preDownloadedSubtitles": opts.pre_downloaded_subtitles,
                    "loopFile": opts.loop_file,
                }),
                error: None,
            }));

            // Auto-match DanDanPlay danmaku when enabled
            if settings.danmaku_enabled {
                let dm_query = item_val
                    .get("SeriesName")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| item_val.get("Name").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let ep_num = if itype == "Episode" {
                    item_val
                        .get("IndexNumber")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32)
                } else {
                    None
                };
                if !dm_query.is_empty() {
                    if let Ok(matches) =
                        danmaku::search_dandanplay(&dm_query, ep_num, &srv.proxy_url).await
                    {
                        let comments = if let Some(first) = matches.first() {
                            danmaku::fetch_dandanplay_comments(first.episode_id, &srv.proxy_url)
                                .await
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "danmaku_auto_matched".into(),
                            payload: json!({
                                "matches": matches,
                                "items": comments,
                            }),
                            error: None,
                        }));
                    }
                }
            }
        });
    }

    fn start_local_playback(&mut self, inspection: LocalMediaInspection, force_popout: Option<bool>) {
        self.playback_gen = self.playback_gen.wrapping_add(1);
        self.playback_switching = self.theater.active;
        let gen = self.playback_gen;
        let mpv = self.mpv.clone();
        let stream_proxy = self.stream_proxy.clone();
        let thumbnails = self.thumbnails.clone();
        let store = self.store.clone();
        let bus = self.bus.clone();
        let main_hwnd = self.main_hwnd;
        let mut settings = self.settings.clone();
        if should_force_popout_for_transparency(
            self.transparency_supported,
            self.mpv.can_use_inprocess_libmpv(),
            self.mpv.is_inprocess_libmpv_active(),
        ) {
            settings.popout_mpv = true;
        }
        let embedded = !(force_popout.unwrap_or(settings.popout_mpv));

        self.rt.spawn(async move {
            let req = MpvPlayRequest {
                url: inspection.mpv_url.clone(),
                title: inspection.title.clone(),
                start_seconds: 0.0,
                embedded,
                loop_file: false,
                external_subtitles: Vec::new(),
                resolved_headers_stripped: false,
                anime4k_preset: Some(settings.anime4k_preset.clone()),
                tone_mapping: Some(settings.tone_mapping.clone()),
                aspect_mode: Some(settings.aspect_mode.clone()),
                video_zoom: Some(settings.video_zoom),
                video_rotate: Some(settings.video_rotate),
                sub_font_size: Some(settings.sub_font_size),
                sub_pos: Some(settings.sub_pos),
                sub_font: Some(settings.sub_font.clone()),
                sub_bold: Some(settings.sub_bold),
                sub_border_size: Some(settings.sub_border_size),
                sub_shadow_offset: Some(settings.sub_shadow_offset),
                sub_ass_override: Some(settings.sub_ass_override.clone()),
                brightness: Some(settings.brightness),
                contrast: Some(settings.contrast),
                saturation: Some(settings.saturation),
                gamma: Some(settings.gamma),
                secondary_sub_pos: Some(settings.secondary_sub_pos),
                secondary_sub_visibility: Some(settings.secondary_sub_enabled),
                secondary_sub_delay: Some(0.0),
                secondary_sub_font_size: Some(settings.secondary_sub_font_size),
                secondary_sub_ass_override: Some(settings.secondary_sub_ass_override.clone()),
                disk_cache_enabled: Some(settings.disk_cache_enabled),
                disk_cache_dir: Some(settings.disk_cache_dir.clone()),
                disk_cache_max_mb: Some(settings.disk_cache_max_mb),
                bluray_device: inspection.bluray_device.clone(),
                ..Default::default()
            };

            if let Err(e) = mpv
                .start_and_play_with_proxy(
                    main_hwnd,
                    None,
                    Some(bus.clone()),
                    None,
                    &settings,
                    req,
                    Some(&stream_proxy),
                )
                .await
            {
                bus.emit(CoreEvent::Toast {
                    message: e,
                    is_error: true,
                });
                return;
            }

            let seek_plan = thumbnails
                .prepare_seek_preview(
                    &store,
                    PrepareSeekPreviewRequest {
                        server_id: None,
                        item_id: Some(format!("local:{}", inspection.normalized_path)),
                        media_source_id: None,
                        stream_url: Some(inspection.mpv_url.clone()),
                        duration_sec: None,
                        resolved_headers_stripped: Some(false),
                        trickplay: None,
                        bluray_device: inspection.bluray_device.clone(),
                    },
                )
                .await
                .ok();

            let item_val = json!({
                "Id": format!("local:{}", inspection.normalized_path),
                "Name": inspection.title,
                "Type": "Video",
            });

            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: format!("playback_started:{gen}"),
                payload: json!({
                    "serverId": Value::Null,
                    "item": item_val,
                    "title": inspection.title,
                    "plan": Value::Null,
                    "mediaSourceId": "local-0",
                    "playSessionId": format!("local-{}", chrono::Utc::now().timestamp_millis()),
                    "streamUrl": inspection.mpv_url,
                    "resolvedHeadersStripped": false,
                    "blurayDevice": inspection.bluray_device,
                    "startSeconds": 0.0,
                    "embedded": embedded,
                    "episodes": [],
                    "segments": [],
                    "seekPlan": seek_plan,
                    "expectedExtSubs": 0,
                    "explicitTrackSelection": false,
                    "preDownloadedSubtitles": [],
                    "loopFile": false,
                }),
                error: None,
            }));
        });
    }

    fn make_watch_input(server_id: &str, item: &Value, pos_sec: f64) -> RecordWatchProgressInput {
        let dur = item
            .get("RunTimeTicks")
            .and_then(|v| v.as_f64())
            .map(|t| (t / 10_000_000.0).max(1.0))
            .unwrap_or(1.0);
        let pct = (pos_sec / dur * 100.0).clamp(0.0, 100.0);
        let pids = item.get("ProviderIds").and_then(|v| v.as_object());
        RecordWatchProgressInput {
            server_id: server_id.to_string(),
            item_id: item
                .get("Id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            item_name: item
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            series_name: item
                .get("SeriesName")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            season_number: item
                .get("ParentIndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            episode_number: item
                .get("IndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            tmdb_id: pids
                .and_then(|m| m.get("Tmdb").or_else(|| m.get("tmdb")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            imdb_id: pids
                .and_then(|m| m.get("Imdb").or_else(|| m.get("imdb")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            position_ticks: (pos_sec.max(0.0) * 10_000_000.0).round() as i64,
            played: pct >= 90.0,
            last_watched_at_ms: None,
        }
    }

    fn make_trakt_scrobble(item: &Value, action: &str, pos_sec: f64, dur_sec: f64) -> TraktScrobbleRequest {
        let dur = dur_sec.max(1.0);
        let pct = (pos_sec / dur * 100.0).clamp(0.0, 100.0);
        let pids = item.get("ProviderIds").and_then(|v| v.as_object());
        TraktScrobbleRequest {
            action: action.to_string(),
            title: item
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            year: item
                .get("ProductionYear")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            item_type: item
                .get("Type")
                .and_then(|v| v.as_str())
                .unwrap_or("Movie")
                .to_string(),
            series_name: item
                .get("SeriesName")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            season_number: item
                .get("ParentIndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            episode_number: item
                .get("IndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            tmdb_id: pids
                .and_then(|m| m.get("Tmdb").or_else(|| m.get("tmdb")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            imdb_id: pids
                .and_then(|m| m.get("Imdb").or_else(|| m.get("imdb")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            progress_percent: pct,
        }
    }

    fn exit_player(&mut self, ctx: &egui::Context) {
        if !self.theater.active {
            return;
        }
        ctx.data_mut(|d| {
            d.remove::<f64>(Id::unique("theater_test_hover_fraction"));
            d.remove::<f64>(Id::unique("theater_timeline_scrub_sec"));
        });

        if let Some(hwnd) = self.main_hwnd {
            if self.theater.is_fullscreen {
                window_chrome::set_fullscreen(hwnd, false);
            }
            if self.theater.is_pip {
                window_chrome::set_pip(hwnd, false);
                ctx.send_viewport_cmd_to(
                    ViewportId::ROOT,
                    ViewportCommand::MinInnerSize(vec2(960.0, 620.0)),
                );
            }
            if self.theater.always_on_top {
                window_chrome::set_always_on_top(hwnd, false);
            }
            if let Some(ov) = self.overlay_hwnd.take() {
                overlay_sync::unbind_overlay(hwnd, ov);
            }
        }

        let cur_snap = self.mpv.get_state();
        let pos_sec = cur_snap.time_pos.max(self.theater.mpv_state.time_pos);
        let dur_sec = cur_snap.duration.max(self.theater.mpv_state.duration).max(1.0);

        if let Some(pctx) = self.playback_ctx.take() {
            if let Some(sid) = pctx.server_id.clone() {
                let store = self.store.clone();
                let item = pctx.item.clone();
                let msid = pctx.media_source_id.clone();
                let psid = pctx.play_session_id.clone();
                let vol = cur_snap.volume.round() as i32;
                let auto_sync_wd = self.webdav_config.auto_sync_watch;
                let trakt_scrobble = pctx.trakt_started && self.trakt_status.connected && self.trakt_status.auto_scrobble;
                self.rt.spawn(async move {
                    if let Ok(srv) = store.get_server(&sid) {
                        let _ = emby::report_playback(
                            &srv,
                            &PlaybackProgressPayload {
                                event: "stopped".into(),
                                item_id: item
                                    .get("Id")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                media_source_id: msid,
                                play_session_id: psid,
                                position_ticks: (pos_sec.max(0.0) * 10_000_000.0).round() as i64,
                                is_paused: true,
                                volume_level: vol,
                            },
                        )
                        .await;
                    }
                    let _ = sync::record_watch_progress(
                        &store,
                        Self::make_watch_input(&sid, &item, pos_sec),
                    );
                    if auto_sync_wd {
                        let _ = sync::sync_watch_history(&store, Some(&sid)).await;
                    }
                    if trakt_scrobble {
                        let req = Self::make_trakt_scrobble(&item, "stop", pos_sec, dur_sec);
                        let _ = sync::trakt_scrobble(&store, &req).await;
                    }
                });
            }
        }

        if let Some(skey) = self.theater.seek_preview.session_key.take() {
            self.thumbnails.cancel_session(&skey);
        }

        self.theater = TheaterPlayerState::default();

        let mpv = self.mpv.clone();
        let sp = self.stream_proxy.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            mpv.stop_with_bus(Some(&bus), None);
            sp.stop_session().await;
        });

        if let Some(sid) = self.active_server_id.clone() {
            self.load_home_for_server(&sid, true);
        }
    }

    fn tick_playback_lifecycle(&mut self) {
        let Some(ref mut pctx) = self.playback_ctx else {
            return;
        };
        if !self.theater.active {
            return;
        }
        let snap = &self.theater.mpv_state;
        if !snap.running {
            return;
        }

        // 1. Restore per-series audio/sub track prefs once tracks settle
        if !pctx.applied_series_prefs
            && !pctx.explicit_track_selection
            && pctx.mpv_loaded
            && !snap.track_list.is_empty()
        {
            let loaded_ext = snap
                .track_list
                .iter()
                .filter(|t| {
                    t.get("type").and_then(|v| v.as_str()) == Some("sub")
                        && t.get("external").and_then(|v| v.as_bool()) == Some(true)
                })
                .count();
            if loaded_ext >= pctx.expected_external_subs || snap.time_pos > 1.2 {
                pctx.applied_series_prefs = true;
                if let Some(prefs) = self.series_prefs.get(&self.theater.series_id).cloned() {
                    let mpv = self.mpv.clone();
                    let tracks = snap.track_list.clone();
                    self.rt.spawn(async move {
                        let audios: Vec<&Value> = tracks
                            .iter()
                            .filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("audio"))
                            .collect();
                        if let Some(matched) = Self::match_track(
                            &audios,
                            prefs.preferred_audio_lang.as_deref(),
                            prefs.preferred_audio_title.as_deref(),
                        ) {
                            if matched.get("selected").and_then(|v| v.as_bool()) != Some(true) {
                                if let Some(id) = matched.get("id").and_then(|v| v.as_i64()) {
                                    let _ = mpv.send_raw_command(json!({ "command": ["set_property", "aid", id] }));
                                }
                            }
                        }

                        if prefs.sub_disabled == Some(true) {
                            let _ = mpv.send_raw_command(json!({ "command": ["set_property", "sid", "no"] }));
                        } else {
                            let subs: Vec<&Value> = tracks
                                .iter()
                                .filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("sub"))
                                .collect();
                            if let Some(matched) = Self::match_track(
                                &subs,
                                prefs.preferred_sub_lang.as_deref(),
                                prefs.preferred_sub_title.as_deref(),
                            ) {
                                if matched.get("selected").and_then(|v| v.as_bool()) != Some(true) {
                                    if let Some(id) = matched.get("id").and_then(|v| v.as_i64()) {
                                        let _ = mpv.send_raw_command(json!({ "command": ["set_property", "sid", id] }));
                                    }
                                }
                            }
                        }
                    });
                }
            }
        }

        // 2. 15s Emby Progress Reporting + Local Watch Progress
        if let Some(ref sid) = pctx.server_id {
            if pctx.last_progress_report_at.elapsed() >= Duration::from_secs(15) && snap.time_pos > 0.0 {
                pctx.last_progress_report_at = Instant::now();
                let sid_c = sid.clone();
                let store = self.store.clone();
                let item = pctx.item.clone();
                let msid = pctx.media_source_id.clone();
                let psid = pctx.play_session_id.clone();
                let pos = snap.time_pos;
                let paused = snap.pause;
                let vol = snap.volume.round() as i32;
                self.rt.spawn(async move {
                    if let Ok(srv) = store.get_server(&sid_c) {
                        let _ = emby::report_playback(
                            &srv,
                            &PlaybackProgressPayload {
                                event: "progress".into(),
                                item_id: item
                                    .get("Id")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string(),
                                media_source_id: msid,
                                play_session_id: psid,
                                position_ticks: (pos.max(0.0) * 10_000_000.0).round() as i64,
                                is_paused: paused,
                                volume_level: vol,
                            },
                        )
                        .await;
                    }
                    let _ = sync::record_watch_progress(
                        &store,
                        Self::make_watch_input(&sid_c, &item, pos),
                    );
                });
            }

            // 3. Trakt Scrobble start / pause / resume
            if self.trakt_status.connected && self.trakt_status.auto_scrobble && snap.duration > 0.0 {
                if !pctx.trakt_started {
                    pctx.trakt_started = true;
                    pctx.last_trakt_pause = Some(snap.pause);
                    let req = Self::make_trakt_scrobble(&pctx.item, "start", snap.time_pos, snap.duration);
                    let store = self.store.clone();
                    self.rt.spawn(async move {
                        let _ = sync::trakt_scrobble(&store, &req).await;
                    });
                } else if pctx.last_trakt_pause != Some(snap.pause) {
                    pctx.last_trakt_pause = Some(snap.pause);
                    let action_str = if snap.pause { "pause" } else { "start" };
                    let req = Self::make_trakt_scrobble(&pctx.item, action_str, snap.time_pos, snap.duration);
                    let store = self.store.clone();
                    self.rt.spawn(async move {
                        let _ = sync::trakt_scrobble(&store, &req).await;
                    });
                }
            }

            // 4. Next Episode Preloading
            if self.settings.next_episode_preload && snap.duration > 0.0 && !self.theater.episodes.is_empty() {
                if let Some(cur_idx) = self
                    .theater
                    .episodes
                    .iter()
                    .position(|e| e.get("Id").and_then(|v| v.as_str()) == Some(self.theater.item_id.as_str()))
                {
                    if let Some(next_ep) = self.theater.episodes.get(cur_idx + 1) {
                        if let Some(next_id) = next_ep.get("Id").and_then(|v| v.as_str()) {
                            if pctx.preloaded_next_ep_id.as_deref() != Some(next_id) {
                                pctx.preloaded_next_ep_id = Some(next_id.to_string());
                                let sid_c = sid.clone();
                                let next_id_owned = next_id.to_string();
                                let store = self.store.clone();
                                let cache = self.preload_cache.clone();
                                self.rt.spawn(async move {
                                    if let Ok(srv) = store.get_server(&sid_c) {
                                        let _ = emby::preload_next_episode(&cache, &srv, &next_id_owned).await;
                                    }
                                });
                            }
                        }
                    }
                }
            }
        }

        // 5. Once-per-segment auto-skip Intro / Outro
        if snap.duration > 0.0 {
            let cur_t = snap.time_pos;
            let dur = snap.duration;
            let series_pref = self.series_prefs.get(&self.theater.series_id);

            let mut intro_seg = self
                .theater
                .media_segments
                .iter()
                .find(|s| {
                    (s.segment_type == "Intro" || s.segment_type == "Recap")
                        && cur_t >= (s.start_seconds - 0.5).max(0.0)
                        && cur_t < s.end_seconds - 0.8
                })
                .cloned();
            if intro_seg.is_none() && self.settings.auto_skip_intro {
                let fallback_sec = series_pref
                    .and_then(|p| p.intro_skip_sec)
                    .unwrap_or(self.settings.skip_intro_sec);
                let is_ep = pctx.item.get("Type").and_then(|v| v.as_str()) == Some("Episode");
                if is_ep && fallback_sec > 10 && dur > fallback_sec as f64 + 30.0 && cur_t < fallback_sec as f64 - 0.8 {
                    intro_seg = Some(MediaSegment {
                        id: "auto-intro".into(),
                        segment_type: "Intro".into(),
                        start_seconds: 0.0,
                        end_seconds: fallback_sec as f64,
                    });
                }
            }

            if self.settings.auto_skip_intro {
                if let Some(seg) = intro_seg {
                    let key = format!("intro:{}:{}", self.theater.item_id, seg.id);
                    if self.theater.skipped_segment_keys.insert(key) {
                        let target = seg.end_seconds;
                        let _ = self
                            .mpv
                            .send_raw_command(json!({ "command": ["seek", target, "absolute"] }));
                        self.theater.intro_toast_text = Some(
                            tr(self.lang, "已自动跳过片头", "Auto-skipped intro").to_string(),
                        );
                    }
                }
            }

            if self.settings.auto_skip_outro {
                let mut outro_seg = self
                    .theater
                    .media_segments
                    .iter()
                    .find(|s| {
                        s.segment_type == "Outro"
                            && cur_t >= (s.start_seconds - 0.5).max(0.0)
                            && cur_t < s.end_seconds - 0.5
                    })
                    .cloned();
                if outro_seg.is_none() {
                    let fallback_outro = series_pref
                        .and_then(|p| p.outro_skip_sec)
                        .unwrap_or(self.settings.skip_outro_sec);
                    if fallback_outro > 10 && dur > fallback_outro as f64 + 30.0 {
                        let start = (dur - fallback_outro as f64).max(0.0);
                        if cur_t >= start - 0.5 && cur_t < dur - 0.5 {
                            outro_seg = Some(MediaSegment {
                                id: "auto-outro".into(),
                                segment_type: "Outro".into(),
                                start_seconds: start,
                                end_seconds: dur,
                            });
                        }
                    }
                }
                if let Some(seg) = outro_seg {
                    let key = format!("outro:{}:{}", self.theater.item_id, seg.id);
                    if self.theater.skipped_segment_keys.insert(key) {
                        if let Some(cur_idx) = self.theater.episodes.iter().position(|e| {
                            e.get("Id").and_then(|v| v.as_str()) == Some(self.theater.item_id.as_str())
                        }) {
                            if let Some(next_ep) = self.theater.episodes.get(cur_idx + 1) {
                                if let (Some(sid), Some(next_id)) = (
                                    pctx.server_id.clone(),
                                    next_ep.get("Id").and_then(|v| v.as_str()).map(str::to_string),
                                ) {
                                    self.start_emby_playback(
                                        &sid,
                                        &next_id,
                                        PendingPlayOptions {
                                            episodes: self.theater.episodes.clone(),
                                            seasons: self.theater.seasons.clone(),
                                            selected_season_id: self
                                                .theater
                                                .selected_season_id
                                                .clone(),
                                            preserve_episodes_drawer: self
                                                .theater
                                                .episodes_drawer_open,
                                            ..Default::default()
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn match_track<'a>(
        tracks: &[&'a Value],
        pref_lang: Option<&str>,
        pref_title: Option<&str>,
    ) -> Option<&'a Value> {
        let l_norm = pref_lang.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
        let t_norm = pref_title.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty());
        if let Some(ref tn) = t_norm {
            if let Some(hit) = tracks.iter().find(|t| {
                t.get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_ascii_lowercase() == *tn)
                    .unwrap_or(false)
            }) {
                return Some(hit);
            }
        }
        if let Some(ref ln) = l_norm {
            if let Some(hit) = tracks.iter().find(|t| {
                t.get("lang")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_ascii_lowercase() == *ln)
                    .unwrap_or(false)
            }) {
                return Some(hit);
            }
        }
        None
    }

    // ==================== Event Drain ====================

    fn drain_core_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                CoreEvent::TextureDecoded {
                    key,
                    width,
                    height,
                    rgba,
                    byte_size,
                } => {
                    if width == 0 || height == 0 {
                        self.textures.mark_failed(&key);
                    } else {
                        self.pending_uploads.push_back(PendingTextureUpload {
                            key,
                            width,
                            height,
                            rgba,
                            byte_size,
                        });
                    }
                }
                CoreEvent::Toast { message, is_error } => {
                    if is_error {
                        self.playback_switching = false;
                    }
                    self.push_toast(message, is_error);
                }
                CoreEvent::CatalogSyncProgress(st) => {
                    if self.active_server_id.as_deref() == Some(st.server_id.as_str()) {
                        self.sync_progress = Some(st);
                    }
                }
                CoreEvent::MpvState(snap) => {
                    self.theater.mpv_state = snap;
                    self.tick_playback_lifecycle();
                }
                CoreEvent::MpvLoaded => {
                    if let Some(ref mut pctx) = self.playback_ctx {
                        pctx.mpv_loaded = true;
                    }
                    self.tick_playback_lifecycle();
                }
                CoreEvent::MpvEof => {
                    if self.theater.active && self.settings.auto_play_next {
                        if let Some(cur_idx) = self.theater.episodes.iter().position(|e| {
                            e.get("Id").and_then(|v| v.as_str()) == Some(self.theater.item_id.as_str())
                        }) {
                            if let Some(next_ep) = self.theater.episodes.get(cur_idx + 1) {
                                if let (Some(sid), Some(next_id)) = (
                                    self.playback_ctx.as_ref().and_then(|c| c.server_id.clone()),
                                    next_ep.get("Id").and_then(|v| v.as_str()).map(str::to_string),
                                ) {
                                    self.start_emby_playback(
                                        &sid,
                                        &next_id,
                                        PendingPlayOptions {
                                            episodes: self.theater.episodes.clone(),
                                            seasons: self.theater.seasons.clone(),
                                            selected_season_id: self
                                                .theater
                                                .selected_season_id
                                                .clone(),
                                            preserve_episodes_drawer: self
                                                .theater
                                                .episodes_drawer_open,
                                            ..Default::default()
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
                CoreEvent::MpvError(msg) => {
                    self.playback_switching = false;
                    self.push_toast(msg, true);
                }
                CoreEvent::MpvStopped => {
                    // Only exit if not currently restarting for episode switch
                    if self.theater.active
                        && !self.theater.mpv_state.running
                        && !self.playback_switching
                    {
                        self.exit_player(ctx);
                    }
                }
                CoreEvent::ActionResult(res) => self.handle_action_result(ctx, res),
            }
        }
    }

    fn handle_action_result(&mut self, ctx: &egui::Context, res: CoreActionResult) {
        match res {
            CoreActionResult::HomeLoaded {
                server_id,
                bundle,
                from_cache: _,
                error,
            } => {
                if self.active_server_id.as_deref() != Some(server_id.as_str()) {
                    return;
                }
                self.home_loading = false;
                if let Some(err) = error {
                    if self.home_bundle.is_some() {
                        self.home_offline = true;
                    } else {
                        self.push_toast(err, true);
                    }
                } else {
                    self.home_offline = false;
                    self.views = bundle
                        .get("views")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.home_bundle = Some(CachedHomePayload {
                        bundle,
                        updated_at_ms: chrono::Utc::now().timestamp_millis(),
                        from_cache: false,
                    });
                    self.refresh_unwatched_count(&server_id);
                    self.working_set_trim_due = Some(Instant::now() + Duration::from_millis(450));
                    ctx.request_repaint_after(Duration::from_millis(450));
                }
            }
            CoreActionResult::ItemsLoaded {
                request_tag,
                server_id,
                payload,
                from_cache,
                error,
            } => {
                let is_all_scope =
                    self.library_view.server_scope == LibraryServerScope::AllServers;
                if is_all_scope {
                    if server_id != "__all__" {
                        return;
                    }
                } else if self.library_view.server_id != server_id {
                    return;
                }
                let expected_prefix = format!("lib:{}:", self.library_gen);
                if !request_tag.starts_with(&expected_prefix) {
                    return;
                }
                self.library_view.loading = false;
                self.library_view.loading_more = false;
                if let Some(err) = error {
                    if from_cache {
                        self.library_view.offline = true;
                    } else {
                        self.library_view.error = Some(err);
                        return;
                    }
                } else if !from_cache {
                    self.library_view.offline = false;
                    self.library_view.error = None;
                }

                let items = payload
                    .get("Items")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let total = payload
                    .get("TotalRecordCount")
                    .and_then(|v| v.as_u64())
                    .map(|n| n as usize)
                    .unwrap_or(items.len());
                if !is_all_scope {
                    self.library_view.total_count = total;
                }

                if !is_all_scope
                    && self.active_server_id.as_deref() == Some(server_id.as_str())
                    && self.library_view.filter_mode == LibraryFilterMode::Unplayed
                    && self.library_view.library_id.is_none()
                    && self.library_view.search_term.is_none()
                    && self.library_view.genre.is_none()
                    && self.library_view.year.is_none()
                    && self.library_view.media_type_filter == crate::ui::library_view::LibraryTypeFilter::All
                {
                    self.unwatched_count = Some(total);
                }

                if is_all_scope {
                    if let Some(pages) = payload.get("perServerPages").and_then(|v| v.as_array()) {
                        for p in pages {
                            if let Some(sid) = p.get("serverId").and_then(|v| v.as_str()) {
                                let raw_count = p
                                    .get("rawCount")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0) as usize;
                                let ok = p.get("ok").and_then(|v| v.as_bool()).unwrap_or(true);
                                self.all_server_pagination.apply_page_result(
                                    sid,
                                    40,
                                    raw_count,
                                    ok,
                                );
                            }
                        }
                    }

                    if request_tag.ends_with("append") {
                        let mut seen: HashSet<(String, String)> = self
                            .library_view
                            .items
                            .iter()
                            .filter_map(|it| {
                                let s = it
                                    .get("_serverId")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let id = it.get("Id").and_then(|v| v.as_str())?.to_string();
                                Some((s, id))
                            })
                            .collect();
                        for it in items {
                            let s = it
                                .get("_serverId")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let id = it
                                .get("Id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            if !id.is_empty() && seen.insert((s, id)) {
                                self.library_view.items.push(it);
                            }
                        }
                        Self::sort_merged_library_items(
                            &mut self.library_view.items,
                            self.library_view.sort_by,
                        );
                    } else {
                        self.library_view.items = items;
                        self.library_view.total_count = total;
                    }

                    let all_exhausted = self.all_server_pagination.all_exhausted(
                        self.servers
                            .iter()
                            .filter(|s| s.authenticated)
                            .map(|s| s.id.as_str()),
                    );
                    self.library_view.cache_exhausted = all_exhausted;
                    if all_exhausted {
                        self.library_view.total_count = self.library_view.items.len();
                    } else {
                        self.library_view.total_count = self
                            .library_view
                            .total_count
                            .max(self.library_view.items.len().saturating_add(1));
                    }

                    if let Some(partial_err) = payload
                        .get("partialError")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        self.library_view.error = Some(match self.lang {
                            UiLang::Zh => format!("部分服务器查询失败: {partial_err}"),
                            UiLang::En => format!("Partial server error: {partial_err}"),
                        });
                    }
                } else if request_tag.ends_with("append") {
                    if items.is_empty() && from_cache {
                        self.library_view.cache_exhausted = true;
                    }
                    self.library_view.items.extend(items);
                } else {
                    self.library_view.items = items;
                }
            }
            CoreActionResult::DetailLoaded {
                server_id,
                item_id,
                detail,
                error,
            } => {
                if self.detail_view.server_id != server_id || self.detail_view.item_id != item_id {
                    return;
                }
                self.detail_view.loading = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                    return;
                }
                if let Some(d) = detail {
                    self.detail_view.offline = d
                        .get("fromCache")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    self.detail_view.item = d.get("item").cloned();
                    self.detail_view.seasons = d
                        .get("seasons")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.detail_view.similar_items = d
                        .get("similar")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.detail_view.episodes = d
                        .get("episodes")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.detail_view.boxset_children = d
                        .get("boxsetChildren")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.detail_view.selected_season_id = d
                        .get("selectedSeasonId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    if let Some(segs) = d.get("mediaSegments") {
                        self.detail_view.media_segments =
                            serde_json::from_value(segs.clone()).unwrap_or_default();
                    }
                    // Restore remembered series prefs onto DetailView selectors
                    let series_id = self
                        .detail_view
                        .item
                        .as_ref()
                        .and_then(|it| {
                            if it.get("Type").and_then(|v| v.as_str()) == Some("Series") {
                                it.get("Id").and_then(|v| v.as_str()).map(str::to_string)
                            } else {
                                it.get("SeriesId").and_then(|v| v.as_str()).map(str::to_string)
                            }
                        });
                    if let Some(sid_key) = series_id {
                        if let Some(sp) = self.series_prefs.get(&sid_key) {
                            let streams = self
                                .detail_view
                                .item
                                .as_ref()
                                .and_then(|it| it.get("MediaSources"))
                                .and_then(|v| v.as_array())
                                .and_then(|a| a.first())
                                .and_then(|s| s.get("MediaStreams"))
                                .and_then(|v| v.as_array())
                                .cloned()
                                .unwrap_or_default();
                            if let Some(ref lang) = sp.preferred_audio_lang {
                                if let Some(st) = streams.iter().find(|s| {
                                    s.get("Type").and_then(|v| v.as_str()) == Some("Audio")
                                        && s.get("Language")
                                            .and_then(|v| v.as_str())
                                            .map(|l| l.eq_ignore_ascii_case(lang))
                                            .unwrap_or(false)
                                }) {
                                    self.detail_view.selected_audio_index =
                                        st.get("Index").and_then(|v| v.as_i64());
                                }
                            }
                            if sp.sub_disabled == Some(true) {
                                self.detail_view.selected_primary_sub_index = Some(-1);
                            } else if let Some(ref lang) = sp.preferred_sub_lang {
                                if let Some(st) = streams.iter().find(|s| {
                                    s.get("Type").and_then(|v| v.as_str()) == Some("Subtitle")
                                        && s.get("Language")
                                            .and_then(|v| v.as_str())
                                            .map(|l| l.eq_ignore_ascii_case(lang))
                                            .unwrap_or(false)
                                }) {
                                    self.detail_view.selected_primary_sub_index =
                                        st.get("Index").and_then(|v| v.as_i64());
                                }
                            }
                        }
                    }
                }
            }
            CoreActionResult::Generic {
                tag,
                payload,
                error,
            } => {
                self.handle_generic_result(ctx, &tag, payload, error);
            }
        }
    }

    fn handle_generic_result(
        &mut self,
        _ctx: &egui::Context,
        tag: &str,
        payload: Value,
        error: Option<String>,
    ) {
        if tag.starts_with("home_cache:") {
            if self.home_bundle.is_none() {
                if let (Some(sid), Some(bundle)) = (
                    payload.get("serverId").and_then(|v| v.as_str()),
                    payload.get("bundle"),
                ) {
                    if self.active_server_id.as_deref() == Some(sid) {
                        self.views = bundle
                            .get("views")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        self.home_bundle = Some(CachedHomePayload {
                            bundle: bundle.clone(),
                            updated_at_ms: payload
                                .get("updatedAtMs")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(0),
                            from_cache: true,
                        });
                        self.home_loading = false;
                    }
                }
            }
            return;
        }

        match tag {
            "latency_probed" => {
                self.probing_latency = false;
                let sid = payload.get("serverId").and_then(|v| v.as_str()).unwrap_or("");
                if self.active_server_id.as_deref() == Some(sid) {
                    if self.test_ping_locked && std::env::var_os("NERV_NATIVE_TEST_HTTP").is_some()
                    {
                        self.active_ping_ms = self.test_ping_override;
                    } else {
                        self.test_ping_override = None;
                        let results: Vec<LineLatencyResult> = serde_json::from_value(
                            payload.get("results").cloned().unwrap_or(json!([])),
                        )
                        .unwrap_or_default();
                        let active_url = self.active_server().map(|s| normalize_url_key(&s.url));
                        let matched = active_url.as_deref().and_then(|u| {
                            results
                                .iter()
                                .find(|r| r.ok && normalize_url_key(&r.url) == u)
                        });
                        let best = matched.or_else(|| results.iter().find(|r| r.ok));
                        self.active_ping_ms = best.map(|r| r.latency_ms as u32);
                    }
                }
            }
            "route_switch_tested" => {
                self.topbar_route_switch.testing = false;
                self.theater.route_switch.testing = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(res) = serde_json::from_value::<Vec<LineLatencyResult>>(payload) {
                    self.topbar_route_switch.results = res.clone();
                    self.theater.route_switch.results = res;
                }
            }
            "server_switched_line" => {
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(updated) = serde_json::from_value::<PublicServerProfile>(payload) {
                    let updated_id = updated.id.clone();
                    let updated_url = updated.url.clone();
                    if let Some(pos) = self.servers.iter().position(|s| s.id == updated_id) {
                        self.servers[pos] = updated;
                    }
                    self.push_toast(
                        format!(
                            "{} {}",
                            tr(self.lang, "已切换线路至", "Switched route to"),
                            redact_sensitive(&updated_url)
                        ),
                        false,
                    );
                    if self.theater.active && self.theater.server_id == updated_id {
                        let cur_pos = self.theater.mpv_state.time_pos;
                        let item_id = self.theater.item_id.clone();
                        let eps = self.theater.episodes.clone();
                        let seasons = self.theater.seasons.clone();
                        let selected_season_id = self.theater.selected_season_id.clone();
                        let preserve_drawer = self.theater.episodes_drawer_open;
                        let msid = self
                            .playback_ctx
                            .as_ref()
                            .map(|c| c.media_source_id.clone());
                        let loop_file = self.playback_ctx.as_ref().map(|c| c.loop_file).unwrap_or(false);
                        self.start_emby_playback(
                            &updated_id,
                            &item_id,
                            PendingPlayOptions {
                                media_source_id: msid,
                                start_seconds: Some(cur_pos),
                                episodes: eps,
                                seasons,
                                selected_season_id,
                                preserve_episodes_drawer: preserve_drawer,
                                loop_file,
                                ..Default::default()
                            },
                        );
                    } else if self.active_server_id.as_deref() == Some(updated_id.as_str()) {
                        self.load_home_for_server(&updated_id, true);
                        self.probe_server_latency(&updated_id);
                    }
                }
            }
            "server_probe" | "server_probe_page" => {
                let target = if tag == "server_probe_page" {
                    &mut self.add_server_page
                } else {
                    &mut self.server_dialog
                };
                target.testing = false;
                if let Some(err) = error {
                    target.error_msg = Some(err);
                } else if let Ok(info) = serde_json::from_value::<PublicServerInfo>(payload) {
                    if target.name.trim().is_empty() && !info.server_name.is_empty() {
                        target.name = info.server_name.clone();
                    }
                    let ver = if info.version.is_empty() {
                        String::new()
                    } else {
                        format!(" (v{})", info.version)
                    };
                    target.probe_msg = Some(format!(
                        "{}: {}{}",
                        tr(self.lang, "连通成功", "Connected"),
                        info.server_name,
                        ver
                    ));
                }
            }
            "server_test_routes" | "server_test_routes_page" => {
                let target = if tag == "server_test_routes_page" {
                    &mut self.add_server_page
                } else {
                    &mut self.server_dialog
                };
                target.testing_lines = false;
                if let Some(err) = error {
                    target.error_msg = Some(err);
                } else if let Ok(res) = serde_json::from_value::<Vec<LineLatencyResult>>(payload) {
                    target.line_results = res;
                }
            }
            "server_saved" | "server_saved_page" => {
                let from_page = tag == "server_saved_page";
                if from_page {
                    self.add_server_page.saving = false;
                } else {
                    self.server_dialog.saving = false;
                }
                if let Some(err) = error {
                    if from_page {
                        self.add_server_page.error_msg = Some(err);
                    } else {
                        self.server_dialog.error_msg = Some(err);
                    }
                } else if let Ok(saved) = serde_json::from_value::<PublicServerProfile>(payload) {
                    let sid = saved.id.clone();
                    if let Some(pos) = self.servers.iter().position(|s| s.id == sid) {
                        self.servers[pos] = saved.clone();
                    } else {
                        self.servers.push(saved.clone());
                    }
                    self.server_select_gen = self.server_select_gen.wrapping_add(1);
                    self.server_select_gen_atomic
                        .store(self.server_select_gen, Ordering::SeqCst);
                    self.active_server_id = Some(sid.clone());
                    self.topbar_route_switch.results.clear();
                    self.active_ping_ms = None;
                    self.textures.clear();
                    self.pending_uploads.clear();
                    self.pending_uploads.shrink_to_fit();
                    if from_page {
                        self.add_server_page = ServerDialogState::default();
                        self.add_server_page.prepare_add_page();
                    } else {
                        self.server_dialog.close();
                    }
                    self.library_view.available_servers = self.available_servers_list();
                    self.sync_home_username();
                    self.unwatched_count = None;
                    self.replace_root_route(AppRoute::Home);
                    self.load_home_for_server(&sid, false);
                    self.probe_server_latency(&sid);
                    self.refresh_unwatched_count(&sid);
                    self.push_toast(
                        format!(
                            "{} {} ({})",
                            tr(self.lang, "已连接", "Connected"),
                            saved.name,
                            saved.username
                        ),
                        false,
                    );
                }
            }
            "server_deleted" => {
                if let Some(sid) = payload.get("deletedId").and_then(|v| v.as_str()) {
                    self.servers.retain(|s| s.id != sid);
                    self.library_view.available_servers = self.available_servers_list();
                    if self.active_server_id.as_deref() == Some(sid) {
                        self.server_select_gen = self.server_select_gen.wrapping_add(1);
                        self.server_select_gen_atomic
                            .store(self.server_select_gen, Ordering::SeqCst);
                        self.active_server_id = self.servers.first().map(|s| s.id.clone());
                        self.sync_home_username();
                        self.unwatched_count = None;
                        self.topbar_route_switch.results.clear();
                        self.active_ping_ms = None;
                        self.home_bundle = None;
                        self.views.clear();
                        if !matches!(self.current_route(), AppRoute::AddServer) {
                            self.replace_root_route(AppRoute::Home);
                        }
                        if let Some(next_id) = self.active_server_id.clone() {
                            self.load_home_for_server(&next_id, false);
                            self.probe_server_latency(&next_id);
                            self.refresh_unwatched_count(&next_id);
                        }
                    }
                    self.push_toast(
                        tr(self.lang, "已移除服务器配置", "Server removed"),
                        false,
                    );
                }
            }
            "unwatched_count" => {
                if let Some(sid) = payload.get("serverId").and_then(|v| v.as_str()) {
                    if self.active_server_id.as_deref() == Some(sid) {
                        self.unwatched_count = payload
                            .get("count")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as usize);
                    }
                }
            }
            "library_genres" => {
                if let Some(sid) = payload.get("serverId").and_then(|v| v.as_str()) {
                    let matches_scope = (self.library_view.server_scope
                        == LibraryServerScope::AllServers
                        && sid == "__all__")
                        || (self.library_view.server_scope == LibraryServerScope::Single
                            && self.library_view.server_id == sid);
                    if matches_scope {
                        if let Ok(g) = serde_json::from_value::<Vec<String>>(
                            payload.get("genres").cloned().unwrap_or(json!([])),
                        ) {
                            self.library_view.genres = g;
                        }
                    }
                }
            }
            "theater_season_episodes" => {
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else {
                    let series_id = payload
                        .get("seriesId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if self.theater.active && self.theater.series_id == series_id {
                        self.theater.selected_season_id = payload
                            .get("seasonId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        self.theater.episodes = payload
                            .get("items")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        self.theater.episodes_drawer_open = true;
                    }
                }
            }
            "detail_season_episodes" => {
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else {
                    self.detail_view.selected_season_id = payload
                        .get("seasonId")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    self.detail_view.episodes = payload
                        .get("items")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                }
            }
            "local_media_picked" => {
                self.local_media_dialog.picking = None;
                if let Some(err) = error {
                    self.local_media_dialog.error = Some(err);
                } else if let Some(path) = payload.get("path").and_then(|v| v.as_str()) {
                    self.local_media_dialog.path_input = path.to_string();
                    if let Some(insp_val) = payload.get("inspection") {
                        if let Ok(insp) = serde_json::from_value::<LocalMediaInspection>(insp_val.clone()) {
                            self.local_media_dialog.inspection = Some(insp);
                        }
                    }
                }
            }
            "local_media_inspected" => {
                self.local_media_dialog.inspecting = false;
                if let Some(err) = error {
                    self.local_media_dialog.error = Some(err);
                    self.local_media_dialog.inspection = None;
                } else if let Ok(insp) = serde_json::from_value::<LocalMediaInspection>(payload) {
                    self.local_media_dialog.inspection = Some(insp);
                }
            }
            "command_search_done" => {
                let q = payload.get("query").and_then(|v| v.as_str()).unwrap_or("");
                if self.command_search.query.trim() == q {
                    self.command_search.loading = false;
                    self.command_search.current_results = payload
                        .get("current")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    self.command_search.federated_results = serde_json::from_value(
                        payload.get("federated").cloned().unwrap_or(json!([])),
                    )
                    .unwrap_or_default();
                }
            }
            "other_sources_done" => {
                self.other_sources_dialog.loading = false;
                if let Some(err) = error {
                    self.other_sources_dialog.error = Some(err);
                } else if let Ok(matches) = serde_json::from_value::<Vec<OtherSourceMatch>>(payload) {
                    self.other_sources_dialog.matches = matches;
                }
            }
            "subtitle_search_done" => {
                self.subtitle_search_dialog.loading = false;
                if let Some(err) = error {
                    self.subtitle_search_dialog.error = Some(err);
                } else if let Ok(res) = serde_json::from_value::<Vec<RemoteSubtitleResult>>(payload) {
                    self.subtitle_search_dialog.results = res;
                }
            }
            "subtitle_downloaded" => {
                self.subtitle_search_dialog.downloading_key = None;
                if let Some(err) = error {
                    self.subtitle_search_dialog.error = Some(err.clone());
                    self.push_toast(err, true);
                } else if let (Some(dl_val), Some(target_str)) = (
                    payload.get("downloaded"),
                    payload.get("target").and_then(|v| v.as_str()),
                ) {
                    if let Ok(dl) = serde_json::from_value::<DownloadedSubtitleResult>(dl_val.clone()) {
                        let target = if target_str == "secondary" {
                            SubtitleMountTarget::Secondary
                        } else {
                            SubtitleMountTarget::Primary
                        };
                        self.subtitle_search_dialog.close();
                        if self.theater.active {
                            let mpv = self.mpv.clone();
                            let path = dl.local_path.clone();
                            self.rt.spawn(async move {
                                match target {
                                    SubtitleMountTarget::Primary => {
                                        let _ = mpv.add_subtitle(&path);
                                    }
                                    SubtitleMountTarget::Secondary => {
                                        let _ = mpv
                                            .set_secondary_sub(SecondarySubRequest {
                                                sid: None,
                                                path: Some(path),
                                            })
                                            .await;
                                    }
                                }
                            });
                        } else {
                            let idx = 9000 + self.pre_downloaded_detail_subs.len() as i64;
                            self.pre_downloaded_detail_subs.push(dl.clone());
                            match target {
                                SubtitleMountTarget::Primary => {
                                    self.detail_view.selected_primary_sub_index = Some(idx);
                                }
                                SubtitleMountTarget::Secondary => {
                                    self.detail_view.selected_secondary_sub_index = Some(idx);
                                }
                            }
                        }
                        self.push_toast(
                            format!(
                                "{}: {}",
                                tr(self.lang, "已挂载字幕", "Mounted subtitle"),
                                dl.file_name
                            ),
                            false,
                        );
                    }
                }
            }
            "sub_style_resolved" => {
                if let Some(f) = payload.get("resolvedFont").and_then(|v| v.as_str()) {
                    self.resolved_sub_font = f.to_string();
                    self.settings_sheet.resolved_sub_font = self.resolved_sub_font.clone();
                }
            }
            "settings_stats_loaded" => {
                self.settings_sheet.loading_disk_stats = false;
                self.settings_sheet.loading_poster_stats = false;
                self.settings_sheet.loading_proxy_stats = false;
                if let Some(ds) = payload.get("disk").and_then(|v| serde_json::from_value::<DiskCacheStats>(v.clone()).ok()) {
                    self.settings_sheet.disk_stats = Some(ds);
                }
                if let Some(ps) = payload.get("poster").and_then(|v| serde_json::from_value::<PosterCacheStats>(v.clone()).ok()) {
                    self.settings_sheet.poster_stats = Some(ps);
                }
                if let Some(xs) = payload.get("proxy").and_then(|v| serde_json::from_value(v.clone()).ok()) {
                    self.settings_sheet.proxy_stats = Some(xs);
                }
            }
            "disk_cache_cleared" => {
                self.settings_sheet.clearing_disk_cache = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(ds) = serde_json::from_value::<DiskCacheStats>(payload) {
                    self.settings_sheet.disk_stats = Some(ds);
                    self.push_toast(tr(self.lang, "已清理视频磁盘缓存", "Video disk cache cleared"), false);
                }
            }
            "poster_cache_cleared" => {
                self.settings_sheet.clearing_poster_cache = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(ps) = serde_json::from_value::<PosterCacheStats>(payload) {
                    self.settings_sheet.poster_stats = Some(ps);
                    self.push_toast(tr(self.lang, "已清理磁盘海报缓存", "Poster disk cache cleared"), false);
                }
            }
            "catalog_cache_cleared" => {
                self.settings_sheet.clearing_catalog_cache = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else {
                    self.push_toast(
                        tr(self.lang, "已重置本地 SQLite 片库索引缓存", "Catalog cache cleared"),
                        false,
                    );
                }
            }
            "sub_config_saved" => {
                self.settings_sheet.saving_sub_config = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(sc) = serde_json::from_value::<PublicSubtitleSearchConfig>(payload) {
                    self.settings_sheet.sub_config = sc;
                    self.settings_sheet.os_api_key_draft.clear();
                    self.push_toast(tr(self.lang, "字幕搜索配置已保存", "Subtitle search config saved"), false);
                }
            }
            "trakt_config_saved" => {
                self.settings_sheet.saving_trakt = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(ts) = serde_json::from_value::<PublicTraktStatus>(payload) {
                    self.trakt_status = ts.clone();
                    self.settings_sheet.trakt_status = ts;
                    self.settings_sheet.trakt_secret_draft.clear();
                    self.push_toast(tr(self.lang, "Trakt 配置已保存", "Trakt config saved"), false);
                }
            }
            "trakt_device_started" => {
                self.settings_sheet.starting_device_flow = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(flow) = serde_json::from_value::<TraktDeviceCodeResponse>(payload) {
                    self.settings_sheet.device_flow = Some(flow);
                    self.settings_sheet.trakt_poll_note = Some(
                        tr(
                            self.lang,
                            "请复制激活码并在 Trakt 网页完成授权，然后点击“轮询确认”。",
                            "Copy the code, authorize on Trakt, then click Verify.",
                        )
                        .to_string(),
                    );
                }
            }
            "trakt_device_polled" => {
                self.settings_sheet.polling_trakt = false;
                if let Some(err) = error {
                    self.settings_sheet.auto_poll_trakt = false;
                    self.settings_sheet.trakt_poll_note = Some(err.clone());
                    self.push_toast(err, true);
                } else if let Ok(res) = serde_json::from_value::<TraktDevicePollResponse>(payload) {
                    match res.status.as_str() {
                        "authorized" => {
                            self.settings_sheet.auto_poll_trakt = false;
                            self.settings_sheet.device_flow = None;
                            self.settings_sheet.trakt_poll_note = None;
                            if let Some(ts) = res.trakt_status {
                                self.trakt_status = ts.clone();
                                self.settings_sheet.trakt_status = ts;
                            }
                            self.push_toast(tr(self.lang, "Trakt 授权成功", "Trakt authorized"), false);
                        }
                        "expired" => {
                            self.settings_sheet.auto_poll_trakt = false;
                            self.settings_sheet.trakt_poll_note = Some(
                                tr(self.lang, "授权码已过期，请重新开始授权。", "Device code expired.")
                                    .to_string(),
                            );
                        }
                        "denied" => {
                            self.settings_sheet.auto_poll_trakt = false;
                            self.settings_sheet.trakt_poll_note = Some(
                                tr(self.lang, "授权请求已被拒绝。", "Authorization denied.")
                                    .to_string(),
                            );
                        }
                        _ => {
                            self.settings_sheet.trakt_poll_note = Some(
                                tr(self.lang, "等待浏览器确认授权…", "Waiting for authorization…")
                                    .to_string(),
                            );
                        }
                    }
                }
            }
            "trakt_synced" => {
                self.settings_sheet.syncing_trakt = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(res) = serde_json::from_value::<TraktSyncHistoryResult>(payload) {
                    self.trakt_status.last_synced_at = res.last_synced_at;
                    self.settings_sheet.trakt_status.last_synced_at = res.last_synced_at;
                    self.push_toast(
                        match self.lang {
                            UiLang::Zh => format!(
                                "Trakt 同步完成：{} 部电影、{} 集剧集",
                                res.pushed_movies, res.pushed_episodes
                            ),
                            UiLang::En => format!(
                                "Trakt synced: {} movies, {} episodes",
                                res.pushed_movies, res.pushed_episodes
                            ),
                        },
                        false,
                    );
                }
            }
            "trakt_disconnected" => {
                if let Ok(ts) = serde_json::from_value::<PublicTraktStatus>(payload) {
                    self.trakt_status = ts.clone();
                    self.settings_sheet.trakt_status = ts;
                    self.settings_sheet.device_flow = None;
                    self.settings_sheet.auto_poll_trakt = false;
                    self.push_toast(tr(self.lang, "已断开 Trakt 连接", "Disconnected from Trakt"), false);
                }
            }
            "webdav_config_saved" => {
                self.settings_sheet.saving_webdav = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(wd) = serde_json::from_value::<PublicWebDavConfig>(payload) {
                    self.webdav_config = wd.clone();
                    self.settings_sheet.webdav_config = wd;
                    self.settings_sheet.wd_password_draft.clear();
                    self.push_toast(tr(self.lang, "WebDAV 配置已保存", "WebDAV config saved"), false);
                }
            }
            "webdav_tested" => {
                self.settings_sheet.testing_webdav = false;
                if let Some(err) = error {
                    self.settings_sheet.wd_test_result = Some(WebDavTestResult {
                        ok: false,
                        status: 0,
                        message: err,
                    });
                } else if let Ok(res) = serde_json::from_value::<WebDavTestResult>(payload) {
                    self.settings_sheet.wd_test_result = Some(res);
                }
            }
            "webdav_backed_up" => {
                self.settings_sheet.backing_up = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(res) = serde_json::from_value::<WebDavBackupResult>(payload) {
                    self.webdav_config.last_backup_at = res.last_backup_at;
                    self.settings_sheet.webdav_config.last_backup_at = res.last_backup_at;
                    self.push_toast(
                        format!(
                            "{}: {}",
                            tr(self.lang, "WebDAV 备份成功", "Backup saved"),
                            res.file_name
                        ),
                        false,
                    );
                    self.dispatch_list_webdav_backups();
                }
            }
            "webdav_backups_listed" => {
                self.settings_sheet.loading_backups = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(list) = serde_json::from_value::<Vec<WebDavBackupEntry>>(payload) {
                    self.settings_sheet.backups = list;
                }
            }
            "webdav_restored" => {
                self.settings_sheet.restoring_path = None;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(res) = serde_json::from_value::<WebDavRestoreResult>(payload) {
                    self.reload_from_store();
                    self.push_toast(
                        match self.lang {
                            UiLang::Zh => format!(
                                "已恢复 {} 台服务器、{} 条观看记录",
                                res.restored_servers, res.restored_watch_entries
                            ),
                            UiLang::En => format!(
                                "Restored {} servers and {} watch entries",
                                res.restored_servers, res.restored_watch_entries
                            ),
                        },
                        false,
                    );
                }
            }
            "watch_history_synced" => {
                self.settings_sheet.syncing_watch = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else {
                    let count = payload.get("mergedCount").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    let last_sync_at = payload.get("lastSyncAt").and_then(|v| v.as_i64()).unwrap_or(0);
                    self.watch_sync_count = count;
                    self.settings_sheet.watch_sync_count = count;
                    self.webdav_config.last_sync_at = last_sync_at;
                    self.settings_sheet.webdav_config.last_sync_at = last_sync_at;
                    self.push_toast(
                        match self.lang {
                            UiLang::Zh => format!("跨端观看同步完成：共 {count} 条记录"),
                            UiLang::En => format!("Watch sync complete: {count} entries"),
                        },
                        false,
                    );
                }
            }
            "danmaku_auto_matched" => {
                if self.theater.active {
                    if let Ok(matches) = serde_json::from_value::<Vec<DanmakuAnimeMatch>>(
                        payload.get("matches").cloned().unwrap_or(json!([])),
                    ) {
                        self.theater.danmaku.anime_matches = matches;
                    }
                    if let Ok(items) = serde_json::from_value::<Vec<DanmakuItem>>(
                        payload.get("items").cloned().unwrap_or(json!([])),
                    ) {
                        self.theater.danmaku.items = items;
                    }
                }
            }
            "danmaku_searched" => {
                self.theater.danmaku.searching = false;
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(matches) = serde_json::from_value::<Vec<DanmakuAnimeMatch>>(payload) {
                    self.theater.danmaku.anime_matches = matches;
                }
            }
            "danmaku_loaded_ep" => {
                if let Some(err) = error {
                    self.push_toast(err, true);
                } else if let Ok(items) = serde_json::from_value::<Vec<DanmakuItem>>(payload) {
                    let n = items.len();
                    self.theater.danmaku.items = items;
                    self.push_toast(
                        match self.lang {
                            UiLang::Zh => format!("已加载 {n} 条弹幕"),
                            UiLang::En => format!("Loaded {n} danmaku comments"),
                        },
                        false,
                    );
                }
            }
            _ => {
                if tag.starts_with("person:") {
                    self.person_view.loading = false;
                    if let Some(err) = error {
                        self.push_toast(err, true);
                    } else if let Some(b) = payload.get("bundle") {
                        if let Ok(bundle) = serde_json::from_value::<EmbyPersonDetailBundle>(b.clone()) {
                            self.person_view.bundle = Some(bundle);
                        }
                    }
                } else if tag.starts_with("fed_home:") {
                    self.federated_view.loading = false;
                    if let Some(h) = payload.get("home") {
                        if let Ok(hb) = serde_json::from_value::<FederatedHomeBundle>(h.clone()) {
                            self.federated_view.home_bundle = Some(hb);
                        }
                    }
                    if let Some(f) = payload.get("favorites") {
                        if let Ok(favs) = serde_json::from_value::<Vec<FederatedItem>>(f.clone()) {
                            self.federated_view.favorites = favs;
                        }
                    }
                } else if tag.starts_with("fed_search:") {
                    self.federated_view.loading = false;
                    if let Some(r) = payload.get("results") {
                        if let Ok(res) = serde_json::from_value::<Vec<FederatedItem>>(r.clone()) {
                            self.federated_view.search_results = res;
                        }
                    }
                } else if tag.starts_with("redirect_play_episode:") {
                    if let (Some(sid), Some(iid)) = (
                        payload.get("serverId").and_then(|v| v.as_str()).map(str::to_string),
                        payload.get("itemId").and_then(|v| v.as_str()).map(str::to_string),
                    ) {
                        let eps = payload
                            .get("episodes")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let seasons = payload
                            .get("seasons")
                            .and_then(|v| v.as_array())
                            .cloned()
                            .unwrap_or_default();
                        let selected_season_id = payload
                            .get("selectedSeasonId")
                            .and_then(|v| v.as_str())
                            .map(str::to_string);
                        let preserve_episodes_drawer = payload
                            .get("preserveEpisodesDrawer")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let loop_file = payload.get("loopFile").and_then(|v| v.as_bool()).unwrap_or(false);
                        let start_seconds = payload.get("startSeconds").and_then(|v| v.as_f64());
                        self.start_emby_playback(
                            &sid,
                            &iid,
                            PendingPlayOptions {
                                episodes: eps,
                                seasons,
                                selected_season_id,
                                preserve_episodes_drawer,
                                start_seconds,
                                loop_file,
                                ..Default::default()
                            },
                        );
                    }
                } else if tag.starts_with("playback_started:") {
                    self.on_playback_started(payload);
                }
            }
        }
    }

    fn on_playback_started(&mut self, payload: Value) {
        self.playback_switching = false;
        self.local_media_dialog.close();
        let server_id = payload
            .get("serverId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let item = payload.get("item").cloned().unwrap_or(json!({}));
        let item_id = item
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let series_id = item
            .get("SeriesId")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&item_id)
            .to_string();
        let title = payload
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Media")
            .to_string();
        let embedded = payload
            .get("embedded")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let start_seconds = payload
            .get("startSeconds")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let media_source_id = payload
            .get("mediaSourceId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let play_session_id = payload
            .get("playSessionId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let stream_url = payload
            .get("streamUrl")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let resolved_headers_stripped = payload
            .get("resolvedHeadersStripped")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let bluray_device = payload
            .get("blurayDevice")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let episodes = payload
            .get("episodes")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let seasons = payload
            .get("seasons")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let selected_season_id = payload
            .get("selectedSeasonId")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let preserve_episodes_drawer = payload
            .get("preserveEpisodesDrawer")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let segments: Vec<MediaSegment> = serde_json::from_value(
            payload.get("segments").cloned().unwrap_or(json!([])),
        )
        .unwrap_or_default();
        let plan: Option<PlaybackPlan> = payload
            .get("plan")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let seek_plan: Option<SeekPreviewPlan> = payload
            .get("seekPlan")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let expected_ext_subs = payload
            .get("expectedExtSubs")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let explicit_track_selection = payload
            .get("explicitTrackSelection")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let pre_downloaded_subtitles: Vec<DownloadedSubtitleResult> = serde_json::from_value(
            payload
                .get("preDownloadedSubtitles")
                .cloned()
                .unwrap_or(json!([])),
        )
        .unwrap_or_default();
        let loop_file = payload
            .get("loopFile")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let keep_episodes_drawer =
            self.theater.active && (self.theater.episodes_drawer_open || preserve_episodes_drawer);
        let keep_fullscreen = self.theater.active && self.theater.is_fullscreen;
        let keep_pip = self.theater.active && self.theater.is_pip;
        let keep_always_on_top = self.theater.active && self.theater.always_on_top;
        let keep_show_stats = if self.theater.active {
            self.theater.show_stats
        } else {
            true
        };
        let mut theater = TheaterPlayerState::default();
        theater.active = true;
        theater.is_fullscreen = keep_fullscreen;
        theater.is_pip = keep_pip;
        theater.always_on_top = keep_always_on_top;
        theater.show_stats = keep_show_stats;
        theater.server_id = server_id.clone().unwrap_or_default();
        theater.item_id = item_id;
        theater.series_id = series_id;
        theater.title = title;
        theater.playback_plan = plan;
        theater.episodes = episodes;
        theater.episodes_drawer_open = keep_episodes_drawer;
        theater.seasons = seasons;
        theater.selected_season_id = selected_season_id;
        theater.media_segments = segments;
        theater.mpv_state = self.mpv.get_state();
        theater.mpv_state.running = true;
        theater.mpv_state.embedded = embedded;
        theater.mpv_state.time_pos = start_seconds;
        theater.server_ping_ms = self.active_ping_ms.map(|m| m as u64);
        if let Some(p) = seek_plan {
            theater.seek_preview.session_key = Some(p.session_key);
            theater.seek_preview.mode = p.mode;
            theater.seek_preview.debounce_ms = p.debounce_ms;
        } else {
            theater.seek_preview.session_key = None;
            theater.seek_preview.mode = "none".to_string();
            theater.seek_preview.debounce_ms = self.settings.seek_preview_debounce_ms;
        }
        theater.danmaku.search_query = item
            .get("SeriesName")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("Name").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();

        self.theater = theater;
        self.playback_ctx = Some(ActivePlaybackContext {
            server_id,
            item,
            media_source_id,
            play_session_id,
            stream_url,
            resolved_headers_stripped,
            bluray_device,
            start_seconds,
            last_progress_report_at: Instant::now(),
            trakt_started: false,
            last_trakt_pause: None,
            preloaded_next_ep_id: None,
            applied_series_prefs: false,
            explicit_track_selection,
            mpv_loaded: false,
            expected_external_subs: expected_ext_subs,
            pre_downloaded_subtitles,
            loop_file,
        });
    }

    fn reload_from_store(&mut self) {
        let cfg = self.store.inner.lock().unwrap().clone();
        self.servers = cfg.servers.iter().map(PublicServerProfile::from).collect();
        self.active_server_id = cfg
            .active_server_id
            .filter(|id| self.servers.iter().any(|s| &s.id == id))
            .or_else(|| self.servers.first().map(|s| s.id.clone()));
        self.settings = cfg.player_settings.clamped();
        if should_force_popout_for_transparency(
            self.transparency_supported,
            self.mpv.can_use_inprocess_libmpv(),
            self.mpv.is_inprocess_libmpv_active(),
        ) {
            self.settings.popout_mpv = true;
        }
        self.trakt_status = PublicTraktStatus::from(&cfg.trakt_config);
        self.webdav_config = PublicWebDavConfig::from(&cfg.webdav_config);
        self.watch_sync_count = sync::load_watch_sync_state(&self.store.config_dir())
            .entries
            .len();
        self.settings_sheet.sync_from_public_configs(
            PublicSubtitleSearchConfig::from(&cfg.subtitle_search_config),
            self.trakt_status.clone(),
            self.webdav_config.clone(),
            self.watch_sync_count,
        );
        self.settings_sheet
            .sync_player_settings(&self.settings, &self.resolved_sub_font);
        self.library_view.available_servers = self.available_servers_list();
        self.sync_home_username();
        self.unwatched_count = None;
        if let Some(sid) = self.active_server_id.clone() {
            self.load_home_for_server(&sid, false);
            self.probe_server_latency(&sid);
            self.refresh_unwatched_count(&sid);
        }
    }

    // ==================== Settings & Dialog Dispatchers ====================

    fn dispatch_refresh_settings_stats(&mut self) {
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let proxy = self.stream_proxy.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let (config_dir, settings) = {
                let cfg = store.inner.lock().unwrap();
                (store.config_dir(), cfg.player_settings.clone())
            };
            let proxy_stats = proxy.get_stats();
            let (disk, poster) = tokio::task::spawn_blocking(move || {
                let d = get_disk_cache_stats(&config_dir, &settings);
                let p = db
                    .as_ref()
                    .and_then(|c| c.get_poster_cache_stats(settings.poster_cache_max_mb).ok());
                (d, p)
            })
            .await
            .unwrap_or_else(|_| (DiskCacheStats::default(), None));

            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "settings_stats_loaded".into(),
                payload: json!({ "disk": disk, "poster": poster, "proxy": proxy_stats }),
                error: None,
            }));
        });
    }

    fn dispatch_list_webdav_backups(&mut self) {
        self.settings_sheet.loading_backups = true;
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let wd = store.inner.lock().unwrap().webdav_config.clone();
            match sync::webdav_list_backups(&wd).await {
                Ok(list) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "webdav_backups_listed".into(),
                    payload: json!(list),
                    error: None,
                })),
                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "webdav_backups_listed".into(),
                    payload: Value::Null,
                    error: Some(e),
                })),
            }
        });
    }

    fn handle_server_dialog_action(&mut self, action: ServerDialogAction) {
        self.handle_server_dialog_action_for(action, false);
    }

    fn handle_server_dialog_action_for(&mut self, action: ServerDialogAction, from_page: bool) {
        match action {
            ServerDialogAction::None | ServerDialogAction::Close => {}
            ServerDialogAction::AppliedFastest(ms) => {
                self.push_toast(
                    match self.lang {
                        UiLang::Zh => format!("已应用最快线路 ({ms} ms)"),
                        UiLang::En => format!("Applied fastest route ({ms} ms)"),
                    },
                    false,
                );
            }
            ServerDialogAction::ProbeServer(profile) => {
                let bus = self.bus.clone();
                let tag = if from_page {
                    "server_probe_page"
                } else {
                    "server_probe"
                };
                self.rt.spawn(async move {
                    match emby::probe_server_info(&profile).await {
                        Ok(info) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: tag.into(),
                            payload: json!(info),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: tag.into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            ServerDialogAction::TestRoutes(profiles) => {
                let bus = self.bus.clone();
                let tag = if from_page {
                    "server_test_routes_page"
                } else {
                    "server_test_routes"
                };
                self.rt.spawn(async move {
                    let mut out = Vec::with_capacity(profiles.len());
                    for p in profiles {
                        let started = Instant::now();
                        match emby::probe_server_info(&p).await {
                            Ok(_) => out.push(LineLatencyResult {
                                url: p.url,
                                ok: true,
                                latency_ms: started.elapsed().as_millis().max(1) as u64,
                                error: None,
                            }),
                            Err(e) => out.push(LineLatencyResult {
                                url: p.url,
                                ok: false,
                                latency_ms: started.elapsed().as_millis().max(1) as u64,
                                error: Some(e),
                            }),
                        }
                    }
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: tag.into(),
                        payload: json!(out),
                        error: None,
                    }));
                });
            }
            ServerDialogAction::SaveAndConnect(req) => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                let tag = if from_page {
                    "server_saved_page"
                } else {
                    "server_saved"
                };
                self.rt.spawn(async move {
                    let res = Self::save_and_login_server(store, req).await;
                    match res {
                        Ok(pub_srv) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: tag.into(),
                            payload: json!(pub_srv),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: tag.into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
        }
    }

    async fn save_and_login_server(
        store: Arc<ConfigStore>,
        req: ServerSaveRequest,
    ) -> Result<PublicServerProfile, String> {
        let existing = req
            .id
            .as_deref()
            .and_then(|id| store.get_server(id).ok());
        let id = req
            .id
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let device_id = existing
            .as_ref()
            .map(|e| e.device_id.clone())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(ConfigStore::new_device_id);

        let mut profile = ServerProfile {
            id: id.clone(),
            name: if req.name.trim().is_empty() {
                "Emby Server".to_string()
            } else {
                req.name.trim().to_string()
            },
            url: normalize_base_url(&req.url),
            backup_urls: req.backup_urls,
            username: req.username.clone(),
            user_id: existing.as_ref().map(|e| e.user_id.clone()).unwrap_or_default(),
            access_token: if req.auth_tab == ServerAuthTab::Token && !req.access_token.is_empty() {
                req.access_token.clone()
            } else {
                existing
                    .as_ref()
                    .map(|e| e.access_token.clone())
                    .unwrap_or_default()
            },
            device_id,
            client_preset: req.client_preset,
            client_name: req.client_name,
            device_name: req.device_name,
            client_version: req.client_version,
            user_agent: req.user_agent,
            proxy_url: req.proxy_url,
            allow_invalid_certs: req.allow_invalid_certs,
            disable_transcoding: req.disable_transcoding,
            server_version: existing
                .as_ref()
                .map(|e| e.server_version.clone())
                .unwrap_or_default(),
            last_connected_at: chrono::Utc::now().timestamp_millis(),
            last_watched_at: existing.as_ref().map(|e| e.last_watched_at).unwrap_or(0),
        };

        HttpPool::global().invalidate_server(&id);

        if req.auth_tab == ServerAuthTab::Password && !req.password.is_empty() {
            let auth = emby::authenticate_by_name(&profile, &req.username, &req.password).await?;
            profile.user_id = auth.user_id;
            profile.username = auth.username;
            profile.access_token = auth.access_token;
            if req.name.trim().is_empty() && !auth.server_name.is_empty() {
                profile.name = auth.server_name;
            }
            profile.server_version = auth.server_version;
        } else if !profile.access_token.is_empty() {
            let auth = emby::authenticate_with_token(&profile).await?;
            profile.user_id = auth.user_id;
            profile.username = auth.username;
            if req.name.trim().is_empty() && !auth.server_name.is_empty() {
                profile.name = auth.server_name;
            }
            profile.server_version = auth.server_version;
        } else {
            return Err("请输入密码或 API Token 进行认证".to_string());
        }

        let pub_srv = PublicServerProfile::from(&profile);
        tokio::task::spawn_blocking(move || {
            let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
            if let Some(pos) = cfg.servers.iter().position(|s| s.id == profile.id) {
                cfg.servers[pos] = profile;
            } else {
                cfg.servers.push(profile);
            }
            cfg.active_server_id = Some(id);
            store.save_locked(&cfg)
        })
        .await
        .map_err(|e| e.to_string())??;

        Ok(pub_srv)
    }

    fn switch_server_route(&mut self, server_id: &str, line_url: &str) {
        let sid = server_id.to_string();
        let sid_inv = sid.clone();
        let new_url = normalize_base_url(line_url);
        let store = self.store.clone();
        let preload = self.preload_cache.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
                let srv = cfg
                    .servers
                    .iter_mut()
                    .find(|s| s.id == sid)
                    .ok_or_else(|| "Server not found".to_string())?;
                let old_primary = normalize_base_url(&srv.url);
                let new_key = normalize_url_key(&new_url);
                let mut backups: Vec<String> = srv
                    .backup_urls
                    .iter()
                    .map(|u| normalize_base_url(u))
                    .filter(|u| !u.is_empty() && normalize_url_key(u) != new_key)
                    .collect();
                if !old_primary.is_empty() && normalize_url_key(&old_primary) != new_key {
                    if !backups.iter().any(|u| normalize_url_key(u) == normalize_url_key(&old_primary)) {
                        backups.insert(0, old_primary);
                    }
                }
                srv.url = new_url;
                srv.backup_urls = backups;
                let pub_srv = PublicServerProfile::from(&*srv);
                store.save_locked(&cfg)?;
                Ok::<_, String>(pub_srv)
            })
            .await;
            HttpPool::global().invalidate_server(&sid_inv);
            preload.invalidate_server(&sid_inv);
            match res {
                Ok(Ok(pub_srv)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "server_switched_line".into(),
                    payload: json!(pub_srv),
                    error: None,
                })),
                Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "server_switched_line".into(),
                    payload: Value::Null,
                    error: Some(e),
                })),
                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "server_switched_line".into(),
                    payload: Value::Null,
                    error: Some(e.to_string()),
                })),
            }
        });
    }

    fn delete_server(&mut self, server_id: &str) {
        let sid = server_id.to_string();
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let image_cache = self.image_cache.clone();
        let preload = self.preload_cache.clone();
        let thumbs = self.thumbnails.clone();
        let sync_mgr = self.sync_manager.clone();
        let bus = self.bus.clone();
        self.textures.clear_server(server_id);

        self.rt.spawn(async move {
            sync_mgr.cancel_server_sync(&sid);
            HttpPool::global().invalidate_server(&sid);
            if let Ok(mut ic) = image_cache.lock() {
                ic.clear_server(&sid);
            }
            preload.invalidate_server(&sid);
            thumbs.clear_server_sessions(&sid);
            let sid_c = sid.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(cdb) = db {
                    let _ = cdb.delete_server_cascade(&sid_c);
                }
                if let Ok(mut cfg) = store.inner.lock() {
                    cfg.servers.retain(|s| s.id != sid_c);
                    if cfg.active_server_id.as_deref() == Some(sid_c.as_str()) {
                        cfg.active_server_id = cfg.servers.first().map(|s| s.id.clone());
                    }
                    let _ = store.save_locked(&cfg);
                }
            })
            .await;
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "server_deleted".into(),
                payload: json!({ "deletedId": sid }),
                error: None,
            }));
        });
    }

    fn select_server(&mut self, server_id: &str) {
        if self.active_server_id.as_deref() == Some(server_id) {
            return;
        }
        self.server_select_gen = self.server_select_gen.wrapping_add(1);
        let gen_expected = self.server_select_gen;
        self.server_select_gen_atomic
            .store(gen_expected, Ordering::SeqCst);

        self.textures.clear();
        self.pending_uploads.clear();
        self.pending_uploads.shrink_to_fit();
        self.topbar_route_switch.results.clear();
        if self.test_ping_locked && std::env::var_os("NERV_NATIVE_TEST_HTTP").is_some() {
            self.active_ping_ms = self.test_ping_override;
        } else {
            self.test_ping_override = None;
            self.active_ping_ms = None;
        }
        self.probing_latency = true;
        self.active_server_id = Some(server_id.to_string());
        self.sync_home_username();
        self.unwatched_count = None;
        self.replace_root_route(AppRoute::Home);
        self.load_home_for_server(server_id, false);
        self.probe_server_latency(server_id);
        self.refresh_unwatched_count(server_id);
        self.egui_ctx.request_repaint();

        let sid = server_id.to_string();
        let store = self.store.clone();
        let gen_atomic = self.server_select_gen_atomic.clone();
        self.rt.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                if gen_atomic.load(Ordering::SeqCst) != gen_expected {
                    return;
                }
                if let Ok(mut cfg) = store.inner.lock() {
                    if gen_atomic.load(Ordering::SeqCst) != gen_expected {
                        return;
                    }
                    cfg.active_server_id = Some(sid);
                    let _ = store.save_locked(&cfg);
                }
            })
            .await;
        });
    }

    fn handle_command_search_action(&mut self, action: CommandSearchAction) {
        match action {
            CommandSearchAction::None | CommandSearchAction::Close => {}
            CommandSearchAction::RunDebouncedSearch { query } => {
                self.cmd_search_gen = self.cmd_search_gen.wrapping_add(1);
                let active_sid = self.active_server_id.clone();
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let servers = store.inner.lock().map(|c| c.servers.clone()).unwrap_or_default();
                    let cur_fut = async {
                        if let Some(ref sid) = active_sid {
                            if let Some(srv) = servers.iter().find(|s| &s.id == sid) {
                                return emby::get_items(
                                    srv,
                                    &LibraryQuery {
                                        search_term: Some(query.clone()),
                                        recursive: Some(true),
                                        limit: Some(8),
                                        ..Default::default()
                                    },
                                )
                                .await
                                .ok()
                                .and_then(|v| v.get("Items").and_then(|a| a.as_array()).cloned())
                                .unwrap_or_default();
                            }
                        }
                        Vec::new()
                    };
                    let fed_fut = async { emby::federated_search(&servers, &query, 6).await };
                    let (cur_res, fed_res) = tokio::join!(cur_fut, fed_fut);
                    let cur_ids: HashSet<String> = cur_res
                        .iter()
                        .filter_map(|i| i.get("Id").and_then(|v| v.as_str()))
                        .map(|id| format!("{}:{id}", active_sid.as_deref().unwrap_or("")))
                        .collect();
                    let filtered_fed: Vec<FederatedItem> = fed_res
                        .into_iter()
                        .filter(|fi| {
                            let iid = fi.item.get("Id").and_then(|v| v.as_str()).unwrap_or("");
                            !cur_ids.contains(&format!("{}:{iid}", fi.server_id))
                        })
                        .collect();
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: "command_search_done".into(),
                        payload: json!({
                            "query": query,
                            "current": cur_res,
                            "federated": filtered_fed,
                        }),
                        error: None,
                    }));
                });
            }
            CommandSearchAction::SubmitFullSearch { server_id, query } => {
                let open_matrix = std::mem::take(&mut self.command_search.open_in_search_matrix);
                if open_matrix || query.trim().is_empty() {
                    self.open_search_matrix(&server_id, query);
                } else {
                    let title = match self.lang {
                        UiLang::Zh => format!("搜索：「{query}」"),
                        UiLang::En => format!("Search: \"{query}\""),
                    };
                    self.open_library(&server_id, None, title, false, Some(query));
                }
            }
            CommandSearchAction::SelectItem { server_id, item } => {
                self.navigate_to_item(&server_id, &item);
            }
            CommandSearchAction::NavigateHome => self.replace_root_route(AppRoute::Home),
            CommandSearchAction::NavigateFavorites => {
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_library(
                        &sid,
                        None,
                        tr(self.lang, "我的收藏", "Favorites").to_string(),
                        true,
                        None,
                    );
                }
            }
            CommandSearchAction::NavigateFederated => self.open_federated(),
            CommandSearchAction::OpenLibrary {
                server_id,
                library_id,
                library_name,
            } => {
                self.open_library(&server_id, Some(library_id), library_name, false, None);
            }
            CommandSearchAction::SelectServer(sid) => self.select_server(&sid),
        }
    }

    fn handle_local_media_action(&mut self, action: LocalMediaDialogAction) {
        match action {
            LocalMediaDialogAction::None | LocalMediaDialogAction::Close => {}
            LocalMediaDialogAction::PickFile | LocalMediaDialogAction::PickFolder => {
                let mode = if matches!(action, LocalMediaDialogAction::PickFolder) {
                    "folder"
                } else {
                    "file"
                };
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match local_media::pick_local_media(mode).await {
                        Ok(Some(path)) => {
                            let insp = local_media::inspect_local_media_path(&path).ok();
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "local_media_picked".into(),
                                payload: json!({ "path": path, "inspection": insp }),
                                error: None,
                            }));
                        }
                        Ok(None) => {
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "local_media_picked".into(),
                                payload: json!({}),
                                error: None,
                            }));
                        }
                        Err(e) => {
                            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "local_media_picked".into(),
                                payload: Value::Null,
                                error: Some(e),
                            }));
                        }
                    }
                });
            }
            LocalMediaDialogAction::InspectPath(raw) => {
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match local_media::inspect_local_media_path(&raw) {
                        Ok(insp) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "local_media_inspected".into(),
                            payload: json!(insp),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "local_media_inspected".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            LocalMediaDialogAction::PlayNow(insp) => {
                let force_popout = if self.theater.active {
                    Some(!self.theater.mpv_state.embedded)
                } else {
                    None
                };
                self.start_local_playback(insp, force_popout);
            }
            LocalMediaDialogAction::PlayFromPath(raw) => {
                match local_media::inspect_local_media_path(&raw) {
                    Ok(insp) => {
                        let force_popout = if self.theater.active {
                            Some(!self.theater.mpv_state.embedded)
                        } else {
                            None
                        };
                        self.start_local_playback(insp, force_popout);
                    }
                    Err(e) => {
                        self.local_media_dialog.launching = false;
                        self.local_media_dialog.error = Some(e);
                    }
                }
            }
        }
    }

    fn open_other_sources_for_item(&mut self, exclude_sid: Option<&str>, item: &Value) {
        let pids: Option<HashMap<String, String>> = item
            .get("ProviderIds")
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        let query = OtherSourcesQuery {
            exclude_server_id: exclude_sid.map(str::to_string),
            item_id: item.get("Id").and_then(|v| v.as_str()).map(str::to_string),
            title: item
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            original_title: item
                .get("OriginalTitle")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            year: item
                .get("ProductionYear")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            item_type: item.get("Type").and_then(|v| v.as_str()).map(str::to_string),
            series_name: item
                .get("SeriesName")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            parent_index_number: item
                .get("ParentIndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            index_number: item
                .get("IndexNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            provider_ids: pids,
        };
        self.other_sources_dialog.open_with_query(query.clone());
        self.dispatch_other_sources_search(query);
    }

    fn dispatch_other_sources_search(&mut self, query: OtherSourcesQuery) {
        self.other_sources_gen = self.other_sources_gen.wrapping_add(1);
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let servers = store.inner.lock().map(|c| c.servers.clone()).unwrap_or_default();
            let matches = emby::search_other_sources(&servers, query).await;
            bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                tag: "other_sources_done".into(),
                payload: json!(matches),
                error: None,
            }));
        });
    }

    fn handle_other_sources_action(&mut self, action: OtherSourcesDialogAction) {
        match action {
            OtherSourcesDialogAction::None | OtherSourcesDialogAction::Close => {}
            OtherSourcesDialogAction::Refresh => {
                if let Some(q) = self.other_sources_dialog.query.clone() {
                    self.dispatch_other_sources_search(q);
                }
            }
            OtherSourcesDialogAction::SelectSource {
                match_item,
                media_source_id,
            } => {
                if let Some(iid) = match_item.item.get("Id").and_then(|v| v.as_str()) {
                    let start_sec = if self.theater.active {
                        Some(self.theater.mpv_state.time_pos)
                    } else {
                        None
                    };
                    let force_popout = if self.theater.active {
                        Some(!self.theater.mpv_state.embedded)
                    } else {
                        None
                    };
                    self.start_emby_playback(
                        &match_item.server_id,
                        iid,
                        PendingPlayOptions {
                            media_source_id,
                            start_seconds: start_sec,
                            force_popout,
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }

    fn open_subtitle_search_dialog(&mut self, server_id: Option<String>, item: Value, mode: SubtitleDialogMode) {
        let pref_lang = self.settings_sheet.sub_config.preferred_language.clone();
        self.subtitle_search_dialog
            .open_for_item(server_id, item, mode, &pref_lang);
        let req = self.subtitle_search_dialog.build_search_request();
        self.dispatch_subtitle_search(req);
    }

    fn dispatch_subtitle_search(&mut self, req: SubtitleSearchRequest) {
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let (profile, sub_cfg) = {
                let cfg = store.inner.lock().unwrap();
                let prof = req
                    .server_id
                    .as_deref()
                    .and_then(|sid| cfg.servers.iter().find(|s| s.id == sid).cloned());
                (prof, cfg.subtitle_search_config.clone())
            };
            match subtitles::search_remote_subtitles(profile.as_ref(), &sub_cfg, &req).await {
                Ok(res) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "subtitle_search_done".into(),
                    payload: json!(res),
                    error: None,
                })),
                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "subtitle_search_done".into(),
                    payload: Value::Null,
                    error: Some(e),
                })),
            }
        });
    }

    fn handle_subtitle_search_action(&mut self, action: SubtitleSearchDialogAction) {
        match action {
            SubtitleSearchDialogAction::None | SubtitleSearchDialogAction::Close => {}
            SubtitleSearchDialogAction::Search(req) => self.dispatch_subtitle_search(req),
            SubtitleSearchDialogAction::DownloadAndMount { sub, target } => {
                let sid = self.subtitle_search_dialog.server_id.clone();
                let item_id = self
                    .subtitle_search_dialog
                    .item
                    .as_ref()
                    .and_then(|it| it.get("Id"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let (config_dir, profile, sub_cfg) = {
                        let cfg = store.inner.lock().unwrap();
                        let prof = sid
                            .as_deref()
                            .and_then(|id| cfg.servers.iter().find(|s| s.id == id).cloned());
                        (store.config_dir(), prof, cfg.subtitle_search_config.clone())
                    };
                    let req = SubtitleDownloadRequest {
                        server_id: sid,
                        item_id,
                        provider: sub.provider,
                        subtitle_id: sub.id,
                        file_id: sub.file_id,
                        format: Some(sub.format),
                        file_name_hint: Some(sub.name),
                    };
                    match subtitles::download_remote_subtitle(
                        &config_dir,
                        profile.as_ref(),
                        &sub_cfg,
                        &req,
                    )
                    .await
                    {
                        Ok(dl) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "subtitle_downloaded".into(),
                            payload: json!({
                                "downloaded": dl,
                                "target": if target == SubtitleMountTarget::Secondary { "secondary" } else { "primary" },
                            }),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "subtitle_downloaded".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
        }
    }

    fn handle_settings_action(&mut self, ctx: &egui::Context, action: SettingsSheetAction) {
        match action {
            SettingsSheetAction::None | SettingsSheetAction::Close => {}
            SettingsSheetAction::SetLang(l) => self.set_lang(l),
            SettingsSheetAction::SetTheme(t) => self.set_theme(ctx, t),
            SettingsSheetAction::PlayerSettingsChanged(next) => self.save_player_settings(next),
            SettingsSheetAction::RefreshProxyStats
            | SettingsSheetAction::RefreshDiskCacheStats
            | SettingsSheetAction::RefreshPosterCacheStats => {
                self.dispatch_refresh_settings_stats();
            }
            SettingsSheetAction::ClearDiskCache => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        let settings = store.inner.lock().unwrap().player_settings.clone();
                        clear_disk_cache(&store.config_dir(), &settings)
                    })
                    .await;
                    match res {
                        Ok(Ok(ds)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "disk_cache_cleared".into(),
                            payload: json!(ds),
                            error: None,
                        })),
                        Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "disk_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "disk_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e.to_string()),
                        })),
                    }
                });
            }
            SettingsSheetAction::ClearPosterCache => {
                let store = self.store.clone();
                let db = self.catalog_db.clone();
                let ic = self.image_cache.clone();
                let bus = self.bus.clone();
                self.textures.clear();
                self.rt.spawn(async move {
                    if let Ok(mut guard) = ic.lock() {
                        guard.clear();
                    }
                    let res = tokio::task::spawn_blocking(move || {
                        let max_mb = store.inner.lock().unwrap().player_settings.poster_cache_max_mb;
                        match db {
                            Some(cdb) => cdb.clear_poster_cache(max_mb),
                            None => Err("Catalog DB unavailable".into()),
                        }
                    })
                    .await;
                    match res {
                        Ok(Ok(ps)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "poster_cache_cleared".into(),
                            payload: json!(ps),
                            error: None,
                        })),
                        Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "poster_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "poster_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e.to_string()),
                        })),
                    }
                });
            }
            SettingsSheetAction::ClearCatalogCache => {
                let db = self.catalog_db.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || match db {
                        Some(cdb) => cdb.clear_catalog_cache(None),
                        None => Err("Catalog DB unavailable".into()),
                    })
                    .await;
                    match res {
                        Ok(Ok(())) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "catalog_cache_cleared".into(),
                            payload: json!({ "ok": true }),
                            error: None,
                        })),
                        Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "catalog_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "catalog_cache_cleared".into(),
                            payload: Value::Null,
                            error: Some(e.to_string()),
                        })),
                    }
                });
            }
            SettingsSheetAction::SaveSubtitleSearchConfig(req) => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
                        if req.clear_api_key {
                            cfg.subtitle_search_config.open_subtitles_api_key.clear();
                        } else if let Some(k) = req.open_subtitles_api_key {
                            cfg.subtitle_search_config.open_subtitles_api_key = k;
                        }
                        if !req.open_subtitles_base_url.is_empty() {
                            cfg.subtitle_search_config.open_subtitles_base_url =
                                req.open_subtitles_base_url;
                        }
                        if !req.preferred_language.is_empty() {
                            cfg.subtitle_search_config.preferred_language = req.preferred_language;
                        }
                        store.save_locked(&cfg)?;
                        Ok::<_, String>(PublicSubtitleSearchConfig::from(&cfg.subtitle_search_config))
                    })
                    .await;
                    match res {
                        Ok(Ok(pub_sc)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "sub_config_saved".into(),
                            payload: json!(pub_sc),
                            error: None,
                        })),
                        Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "sub_config_saved".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "sub_config_saved".into(),
                            payload: Value::Null,
                            error: Some(e.to_string()),
                        })),
                    }
                });
            }
            SettingsSheetAction::SaveTraktConfig(req) => {
                self.save_trakt_and_maybe_auth(req, false);
            }
            SettingsSheetAction::TraktStartAuth(req) => {
                self.save_trakt_and_maybe_auth(req, true);
            }
            SettingsSheetAction::TraktPollAuth(device_code) => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match sync::trakt_poll_device_auth(&store, &device_code).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "trakt_device_polled".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "trakt_device_polled".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            SettingsSheetAction::TraktSyncHistory => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match sync::trakt_sync_history(&store, None).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "trakt_synced".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "trakt_synced".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            SettingsSheetAction::TraktDisconnect => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
                        cfg.trakt_config.access_token.clear();
                        cfg.trakt_config.refresh_token.clear();
                        cfg.trakt_config.expires_at = 0;
                        cfg.trakt_config.username.clear();
                        store.save_locked(&cfg)?;
                        Ok::<_, String>(PublicTraktStatus::from(&cfg.trakt_config))
                    })
                    .await;
                    if let Ok(Ok(ts)) = res {
                        bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "trakt_disconnected".into(),
                            payload: json!(ts),
                            error: None,
                        }));
                    }
                });
            }
            SettingsSheetAction::SaveWebDavConfig(req) => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
                        cfg.webdav_config.url = req.url;
                        cfg.webdav_config.username = req.username;
                        if req.clear_password {
                            cfg.webdav_config.password.clear();
                        } else if let Some(pw) = req.password {
                            cfg.webdav_config.password = pw;
                        }
                        cfg.webdav_config.backup_path = req.backup_path;
                        cfg.webdav_config.auto_sync_watch = req.auto_sync_watch;
                        store.save_locked(&cfg)?;
                        Ok::<_, String>(PublicWebDavConfig::from(&cfg.webdav_config))
                    })
                    .await;
                    match res {
                        Ok(Ok(wd)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_config_saved".into(),
                            payload: json!(wd),
                            error: None,
                        })),
                        Ok(Err(e)) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_config_saved".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_config_saved".into(),
                            payload: Value::Null,
                            error: Some(e.to_string()),
                        })),
                    }
                });
            }
            SettingsSheetAction::TestWebDav(draft) => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let mut wd = store.inner.lock().unwrap().webdav_config.clone();
                    if let Some(u) = draft.url {
                        wd.url = u;
                    }
                    if let Some(un) = draft.username {
                        wd.username = un;
                    }
                    if let Some(pw) = draft.password {
                        wd.password = pw;
                    }
                    match sync::webdav_test(&wd).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_tested".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_tested".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            SettingsSheetAction::BackupWebDav { passphrase } => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match sync::webdav_backup(&store, passphrase.as_deref()).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_backed_up".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_backed_up".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            SettingsSheetAction::ListWebDavBackups => self.dispatch_list_webdav_backups(),
            SettingsSheetAction::RestoreWebDavBackup {
                remote_path,
                passphrase,
            } => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match sync::webdav_restore(&store, &remote_path, passphrase.as_deref()).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_restored".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "webdav_restored".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            SettingsSheetAction::SyncWatchHistory => {
                let store = self.store.clone();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match sync::sync_watch_history(&store, None).await {
                        Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "watch_history_synced".into(),
                            payload: json!(r),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "watch_history_synced".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
        }
    }

    fn save_trakt_and_maybe_auth(&mut self, req: SaveTraktConfigRequest, start_auth: bool) {
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            let saved = tokio::task::spawn_blocking(move || {
                let mut cfg = store.inner.lock().map_err(|_| "Config lock".to_string())?;
                cfg.trakt_config.client_id = req.client_id;
                if req.clear_client_secret {
                    cfg.trakt_config.client_secret.clear();
                } else if let Some(cs) = req.client_secret {
                    cfg.trakt_config.client_secret = cs;
                }
                cfg.trakt_config.api_base_url = req.api_base_url;
                cfg.trakt_config.auto_scrobble = req.auto_scrobble;
                store.save_locked(&cfg)?;
                Ok::<_, String>((PublicTraktStatus::from(&cfg.trakt_config), store.clone()))
            })
            .await;

            match saved {
                Ok(Ok((ts, st_arc))) => {
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: "trakt_config_saved".into(),
                        payload: json!(ts),
                        error: None,
                    }));
                    if start_auth {
                        match sync::trakt_start_device_auth(&st_arc).await {
                            Ok(flow) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "trakt_device_started".into(),
                                payload: json!(flow),
                                error: None,
                            })),
                            Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "trakt_device_started".into(),
                                payload: Value::Null,
                                error: Some(e),
                            })),
                        }
                    }
                }
                Ok(Err(e)) => {
                    let tag = if start_auth {
                        "trakt_device_started"
                    } else {
                        "trakt_config_saved"
                    };
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: tag.into(),
                        payload: Value::Null,
                        error: Some(e),
                    }));
                }
                Err(e) => {
                    let tag = if start_auth {
                        "trakt_device_started"
                    } else {
                        "trakt_config_saved"
                    };
                    bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                        tag: tag.into(),
                        payload: Value::Null,
                        error: Some(e.to_string()),
                    }));
                }
            }
        });
    }

    // ==================== Theater Action Handler ====================

    fn handle_theater_action(&mut self, ctx: &egui::Context, action: TheaterAction) {
        match action {
            TheaterAction::None => {}
            TheaterAction::ExitPlayer => self.exit_player(ctx),
            TheaterAction::PlayPause => {
                let _ = self.mpv.send_raw_command(json!({ "command": ["cycle", "pause"] }));
            }
            TheaterAction::SeekTo(sec) => {
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["seek", sec.max(0.0), "absolute"] }));
            }
            TheaterAction::SeekRelative(delta) => {
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["seek", delta, "relative"] }));
            }
            TheaterAction::SetVolume(vol) => {
                let v = vol.clamp(0.0, 130.0);
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "volume", v] }));
            }
            TheaterAction::ToggleMute => {
                let _ = self.mpv.send_raw_command(json!({ "command": ["cycle", "mute"] }));
            }
            TheaterAction::SetSpeed(spd) => {
                let s = spd.clamp(0.25, 4.0);
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "speed", s] }));
            }
            TheaterAction::SelectAudio(id) => {
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "aid", id] }));
                if let Some(tr_obj) = self
                    .theater
                    .mpv_state
                    .track_list
                    .iter()
                    .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("audio") && t.get("id").and_then(|v| v.as_i64()) == Some(id))
                    .cloned()
                {
                    let lang = tr_obj.get("lang").and_then(|v| v.as_str()).map(str::to_string);
                    let title = tr_obj.get("title").and_then(|v| v.as_str()).map(str::to_string);
                    let sid_key = self.theater.series_id.clone();
                    self.save_series_prefs(
                        &sid_key,
                        SeriesPlaybackPrefs {
                            preferred_audio_lang: lang,
                            preferred_audio_title: title,
                            ..Default::default()
                        },
                    );
                }
            }
            TheaterAction::SelectPrimarySub(id) => {
                if id <= 0 {
                    let _ = self
                        .mpv
                        .send_raw_command(json!({ "command": ["set_property", "sid", "no"] }));
                    let sid_key = self.theater.series_id.clone();
                    self.save_series_prefs(
                        &sid_key,
                        SeriesPlaybackPrefs {
                            sub_disabled: Some(true),
                            ..Default::default()
                        },
                    );
                } else {
                    if self.theater.mpv_state.secondary_sid == Some(id) {
                        let _ = self.mpv.send_raw_command(
                            json!({ "command": ["set_property", "secondary-sid", "no"] }),
                        );
                    }
                    let _ = self
                        .mpv
                        .send_raw_command(json!({ "command": ["set_property", "sid", id] }));
                    if let Some(tr_obj) = self
                        .theater
                        .mpv_state
                        .track_list
                        .iter()
                        .find(|t| t.get("type").and_then(|v| v.as_str()) == Some("sub") && t.get("id").and_then(|v| v.as_i64()) == Some(id))
                        .cloned()
                    {
                        let lang = tr_obj.get("lang").and_then(|v| v.as_str()).map(str::to_string);
                        let title = tr_obj.get("title").and_then(|v| v.as_str()).map(str::to_string);
                        let sid_key = self.theater.series_id.clone();
                        self.save_series_prefs(
                            &sid_key,
                            SeriesPlaybackPrefs {
                                preferred_sub_lang: lang,
                                preferred_sub_title: title,
                                sub_disabled: Some(false),
                                ..Default::default()
                            },
                        );
                    }
                }
            }
            TheaterAction::SelectSecondarySub(opt_id) => {
                let mpv = self.mpv.clone();
                let bus = self.bus.clone();
                let sid_val = match opt_id {
                    Some(id) if id > 0 => json!(id),
                    _ => json!("no"),
                };
                self.rt.spawn(async move {
                    if let Err(e) = mpv
                        .set_secondary_sub(SecondarySubRequest {
                            sid: Some(sid_val),
                            path: None,
                        })
                        .await
                    {
                        bus.emit(CoreEvent::Toast {
                            message: e,
                            is_error: true,
                        });
                    }
                });
            }
            TheaterAction::SwapSubtitles => {
                if let Err(e) = self.mpv.swap_subtitles() {
                    self.push_toast(e, true);
                }
            }
            TheaterAction::ToggleSecondarySub(vis) => {
                self.settings.secondary_sub_enabled = vis;
                let _ = self.mpv.set_secondary_sub_visibility(vis);
                self.save_player_settings(self.settings.clone());
            }
            TheaterAction::UpdateSubStyle => {
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "sub-delay", self.theater.primary_sub_delay] }));
                let _ = self.mpv.set_secondary_sub_delay(self.theater.secondary_sub_delay);
                let _ = self.mpv.set_secondary_sub_pos(self.settings.secondary_sub_pos);
                let scale = mpv_engine::compute_secondary_sub_scale(
                    self.settings.secondary_sub_font_size,
                    self.settings.sub_font_size,
                );
                let _ = self.mpv.set_secondary_sub_scale(scale);
                let _ = self
                    .mpv
                    .set_secondary_sub_ass_override(&self.settings.secondary_sub_ass_override);
                self.save_player_settings(self.settings.clone());
            }
            TheaterAction::OpenSubtitleSearch => {
                let sid = self.playback_ctx.as_ref().and_then(|c| c.server_id.clone());
                let item = self
                    .playback_ctx
                    .as_ref()
                    .map(|c| c.item.clone())
                    .unwrap_or_else(|| json!({ "Id": self.theater.item_id, "Name": self.theater.title }));
                self.open_subtitle_search_dialog(sid, item, SubtitleDialogMode::Player);
            }
            TheaterAction::OpenOtherSources => {
                let sid = self
                    .playback_ctx
                    .as_ref()
                    .and_then(|c| c.server_id.as_deref())
                    .map(str::to_string);
                let item = self
                    .playback_ctx
                    .as_ref()
                    .map(|c| c.item.clone())
                    .unwrap_or_else(|| json!({ "Id": self.theater.item_id, "Name": self.theater.title }));
                self.open_other_sources_for_item(sid.as_deref(), &item);
            }
            TheaterAction::OpenLocalMedia => self.local_media_dialog.open_dialog(),
            TheaterAction::SwitchEpisode(ep_id) => {
                if let Some(sid) = self.playback_ctx.as_ref().and_then(|c| c.server_id.clone()) {
                    let eps = self.theater.episodes.clone();
                    let seasons = self.theater.seasons.clone();
                    let selected_season_id = self.theater.selected_season_id.clone();
                    let preserve_drawer = self.theater.episodes_drawer_open;
                    let loop_file = self.playback_ctx.as_ref().map(|c| c.loop_file).unwrap_or(false);
                    self.start_emby_playback(
                        &sid,
                        &ep_id,
                        PendingPlayOptions {
                            episodes: eps,
                            seasons,
                            selected_season_id,
                            preserve_episodes_drawer: preserve_drawer,
                            loop_file,
                            ..Default::default()
                        },
                    );
                }
            }
            TheaterAction::SkipIntroNow => {
                let cur_t = self.theater.mpv_state.time_pos;
                let dur = self.theater.mpv_state.duration.max(1.0);
                let target = self
                    .theater
                    .media_segments
                    .iter()
                    .find(|s| (s.segment_type == "Intro" || s.segment_type == "Recap") && cur_t < s.end_seconds)
                    .map(|s| s.end_seconds)
                    .unwrap_or_else(|| {
                        let skip_s = self
                            .series_prefs
                            .get(&self.theater.series_id)
                            .and_then(|p| p.intro_skip_sec)
                            .unwrap_or(self.settings.skip_intro_sec);
                        (cur_t + skip_s as f64).min(dur - 1.0)
                    });
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["seek", target, "absolute"] }));
            }
            TheaterAction::RememberSeriesIntro(sec) => {
                let sid_key = self.theater.series_id.clone();
                let clamped = sec.clamp(10, 300);
                self.save_series_prefs(
                    &sid_key,
                    SeriesPlaybackPrefs {
                        intro_skip_sec: Some(clamped),
                        ..Default::default()
                    },
                );
                self.push_toast(
                    match self.lang {
                        UiLang::Zh => format!("已记住本剧片头 {clamped} 秒"),
                        UiLang::En => format!("Remembered {clamped}s intro for series"),
                    },
                    false,
                );
            }
            TheaterAction::ToggleFullscreen => {
                self.theater.is_fullscreen = !self.theater.is_fullscreen;
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::set_fullscreen(hwnd, self.theater.is_fullscreen);
                    let active_vh = self.mpv.active_video_hwnd().unwrap_or(0);
                    let ov_h = self.overlay_hwnd.unwrap_or(0);
                    window_chrome::ensure_theater_sync(hwnd, active_vh, ov_h);
                }
            }
            TheaterAction::TogglePip => {
                self.theater.is_pip = !self.theater.is_pip;
                let entering_pip = self.theater.is_pip;
                if entering_pip && self.theater.is_fullscreen {
                    self.theater.is_fullscreen = false;
                    if let Some(hwnd) = self.main_hwnd {
                        window_chrome::set_fullscreen(hwnd, false);
                    }
                }
                ctx.send_viewport_cmd_to(
                    ViewportId::ROOT,
                    ViewportCommand::MinInnerSize(if entering_pip {
                        vec2(320.0, 180.0)
                    } else {
                        vec2(960.0, 620.0)
                    }),
                );
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::set_pip(hwnd, entering_pip);
                }
                self.theater.always_on_top = entering_pip;
            }
            TheaterAction::ToggleAlwaysOnTop => {
                self.theater.always_on_top = !self.theater.always_on_top;
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::set_always_on_top(hwnd, self.theater.always_on_top);
                }
            }
            TheaterAction::TogglePopout => {
                if should_force_popout_for_transparency(
                    self.transparency_supported,
                    self.mpv.can_use_inprocess_libmpv(),
                    self.mpv.is_inprocess_libmpv_active(),
                ) {
                    self.push_toast(
                        tr(
                            self.lang,
                            "当前系统未开启 DWM 透明合成，仅支持独立 MPV 窗口",
                            "Transparent composition unavailable; pop-out MPV only",
                        ),
                        true,
                    );
                    return;
                }
                let next_popout = self.theater.mpv_state.embedded;
                let cur_pos = self.theater.mpv_state.time_pos;
                if let Some(pctx) = self.playback_ctx.clone() {
                    if let Some(sid) = pctx.server_id {
                        let eps = self.theater.episodes.clone();
                        let seasons = self.theater.seasons.clone();
                        let selected_season_id = self.theater.selected_season_id.clone();
                        let preserve_drawer = self.theater.episodes_drawer_open;
                        self.start_emby_playback(
                            &sid,
                            &self.theater.item_id.clone(),
                            PendingPlayOptions {
                                media_source_id: Some(pctx.media_source_id),
                                start_seconds: Some(cur_pos),
                                force_popout: Some(next_popout),
                                episodes: eps,
                                seasons,
                                selected_season_id,
                                preserve_episodes_drawer: preserve_drawer,
                                pre_downloaded_subtitles: pctx.pre_downloaded_subtitles,
                                loop_file: pctx.loop_file,
                                ..Default::default()
                            },
                        );
                    } else if let Ok(insp) = local_media::inspect_local_media_path(
                        pctx.bluray_device
                            .as_deref()
                            .unwrap_or(&pctx.stream_url),
                    ) {
                        self.start_local_playback(insp, Some(next_popout));
                    }
                }
            }
            TheaterAction::Screenshot => {
                match self.mpv.screenshot() {
                    Ok(path) => self.push_toast(
                        format!("{}: {path}", tr(self.lang, "截图已保存", "Screenshot saved")),
                        false,
                    ),
                    Err(e) => self.push_toast(e, true),
                }
            }
            TheaterAction::SetAbLoop(a, b) => {
                self.theater.ab_a = a;
                self.theater.ab_b = b;
                let va = a.map(|v| json!(v)).unwrap_or_else(|| json!("no"));
                let vb = b.map(|v| json!(v)).unwrap_or_else(|| json!("no"));
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "ab-loop-a", va] }));
                let _ = self
                    .mpv
                    .send_raw_command(json!({ "command": ["set_property", "ab-loop-b", vb] }));
            }
            TheaterAction::LaunchExternal(player) => {
                if let Some(ref pctx) = self.playback_ctx {
                    let custom_path = match player.as_str() {
                        "potplayer" => Some(self.settings.potplayer_path.clone()),
                        "mpv" => Some(self.settings.mpv_external_path.clone()),
                        "vlc" => Some(self.settings.vlc_path.clone()),
                        _ => None,
                    }
                    .filter(|s| !s.trim().is_empty());
                    let ua = self.active_server().map(|s| s.user_agent.clone());
                    let req = ExternalPlayerRequest {
                        player,
                        url: pctx.stream_url.clone(),
                        title: self.theater.title.clone(),
                        start_seconds: self.theater.mpv_state.time_pos,
                        subtitle_url: None,
                        user_agent: ua,
                        custom_path,
                    };
                    if let Err(e) = launch_external_player(req) {
                        self.push_toast(e, true);
                    }
                }
            }
            TheaterAction::TestRoutes => {
                if let Some(srv_pub) = self.active_server() {
                    let sid = srv_pub.id.clone();
                    self.theater.route_switch.testing = true;
                    let store = self.store.clone();
                    let bus = self.bus.clone();
                    self.rt.spawn(async move {
                        if let Ok(srv) = store.get_server(&sid) {
                            match emby::test_server_lines(&srv).await {
                                Ok(res) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                    tag: "route_switch_tested".into(),
                                    payload: json!(res),
                                    error: None,
                                })),
                                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                    tag: "route_switch_tested".into(),
                                    payload: Value::Null,
                                    error: Some(e),
                                })),
                            }
                        }
                    });
                }
            }
            TheaterAction::SwitchRoute { server_id, url } => {
                self.switch_server_route(&server_id, &url);
            }
            TheaterAction::UpdatePlayerSettings(next) => self.save_player_settings(next),
            TheaterAction::ApplyAnime4k(preset) => {
                self.settings.anime4k_preset = preset.clone();
                self.save_player_settings(self.settings.clone());
                if let Err(e) = self.mpv.set_anime4k(&preset) {
                    self.push_toast(e, true);
                }
            }
            TheaterAction::ApplyToneMapping(tm) => {
                self.settings.tone_mapping = tm.clone();
                self.save_player_settings(self.settings.clone());
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "tone-mapping", tm]
                }));
            }
            TheaterAction::ApplyDeband(enabled) => {
                self.settings.deband = enabled;
                self.save_player_settings(self.settings.clone());
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "deband", if enabled { "yes" } else { "no" }]
                }));
            }
            TheaterAction::ApplyHdrPassthrough(enabled) => {
                self.settings.hdr_passthrough = enabled;
                self.save_player_settings(self.settings.clone());
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "target-colorspace-hint", if enabled { "yes" } else { "no" }]
                }));
            }
            TheaterAction::ApplyEq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => {
                self.settings.brightness = brightness;
                self.settings.contrast = contrast;
                self.settings.saturation = saturation;
                self.settings.gamma = gamma;
                self.save_player_settings(self.settings.clone());
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "brightness", brightness]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "contrast", contrast]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "saturation", saturation]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "gamma", gamma]
                }));
            }
            TheaterAction::ApplyGeometry {
                aspect,
                zoom,
                rotate,
            } => {
                self.settings.aspect_mode = aspect.clone();
                self.settings.video_zoom = zoom;
                self.settings.video_rotate = rotate;
                self.save_player_settings(self.settings.clone());
                let (aspect_override, panscan) = match aspect.as_str() {
                    "fill" => ("-1", 1.0_f64),
                    "auto" | "" => ("-1", 0.0_f64),
                    other => (other, 0.0_f64),
                };
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "video-aspect-override", aspect_override]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "panscan", panscan]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "video-zoom", zoom.clamp(-0.5, 1.5)]
                }));
                let rot = match rotate {
                    90 => 90,
                    180 => 180,
                    270 => 270,
                    _ => 0,
                };
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "video-rotate", rot]
                }));
            }
            TheaterAction::ApplyPrimarySubStyle => {
                self.settings.clamp_in_place();
                let req = SubtitleStyleRequest {
                    sub_font: self.settings.sub_font.clone(),
                    sub_bold: self.settings.sub_bold,
                    sub_border_size: self.settings.sub_border_size,
                    sub_shadow_offset: self.settings.sub_shadow_offset,
                    sub_ass_override: self.settings.sub_ass_override.clone(),
                };
                if let Ok(res) = self.mpv.apply_subtitle_style(&req) {
                    self.resolved_sub_font = res.resolved_font;
                }
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "sub-font-size", self.settings.sub_font_size]
                }));
                let _ = self.mpv.send_raw_command(json!({
                    "command": ["set_property", "sub-pos", self.settings.sub_pos]
                }));
                self.save_player_settings(self.settings.clone());
            }
            TheaterAction::Danmaku(dm_act) => self.handle_danmaku_action(dm_act),
            TheaterAction::MinimizeWindow => {
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::minimize(hwnd);
                }
            }
            TheaterAction::ToggleMaximizeWindow => {
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::toggle_maximize(hwnd);
                    let active_vh = self.mpv.active_video_hwnd().unwrap_or(0);
                    let ov_h = self.overlay_hwnd.unwrap_or(0);
                    window_chrome::ensure_theater_sync(hwnd, active_vh, ov_h);
                }
            }
            TheaterAction::StartWindowDrag => {
                if !self.theater.is_fullscreen {
                    if self.overlay_hwnd.is_some() {
                        if let Some(hwnd) = self.main_hwnd {
                            window_chrome::start_window_drag(hwnd);
                        }
                    } else {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                }
            }
            TheaterAction::CloseWindow => {
                self.exit_player(ctx);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn handle_danmaku_action(&mut self, action: DanmakuAction) {
        match action {
            DanmakuAction::None | DanmakuAction::CloseDrawer => {}
            DanmakuAction::ToggleEnabled(enabled) => {
                let mut next = self.settings.clone();
                next.danmaku_enabled = enabled;
                self.save_player_settings(next);
            }
            DanmakuAction::UpdateSettings(next) => {
                self.save_player_settings(next);
            }
            DanmakuAction::SearchAnime(q) => {
                self.theater.danmaku.searching = true;
                let proxy = self
                    .active_server()
                    .map(|s| s.proxy_url.clone())
                    .unwrap_or_default();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match danmaku::search_dandanplay(&q, None, &proxy).await {
                        Ok(m) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "danmaku_searched".into(),
                            payload: json!(m),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "danmaku_searched".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            DanmakuAction::LoadEpisode(ep_id) => {
                let proxy = self
                    .active_server()
                    .map(|s| s.proxy_url.clone())
                    .unwrap_or_default();
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    match danmaku::fetch_dandanplay_comments(ep_id, &proxy).await {
                        Ok(items) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "danmaku_loaded_ep".into(),
                            payload: json!(items),
                            error: None,
                        })),
                        Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                            tag: "danmaku_loaded_ep".into(),
                            payload: Value::Null,
                            error: Some(e),
                        })),
                    }
                });
            }
            DanmakuAction::ImportXml => {
                let bus = self.bus.clone();
                self.rt.spawn(async move {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_title("Import XML Danmaku")
                        .add_filter("Danmaku XML", &["xml"])
                        .pick_file()
                        .await;
                    if let Some(h) = picked {
                        let p = h.path().to_string_lossy().to_string();
                        match danmaku::load_xml_danmaku_file(&p) {
                            Ok(items) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "danmaku_loaded_ep".into(),
                                payload: json!(items),
                                error: None,
                            })),
                            Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                tag: "danmaku_loaded_ep".into(),
                                payload: Value::Null,
                                error: Some(e),
                            })),
                        }
                    }
                });
            }
        }
    }

    // ==================== Drag & Drop Handler (Both Viewports) ====================

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        for f in dropped {
            let path = f.path();
            let path_str = path.to_string_lossy().to_string();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();

            if self.theater.active {
                if matches!(
                    ext.as_str(),
                    "ass" | "ssa" | "srt" | "vtt" | "sub" | "sup" | "idx"
                ) {
                    match self.mpv.add_subtitle(&path_str) {
                        Ok(()) => self.push_toast(
                            format!(
                                "{}: {}",
                                tr(self.lang, "已挂载外挂字幕", "Loaded subtitle"),
                                path.file_name().and_then(|n| n.to_str()).unwrap_or(&path_str)
                            ),
                            false,
                        ),
                        Err(e) => self.push_toast(e, true),
                    }
                    continue;
                }
                if ext == "xml" {
                    match danmaku::load_xml_danmaku_file(&path_str) {
                        Ok(items) => {
                            let n = items.len();
                            self.theater.danmaku.items = items;
                            if !self.settings.danmaku_enabled {
                                let mut next = self.settings.clone();
                                next.danmaku_enabled = true;
                                self.save_player_settings(next);
                            }
                            self.push_toast(
                                match self.lang {
                                    UiLang::Zh => format!("已加载 {n} 条 XML 弹幕"),
                                    UiLang::En => format!("Loaded {n} XML danmaku"),
                                },
                                false,
                            );
                        }
                        Err(e) => self.push_toast(e, true),
                    }
                    continue;
                }
            }

            if let Ok(insp) = local_media::inspect_local_media_path(&path_str) {
                let force_popout = if self.theater.active {
                    Some(!self.theater.mpv_state.embedded)
                } else {
                    None
                };
                self.start_local_playback(insp, force_popout);
                return;
            }
        }
    }

    // ==================== TestDriver Execution & State Snapshot ====================

    fn process_test_actions(&mut self, ctx: &egui::Context) {
        while let Some(PendingTestAction { payload, reply }) = self.test_driver.pop_action() {
            if payload.action == "capture_frame" {
                self.handle_capture_frame_test_action(ctx, payload, reply);
                continue;
            }
            let res = self.execute_single_test_action(ctx, payload);
            if let Ok(ref val) = res {
                if val.get("closing").and_then(|v| v.as_bool()) == Some(true) {
                    let _ = reply.send(Ok(json!({ "closing": true })));
                    self.exit_player(ctx);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
            let _ = reply.send(res);
        }
    }

    fn handle_capture_frame_test_action(
        &mut self,
        ctx: &egui::Context,
        p: TestActionPayload,
        reply: tokio::sync::oneshot::Sender<Result<Value, String>>,
    ) {
        let Some(raw_out) = p.out_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            let _ = reply.send(Err("capture_frame requires outPath".to_string()));
            return;
        };
        let out_path = std::path::PathBuf::from(raw_out);
        let composite_mpv = p.composite_mpv.unwrap_or(false)
            && self.theater.active
            && self.theater.mpv_state.embedded;
        let libmpv_active = self.mpv.is_inprocess_libmpv_active();

        if composite_mpv && !libmpv_active {
            self.theater.last_mouse_move_instant = Instant::now();
            let (ov_tx, ov_rx) = tokio::sync::oneshot::channel::<Arc<egui::ColorImage>>();
            self.pending_overlay_screenshot = Some(ov_tx);
            ctx.request_repaint();

            let mpv = self.mpv.clone();
            self.rt.spawn(async move {
                let tmp_mpv = out_path.with_extension(format!("mpv-{}.png", Uuid::new_v4().simple()));
                if let Err(e) = mpv.screenshot_to_path(&tmp_mpv) {
                    let _ = reply.send(Err(format!("mpv screenshot_to_path failed: {e}")));
                    return;
                }

                let ov_img = match tokio::time::timeout(Duration::from_secs(6), ov_rx).await {
                    Ok(Ok(img)) => img,
                    Ok(Err(_)) => {
                        let _ = std::fs::remove_file(&tmp_mpv);
                        let _ = reply.send(Err("overlay screenshot channel dropped".to_string()));
                        return;
                    }
                    Err(_) => {
                        let _ = std::fs::remove_file(&tmp_mpv);
                        let _ = reply.send(Err("timed out waiting for overlay GPU framebuffer".to_string()));
                        return;
                    }
                };

                // Poll until mpv finishes flushing the D3D11 + libass PNG to disk
                let mut mpv_decoded = None;
                for _ in 0..60 {
                    let tmp_clone = tmp_mpv.clone();
                    let attempt = tokio::task::spawn_blocking(move || {
                        let meta = std::fs::metadata(&tmp_clone).ok()?;
                        if meta.len() < 128 {
                            return None;
                        }
                        image::open(&tmp_clone).ok().map(|im| im.to_rgba8())
                    })
                    .await
                    .ok()
                    .flatten();
                    if let Some(rgba) = attempt {
                        mpv_decoded = Some(rgba);
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(60)).await;
                }
                let _ = std::fs::remove_file(&tmp_mpv);

                let Some(mpv_rgba) = mpv_decoded else {
                    let _ = reply.send(Err("timed out waiting for MPV D3D11 screenshot file".to_string()));
                    return;
                };

                let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
                    let [ov_w_us, ov_h_us] = ov_img.resolution();
                    let ov_w = ov_w_us as u32;
                    let ov_h = ov_h_us as u32;
                    if ov_w == 0 || ov_h == 0 {
                        return Err("empty overlay framebuffer".to_string());
                    }

                    let (mpv_w, mpv_h) = mpv_rgba.dimensions();
                    let mut canvas = image::RgbaImage::from_pixel(ov_w, ov_h, image::Rgba([0, 0, 0, 255]));
                    if mpv_w > 0 && mpv_h > 0 {
                        let scale = (ov_w as f64 / mpv_w as f64).min(ov_h as f64 / mpv_h as f64);
                        let dst_w = ((mpv_w as f64 * scale).round() as u32).clamp(1, ov_w);
                        let dst_h = ((mpv_h as f64 * scale).round() as u32).clamp(1, ov_h);
                        let off_x = (ov_w.saturating_sub(dst_w)) / 2;
                        let off_y = (ov_h.saturating_sub(dst_h)) / 2;
                        let resized = image::imageops::resize(
                            &mpv_rgba,
                            dst_w,
                            dst_h,
                            image::imageops::FilterType::CatmullRom,
                        );
                        image::imageops::replace(&mut canvas, &resized, off_x as i64, off_y as i64);
                    }

                    // Premultiplied Porter-Duff src-over blend of real egui_glow overlay over MPV D3D11 video
                    for (dst_px, src_c) in canvas.pixels_mut().zip(ov_img.pixels().iter()) {
                        let a = src_c.a() as u16;
                        if a == 0 {
                            continue;
                        }
                        if a == 255 {
                            *dst_px = image::Rgba([src_c.r(), src_c.g(), src_c.b(), 255]);
                        } else {
                            let inv = 255 - a;
                            let r = (src_c.r() as u16 + (dst_px[0] as u16 * inv + 127) / 255).min(255) as u8;
                            let g = (src_c.g() as u16 + (dst_px[1] as u16 * inv + 127) / 255).min(255) as u8;
                            let b = (src_c.b() as u16 + (dst_px[2] as u16 * inv + 127) / 255).min(255) as u8;
                            *dst_px = image::Rgba([r, g, b, 255]);
                        }
                    }

                    if let Some(parent) = out_path.parent() {
                        if !parent.as_os_str().is_empty() {
                            std::fs::create_dir_all(parent)
                                .map_err(|e| format!("create screenshot dir failed: {e}"))?;
                        }
                    }
                    canvas
                        .save(&out_path)
                        .map_err(|e| format!("save composited screenshot failed: {e}"))?;
                    let bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                    Ok(json!({
                        "mode": "GpuFramebuffer+MpvD3D11",
                        "width": ov_w,
                        "height": ov_h,
                        "bytes": bytes,
                        "mpvVideoSize": [mpv_w, mpv_h]
                    }))
                })
                .await
                .map_err(|e| format!("join screenshot task failed: {e}"))
                .and_then(|r| r);

                let _ = reply.send(res);
            });
            return;
        }

        if composite_mpv && libmpv_active {
            self.theater.last_mouse_move_instant = Instant::now();
        }
        let canvas_bg = if self.theater.active && self.theater.mpv_state.embedded {
            Color32::BLACK
        } else {
            ThemeTokens::for_mode(self.theme).canvas
        };
        let mode_label = if composite_mpv && libmpv_active {
            "LibmpvOpenGL"
        } else {
            "GpuFramebuffer"
        };
        let mpv_video_size = (composite_mpv && libmpv_active).then_some([
            self.theater.mpv_state.video_width,
            self.theater.mpv_state.video_height,
        ]);
        let rt = self.rt.clone();
        let reply_slot = Arc::new(Mutex::new(Some(reply)));
        ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        ctx.request_screenshot(move |img: Arc<egui::ColorImage>| {
            let reply_opt = reply_slot.lock().ok().and_then(|mut g| g.take());
            rt.spawn(async move {
                let res = tokio::task::spawn_blocking(move || -> Result<Value, String> {
                    let [w_us, h_us] = img.resolution();
                    let w = w_us as u32;
                    let h = h_us as u32;
                    if w == 0 || h == 0 {
                        return Err("empty root GPU framebuffer".to_string());
                    }
                    let raw = composite_screenshot_rgba(img.pixels(), canvas_bg);
                    let rgba = image::RgbaImage::from_raw(w, h, raw)
                        .ok_or_else(|| "failed to build RGBA image buffer".to_string())?;
                    if let Some(parent) = out_path.parent() {
                        if !parent.as_os_str().is_empty() {
                            std::fs::create_dir_all(parent)
                                .map_err(|e| format!("create screenshot dir failed: {e}"))?;
                        }
                    }
                    rgba.save(&out_path)
                        .map_err(|e| format!("save GPU screenshot failed: {e}"))?;
                    let bytes = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                    let mut out = json!({
                        "mode": mode_label,
                        "width": w,
                        "height": h,
                        "bytes": bytes
                    });
                    if let Some(vs) = mpv_video_size {
                        out["mpvVideoSize"] = json!(vs);
                    }
                    Ok(out)
                })
                .await
                .map_err(|e| format!("join screenshot task failed: {e}"))
                .and_then(|r| r);

                if let Some(tx) = reply_opt {
                    let _ = tx.send(res);
                }
            });
        });
        ctx.request_repaint();
    }

    fn execute_single_test_action(
        &mut self,
        ctx: &egui::Context,
        p: TestActionPayload,
    ) -> Result<Value, String> {
        match p.action.as_str() {
            "focus_window" => {
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::focus_window(hwnd);
                }
                Ok(json!({ "focused": true }))
            }
            "set_theme" => {
                let mode = ThemeMode::from_pref_str(p.theme.as_deref().unwrap_or("dark"));
                self.set_theme(ctx, mode);
                Ok(json!({ "theme": self.theme.as_pref_str() }))
            }
            "set_lang" => {
                let lang = UiLang::from_pref_str(p.lang.as_deref().unwrap_or("zh"));
                self.set_lang(lang);
                Ok(json!({ "lang": self.lang.as_pref_str() }))
            }
            "set_topbar_collapsed" => {
                let collapsed = p.collapsed.unwrap_or(!self.prefs.topbar_collapsed);
                self.set_topbar_collapsed(collapsed);
                Ok(json!({ "topbarCollapsed": collapsed }))
            }
            "set_sidebar_mode" => {
                let mode = SidebarMode::from_pref_str(p.mode.as_deref().unwrap_or("hover"));
                self.set_sidebar_mode(mode);
                Ok(json!({ "sidebarMode": mode.as_pref_str() }))
            }
            "set_sidebar_drawer" => {
                let open = p
                    .open
                    .or(p.drawer)
                    .or(p.enabled)
                    .unwrap_or(!self.sidebar_state.drawer_open);
                self.sidebar_state.drawer_open = open;
                if !open && self.sidebar_state.mode == SidebarMode::Pinned {
                    self.set_sidebar_mode(SidebarMode::Hover);
                }
                ctx.request_repaint();
                Ok(json!({
                    "sidebarDrawerOpen": self.sidebar_state.drawer_open,
                    "sidebarMode": self.sidebar_state.mode.as_pref_str(),
                }))
            }
            "set_preplay_expanded" => {
                let expanded = p.open.or(p.enabled).unwrap_or(true);
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::unique("detail_test_preplay_expanded"), expanded);
                });
                ctx.request_repaint();
                Ok(json!({ "preplayExpanded": expanded }))
            }
            "set_libraries_open" => {
                let open = p.open.unwrap_or(!self.sidebar_state.libs_open);
                self.sidebar_state.libs_open = open;
                Ok(json!({ "librariesOpen": open }))
            }
            "navigate_home" => {
                self.replace_root_route(AppRoute::Home);
                Ok(json!({ "route": "home" }))
            }
            "navigate_library" => {
                let sid = p
                    .server_id
                    .or_else(|| self.active_server_id.clone())
                    .ok_or_else(|| "No active server".to_string())?;
                let view = p
                    .library_id
                    .as_deref()
                    .and_then(|lid| {
                        self.views
                            .iter()
                            .find(|v| v.get("Id").and_then(|x| x.as_str()) == Some(lid))
                    })
                    .or_else(|| self.views.first());
                let lib_id = p
                    .library_id
                    .or_else(|| view.and_then(|v| v.get("Id").and_then(|x| x.as_str()).map(str::to_string)))
                    .ok_or_else(|| "No library available".to_string())?;
                let lib_name = p
                    .title
                    .or_else(|| view.and_then(|v| v.get("Name").and_then(|x| x.as_str()).map(str::to_string)))
                    .unwrap_or_else(|| "Library".to_string());
                self.open_library(&sid, Some(lib_id.clone()), lib_name, false, None);
                Ok(json!({ "route": "library", "libraryId": lib_id }))
            }
            "navigate_detail" => {
                let sid = p
                    .server_id
                    .or_else(|| self.active_server_id.clone())
                    .ok_or_else(|| "No active server".to_string())?;
                let item_id = p
                    .item_id
                    .or_else(|| self.first_home_item_id())
                    .or_else(|| {
                        self.library_view
                            .items
                            .first()
                            .and_then(|v| v.get("Id").and_then(|x| x.as_str()).map(str::to_string))
                    })
                    .ok_or_else(|| "No item available for detail".to_string())?;
                self.open_detail(&sid, &item_id, None);
                Ok(json!({ "route": "detail", "itemId": item_id }))
            }
            "navigate_federated" => {
                self.open_federated();
                Ok(json!({ "route": "federated" }))
            }
            "navigate_settings" => {
                let tab = p.tab.as_deref().map(|t| match t {
                    "subtitle" => SettingsTab::SubtitlesVideo,
                    "cache" => SettingsTab::DiskCache,
                    "trakt" => SettingsTab::TraktSync,
                    "webdav" => SettingsTab::WebDavSync,
                    _ => SettingsTab::Playback,
                });
                self.open_settings_page(tab);
                Ok(json!({ "route": "settings" }))
            }
            "navigate_add_server" => {
                self.open_add_server_page();
                Ok(json!({ "route": "add_server" }))
            }
            "navigate_search" => {
                let sid = p
                    .server_id
                    .or_else(|| self.active_server_id.clone())
                    .or_else(|| self.servers.first().map(|s| s.id.clone()))
                    .ok_or_else(|| "No active server".to_string())?;
                let q = p.query.unwrap_or_default();
                self.open_search_matrix(&sid, q);
                Ok(json!({ "route": "search" }))
            }
            "open_episodes_drawer" => {
                let open = p
                    .open
                    .or(p.drawer)
                    .unwrap_or(!self.theater.episodes_drawer_open);
                self.theater.episodes_drawer_open = open;
                self.theater.last_mouse_move_instant = Instant::now();
                ctx.request_repaint();
                Ok(json!({ "open": open }))
            }
            "set_window_size" => {
                let w = p.width.unwrap_or(1280.0).max(840.0);
                let h = p.height.unwrap_or(720.0).max(600.0);
                if !self.theater.is_pip {
                    ctx.send_viewport_cmd_to(
                        ViewportId::ROOT,
                        ViewportCommand::MinInnerSize(vec2(w.min(960.0), h.min(620.0))),
                    );
                }
                ctx.send_viewport_cmd_to(
                    ViewportId::ROOT,
                    ViewportCommand::InnerSize(vec2(w, h)),
                );
                ctx.request_repaint();
                Ok(json!({ "width": w, "height": h }))
            }
            "open_command_palette" => {
                let open = p.open.unwrap_or(true);
                if open {
                    self.command_search.open_palette();
                } else {
                    self.command_search.close();
                }
                Ok(json!({ "open": self.command_search.open }))
            }
            "open_settings" => {
                let open = p.open.unwrap_or(true);
                if open {
                    if let Some(ref tab) = p.tab {
                        self.settings_sheet.active_tab = match tab.as_str() {
                            "subtitle" => SettingsTab::SubtitlesVideo,
                            "cache" => SettingsTab::DiskCache,
                            "trakt" => SettingsTab::TraktSync,
                            "webdav" => SettingsTab::WebDavSync,
                            _ => SettingsTab::Playback,
                        };
                    }
                    self.sync_settings_state_for_view();
                    if !self.theater.active && matches!(self.current_route(), AppRoute::Settings) {
                        self.settings_sheet.close();
                    } else {
                        self.settings_sheet.open_drawer();
                    }
                } else {
                    self.settings_sheet.close();
                }
                Ok(json!({ "open": self.settings_sheet.open }))
            }
            "open_local_media" => {
                let open = p.open.unwrap_or(true);
                if open {
                    self.local_media_dialog.open_dialog();
                } else {
                    self.local_media_dialog.close();
                }
                Ok(json!({ "open": self.local_media_dialog.open }))
            }
            "select_secondary_sub" => {
                if self.theater.active {
                    let pri = self.theater.mpv_state.primary_sid;
                    let disable = p.sid.as_ref().and_then(|v| v.as_str()) == Some("no")
                        || p.index == Some(-1);
                    let target_sid = if disable {
                        None
                    } else {
                        p.sid
                            .as_ref()
                            .and_then(|v| v.as_i64())
                            .or(p.index)
                            .or_else(|| {
                                let title_q = p.title.as_deref().map(str::trim).filter(|s| !s.is_empty());
                                self.theater
                                    .mpv_state
                                    .track_list
                                    .iter()
                                    .filter(|t| t.get("type").and_then(|v| v.as_str()) == Some("sub"))
                                    .filter(|t| t.get("id").and_then(|v| v.as_i64()) != pri)
                                    .find(|t| {
                                        if let Some(tq) = title_q {
                                            let tl = tq.to_ascii_lowercase();
                                            let name = t.get("title").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                                            let lang = t.get("lang").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                                            name.contains(&tl) || lang.contains(&tl)
                                        } else {
                                            true
                                        }
                                    })
                                    .and_then(|t| t.get("id").and_then(|v| v.as_i64()))
                            })
                    };
                    self.handle_theater_action(ctx, TheaterAction::SelectSecondarySub(target_sid));
                    Ok(json!({ "secondarySid": target_sid }))
                } else {
                    let disable = p.sid.as_ref().and_then(|v| v.as_str()) == Some("no")
                        || p.index == Some(-1);
                    if disable {
                        self.detail_view.selected_secondary_sub_index = None;
                        return Ok(json!({ "secondarySubIndex": Value::Null }));
                    }
                    let matched_idx = if let Some(idx) = p.index.or_else(|| p.sid.as_ref().and_then(|v| v.as_i64())) {
                        Some(idx)
                    } else {
                        let source_item = self
                            .detail_view
                            .focused_episode_id
                            .as_deref()
                            .and_then(|eid| {
                                self.detail_view.episodes.iter().find(|ep| {
                                    ep.get("Id").and_then(|v| v.as_str()) == Some(eid)
                                })
                            })
                            .or_else(|| self.detail_view.item.as_ref());
                        let sources = source_item
                            .and_then(|it| it.get("MediaSources"))
                            .and_then(|v| v.as_array())
                            .map(|a| a.as_slice())
                            .unwrap_or(&[]);
                        let src = self
                            .detail_view
                            .selected_source_id
                            .as_deref()
                            .and_then(|sid| sources.iter().find(|s| s.get("Id").and_then(|v| v.as_str()) == Some(sid)))
                            .or_else(|| sources.first());
                        let streams = src
                            .and_then(|s| s.get("MediaStreams"))
                            .and_then(|v| v.as_array())
                            .map(|a| a.as_slice())
                            .unwrap_or(&[]);
                        let title_q = p.title.as_deref().map(str::trim).filter(|s| !s.is_empty());
                        streams
                            .iter()
                            .filter(|s| s.get("Type").and_then(|v| v.as_str()) == Some("Subtitle"))
                            .filter(|s| {
                                s.get("Index").and_then(|v| v.as_i64())
                                    != self.detail_view.selected_primary_sub_index
                            })
                            .find(|s| {
                                if let Some(tq) = title_q {
                                    let tl = tq.to_ascii_lowercase();
                                    let dt = s.get("DisplayTitle").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                                    let tt = s.get("Title").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                                    let lg = s.get("Language").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
                                    dt.contains(&tl) || tt.contains(&tl) || lg.contains(&tl)
                                } else {
                                    true
                                }
                            })
                            .and_then(|s| s.get("Index").and_then(|v| v.as_i64()))
                    };
                    self.detail_view.selected_secondary_sub_index = matched_idx;
                    Ok(json!({ "secondarySubIndex": matched_idx }))
                }
            }
            "play_focused" => {
                let sid = p
                    .server_id
                    .or_else(|| self.active_server_id.clone())
                    .ok_or_else(|| "No active server".to_string())?;
                let iid = p
                    .item_id
                    .or_else(|| {
                        self.detail_view
                            .focused_episode_id
                            .clone()
                            .or_else(|| (!self.detail_view.item_id.is_empty()).then(|| self.detail_view.item_id.clone()))
                    })
                    .or_else(|| self.first_home_item_id())
                    .ok_or_else(|| "No playable item found".to_string())?;
                let eps = self.detail_view.episodes.clone();
                let seasons = self.detail_view.seasons.clone();
                let selected_season_id = self.detail_view.selected_season_id.clone();
                self.start_emby_playback(
                    &sid,
                    &iid,
                    PendingPlayOptions {
                        media_source_id: self.detail_view.selected_source_id.clone(),
                        audio_index: self.detail_view.selected_audio_index,
                        primary_sub_index: self.detail_view.selected_primary_sub_index,
                        secondary_sub_index: self.detail_view.selected_secondary_sub_index,
                        start_seconds: p.start_seconds,
                        episodes: eps,
                        seasons,
                        selected_season_id,
                        loop_file: p.loop_file.unwrap_or(false),
                        ..Default::default()
                    },
                );
                Ok(json!({ "playingItemId": iid }))
            }
            "seek" => {
                if let Some(sec) = p.seconds {
                    self.handle_theater_action(ctx, TheaterAction::SeekTo(sec));
                } else if let Some(rel) = p.relative {
                    self.handle_theater_action(ctx, TheaterAction::SeekRelative(rel));
                }
                if let Some(paused) = p.pause {
                    let _ = self.mpv.send_raw_command(json!({
                        "command": ["set_property", "pause", paused]
                    }));
                }
                Ok(json!({ "ok": true }))
            }
            "hover_timeline" => {
                self.theater.last_mouse_move_instant = Instant::now();
                let dur = self.theater.mpv_state.duration.max(1.0);
                let frac = p
                    .fraction
                    .or_else(|| p.seconds.map(|s| s / dur))
                    .unwrap_or(0.4)
                    .clamp(0.0, 1.0);
                ctx.data_mut(|d| {
                    d.insert_temp(Id::unique("theater_test_hover_fraction"), frac);
                });
                Ok(json!({ "fraction": frac }))
            }
            "open_sub_popover" => {
                self.theater.last_mouse_move_instant = Instant::now();
                let open = p.open.unwrap_or(true);
                self.theater.active_popover = if open {
                    TheaterPopover::DualSub
                } else {
                    TheaterPopover::None
                };
                Ok(json!({ "open": open }))
            }
            "open_video_controls" => {
                self.theater.last_mouse_move_instant = Instant::now();
                let open = p.open.unwrap_or(true);
                self.theater.active_popover = if open {
                    TheaterPopover::VideoControls
                } else {
                    TheaterPopover::None
                };
                ctx.request_repaint();
                Ok(json!({ "open": open }))
            }
            "open_more_menu" => {
                self.theater.last_mouse_move_instant = Instant::now();
                let open = p.open.unwrap_or(true);
                self.theater.active_popover = if open {
                    TheaterPopover::MoreMenu
                } else {
                    TheaterPopover::None
                };
                ctx.request_repaint();
                Ok(json!({ "open": open }))
            }
            "toggle_danmaku" => {
                let next_enabled = p.enabled.unwrap_or(!self.settings.danmaku_enabled);
                self.handle_danmaku_action(DanmakuAction::ToggleEnabled(next_enabled));
                Ok(json!({ "danmakuEnabled": next_enabled }))
            }
            "toggle_stats" => {
                self.theater.show_stats = p.open.unwrap_or(!self.theater.show_stats);
                ctx.request_repaint();
                Ok(json!({ "showStats": self.theater.show_stats }))
            }
            "select_server" => {
                let sid = p
                    .server_id
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "select_server requires serverId".to_string())?;
                if !self.servers.iter().any(|s| s.id == sid) {
                    return Err(format!("Unknown serverId: {sid}"));
                }
                self.select_server(sid);
                Ok(json!({ "activeServerId": self.active_server_id }))
            }
            "scroll_to" => {
                let y = p.offset_y.unwrap_or(0.0).max(0.0);
                let scrolled = y > 16.0;
                match self.current_route() {
                    AppRoute::Home => {
                        self.home_view.pending_scroll_y = Some(y);
                        self.home_view.scrolled = scrolled;
                    }
                    AppRoute::Detail { .. } => {
                        self.detail_view.pending_scroll_y = Some(y);
                        self.detail_view.scrolled = scrolled;
                    }
                    AppRoute::Library { .. }
                    | AppRoute::Favorites { .. }
                    | AppRoute::Unplayed { .. }
                    | AppRoute::Search { .. } => {
                        self.library_view.pending_scroll_y = Some(y);
                        self.library_view.scrolled = scrolled;
                    }
                    AppRoute::Federated => {
                        self.federated_view.pending_scroll_y = Some(y);
                        self.federated_view.scrolled = scrolled;
                    }
                    AppRoute::Person { .. } => {
                        self.person_view.pending_scroll_y = Some(y);
                        self.person_view.scrolled = scrolled;
                    }
                    AppRoute::Settings | AppRoute::AddServer => {}
                }
                ctx.request_repaint();
                Ok(json!({ "offsetY": y, "scrolled": scrolled }))
            }
            "set_ping_ms" => {
                if std::env::var_os("NERV_NATIVE_TEST_HTTP").is_none() {
                    return Err(
                        "set_ping_ms is only available when NERV_NATIVE_TEST_HTTP is set"
                            .to_string(),
                    );
                }
                self.test_ping_override = p.ping_ms;
                self.test_ping_locked = p.lock.unwrap_or(p.ping_ms.is_some());
                self.active_ping_ms = p.ping_ms;
                self.probing_latency = false;
                ctx.request_repaint();
                Ok(json!({
                    "activePingMs": self.active_ping_ms,
                    "locked": self.test_ping_locked
                }))
            }
            "stop_mpv" => {
                self.exit_player(ctx);
                Ok(json!({ "stopped": true }))
            }
            "close_app" => Ok(json!({ "closing": true })),
            other => Err(format!("Unknown test action: {other}")),
        }
    }

    fn first_home_item_id(&self) -> Option<String> {
        let b = &self.home_bundle.as_ref()?.bundle;
        for key in ["featured", "resume", "nextUp"] {
            if let Some(id) = b
                .pointer(&format!("/{key}/0/Id"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return Some(id.to_string());
            }
        }
        b.pointer("/latestByLibrary/0/items/0/Id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    fn publish_test_state(&self) {
        if !self.test_driver.is_enabled() {
            return;
        }
        let home_row_count = self
            .home_bundle
            .as_ref()
            .and_then(|b| b.bundle.get("latestByLibrary"))
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);

        let route_str = if self.active_server_id.is_none()
            && matches!(self.current_route(), AppRoute::Home)
        {
            "onboarding".to_string()
        } else {
            self.current_route().tag_name().to_string()
        };

        let detail_item_id = match self.current_route() {
            AppRoute::Detail { item_id, .. } => Some(item_id.clone()),
            _ => None,
        };

        let main_rect = self
            .main_hwnd
            .map(window_chrome::get_window_rect)
            .unwrap_or([0, 0, 0, 0]);
        let video_rect = self
            .mpv
            .active_video_hwnd()
            .map(window_chrome::get_window_rect)
            .unwrap_or([0, 0, 0, 0]);
        let overlay_rect = self
            .overlay_hwnd
            .map(window_chrome::get_window_rect)
            .unwrap_or([0, 0, 0, 0]);

        let snap = &self.theater.mpv_state;
        self.test_driver.update_state(SanitizedTestState {
            route: route_str,
            theme: self.theme.as_pref_str().to_string(),
            lang: self.lang.as_pref_str().to_string(),
            topbar_collapsed: self.prefs.topbar_collapsed,
            sidebar_mode: self.sidebar_state.mode.as_pref_str().to_string(),
            libraries_open: self.sidebar_state.libs_open,
            servers_count: self.servers.len(),
            active_server_id: self.active_server_id.clone(),
            active_ping_ms: self.active_ping_ms,
            home_loaded: self.home_bundle.is_some(),
            home_row_count,
            library_items_count: self.library_view.items.len(),
            detail_item_id,
            detail_loaded: !self.detail_view.loading && self.detail_view.item.is_some(),
            mpv_running: snap.running,
            mpv_backend: self.mpv.backend_label().to_string(),
            mpv_state: TestMpvState {
                time_pos: snap.time_pos,
                duration: snap.duration,
                video_width: snap.video_width,
                video_height: snap.video_height,
                video_fps: snap.video_fps,
                cache_speed: snap.cache_speed,
                primary_sid: snap.primary_sid,
                secondary_sid: snap.secondary_sid,
                sub_text: snap.sub_text.clone(),
                secondary_sub_text: snap.secondary_sub_text.clone(),
                hwdec_current: snap.hwdec_current.clone(),
            },
            hwnd_rects: TestHwndRects {
                main: main_rect,
                video: video_rect,
                overlay: overlay_rect,
            },
            frame_count: self.frame_count,
            rss_bytes: 0,
            private_bytes: 0,
            transparency_supported: self.transparency_supported,
            popout_mpv: self.settings.popout_mpv,
            settings_open: self.settings_sheet.open
                || matches!(self.current_route(), AppRoute::Settings),
            episodes_drawer_open: self.theater.episodes_drawer_open,
            sidebar_drawer_open: self.sidebar_state.drawer_open
                || self.sidebar_state.mode == SidebarMode::Pinned,
        });
    }

    // ==================== Shared Modal Dialog Renderer ====================

    fn render_shared_dialogs(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        let srv_act = render_server_dialog(ctx, tokens, self.lang, &mut self.server_dialog);
        self.handle_server_dialog_action(srv_act);

        let cmd_act = render_command_search(
            ctx,
            tokens,
            self.lang,
            &mut self.command_search,
            &self.servers,
            self.active_server_id.as_deref(),
            &self.views,
        );
        self.handle_command_search_action(cmd_act);

        let local_act = render_local_media_dialog(ctx, tokens, self.lang, &mut self.local_media_dialog);
        self.handle_local_media_action(local_act);

        let other_act =
            render_other_sources_dialog(ctx, tokens, self.lang, &mut self.other_sources_dialog);
        self.handle_other_sources_action(other_act);

        let sub_act =
            render_subtitle_search_dialog(ctx, tokens, self.lang, &mut self.subtitle_search_dialog);
        self.handle_subtitle_search_action(sub_act);

        let set_act = render_settings_sheet(
            ctx,
            tokens,
            self.lang,
            self.theme,
            &mut self.settings_sheet,
            &self.settings,
            &self.resolved_sub_font,
        );
        self.handle_settings_action(ctx, set_act);

        self.render_toasts(ctx, tokens);
    }

    fn render_toasts(&mut self, ctx: &egui::Context, tokens: &ThemeTokens) {
        self.toasts
            .retain(|t| t.created_at.elapsed() < Duration::from_secs(4));
        if self.toasts.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let mut dismiss_idx = None;
        let (anchor, offset) = if self.theater.active {
            // In Theater mode anchor below top-right OSD so toasts NEVER cover bottom-right player controls
            (Align2::RIGHT_TOP, vec2(-18.0, 68.0))
        } else {
            (Align2::RIGHT_BOTTOM, vec2(-18.0, -18.0))
        };
        Area::new(Id::unique("nerv_toast_stack"))
            .order(Order::Tooltip)
            .anchor(anchor, offset)
            .show(ctx, |ui| {
                ui.set_max_width((screen.width() * 0.42).clamp(260.0, 420.0));
                ui.spacing_mut().item_spacing.y = 6.0;
                for (idx, t) in self.toasts.iter().enumerate() {
                    if toast_banner(ui, tokens, self.lang, &t.message, t.is_error) {
                        dismiss_idx = Some(idx);
                    }
                }
            });
        if let Some(i) = dismiss_idx {
            self.toasts.remove(i);
        }
    }
}

#[cfg(windows)]
fn find_thread_window_by_title(target_title: &str, exclude_hwnd: isize) -> Option<isize> {
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowTextW};

    struct SearchCtx<'a> {
        target: &'a str,
        exclude: isize,
        found: isize,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut SearchCtx<'_>);
        let hi = hwnd as isize;
        if hi == ctx.exclude {
            return 1;
        }
        let mut buf = [0u16; 128];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if title == ctx.target {
                ctx.found = hi;
                return 0;
            }
        }
        1
    }

    let mut ctx = SearchCtx {
        target: target_title,
        exclude: exclude_hwnd,
        found: 0,
    };
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(enum_cb),
            &mut ctx as *mut _ as LPARAM,
        );
    }
    if ctx.found != 0 {
        Some(ctx.found)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn find_thread_window_by_title(_target_title: &str, _exclude_hwnd: isize) -> Option<isize> {
    None
}

impl eframe::App for NervCinemaApp {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let Some(gl) = gl {
            self.mpv.destroy_gl_resources(gl);
        }
        destroy_gl_resources(gl);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        compute_clear_color(
            self.theater.active,
            self.theater.mpv_state.embedded,
            self.mpv.is_inprocess_libmpv_active(),
            self.theme,
        )
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.saturating_add(1);
        self.textures.begin_frame();

        if !self.chrome_installed {
            if let Some(hwnd) = window_chrome::extract_hwnd(frame) {
                self.main_hwnd = Some(hwnd);
                let _ = window_chrome::install_chrome(hwnd);
                self.chrome_installed = true;
            }
        }

        if let Some(hwnd) = self.main_hwnd {
            self.is_maximized = window_chrome::is_maximized(hwnd);
        }

        self.drain_core_events(ctx);
        self.textures.drain_uploads(
            ctx,
            &mut self.pending_uploads,
            DEFAULT_MAX_UPLOADS_PER_FRAME,
        );
        if self.pending_uploads.is_empty() && self.pending_uploads.capacity() > 32 {
            self.pending_uploads.shrink_to_fit();
        }
        if let Some(due) = self.working_set_trim_due {
            let now = Instant::now();
            if now >= due && self.pending_uploads.is_empty() {
                crate::test_driver::trim_process_working_set();
                self.working_set_trim_count = self.working_set_trim_count.saturating_add(1);
                if self.working_set_trim_count == 1 {
                    let next = now + Duration::from_millis(1200);
                    self.working_set_trim_due = Some(next);
                    ctx.request_repaint_after(Duration::from_millis(1200));
                } else {
                    self.working_set_trim_due = None;
                }
            } else {
                let wait = due
                    .saturating_duration_since(now)
                    .max(Duration::from_millis(80));
                ctx.request_repaint_after(wait);
            }
        }
        if self.test_driver.is_enabled() {
            self.process_test_actions(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let tokens = ThemeTokens::for_mode(self.theme);

        // Unconditionally drain pending libmpv GL init / teardown every frame on ViewportId::ROOT
        // regardless of self.theater.active so first-play init and post-exit teardown never deadlock.
        if self.mpv.has_pending_render_work() {
            let mpv_gl = self.mpv.clone();
            let ctx_gl = ctx.clone();
            let cb = eframe::egui_glow::CallbackFn::new(move |_info, painter| {
                mpv_gl.process_gl_render_work(painter.gl(), &ctx_gl);
            });
            ui.painter().add(egui::PaintCallback {
                rect: egui::Rect::from_min_size(ctx.content_rect().min, vec2(1.0, 1.0)),
                callback: Arc::new(cb),
            });
        }

        // Global Ctrl+K / Cmd+K shortcut when not in embedded theater mode
        if !self.theater.active && ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
            self.command_search.toggle();
        }

        // Handle dropped files on root viewport
        self.handle_dropped_files(&ctx);

        // Theater Mode (Embedded vs Popout)
        if self.theater.active {
            if !self.has_open_modal_dialog() {
                if let Some(act) = handle_theater_hotkeys(&ctx, &mut self.theater) {
                    self.handle_theater_action(&ctx, act);
                }
            }

            if self.theater.active
                && self.theater.mpv_state.embedded
                && self.mpv.is_inprocess_libmpv_active()
            {
                // Single-Window In-Process libmpv OpenGL Composition on ViewportId::ROOT.
                // Do not spawn or bind NERV-Theater-Overlay or VideoHost; render video + HUD on the
                // same OpenGL canvas so Dual Kawase Liquid Glass blurs live video at 120Hz.
                if let (Some(main_h), Some(ov_h)) = (self.main_hwnd, self.overlay_hwnd.take()) {
                    overlay_sync::unbind_overlay(main_h, ov_h);
                }
                let srv_ref = self.active_server().cloned();
                let mut act = TheaterAction::None;
                CentralPanel::default()
                    .frame(Frame::NONE)
                    .show(ui, |ui| {
                        let stage_rect = ctx.content_rect();
                        ui.painter().rect_filled(
                            stage_rect,
                            egui::epaint::CornerRadius::ZERO,
                            Color32::BLACK,
                        );
                        let mpv_gl = self.mpv.clone();
                        let ctx_gl = ctx.clone();
                        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                            let vp = info.viewport_in_pixels();
                            let rect_phys =
                                [vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px];
                            let gl = painter.gl();
                            mpv_gl.process_gl_render_work(gl, &ctx_gl);
                            mpv_gl.render_gl_frame(gl, rect_phys, painter.intermediate_fbo());
                        });
                        ui.painter().add(egui::PaintCallback {
                            rect: stage_rect,
                            callback: Arc::new(cb),
                        });
                        act = render_theater_overlay(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.settings,
                            srv_ref.as_ref(),
                            &mut self.theater,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.thumbnails,
                        );
                    });
                self.handle_theater_action(&ctx, act);
                if let Some(season_id) = self.theater.pending_season_select.take() {
                    self.fetch_theater_season_episodes(&season_id);
                }
                self.render_shared_dialogs(&ctx, &tokens);
                self.publish_test_state();
                return;
            } else if self.theater.active && self.theater.mpv_state.embedded {
                // Paint solid cinema black behind WS_CLIPCHILDREN video_hwnd so the desktop
                // can never flash through during resizes or episode transitions, while keeping
                // the separate overlay viewport 100% alpha-transparent.
                ui.painter().rect_filled(
                    ctx.content_rect(),
                    egui::epaint::CornerRadius::ZERO,
                    Color32::BLACK,
                );

                // Self-heal video_hwnd, mpv's inner child window, and overlay_hwnd alignment
                // against main_hwnd's exact client area (zero-cost no-op when already aligned).
                if let Some(main_h) = self.main_hwnd {
                    let active_vh = self.mpv.active_video_hwnd().unwrap_or(0);
                    let ov_h = self.overlay_hwnd.unwrap_or(0);
                    window_chrome::ensure_theater_sync(main_h, active_vh, ov_h);
                }

                // Render all HUD, danmaku, OSD & dialogs inside synchronized transparent overlay viewport.
                let (main_pos, main_size, is_minimized) = ctx.input(|i| {
                    let vp = i.viewport();
                    let pos = vp.inner_rect.map(|r| r.min).unwrap_or(pos2(0.0, 0.0));
                    let sz = vp
                        .inner_rect
                        .map(|r| r.size())
                        .unwrap_or_else(|| ctx.content_rect().size());
                    let min = vp.minimized.unwrap_or(false);
                    (pos, sz, min)
                });

                let ov_builder = egui::ViewportBuilder::default()
                    .with_title("NERV-Theater-Overlay")
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_taskbar(false)
                    .with_resizable(false)
                    .with_position(main_pos)
                    .with_inner_size(main_size)
                    .with_visible(!is_minimized);

                let mut deferred_theater_act = TheaterAction::None;
                let mut should_bind_overlay = false;

                ctx.show_viewport_immediate(
                    ViewportId::from_hash_of("theater_overlay"),
                    ov_builder,
                    |ov_ui, _class| {
                        let ov_ctx = ov_ui.ctx().clone();
                        if self.overlay_hwnd.is_none() {
                            if let Some(main_h) = self.main_hwnd {
                                if let Some(ov_h) =
                                    find_thread_window_by_title("NERV-Theater-Overlay", main_h)
                                {
                                    self.overlay_hwnd = Some(ov_h);
                                    should_bind_overlay = true;
                                }
                            }
                        }

                        self.handle_dropped_files(&ov_ctx);
                        if !self.has_open_modal_dialog() {
                            if let Some(act) = handle_theater_hotkeys(&ov_ctx, &mut self.theater) {
                                deferred_theater_act = act;
                            }
                        }

                        let srv_ref = self.active_server().cloned();
                        CentralPanel::default()
                            .frame(Frame::NONE.fill(Color32::TRANSPARENT))
                            .show(ov_ui, |ui| {
                                let act = render_theater_overlay(
                                    ui,
                                    &tokens,
                                    self.lang,
                                    &mut self.settings,
                                    srv_ref.as_ref(),
                                    &mut self.theater,
                                    &mut self.textures,
                                    self.rt.handle(),
                                    &self.bus,
                                    &self.thumbnails,
                                );
                                if !matches!(act, TheaterAction::None) {
                                    deferred_theater_act = act;
                                }
                            });

                        // Render player-invoked dialogs on the overlay viewport so they appear above video_hwnd
                        self.render_shared_dialogs(&ov_ctx, &tokens);

                        if let Some(ov_tx) = self.pending_overlay_screenshot.take() {
                            let tx_slot = Arc::new(Mutex::new(Some(ov_tx)));
                            let full_rect = ov_ctx.content_rect();
                            let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
                                if let Some(tx) = tx_slot.lock().ok().and_then(|mut g| g.take()) {
                                    let img = painter.read_screen_rgba(info.screen_size_px);
                                    let _ = tx.send(Arc::new(img));
                                }
                            });
                            ov_ctx
                                .layer_painter(egui::LayerId::new(
                                    Order::Debug,
                                    Id::unique("theater_overlay_capture_cb"),
                                ))
                                .add(egui::PaintCallback {
                                    rect: full_rect,
                                    callback: Arc::new(cb),
                                });
                        }
                    },
                );

                if should_bind_overlay {
                    if let (Some(main_h), Some(ov_h)) = (self.main_hwnd, self.overlay_hwnd) {
                        let _ = overlay_sync::bind_overlay(main_h, ov_h);
                    }
                }
                if !matches!(deferred_theater_act, TheaterAction::None) {
                    self.handle_theater_action(&ctx, deferred_theater_act);
                }
                if let Some(season_id) = self.theater.pending_season_select.take() {
                    self.fetch_theater_season_episodes(&season_id);
                }
                self.publish_test_state();
                return;
            } else if self.theater.active {
                // Popout MPV mode: render remote controls directly inside main window
                if let (Some(main_h), Some(ov_h)) = (self.main_hwnd, self.overlay_hwnd.take()) {
                    overlay_sync::unbind_overlay(main_h, ov_h);
                }
                let srv_ref = self.active_server().cloned();
                let mut act = TheaterAction::None;
                CentralPanel::default()
                    .frame(Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        act = render_theater_overlay(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.settings,
                            srv_ref.as_ref(),
                            &mut self.theater,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.thumbnails,
                        );
                    });
                self.handle_theater_action(&ctx, act);
                if let Some(season_id) = self.theater.pending_season_select.take() {
                    self.fetch_theater_season_episodes(&season_id);
                }
                self.render_shared_dialogs(&ctx, &tokens);
                self.publish_test_state();
                return;
            }
        }

        // Clean up overlay binding if playback is not active
        if let (Some(main_h), Some(ov_h)) = (self.main_hwnd, self.overlay_hwnd.take()) {
            overlay_sync::unbind_overlay(main_h, ov_h);
        }

        // ==================== Normal Browsing Shell ====================
        let full_rect = ctx.content_rect();
        ui.painter()
            .rect_filled(full_rect, egui::epaint::CornerRadius::ZERO, tokens.canvas);
        paint_ambient_backdrop(ui, full_rect, &tokens);

        let active_route = self.current_route().clone();
        let sidebar_route = match &active_route {
            AppRoute::Home => SidebarActiveRoute::Home,
            AppRoute::Favorites { .. } => SidebarActiveRoute::Favorites,
            AppRoute::Unplayed { .. } => SidebarActiveRoute::Unplayed,
            AppRoute::Federated => SidebarActiveRoute::Federated,
            AppRoute::Library {
                server_id,
                library_id,
                ..
            } => SidebarActiveRoute::Library {
                server_id,
                library_id,
            },
            AppRoute::Settings => SidebarActiveRoute::Settings,
            AppRoute::AddServer => SidebarActiveRoute::AddServer,
            AppRoute::Search { .. } | AppRoute::Detail { .. } | AppRoute::Person { .. } => {
                SidebarActiveRoute::Other
            }
        };

        let sb_act = render_sidebar(
            &ctx,
            ui,
            &tokens,
            &mut self.sidebar_state,
            &SidebarInput {
                servers: &self.servers,
                active_server_id: self.active_server_id.as_deref(),
                views: &self.views,
                active_route: sidebar_route,
                unwatched_count: self.unwatched_count,
                mpv_available: self.mpv_available,
                lang: self.lang,
            },
        );
        self.handle_sidebar_action(sb_act);

        let mut pending_home_act = HomeAction::None;
        let mut pending_lib_act = LibraryAction::None;
        let mut pending_detail_act = DetailAction::None;
        let mut pending_person_act = PersonAction::None;
        let mut pending_fed_act = FederatedAction::None;
        let mut pending_settings_act = SettingsSheetAction::None;
        let mut pending_add_server_act = ServerDialogAction::None;
        let mut topbar_act = TopbarAction::None;

        CentralPanel::default()
            .frame(Frame::NONE)
            .show(ui, |ui| {
                let canvas_rect = ui.max_rect();

                // Active Route Content
                match &active_route {
                    AppRoute::Settings => {
                        self.settings_sheet
                            .sync_player_settings(&self.settings, &self.resolved_sub_font);
                        pending_settings_act = render_settings_page(
                            ui,
                            &mut self.settings_sheet,
                            &tokens,
                            self.lang,
                            self.prefs.topbar_collapsed,
                        );
                    }
                    AppRoute::AddServer => {
                        let bound_servers: Vec<BoundServerItem> =
                            self.servers.iter().map(BoundServerItem::from).collect();
                        pending_add_server_act = render_add_server_page(
                            ui,
                            &mut self.add_server_page,
                            &bound_servers,
                            self.active_server_id.as_deref(),
                            &tokens,
                            self.lang,
                            self.prefs.topbar_collapsed,
                        );
                    }
                    AppRoute::Federated => {
                        pending_fed_act = render_federated_view(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.federated_view,
                            &self.servers,
                            self.prefs.topbar_collapsed,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.store,
                            &self.image_cache,
                            self.catalog_db.as_ref(),
                        );
                    }
                    _ if self.active_server_id.is_none() => {
                        pending_home_act = render_onboarding_welcome(ui, &tokens, self.lang);
                    }
                    AppRoute::Home => {
                        self.sync_home_username();
                        let sid = self.active_server_id.clone().unwrap_or_default();
                        let sname = self
                            .active_server()
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                        pending_home_act = render_home_view(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.home_view,
                            self.home_bundle.as_ref(),
                            self.home_loading,
                            self.home_offline,
                            &sid,
                            &sname,
                            self.sync_progress.as_ref(),
                            self.watch_sync_count,
                            self.prefs.topbar_collapsed,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.store,
                            &self.image_cache,
                            self.catalog_db.as_ref(),
                        );
                    }
                    AppRoute::Library { .. }
                    | AppRoute::Favorites { .. }
                    | AppRoute::Unplayed { .. }
                    | AppRoute::Search { .. } => {
                        if matches!(active_route, AppRoute::Search { .. }) {
                            self.library_view.search_matrix_mode = true;
                        }
                        pending_lib_act = render_library_view(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.library_view,
                            self.sync_progress.as_ref(),
                            self.prefs.topbar_collapsed,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.store,
                            &self.image_cache,
                            self.catalog_db.as_ref(),
                        );
                    }
                    AppRoute::Detail { .. } => {
                        pending_detail_act = render_detail_view(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.detail_view,
                            &self.settings.anime4k_preset,
                            self.prefs.topbar_collapsed,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.store,
                            &self.image_cache,
                            self.catalog_db.as_ref(),
                        );
                    }
                    AppRoute::Person { .. } => {
                        pending_person_act = render_person_view(
                            ui,
                            &tokens,
                            self.lang,
                            &mut self.person_view,
                            self.prefs.topbar_collapsed,
                            &mut self.textures,
                            self.rt.handle(),
                            &self.bus,
                            &self.store,
                            &self.image_cache,
                            self.catalog_db.as_ref(),
                        );
                    }
                }

                // Floating Custom Frameless Topbar over main canvas
                let can_back = self.route_stack.len() > 1;
                let active_srv = self.active_server();
                let top_scrolled = match &active_route {
                    AppRoute::Home => self.home_view.scrolled,
                    AppRoute::Detail { .. } => self.detail_view.scrolled,
                    AppRoute::Library { .. }
                    | AppRoute::Favorites { .. }
                    | AppRoute::Unplayed { .. }
                    | AppRoute::Search { .. } => self.library_view.scrolled,
                    AppRoute::Federated => self.federated_view.scrolled,
                    AppRoute::Person { .. } => self.person_view.scrolled,
                    AppRoute::Settings | AppRoute::AddServer => false,
                };
                let (sync_running, sync_synced_count, sync_total_count) = match &self.sync_progress
                {
                    Some(st) => (
                        st.running,
                        st.synced_count.max(0) as usize,
                        st.total_count.max(0) as usize,
                    ),
                    None => (false, 0, 0),
                };
                let from_cache = self.home_bundle.as_ref().is_some_and(|b| b.from_cache);
                let active_nav = match &active_route {
                    AppRoute::Home => TopbarNavTab::Home,
                    AppRoute::Library { .. } | AppRoute::Search { .. } => TopbarNavTab::Libraries,
                    AppRoute::Federated => TopbarNavTab::Federated,
                    AppRoute::Favorites { .. } => TopbarNavTab::Favorites,
                    AppRoute::Unplayed { .. } => TopbarNavTab::Unplayed,
                    AppRoute::Detail { .. }
                    | AppRoute::Person { .. }
                    | AppRoute::Settings
                    | AppRoute::AddServer => TopbarNavTab::None,
                };
                let tb_state = TopbarState {
                    can_go_back: can_back,
                    show_sidebar_toggle: true,
                    active_nav,
                    has_any_server: !self.servers.is_empty(),
                    active_server_name: active_srv.map(|s| s.name.clone()),
                    active_server_host: active_srv.map(|s| s.url.clone()),
                    active_ping_ms: self.active_ping_ms,
                    mpv_available: self.mpv_available,
                    loading_home: self.home_loading,
                    probing_latency: self.probing_latency,
                    is_maximized: self.is_maximized,
                    topbar_collapsed: self.prefs.topbar_collapsed,
                    top_scrolled,
                    utility_popover_open: self.topbar_utility_open,
                    sync_running,
                    sync_synced_count,
                    sync_total_count,
                    watch_sync_count: self.watch_sync_count,
                    from_cache,
                    lang: self.lang,
                    theme: self.theme,
                };
                let sidebar_toggle_offset = if tb_state.show_sidebar_toggle {
                    40.0
                } else {
                    0.0
                };
                self.topbar_route_anchor = pos2(
                    canvas_rect.min.x
                        + 18.0
                        + sidebar_toggle_offset
                        + if can_back { 40.0 } else { 0.0 },
                    canvas_rect.min.y + 54.0,
                );
                topbar_act = render_topbar(ui, &tokens, &tb_state, canvas_rect);
            });

        self.handle_topbar_action(&ctx, topbar_act);
        self.handle_home_action(pending_home_act);
        if self.home_view.pending_open_continue_watching {
            self.home_view.pending_open_continue_watching = false;
            if let Some(sid) = self.active_server_id.clone() {
                self.open_unplayed(&sid);
            }
        }
        if self.home_view.pending_open_all_recent {
            self.home_view.pending_open_all_recent = false;
            if let Some(sid) = self.active_server_id.clone() {
                self.open_search_matrix(&sid, String::new());
            }
        }
        self.handle_library_action(pending_lib_act);
        self.handle_detail_action(pending_detail_act);
        self.handle_person_action(pending_person_act);
        self.handle_federated_action(pending_fed_act);
        self.handle_settings_action(&ctx, pending_settings_act);
        self.handle_server_dialog_action_for(pending_add_server_act, true);
        if let Some(bound_act) = self.add_server_page.take_pending_bound_action() {
            match bound_act {
                BoundServerAction::Select(sid) => self.select_server(&sid),
                BoundServerAction::Edit(sid) => {
                    if let Some(srv) = self.servers.iter().find(|s| s.id == sid).cloned() {
                        self.server_dialog.open_edit(&srv);
                    }
                }
                BoundServerAction::Remove(sid) => self.delete_server(&sid),
            }
        }

        if let Some(srv) = self.active_server().cloned() {
            let route_act = render_route_switch_popover(
                &ctx,
                &tokens,
                self.lang,
                &mut self.topbar_route_switch,
                &srv,
                self.topbar_route_anchor,
            );
            match route_act {
                RouteSwitchAction::None => {}
                RouteSwitchAction::Close => self.topbar_route_switch.open = false,
                RouteSwitchAction::TestLines(sid) => {
                    self.topbar_route_switch.testing = true;
                    let store = self.store.clone();
                    let bus = self.bus.clone();
                    self.rt.spawn(async move {
                        if let Ok(s) = store.get_server(&sid) {
                            match emby::test_server_lines(&s).await {
                                Ok(res) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                    tag: "route_switch_tested".into(),
                                    payload: json!(res),
                                    error: None,
                                })),
                                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                                    tag: "route_switch_tested".into(),
                                    payload: Value::Null,
                                    error: Some(e),
                                })),
                            }
                        }
                    });
                }
                RouteSwitchAction::SwitchRoute { server_id, url } => {
                    self.topbar_route_switch.open = false;
                    self.switch_server_route(&server_id, &url);
                }
            }
        }

        self.render_shared_dialogs(&ctx, &tokens);
        self.publish_test_state();
    }
}

impl NervCinemaApp {
    fn handle_sidebar_action(&mut self, action: SidebarAction) {
        match action {
            SidebarAction::None => {}
            SidebarAction::NavigateHome => self.replace_root_route(AppRoute::Home),
            SidebarAction::NavigateFavorites => {
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_library(
                        &sid,
                        None,
                        tr(self.lang, "我的收藏", "Favorites").to_string(),
                        true,
                        None,
                    );
                }
            }
            SidebarAction::NavigateUnplayed => {
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_unplayed(&sid);
                }
            }
            SidebarAction::NavigateFederated => self.open_federated(),
            SidebarAction::SelectServer(sid) => self.select_server(&sid),
            SidebarAction::OpenLibrary(sid, lib_id, lib_name) => {
                self.open_library(&sid, Some(lib_id), lib_name, false, None);
            }
            SidebarAction::EditServer(sid) => {
                if let Some(srv) = self.servers.iter().find(|s| s.id == sid).cloned() {
                    self.server_dialog.open_edit(&srv);
                }
            }
            SidebarAction::SwitchRoute(sid, url) => self.switch_server_route(&sid, &url),
            SidebarAction::RemoveServer(sid) => self.delete_server(&sid),
            SidebarAction::OpenLocalMedia => self.local_media_dialog.open_dialog(),
            SidebarAction::AddServer => self.open_add_server_page(),
            SidebarAction::OpenSettings => self.open_settings_page(None),
            SidebarAction::SetMode(m) => self.set_sidebar_mode(m),
        }
    }

    fn trigger_watch_sync_now(&self) {
        let store = self.store.clone();
        let bus = self.bus.clone();
        self.rt.spawn(async move {
            match sync::sync_watch_history(&store, None).await {
                Ok(r) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "watch_history_synced".into(),
                    payload: json!(r),
                    error: None,
                })),
                Err(e) => bus.emit(CoreEvent::ActionResult(CoreActionResult::Generic {
                    tag: "watch_history_synced".into(),
                    payload: Value::Null,
                    error: Some(e),
                })),
            }
        });
    }

    fn trigger_incremental_sync(&self, server_id: String, library_id: Option<String>) {
        let store = self.store.clone();
        let db = self.catalog_db.clone();
        let sync_mgr = self.sync_manager.clone();
        let bus = self.bus.clone();
        let throttle_ms = self.settings.sync_throttle_ms;
        self.rt.spawn(async move {
            if let (Ok(srv), Some(cdb)) = (store.get_server(&server_id), db) {
                let _ = sync_mgr
                    .sync_library_incremental_with_bus(
                        &srv,
                        &cdb,
                        library_id.as_deref(),
                        false,
                        throttle_ms,
                        &bus,
                    )
                    .await;
            }
        });
    }

    fn handle_topbar_action(&mut self, ctx: &egui::Context, action: TopbarAction) {
        match action {
            TopbarAction::None => {}
            TopbarAction::Back => {
                self.topbar_utility_open = false;
                self.go_back();
            }
            TopbarAction::NavigateHome => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                self.replace_root_route(AppRoute::Home);
            }
            TopbarAction::NavigateLibraries => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_library(
                        &sid,
                        None,
                        common::all_libraries(self.lang).to_string(),
                        false,
                        None,
                    );
                }
            }
            TopbarAction::NavigateFederated => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                if !self.servers.is_empty() {
                    self.open_federated();
                }
            }
            TopbarAction::NavigateFavorites => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_library(
                        &sid,
                        None,
                        tr(self.lang, "我的收藏", "Favorites").to_string(),
                        true,
                        None,
                    );
                }
            }
            TopbarAction::NavigateUnplayed => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                if let Some(sid) = self.active_server_id.clone() {
                    self.open_unplayed(&sid);
                }
            }
            TopbarAction::ToggleSidebarDrawer => {
                self.topbar_utility_open = false;
                self.sidebar_state.drawer_open = !self.sidebar_state.drawer_open;
            }
            TopbarAction::ToggleRoutePopover => {
                self.topbar_route_switch.open = !self.topbar_route_switch.open;
                if self.topbar_route_switch.open {
                    self.topbar_utility_open = false;
                }
            }
            TopbarAction::ToggleUtilityPopover => {
                self.topbar_utility_open = !self.topbar_utility_open;
                if self.topbar_utility_open {
                    self.topbar_route_switch.open = false;
                }
            }
            TopbarAction::CloseUtilityPopover => {
                self.topbar_utility_open = false;
            }
            TopbarAction::OpenCommandSearch => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                self.command_search.open_palette();
            }
            TopbarAction::OpenLocalMedia => {
                self.topbar_utility_open = false;
                self.local_media_dialog.open_dialog();
            }
            TopbarAction::Refresh => {
                self.topbar_utility_open = false;
                if let Some(sid) = self.active_server_id.clone() {
                    self.probe_server_latency(&sid);
                    if matches!(self.current_route(), AppRoute::Home) {
                        self.load_home_for_server(&sid, true);
                    }
                }
            }
            TopbarAction::SyncWatchNow => {
                self.topbar_utility_open = false;
                self.trigger_watch_sync_now();
            }
            TopbarAction::IncrementalSync => {
                self.topbar_utility_open = false;
                if let Some(sid) = self.active_server_id.clone() {
                    self.trigger_incremental_sync(sid, None);
                }
            }
            TopbarAction::SetLang(l) => self.set_lang(l),
            TopbarAction::ToggleTheme => self.set_theme(ctx, self.theme.toggle()),
            TopbarAction::ToggleTopbarCollapsed => {
                self.topbar_utility_open = false;
                self.topbar_route_switch.open = false;
                self.set_topbar_collapsed(!self.prefs.topbar_collapsed);
            }
            TopbarAction::Minimize => {
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::minimize(hwnd);
                }
            }
            TopbarAction::ToggleMaximize => {
                if let Some(hwnd) = self.main_hwnd {
                    window_chrome::toggle_maximize(hwnd);
                }
            }
            TopbarAction::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn handle_home_action(&mut self, action: HomeAction) {
        match action {
            HomeAction::None => {}
            HomeAction::OpenDetail {
                server_id,
                item_id,
                item,
            } => self.open_detail(&server_id, &item_id, item),
            HomeAction::PlayItem { server_id, item_id } => {
                self.start_emby_playback(&server_id, &item_id, PendingPlayOptions::default());
            }
            HomeAction::OpenLibrary {
                server_id,
                library_id,
                library_name,
            } => self.open_library(&server_id, Some(library_id), library_name, false, None),
            HomeAction::OpenAddServer => self.open_add_server_page(),
            HomeAction::OpenLocalMedia => self.local_media_dialog.open_dialog(),
            HomeAction::RefreshHome => {
                if let Some(sid) = self.active_server_id.clone() {
                    self.load_home_for_server(&sid, true);
                }
            }
            HomeAction::SyncWatchNow => {
                self.trigger_watch_sync_now();
            }
        }
    }

    fn handle_library_action(&mut self, action: LibraryAction) {
        match action {
            LibraryAction::None => {}
            LibraryAction::OpenDetail {
                server_id,
                item_id,
                item,
            } => self.open_detail(&server_id, &item_id, item),
            LibraryAction::PlayItem { server_id, item_id } => {
                self.start_emby_playback(&server_id, &item_id, PendingPlayOptions::default());
            }
            LibraryAction::QueryChanged => {
                self.fetch_library_genres();
                self.fetch_library_items(0, false);
            }
            LibraryAction::LoadMore { offset } => self.fetch_library_items(offset, true),
            LibraryAction::IncrementalSync => {
                let sid = self.library_view.server_id.clone();
                let lib_id = self.library_view.library_id.clone();
                self.trigger_incremental_sync(sid, lib_id);
            }
        }
    }

    fn handle_detail_action(&mut self, action: DetailAction) {
        match action {
            DetailAction::None => {}
            DetailAction::Back => self.go_back(),
            DetailAction::Play {
                server_id,
                item_id,
                media_source_id,
                audio_index,
                primary_sub_index,
                secondary_sub_index,
            } => {
                let explicit = audio_index.is_some()
                    || primary_sub_index.is_some()
                    || secondary_sub_index.is_some();
                let eps = self.detail_view.episodes.clone();
                let seasons = self.detail_view.seasons.clone();
                let selected_season_id = self.detail_view.selected_season_id.clone();
                let pre_subs = self.pre_downloaded_detail_subs.clone();
                self.start_emby_playback(
                    &server_id,
                    &item_id,
                    PendingPlayOptions {
                        media_source_id,
                        audio_index,
                        primary_sub_index,
                        secondary_sub_index,
                        explicit_track_selection: explicit,
                        episodes: eps,
                        seasons,
                        selected_season_id,
                        pre_downloaded_subtitles: pre_subs,
                        ..Default::default()
                    },
                );
            }
            DetailAction::SelectSeason(season_id) => {
                let sid = self.detail_view.server_id.clone();
                let series_id = self
                    .detail_view
                    .item
                    .as_ref()
                    .and_then(|it| {
                        if it.get("Type").and_then(|v| v.as_str()) == Some("Series") {
                            it.get("Id").and_then(|v| v.as_str()).map(str::to_string)
                        } else {
                            it.get("SeriesId").and_then(|v| v.as_str()).map(str::to_string)
                        }
                    })
                    .unwrap_or_else(|| self.detail_view.item_id.clone());
                self.fetch_detail_season(&sid, &series_id, &season_id);
            }
            DetailAction::FocusEpisode(ep_id) => {
                self.detail_view.focused_episode_id = Some(ep_id);
            }
            DetailAction::OpenDetail {
                server_id,
                item_id,
                item,
            } => self.open_detail(&server_id, &item_id, item),
            DetailAction::OpenPerson {
                server_id,
                person_id,
                person_name,
            } => self.open_person(&server_id, &person_id, &person_name),
            DetailAction::SearchOtherSources { item } => {
                let sid = self.detail_view.server_id.clone();
                self.open_other_sources_for_item(Some(&sid), &item);
            }
            DetailAction::OpenSubtitleSearch { item_id, title } => {
                let sid = self.detail_view.server_id.clone();
                let item = self
                    .detail_view
                    .item
                    .clone()
                    .unwrap_or_else(|| json!({ "Id": item_id, "Name": title }));
                self.open_subtitle_search_dialog(Some(sid), item, SubtitleDialogMode::Detail);
            }
            DetailAction::ToggleFavorite { item_id, is_fav } => {
                if let Some(ref mut it) = self.detail_view.item {
                    if let Some(obj) = it.as_object_mut() {
                        let ud = obj.entry("UserData").or_insert_with(|| json!({}));
                        if let Some(udo) = ud.as_object_mut() {
                            udo.insert("IsFavorite".into(), json!(is_fav));
                        }
                    }
                }
                let sid = self.detail_view.server_id.clone();
                let store = self.store.clone();
                let db = self.catalog_db.clone();
                self.rt.spawn(async move {
                    if let Ok(srv) = store.get_server(&sid) {
                        let _ = match db.as_deref() {
                            Some(cdb) => emby::toggle_favorite_and_persist(&srv, &item_id, is_fav, cdb).await,
                            None => emby::toggle_favorite(&srv, &item_id, is_fav).await,
                        };
                    }
                });
            }
            DetailAction::TogglePlayed { item_id, is_played } => {
                if let Some(ref mut it) = self.detail_view.item {
                    if let Some(obj) = it.as_object_mut() {
                        let ud = obj.entry("UserData").or_insert_with(|| json!({}));
                        if let Some(udo) = ud.as_object_mut() {
                            udo.insert("Played".into(), json!(is_played));
                        }
                    }
                }
                let sid = self.detail_view.server_id.clone();
                let store = self.store.clone();
                let db = self.catalog_db.clone();
                self.rt.spawn(async move {
                    if let Ok(srv) = store.get_server(&sid) {
                        let _ = match db.as_deref() {
                            Some(cdb) => emby::toggle_played_and_persist(&srv, &item_id, is_played, cdb).await,
                            None => emby::toggle_played(&srv, &item_id, is_played).await,
                        };
                    }
                });
            }
            DetailAction::LaunchExternal {
                player,
                item_id,
                media_source_id,
            } => {
                let sid = self.detail_view.server_id.clone();
                let store = self.store.clone();
                let bus = self.bus.clone();
                let settings = self.settings.clone();
                self.rt.spawn(async move {
                    let Ok(srv) = store.get_server(&sid) else {
                        return;
                    };
                    match emby::get_playback_plan(&srv, &item_id, media_source_id.as_deref(), 0).await {
                        Ok(plan) => {
                            if let Some(src) = plan.sources.first() {
                                let custom = match player.as_str() {
                                    "potplayer" => Some(settings.potplayer_path.clone()),
                                    "mpv" => Some(settings.mpv_external_path.clone()),
                                    "vlc" => Some(settings.vlc_path.clone()),
                                    _ => None,
                                }
                                .filter(|s| !s.trim().is_empty());
                                if let Err(e) = launch_external_player(ExternalPlayerRequest {
                                    player,
                                    url: src.stream_url.clone(),
                                    title: src.name.clone(),
                                    start_seconds: 0.0,
                                    subtitle_url: src.external_subtitles.first().map(|s| s.url.clone()),
                                    user_agent: Some(srv.user_agent),
                                    custom_path: custom,
                                }) {
                                    bus.emit(CoreEvent::Toast {
                                        message: e,
                                        is_error: true,
                                    });
                                }
                            }
                        }
                        Err(e) => bus.emit(CoreEvent::Toast {
                            message: e,
                            is_error: true,
                        }),
                    }
                });
            }
            DetailAction::SetAnime4kPreset(preset) => {
                let mut next = self.settings.clone();
                next.anime4k_preset = preset;
                self.save_player_settings(next);
            }
            DetailAction::SaveSeriesPrefs {
                series_id,
                audio_index,
                sub_index,
                sec_sub_index: _,
            } => {
                let source_item = self
                    .detail_view
                    .focused_episode_id
                    .as_deref()
                    .and_then(|eid| {
                        self.detail_view.episodes.iter().find(|ep| {
                            ep.get("Id").and_then(|v| v.as_str()) == Some(eid)
                        })
                    })
                    .or_else(|| self.detail_view.item.as_ref());
                let streams = source_item
                    .and_then(|it| it.get("MediaSources"))
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|s| s.get("MediaStreams"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let audio_st = audio_index.and_then(|idx| {
                    streams
                        .iter()
                        .find(|s| s.get("Index").and_then(|v| v.as_i64()) == Some(idx))
                });
                let sub_st = sub_index.and_then(|idx| {
                    streams
                        .iter()
                        .find(|s| s.get("Index").and_then(|v| v.as_i64()) == Some(idx))
                });
                self.save_series_prefs(
                    &series_id,
                    SeriesPlaybackPrefs {
                        preferred_audio_lang: audio_st
                            .and_then(|s| s.get("Language").and_then(|v| v.as_str()).map(str::to_string)),
                        preferred_audio_title: audio_st
                            .and_then(|s| s.get("DisplayTitle").or_else(|| s.get("Title")).and_then(|v| v.as_str()).map(str::to_string)),
                        preferred_sub_lang: sub_st
                            .and_then(|s| s.get("Language").and_then(|v| v.as_str()).map(str::to_string)),
                        preferred_sub_title: sub_st
                            .and_then(|s| s.get("DisplayTitle").or_else(|| s.get("Title")).and_then(|v| v.as_str()).map(str::to_string)),
                        sub_disabled: sub_index.map(|i| i < 0),
                        ..Default::default()
                    },
                );
            }
        }
    }

    fn handle_person_action(&mut self, action: PersonAction) {
        match action {
            PersonAction::None => {}
            PersonAction::Back => self.go_back(),
            PersonAction::OpenDetail {
                server_id,
                item_id,
                item,
            } => self.open_detail(&server_id, &item_id, item),
        }
    }

    fn handle_federated_action(&mut self, action: FederatedAction) {
        match action {
            FederatedAction::None => {}
            FederatedAction::Refresh => {
                if self.federated_view.tab == FederatedTab::Search
                    && !self.federated_view.search_query.trim().is_empty()
                {
                    let q = self.federated_view.search_query.clone();
                    self.fetch_federated_search(&q);
                } else {
                    self.fetch_federated_home();
                }
            }
            FederatedAction::RunSearch(q) => self.fetch_federated_search(&q),
            FederatedAction::OpenDetail {
                server_id,
                item_id,
                item,
            } => self.open_detail(&server_id, &item_id, item),
            FederatedAction::PlayItem { server_id, item_id } => {
                self.start_emby_playback(&server_id, &item_id, PendingPlayOptions::default());
            }
        }
    }
}

pub fn composite_screenshot_rgba(pixels: &[egui::Color32], bg: egui::Color32) -> Vec<u8> {
    let mut raw = Vec::with_capacity(pixels.len() * 4);
    let bg_r = bg.r() as u16;
    let bg_g = bg.g() as u16;
    let bg_b = bg.b() as u16;
    for c in pixels {
        if c.a() == 255 {
            raw.extend_from_slice(&[c.r(), c.g(), c.b(), 255]);
        } else {
            let a = c.a() as u16;
            let sr = c.r().min(c.a()) as u16;
            let sg = c.g().min(c.a()) as u16;
            let sb = c.b().min(c.a()) as u16;
            let inv = 255 - a;
            let r = (sr + (bg_r * inv + 127) / 255).min(255) as u8;
            let g = (sg + (bg_g * inv + 127) / 255).min(255) as u8;
            let b = (sb + (bg_b * inv + 127) / 255).min(255) as u8;
            raw.extend_from_slice(&[r, g, b, 255]);
        }
    }
    raw
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composite_screenshot_rgba_forces_opaque_alpha_without_amplifying_noise() {
        let bg = egui::Color32::from_rgb(10, 10, 12);
        let opaque = egui::Color32::from_rgb(13, 11, 12);
        let transparent = egui::Color32::TRANSPARENT;
        let semi = egui::Color32::from_rgba_unmultiplied(200, 100, 40, 128);
        let corrupted = egui::Color32::from_rgba_premultiplied(200, 50, 10, 1);

        let out = composite_screenshot_rgba(&[opaque, transparent, semi, corrupted], bg);
        assert_eq!(out.len(), 16);

        // Opaque pixel preserved verbatim with alpha = 255
        assert_eq!(&out[0..4], &[13, 11, 12, 255]);

        // Transparent pixel resolves to opaque bg
        assert_eq!(&out[4..8], &[10, 10, 12, 255]);

        // Semi-transparent pixel Porter-Duff src-over bg with alpha = 255
        let inv_semi = 255_u16 - semi.a() as u16;
        let exp_semi = [
            (semi.r().min(semi.a()) as u16 + (10 * inv_semi + 127) / 255) as u8,
            (semi.g().min(semi.a()) as u16 + (10 * inv_semi + 127) / 255) as u8,
            (semi.b().min(semi.a()) as u16 + (12 * inv_semi + 127) / 255) as u8,
            255,
        ];
        assert_eq!(&out[8..12], &exp_semi);

        // Corrupted non-premultiplied (r=200, g=50, b=10, a=1) must NOT amplify to 255
        // Clamped sr=sg=sb=1 over bg=(10,10,12) with inv=254 -> [11, 11, 13, 255]
        assert_eq!(&out[12..16], &[11, 11, 13, 255]);
        assert!(out.chunks_exact(4).all(|px| px[3] == 255));
    }

    #[test]
    fn all_servers_pagination_advances_independently_on_asymmetric_servers() {
        let mut pag = AllServersPaginationState::default();
        let active = ["srv-large", "srv-small"];

        // Initial page cursors start at 0 for both servers
        assert_eq!(pag.next_cursor_for("srv-large"), Some(0));
        assert_eq!(pag.next_cursor_for("srv-small"), Some(0));
        assert!(!pag.all_exhausted(active));

        // Page 0: srv-large returns full 40, srv-small returns only 10 (< 40 => exhausted)
        pag.apply_page_result("srv-large", 40, 40, true);
        pag.apply_page_result("srv-small", 40, 10, true);
        assert_eq!(pag.next_cursor_for("srv-large"), Some(40));
        assert_eq!(pag.next_cursor_for("srv-small"), None);
        assert!(!pag.all_exhausted(active));

        // Page 1: only srv-large advances to 80
        pag.apply_page_result("srv-large", 40, 40, true);
        assert_eq!(pag.next_cursor_for("srv-large"), Some(80));
        assert!(!pag.all_exhausted(active));

        // Page 2: srv-large returns final 5 items (< 40 => now both exhausted)
        pag.apply_page_result("srv-large", 40, 5, true);
        assert_eq!(pag.next_cursor_for("srv-large"), None);
        assert!(pag.all_exhausted(active));

        // Reset restores cursors for a fresh query
        pag.reset();
        assert_eq!(pag.next_cursor_for("srv-large"), Some(0));
        assert_eq!(pag.next_cursor_for("srv-small"), Some(0));
        assert!(!pag.all_exhausted(active));
    }

    #[test]
    fn theater_esc_blocked_while_modal_dialog_open() {
        assert!(should_handle_theater_hotkeys(
            true, false, false, false, false, false, false
        ));
        // Any open modal dialog blocks Theater Esc/hotkeys
        for i in 0..6 {
            assert!(!should_handle_theater_hotkeys(
                true,
                i == 0,
                i == 1,
                i == 2,
                i == 3,
                i == 4,
                i == 5,
            ));
        }

        // Verify with egui::Context + handle_theater_hotkeys: Esc never exits while modal open
        let ctx = egui::Context::default();
        let mut theater = TheaterPlayerState::default();
        theater.active = true;
        let modal_open = true;

        let mut act = None;
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| {
                if should_handle_theater_hotkeys(
                    theater.active,
                    modal_open,
                    false,
                    false,
                    false,
                    false,
                    false,
                ) {
                    act = handle_theater_hotkeys(&ctx, &mut theater);
                }
            },
        );
        out.textures_delta.clear();
        assert!(act.is_none(), "Esc must not trigger ExitPlayer while a modal dialog is open");

        // When all modals are closed, Esc dispatches TheaterAction::ExitPlayer
        let mut act2 = None;
        let mut out2 = ctx.run_ui(
            egui::RawInput {
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| {
                if should_handle_theater_hotkeys(
                    theater.active,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                ) {
                    act2 = handle_theater_hotkeys(&ctx, &mut theater);
                }
            },
        );
        out2.textures_delta.clear();
        assert!(matches!(act2, Some(TheaterAction::ExitPlayer)));
    }

    #[test]
    fn add_server_page_and_modal_server_dialog_stay_isolated() {
        let mut add_page = ServerDialogState::default();
        add_page.prepare_add_page();
        add_page.name = "New Server".into();
        add_page.url = "http://127.0.0.1:8096".into();

        let mut modal_dialog = ServerDialogState::default();
        let existing = PublicServerProfile {
            id: "srv-1".into(),
            name: "Existing".into(),
            url: "http://127.0.0.1:8097".into(),
            backup_urls: vec![],
            username: "tester".into(),
            user_id: "u1".into(),
            authenticated: true,
            device_id: "dev".into(),
            client_preset: "senplayer".into(),
            client_name: "SenPlayer".into(),
            device_name: "Windows Desktop".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.0".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        };
        modal_dialog.open_edit(&existing);

        assert!(modal_dialog.open);
        assert_eq!(modal_dialog.editing_id.as_deref(), Some("srv-1"));
        assert!(!add_page.open);
        assert_eq!(add_page.editing_id, None);
        assert_eq!(add_page.name, "New Server");
        assert_eq!(add_page.url, "http://127.0.0.1:8096");
    }

    #[test]
    fn transparency_only_gates_external_mpv_fallback() {
        assert!(!should_force_popout_for_transparency(false, true, false));
        assert!(!should_force_popout_for_transparency(false, false, true));
        assert!(should_force_popout_for_transparency(false, false, false));
        assert!(!should_force_popout_for_transparency(true, false, false));
    }

    #[test]
    fn clear_color_is_opaque_black_only_for_inprocess_libmpv_embedded() {
        assert_eq!(
            compute_clear_color(true, true, true, ThemeMode::Dark),
            [0.0, 0.0, 0.0, 1.0]
        );
        assert_eq!(
            compute_clear_color(true, true, false, ThemeMode::Dark),
            [0.0, 0.0, 0.0, 0.0]
        );
        assert_ne!(
            compute_clear_color(true, false, true, ThemeMode::Dark),
            [0.0, 0.0, 0.0, 0.0]
        );
        assert_ne!(
            compute_clear_color(false, true, true, ThemeMode::Dark),
            [0.0, 0.0, 0.0, 1.0]
        );
    }
}
