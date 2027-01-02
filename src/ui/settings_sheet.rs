use crate::core::db::PosterCacheStats;
use crate::core::mpv_engine::DiskCacheStats;
use crate::core::store::{
    PlayerSettings, PublicSubtitleSearchConfig, PublicTraktStatus, PublicWebDavConfig,
};
use crate::core::stream_proxy::StreamProxyStats;
use crate::core::sync::{TraktDeviceCodeResponse, WebDavBackupEntry, WebDavTestResult};
use crate::ui::i18n::{common, format_relative_watched_compact, tr, UiLang};
use crate::ui::theme::{radii, spacing, typography, ThemeMode, ThemeTokens};
use crate::ui::widgets::{
    badge_pill, cinepulse_switch, ease_out_cubic, frosted_dropdown_item, frosted_glass_frame,
    frosted_select_dropdown, glass_card_frame, hairline_separator, icon_circle_button,
    pill_button, primary_cta_button, segmented_lang_control,
};
use egui::epaint::{CornerRadius, Stroke};
use egui::{
    pos2, vec2, Align, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Key, Layout,
    Margin, Order, ProgressBar, RichText, ScrollArea, Sense, Slider, TextEdit, Ui,
};
use egui_phosphor::regular;
use std::hash::Hash;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    Playback,
    SubtitlesVideo,
    DiskCache,
    TraktSync,
    WebDavSync,
}

#[derive(Debug, Clone)]
pub struct SaveSubConfigRequest {
    pub open_subtitles_api_key: Option<String>,
    pub clear_api_key: bool,
    pub open_subtitles_base_url: String,
    pub preferred_language: String,
}

#[derive(Debug, Clone)]
pub struct SaveTraktConfigRequest {
    pub client_id: String,
    pub client_secret: Option<String>,
    pub clear_client_secret: bool,
    pub api_base_url: String,
    pub auto_scrobble: bool,
}

#[derive(Debug, Clone)]
pub struct SaveWebDavConfigRequest {
    pub url: String,
    pub username: String,
    pub password: Option<String>,
    pub clear_password: bool,
    pub backup_path: String,
    pub auto_sync_watch: bool,
}

#[derive(Debug, Clone)]
pub struct WebDavTestDraft {
    pub url: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SettingsSheetAction {
    None,
    Close,
    SetLang(UiLang),
    SetTheme(ThemeMode),
    PlayerSettingsChanged(PlayerSettings),
    RefreshProxyStats,
    RefreshDiskCacheStats,
    ClearDiskCache,
    RefreshPosterCacheStats,
    ClearPosterCache,
    ClearCatalogCache,
    SaveSubtitleSearchConfig(SaveSubConfigRequest),
    SaveTraktConfig(SaveTraktConfigRequest),
    TraktStartAuth(SaveTraktConfigRequest),
    TraktPollAuth(String),
    TraktSyncHistory,
    TraktDisconnect,
    SaveWebDavConfig(SaveWebDavConfigRequest),
    TestWebDav(WebDavTestDraft),
    BackupWebDav { passphrase: Option<String> },
    ListWebDavBackups,
    RestoreWebDavBackup { remote_path: String, passphrase: Option<String> },
    SyncWatchHistory,
}

#[derive(Debug, Clone)]
pub struct SettingsSheetState {
    pub open: bool,
    pub active_tab: SettingsTab,

    // Synced player settings snapshot for full-page `AppRoute::Settings`
    pub player_settings: PlayerSettings,
    pub resolved_sub_font: String,
    pub saved_status_at: Option<Instant>,
    pub saved_status_text: Option<String>,

    // Subtitle Search
    pub sub_config: PublicSubtitleSearchConfig,
    pub os_api_key_draft: String,
    pub os_base_url_draft: String,
    pub os_lang_draft: String,
    pub saving_sub_config: bool,

    // Stats
    pub disk_stats: Option<DiskCacheStats>,
    pub loading_disk_stats: bool,
    pub clearing_disk_cache: bool,
    pub poster_stats: Option<PosterCacheStats>,
    pub loading_poster_stats: bool,
    pub clearing_poster_cache: bool,
    pub clearing_catalog_cache: bool,
    pub proxy_stats: Option<StreamProxyStats>,
    pub loading_proxy_stats: bool,

    // Trakt
    pub trakt_status: PublicTraktStatus,
    pub trakt_client_id_draft: String,
    pub trakt_secret_draft: String,
    pub trakt_api_base_draft: String,
    pub trakt_auto_scrobble_draft: bool,
    pub saving_trakt: bool,
    pub device_flow: Option<TraktDeviceCodeResponse>,
    pub starting_device_flow: bool,
    pub polling_trakt: bool,
    pub auto_poll_trakt: bool,
    pub last_trakt_poll_at: Option<Instant>,
    pub trakt_poll_note: Option<String>,
    pub syncing_trakt: bool,

    // WebDAV & Watch Sync
    pub webdav_config: PublicWebDavConfig,
    pub wd_url_draft: String,
    pub wd_username_draft: String,
    pub wd_password_draft: String,
    pub wd_backup_path_draft: String,
    pub wd_auto_sync_draft: bool,
    pub saving_webdav: bool,
    pub testing_webdav: bool,
    pub wd_test_result: Option<WebDavTestResult>,
    pub backup_passphrase: String,
    pub backing_up: bool,
    pub loading_backups: bool,
    pub backups: Vec<WebDavBackupEntry>,
    pub restoring_path: Option<String>,
    pub watch_sync_count: usize,
    pub syncing_watch: bool,
}

impl Default for SettingsSheetState {
    fn default() -> Self {
        Self {
            open: false,
            active_tab: SettingsTab::Playback,
            player_settings: PlayerSettings::default(),
            resolved_sub_font: String::new(),
            saved_status_at: None,
            saved_status_text: None,
            sub_config: PublicSubtitleSearchConfig::from(&Default::default()),
            os_api_key_draft: String::new(),
            os_base_url_draft: "https://api.opensubtitles.com/api/v1".to_string(),
            os_lang_draft: "zh,zho,chi,en".to_string(),
            saving_sub_config: false,
            disk_stats: None,
            loading_disk_stats: false,
            clearing_disk_cache: false,
            poster_stats: None,
            loading_poster_stats: false,
            clearing_poster_cache: false,
            clearing_catalog_cache: false,
            proxy_stats: None,
            loading_proxy_stats: false,
            trakt_status: PublicTraktStatus::from(&Default::default()),
            trakt_client_id_draft: String::new(),
            trakt_secret_draft: String::new(),
            trakt_api_base_draft: "https://api.trakt.tv".to_string(),
            trakt_auto_scrobble_draft: true,
            saving_trakt: false,
            device_flow: None,
            starting_device_flow: false,
            polling_trakt: false,
            auto_poll_trakt: false,
            last_trakt_poll_at: None,
            trakt_poll_note: None,
            syncing_trakt: false,
            webdav_config: PublicWebDavConfig::from(&Default::default()),
            wd_url_draft: String::new(),
            wd_username_draft: String::new(),
            wd_password_draft: String::new(),
            wd_backup_path_draft: "/nerv-cinema".to_string(),
            wd_auto_sync_draft: false,
            saving_webdav: false,
            testing_webdav: false,
            wd_test_result: None,
            backup_passphrase: String::new(),
            backing_up: false,
            loading_backups: false,
            backups: Vec::new(),
            restoring_path: None,
            watch_sync_count: 0,
            syncing_watch: false,
        }
    }
}

impl SettingsSheetState {
    pub fn sync_from_public_configs(
        &mut self,
        sub_cfg: PublicSubtitleSearchConfig,
        trakt: PublicTraktStatus,
        webdav: PublicWebDavConfig,
        watch_sync_count: usize,
    ) {
        self.os_base_url_draft = sub_cfg.open_subtitles_base_url.clone();
        self.os_lang_draft = sub_cfg.preferred_language.clone();
        self.sub_config = sub_cfg;

        self.trakt_client_id_draft = trakt.client_id.clone();
        self.trakt_api_base_draft = trakt.api_base_url.clone();
        self.trakt_auto_scrobble_draft = trakt.auto_scrobble;
        self.trakt_status = trakt;

        self.wd_url_draft = webdav.url.clone();
        self.wd_username_draft = webdav.username.clone();
        self.wd_backup_path_draft = webdav.backup_path.clone();
        self.wd_auto_sync_draft = webdav.auto_sync_watch;
        self.webdav_config = webdav;
        self.watch_sync_count = watch_sync_count;
    }

    pub fn sync_player_settings(&mut self, settings: &PlayerSettings, resolved_sub_font: &str) {
        self.player_settings = settings.clone();
        self.resolved_sub_font = resolved_sub_font.to_string();
    }

    pub fn mark_saved(&mut self, note: impl Into<String>) {
        self.saved_status_at = Some(Instant::now());
        self.saved_status_text = Some(note.into());
    }

    pub fn open_drawer(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.auto_poll_trakt = false;
        self.os_api_key_draft.clear();
        self.trakt_secret_draft.clear();
        self.wd_password_draft.clear();
        self.backup_passphrase.clear();
    }

    fn build_trakt_save_req(&self, clear_secret: bool) -> SaveTraktConfigRequest {
        SaveTraktConfigRequest {
            client_id: self.trakt_client_id_draft.trim().to_string(),
            client_secret: if clear_secret {
                None
            } else {
                let s = self.trakt_secret_draft.trim();
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_string())
                }
            },
            clear_client_secret: clear_secret,
            api_base_url: if self.trakt_api_base_draft.trim().is_empty() {
                "https://api.trakt.tv".to_string()
            } else {
                self.trakt_api_base_draft.trim().to_string()
            },
            auto_scrobble: self.trakt_auto_scrobble_draft,
        }
    }
}

fn format_bytes_human(bytes: u64) -> String {
    if bytes == 0 {
        return "0 MB".to_string();
    }
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

fn cinepulse_section_header(ui: &mut Ui, tokens: &ThemeTokens, icon: &str, title: &str) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.label(
            RichText::new(icon)
                .size(14.5)
                .color(tokens.muted),
        );
        ui.label(
            RichText::new(title)
                .font(crate::ui::fonts::medium_font(13.5))
                .color(tokens.text.gamma_multiply(0.92)),
        );
    });
}

fn cinepulse_grouped_card(tokens: &ThemeTokens) -> Frame {
    glass_card_frame(tokens, radii::LG).inner_margin(Margin::same(0))
}

fn cinepulse_row_padding() -> Margin {
    Margin::symmetric(16, 11)
}

fn cinepulse_switch_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: impl Hash,
    title: &str,
    subtitle: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
        ui.horizontal(|ui| {
            let text_w = (ui.available_width() - 60.0).max(160.0);
            ui.vertical(|ui| {
                ui.set_max_width(text_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(typography::title_md(title, tokens.text));
                if !subtitle.is_empty() {
                    ui.label(typography::body_sm(subtitle, tokens.muted));
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if cinepulse_switch(ui, tokens, id_salt, value) {
                    changed = true;
                }
            });
        });
    });
    changed
}

fn cinepulse_dropdown_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    id_salt: impl Hash,
    title: &str,
    subtitle: &str,
    selected_label: &str,
    dropdown_width: f32,
    build_menu: impl FnOnce(&mut Ui),
) {
    Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
        let avail = ui.available_width();
        let w = dropdown_width.min((avail * 0.48).max(160.0));
        if avail < 460.0 {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(typography::title_md(title, tokens.text));
                if !subtitle.is_empty() {
                    ui.label(typography::body_sm(subtitle, tokens.muted));
                }
                frosted_select_dropdown(
                    ui,
                    id_salt,
                    selected_label,
                    (avail - 4.0).max(160.0),
                    30.0,
                    false,
                    tokens,
                    build_menu,
                );
            });
        } else {
            ui.horizontal(|ui| {
                let text_w = (avail - w - 16.0).max(160.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(typography::title_md(title, tokens.text));
                    if !subtitle.is_empty() {
                        ui.label(typography::body_sm(subtitle, tokens.muted));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    frosted_select_dropdown(
                        ui,
                        id_salt,
                        selected_label,
                        w,
                        30.0,
                        false,
                        tokens,
                        build_menu,
                    );
                });
            });
        }
    });
}

fn cinepulse_slider_row<Num: egui::emath::Numeric>(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    title: &str,
    subtitle: &str,
    value: &mut Num,
    range: std::ops::RangeInclusive<Num>,
    step_by: Option<f64>,
    suffix: &str,
    enabled: bool,
) -> bool {
    let mut changed = false;
    let add_slider = |ui: &mut Ui, value: &mut Num| -> bool {
        let before_num = *value;
        let before = before_num.to_f64();
        let mut slider = Slider::new(value, range.clone()).suffix(suffix);
        if let Some(step) = step_by {
            slider = slider.step_by(step);
        }
        let resp = ui.add_enabled(enabled, slider);
        if resp.changed() {
            if (value.to_f64() - before).abs() > 1e-6 {
                return true;
            }
            *value = before_num;
        }
        false
    };
    Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
        let avail = ui.available_width();
        if avail < 460.0 {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.label(typography::title_md(title, tokens.text));
                if !subtitle.is_empty() {
                    ui.label(typography::body_sm(subtitle, tokens.muted));
                }
                changed |= add_slider(ui, value);
            });
        } else {
            ui.horizontal(|ui| {
                let text_w = (avail - 230.0).max(160.0);
                ui.vertical(|ui| {
                    ui.set_max_width(text_w);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(typography::title_md(title, tokens.text));
                    if !subtitle.is_empty() {
                        ui.label(typography::body_sm(subtitle, tokens.muted));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    changed |= add_slider(ui, value);
                });
            });
        }
    });
    changed
}

fn danger_maintenance_button(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    icon: &str,
    label: &str,
) -> egui::Response {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.widgets.hovered.weak_bg_fill = tokens.surface_highest;
        v.widgets.hovered.bg_fill = tokens.surface_highest;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.danger.gamma_multiply(0.55));
        v.widgets.active.weak_bg_fill = tokens.surface_highest;
        v.widgets.active.bg_fill = tokens.surface_highest;

        let text = format!("{icon}  {label}");
        let btn = egui::Button::new(
            RichText::new(text)
                .size(13.5)
                .strong()
                .color(tokens.danger_text),
        )
        .fill(tokens.surface_high)
        .stroke(Stroke::new(1.0, tokens.border))
        .corner_radius(CornerRadius::same(18))
        .min_size(vec2(0.0, 34.0));

        ui.add(btn).on_hover_cursor(CursorIcon::PointingHand)
    })
    .inner
}

fn cinepulse_text_input(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    value: &mut String,
    hint: &str,
    password: bool,
    monospace: bool,
) -> egui::Response {
    ui.scope(|ui| {
        let v = ui.visuals_mut();
        v.extreme_bg_color = tokens.surface;
        v.text_edit_bg_color = Some(tokens.surface);
        v.widgets.inactive.bg_fill = tokens.surface;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.border_strong);
        v.widgets.active.bg_stroke = Stroke::new(1.5, tokens.primary);

        let mut edit = TextEdit::singleline(value)
            .password(password)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(10, 7));
        if monospace {
            edit = edit.font(FontId::new(12.5, FontFamily::Monospace));
        }
        if !hint.is_empty() {
            edit = edit.hint_text(hint);
        }
        ui.add(edit)
    })
    .inner
}

fn saved_status_pill(ui: &mut Ui, tokens: &ThemeTokens, state: &SettingsSheetState, lang: UiLang) {
    let show = state
        .saved_status_at
        .map(|t| t.elapsed() < Duration::from_millis(2400))
        .unwrap_or(false);
    if !show {
        return;
    }
    if let Some(at) = state.saved_status_at {
        let rem = Duration::from_millis(2400).saturating_sub(at.elapsed());
        if !rem.is_zero() {
            ui.ctx().request_repaint_after(rem);
        }
    }
    let msg = state
        .saved_status_text
        .as_deref()
        .unwrap_or_else(|| tr(lang, "设置已保存", "Settings saved"));
    Frame::new()
        .fill(tokens.surface_high)
        .stroke(Stroke::new(1.0, tokens.primary.gamma_multiply(0.6)))
        .corner_radius(CornerRadius::same(18))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(regular::CHECK_CIRCLE).size(14.0).color(tokens.primary));
                ui.label(typography::label_sm(msg, tokens.primary));
            });
        });
}

fn hwdec_options(lang: UiLang) -> [(&'static str, &'static str); 4] {
    [
        ("auto-safe", tr(lang, "自动安全硬解 (auto-safe)", "Auto Safe (auto-safe)")),
        ("d3d11va", tr(lang, "D3D11 原生零拷贝 (d3d11va)", "D3D11 Native (d3d11va)")),
        ("d3d11va-copy", tr(lang, "D3D11 兼容拷贝 (d3d11va-copy)", "D3D11 Copy (d3d11va-copy)")),
        ("no", tr(lang, "关闭硬解 · 软件解码", "Software Decode (Off)")),
    ]
}

fn tone_mapping_options(lang: UiLang) -> [(&'static str, &'static str); 5] {
    [
        ("bt.2446a", tr(lang, "BT.2446a 自动影院映射 (推荐)", "BT.2446a (Recommended)")),
        ("hable", "Hable Filmic"),
        ("mobius", "Mobius"),
        ("reinhard", "Reinhard"),
        ("clip", tr(lang, "Clip 硬截断", "Clip")),
    ]
}

fn anime4k_options(lang: UiLang) -> [(&'static str, &'static str); 10] {
    [
        ("off", tr(lang, "关闭 (原始画质)", "Off (Original)")),
        ("mode_a", tr(lang, "Mode A 快速 (1080p 动漫推荐)", "Mode A Fast (1080p Anime)")),
        ("mode_b", tr(lang, "Mode B 快速 (720p/低清重制)", "Mode B Fast (720p)")),
        ("mode_c", tr(lang, "Mode C 快速 (强去噪)", "Mode C Fast (Denoise)")),
        ("mode_aa", tr(lang, "Mode A+A 双倍锐化 (经典番剧)", "Mode A+A (Sharp)")),
        ("mode_bb", tr(lang, "Mode B+B 双倍柔和 (抑制锯齿)", "Mode B+B (Soft)")),
        ("mode_ca", tr(lang, "Mode C+A 去噪+锐化 (老片修复)", "Mode C+A (Restore)")),
        ("mode_a_hq", tr(lang, "Mode A HQ 高质量", "Mode A HQ")),
        ("mode_b_hq", tr(lang, "Mode B HQ 高质量", "Mode B HQ")),
        ("mode_c_hq", tr(lang, "Mode C HQ 高质量", "Mode C HQ")),
    ]
}

fn sub_font_options(lang: UiLang) -> [(&'static str, &'static str); 8] {
    [
        ("auto", tr(lang, "自动推荐 (MiSans / Noto Sans SC)", "Auto (MiSans / Noto Sans SC)")),
        ("MiSans Medium", tr(lang, "小米 MiSans Medium (推荐)", "MiSans Medium")),
        ("Noto Sans SC Medium", "Noto Sans SC Medium"),
        ("Source Han Sans SC", "Source Han Sans SC"),
        ("STXihei", tr(lang, "华文细黑 (STXihei)", "STXihei")),
        ("YouYuan", tr(lang, "幼圆 (YouYuan)", "YouYuan")),
        ("SimHei", tr(lang, "黑体 (SimHei)", "SimHei")),
        ("Microsoft YaHei", tr(lang, "微软雅黑 (自动加粗)", "Microsoft YaHei (Auto Bold)")),
    ]
}

fn primary_ass_override_options(lang: UiLang) -> [(&'static str, &'static str); 5] {
    [
        ("no", tr(lang, "保留原字幕 ASS 特效 (推荐)", "Preserve ASS Effects (Default)")),
        ("clean_font", tr(lang, "仅替换干净字体 (保留位置/颜色)", "Clean Font Only (Keep Layout)")),
        ("scale", tr(lang, "仅按字号缩放 ASS", "Scale ASS Only")),
        ("force", tr(lang, "强制覆盖字号与样式", "Force Override Styles")),
        ("strip", tr(lang, "剥离全部 ASS 特效", "Strip All ASS Styles")),
    ]
}

fn secondary_ass_override_options(lang: UiLang) -> [(&'static str, &'static str); 5] {
    [
        ("strip", tr(lang, "剥离特效固定顶部 (推荐)", "Strip & Pin Top (Recommended)")),
        ("scale", tr(lang, "按比例缩放", "Scale")),
        ("force", tr(lang, "强制样式", "Force")),
        ("yes", tr(lang, "允许覆盖 (yes)", "Override (yes)")),
        ("no", tr(lang, "保留原生 ASS", "Keep Native ASS")),
    ]
}

fn external_player_options(lang: UiLang) -> [(&'static str, &'static str); 3] {
    [
        ("potplayer", tr(lang, "PotPlayer (推荐)", "PotPlayer")),
        ("mpv", "MPV (External)"),
        ("vlc", "VLC Media Player"),
    ]
}

fn ram_cache_preset_label(mb: u32, lang: UiLang) -> String {
    match mb {
        128 => tr(lang, "128 MB · 轻量串流", "128 MB · Light").to_string(),
        256 => tr(lang, "256 MB · 标准推荐", "256 MB · Balanced").to_string(),
        512 => tr(lang, "512 MB · 高码率推荐", "512 MB · High Bitrate").to_string(),
        1024 => tr(lang, "1024 MB · 原盘极限缓冲", "1024 MB · Remux Max").to_string(),
        other => format!("{other} MB"),
    }
}

fn render_tab_bar(ui: &mut Ui, tokens: &ThemeTokens, state: &mut SettingsSheetState, lang: UiLang) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let tabs = [
            (SettingsTab::Playback, regular::SLIDERS_HORIZONTAL, tr(lang, "播放器设置", "Player")),
            (
                SettingsTab::SubtitlesVideo,
                regular::SPARKLE,
                tr(lang, "字幕与视频增强", "Subtitles & Video"),
            ),
            (
                SettingsTab::DiskCache,
                regular::HARD_DRIVES,
                tr(lang, "缓存与网络代理", "Cache & Proxy"),
            ),
            (SettingsTab::TraktSync, regular::LINK, tr(lang, "Trakt 同步", "Trakt Sync")),
            (
                SettingsTab::WebDavSync,
                regular::CLOUD_ARROW_UP,
                tr(lang, "WebDAV 与跨端", "WebDAV & Sync"),
            ),
        ];
        for (tab_id, icon, lbl) in tabs {
            let active = state.active_tab == tab_id;
            let active_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
                Id::unique(("settings_tab_pill", tab_id as u8)),
                active,
                0.15,
            ));
            let text = format!("{icon} {lbl}");
            let pill_font = crate::ui::fonts::medium_font(12.0);
            let galley = ui
                .painter()
                .layout_no_wrap(text.clone(), pill_font.clone(), Color32::WHITE);
            let w = galley.size().x + 20.0;
            let h = (galley.size().y + 10.0).max(28.0);
            let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
            let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
                resp.id.with("hover"),
                resp.hovered() || resp.has_focus(),
                0.12,
            ));
            if ui.is_rect_visible(rect) {
                let idle_bg = tokens.surface.lerp_to_gamma(tokens.surface_high, hover_t);
                let act_bg = tokens.primary.lerp_to_gamma(tokens.primary_hover, hover_t);
                let bg = idle_bg.lerp_to_gamma(act_bg, active_t);
                let border_col = tokens
                    .border
                    .lerp_to_gamma(tokens.border_strong, hover_t)
                    .lerp_to_gamma(act_bg, active_t);
                let fg = tokens.text.lerp_to_gamma(tokens.on_primary, active_t);
                let p = ui.painter();
                p.rect(
                    rect,
                    CornerRadius::same(14),
                    bg,
                    Stroke::new(1.0, border_col),
                    egui::epaint::StrokeKind::Inside,
                );
                let fg_galley = p.layout_no_wrap(text, pill_font, fg);
                let draw_pos = if fg_galley.mesh_bounds.is_positive() {
                    rect.center() - fg_galley.mesh_bounds.center().to_vec2()
                } else {
                    pos2(
                        rect.center().x - fg_galley.size().x * 0.5,
                        rect.center().y - fg_galley.size().y * 0.5,
                    )
                };
                p.galley(draw_pos, fg_galley, fg);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                state.active_tab = tab_id;
            }
        }
    });
}

fn render_playback_tab(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    draft: &mut PlayerSettings,
    settings_dirty: &mut bool,
    action: &mut SettingsSheetAction,
) {
    // Section 1: 解码与画质
    cinepulse_section_header(
        ui,
        tokens,
        regular::MONITOR_PLAY,
        tr(lang, "解码与画质", "Decoding & Picture"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        let mut hwdec_enabled = draft.hwdec != "no";
        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_hwdec_toggle",
            tr(lang, "硬件解码加速", "Hardware Decode Acceleration"),
            tr(
                lang,
                "优先使用 GPU 硬解 HEVC / AV1 4K 高码率视频流，降低功耗与发热",
                "Prefer GPU hardware decoding for high-bitrate HEVC / AV1 4K streams",
            ),
            &mut hwdec_enabled,
        ) {
            draft.hwdec = if hwdec_enabled {
                "auto-safe".to_string()
            } else {
                "no".to_string()
            };
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        let hw_opts = hwdec_options(lang);
        let hw_lbl = hw_opts
            .iter()
            .find(|(k, _)| *k == draft.hwdec)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.hwdec)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_hwdec_backend",
            tr(lang, "MPV 硬解引擎策略", "MPV Hardware Decode Mode"),
            tr(
                lang,
                "在 D3D11 原生零拷贝与兼容拷贝模式之间切换",
                "Select D3D11VA zero-copy, copy-back, or auto-safe fallback",
            ),
            &hw_lbl,
            236.0,
            |ui| {
                for (k, v) in hw_opts {
                    if frosted_dropdown_item(ui, draft.hwdec == k, v, tokens).clicked() {
                        draft.hwdec = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_hdr_passthrough",
            tr(lang, "HDR 直通输出", "HDR Passthrough"),
            tr(
                lang,
                "开启后由 HDR 显示器原生处理动态范围元数据；关闭则启用色调映射",
                "Pass raw HDR metadata directly to display; otherwise apply tone mapping",
            ),
            &mut draft.hdr_passthrough,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        let tm_opts = tone_mapping_options(lang);
        let tm_lbl = tm_opts
            .iter()
            .find(|(k, _)| *k == draft.tone_mapping)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.tone_mapping)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_tone_mapping",
            tr(lang, "杜比视界与 HDR 色彩映射", "Dolby Vision & HDR Tone Mapping"),
            tr(
                lang,
                "在 SDR 或普通显示器上播放 HDR / Dolby Vision 时的色调映射曲线",
                "Tone-mapping curve applied when playing HDR / Dolby Vision on SDR screens",
            ),
            &tm_lbl,
            236.0,
            |ui| {
                for (k, v) in tm_opts {
                    if frosted_dropdown_item(ui, draft.tone_mapping == k, v, tokens).clicked() {
                        draft.tone_mapping = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        let a4k_opts = anime4k_options(lang);
        let a4k_lbl = a4k_opts
            .iter()
            .find(|(k, _)| *k == draft.anime4k_preset)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.anime4k_preset)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_anime4k_preset",
            tr(lang, "Anime4K v4 实时超分着色器", "Anime4K v4 Shader Preset"),
            tr(
                lang,
                "为 1080p / 720p 番剧启用 GPU GLSL 超分辨率与去噪链路",
                "Apply GPU GLSL Anime4K v4 super-resolution & denoising shaders",
            ),
            &a4k_lbl,
            236.0,
            |ui| {
                for (k, v) in a4k_opts {
                    if frosted_dropdown_item(ui, draft.anime4k_preset == k, v, tokens).clicked() {
                        draft.anime4k_preset = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_deband",
            tr(lang, "暗场去色带 (Deband)", "Deband Filter"),
            tr(
                lang,
                "平滑低码率动漫与暗部渐变画面的色阶断层",
                "Reduces color banding artifacts in dark scenes and anime gradients",
            ),
            &mut draft.deband,
        ) {
            *settings_dirty = true;
        }
    });

    ui.add_space(spacing::GUTTER_LG);

    // Section 2: 音频与字幕偏好
    cinepulse_section_header(
        ui,
        tokens,
        regular::SUBTITLES,
        tr(lang, "音频与字幕偏好", "Audio, Subtitles & Interface"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        let font_opts = sub_font_options(lang);
        let font_lbl = font_opts
            .iter()
            .find(|(k, _)| *k == draft.sub_font)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.sub_font)
            .to_string();
        let font_sub = if state.resolved_sub_font.is_empty() {
            tr(
                lang,
                "默认渲染外挂与内嵌字幕时使用的字体族",
                "Font family applied to primary subtitle rendering",
            )
            .to_string()
        } else {
            format!(
                "{}{}",
                tr(lang, "当前生效字体：", "Resolved font: "),
                state.resolved_sub_font
            )
        };
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_sub_font",
            tr(lang, "首选字幕字体", "Preferred Subtitle Font"),
            &font_sub,
            &font_lbl,
            236.0,
            |ui| {
                for (k, v) in font_opts {
                    if frosted_dropdown_item(ui, draft.sub_font == k, v, tokens).clicked() {
                        draft.sub_font = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        let ass_opts = primary_ass_override_options(lang);
        let ass_lbl = ass_opts
            .iter()
            .find(|(k, _)| *k == draft.sub_ass_override)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.sub_ass_override)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_sub_ass_override",
            tr(lang, "首选字幕格式与特效策略", "Subtitle ASS Style Strategy"),
            tr(
                lang,
                "优先保留高还原度 ASS 特效，或仅替换为干净字体",
                "Preserve ASS effects or replace with clean typography",
            ),
            &ass_lbl,
            236.0,
            |ui| {
                for (k, v) in ass_opts {
                    if frosted_dropdown_item(ui, draft.sub_ass_override == k, v, tokens).clicked()
                    {
                        draft.sub_ass_override = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_secondary_sub",
            tr(lang, "默认启用双语次字幕", "Enable Secondary Dual Subtitle"),
            tr(
                lang,
                "在屏幕顶部同步显示第二语言字幕，支持与主字幕互换",
                "Show secondary language subtitle pinned at top with quick swap",
            ),
            &mut draft.secondary_sub_enabled,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_danmaku_default",
            tr(lang, "默认开启弹弹play 弹幕", "Enable Danmaku by Default"),
            tr(
                lang,
                "进入内置影院播放器时自动匹配并渲染 120Hz 弹幕层",
                "Automatically match and render 120Hz danmaku overlay during playback",
            ),
            &mut draft.danmaku_enabled,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "默认输出音量", "Default Volume"),
            tr(
                lang,
                "新启动 MPV 播放会话时的初始音量百分比 (支持 130% 增益)",
                "Initial volume percentage for new MPV playback sessions",
            ),
            &mut draft.default_volume,
            0.0..=130.0,
            Some(1.0),
            "%",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "默认播放倍速", "Default Playback Speed"),
            tr(
                lang,
                "打开影片或剧集时的默认播放速率",
                "Default playback speed when starting a movie or episode",
            ),
            &mut draft.default_speed,
            0.5..=3.0,
            Some(0.05),
            "x",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        // Language & Theme row
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            let avail = ui.available_width();
            let controls = |ui: &mut Ui, action: &mut SettingsSheetAction| {
                if let Some(next_lang) = segmented_lang_control(ui, tokens, lang) {
                    *action = SettingsSheetAction::SetLang(next_lang);
                }
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::SUN),
                    tr(lang, "浅色", "Light"),
                    tokens.mode == ThemeMode::Light,
                )
                .clicked()
                {
                    *action = SettingsSheetAction::SetTheme(ThemeMode::Light);
                }
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::MOON),
                    tr(lang, "暗夜", "Dark"),
                    tokens.mode == ThemeMode::Dark,
                )
                .clicked()
                {
                    *action = SettingsSheetAction::SetTheme(ThemeMode::Dark);
                }
            };
            if avail < 520.0 {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.label(typography::title_md(
                        tr(lang, "界面语言与外观主题", "Language & Appearance"),
                        tokens.text,
                    ));
                    ui.label(typography::body_sm(
                        tr(
                            lang,
                            "即时切换简体中文 / English 与黑曜石影院 / 银白浅色主题",
                            "Switch interface language and Obsidian Dark / Silver Light theme",
                        ),
                        tokens.muted,
                    ));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        controls(ui, action);
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width((avail - 230.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(typography::title_md(
                            tr(lang, "界面语言与外观主题", "Language & Appearance"),
                            tokens.text,
                        ));
                        ui.label(typography::body_sm(
                            tr(
                                lang,
                                "即时切换简体中文 / English 与黑曜石影院 / 银白浅色主题",
                                "Switch interface language and Obsidian Dark / Silver Light theme",
                            ),
                            tokens.muted,
                        ));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        controls(ui, action);
                    });
                });
            }
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    // Section 3: 播放行为与缓存
    cinepulse_section_header(
        ui,
        tokens,
        regular::SLIDERS_HORIZONTAL,
        tr(lang, "播放行为与缓存", "Playback Behavior & Cache"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_auto_skip_intro",
            tr(lang, "自动跳过片头", "Auto Skip Intro"),
            tr(
                lang,
                "读取 Emby 章节或本剧记忆片头区间，自动跳过一次（不阻碍手动回拖）",
                "Uses Emby chapters or remembered intro timestamp to auto-skip once",
            ),
            &mut draft.auto_skip_intro,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "快捷跳过片头时长 (O 键)", "Quick Skip Intro Duration (Key O)"),
            tr(
                lang,
                "未匹配到章节标记时按 O 键或点击跳过片头的默认步进秒数",
                "Fallback intro skip length in seconds when chapter markers are absent",
            ),
            &mut draft.skip_intro_sec,
            30..=150,
            None,
            "s",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_auto_skip_outro",
            tr(lang, "自动跳过片尾", "Auto Skip Outro"),
            tr(
                lang,
                "进入片尾演职员表区间时自动跳过或触发下一集连播",
                "Automatically skips ending credits or advances to next episode",
            ),
            &mut draft.auto_skip_outro,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "片尾默认跳过时长", "Default Skip Outro Duration"),
            tr(
                lang,
                "在最后区间内触发自动跳过或连播倒计时的秒数",
                "Remaining seconds window before triggering outro skip or auto-next",
            ),
            &mut draft.skip_outro_sec,
            15..=240,
            None,
            "s",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_auto_play_next",
            tr(lang, "自动连播下一集", "Auto-Play Next Episode"),
            tr(
                lang,
                "当前剧集播完后自动加载并续接下一集与弹幕",
                "Seamlessly loads the next episode and matches danmaku when finished",
            ),
            &mut draft.auto_play_next,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_next_ep_preload",
            tr(lang, "下一集直链预加载", "Next Episode Preloading"),
            tr(
                lang,
                "观看当前剧集时提前解析下一集 302 直链与外挂字幕",
                "Pre-resolves next episode 302 stream URL and external subtitles",
            ),
            &mut draft.next_episode_preload,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_popout_mpv",
            tr(lang, "默认使用独立弹出 MPV 窗口", "Pop-out MPV Window by Default"),
            tr(
                lang,
                "关闭则默认嵌在主窗口内（带透明磨砂控制栏与 120Hz 弹幕）",
                "When off, embeds D3D11 MPV inside the main window with frosted HUD",
            ),
            &mut draft.popout_mpv,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        let ext_opts = external_player_options(lang);
        let ext_lbl = ext_opts
            .iter()
            .find(|(k, _)| *k == draft.default_external_player)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.default_external_player)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_ext_player",
            tr(lang, "默认外部播放器", "Default External Player"),
            tr(
                lang,
                "点击外部播放器按钮时优先拉起的本地桌面播放器",
                "External desktop player launched when invoking external playback",
            ),
            &ext_lbl,
            236.0,
            |ui| {
                for (k, v) in ext_opts {
                    if frosted_dropdown_item(ui, draft.default_external_player == k, v, tokens)
                        .clicked()
                    {
                        draft.default_external_player = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        let cache_lbl = ram_cache_preset_label(draft.cache_mb, lang);
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_ram_cache_preset",
            tr(lang, "网络预加载内存缓冲上限", "RAM Demuxer Cache Limit"),
            tr(
                lang,
                "为 4K 原盘局域网或远程串流预留的 MPV 内存缓冲区大小 (64–1024 MB)",
                "MPV RAM demuxer buffer reserved for high-bitrate 4K / remote streams",
            ),
            &cache_lbl,
            236.0,
            |ui| {
                for preset in [128_u32, 256, 512, 1024] {
                    let p_lbl = ram_cache_preset_label(preset, lang);
                    if frosted_dropdown_item(ui, draft.cache_mb == preset, &p_lbl, tokens).clicked()
                    {
                        draft.cache_mb = preset;
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        // Bottom isolated maintenance row: 清理缓存
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            let avail = ui.available_width();
            let size_line = if let Some(ref ps) = state.poster_stats {
                match lang {
                    UiLang::Zh => format!(
                        "当前已占用本地空间 {}（包含 {} 张海报，索引 {} 条片源）",
                        format_bytes_human(ps.used_bytes),
                        ps.file_count,
                        ps.cached_items_count
                    ),
                    UiLang::En => format!(
                        "Using {} locally ({} cached posters, {} catalog items)",
                        format_bytes_human(ps.used_bytes),
                        ps.file_count,
                        ps.cached_items_count
                    ),
                }
            } else {
                match lang {
                    UiLang::Zh => format!(
                        "海报缓存配额上限 {} MB（点击右侧按钮清理或前往「缓存与网络代理」查看明细）",
                        draft.poster_cache_max_mb
                    ),
                    UiLang::En => format!(
                        "Poster LRU quota {} MB (click to clear or inspect in Cache & Proxy)",
                        draft.poster_cache_max_mb
                    ),
                }
            };

            let render_btns = |ui: &mut Ui, state: &mut SettingsSheetState, action: &mut SettingsSheetAction| {
                if ui
                    .add_enabled_ui(!state.clearing_poster_cache, |ui| {
                        danger_maintenance_button(
                            ui,
                            tokens,
                            regular::TRASH,
                            tr(lang, "清理缓存", "Clear Cache"),
                        )
                    })
                    .inner
                    .clicked()
                {
                    state.clearing_poster_cache = true;
                    *action = SettingsSheetAction::ClearPosterCache;
                }
                if icon_circle_button(
                    ui,
                    tokens,
                    32.0,
                    regular::ARROWS_CLOCKWISE,
                    state.loading_poster_stats,
                    Some(tr(lang, "刷新缓存占用", "Refresh cache usage")),
                )
                .clicked()
                {
                    state.loading_poster_stats = true;
                    *action = SettingsSheetAction::RefreshPosterCacheStats;
                }
            };

            if avail < 460.0 {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.label(typography::title_md(
                        tr(lang, "海报元数据与字幕缓存", "Poster Metadata & Cache"),
                        tokens.text,
                    ));
                    ui.label(
                        RichText::new(&size_line)
                            .font(FontId::new(12.0, FontFamily::Monospace))
                            .color(tokens.muted),
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        render_btns(ui, state, action);
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    let text_w = (avail - 180.0).max(160.0);
                    ui.vertical(|ui| {
                        ui.set_max_width(text_w);
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(typography::title_md(
                            tr(lang, "海报元数据与字幕缓存", "Poster Metadata & Cache"),
                            tokens.text,
                        ));
                        ui.label(
                            RichText::new(&size_line)
                                .font(FontId::new(12.0, FontFamily::Monospace))
                                .color(tokens.muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        render_btns(ui, state, action);
                    });
                });
            }
        });
    });
}

fn render_subtitles_video_tab(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    draft: &mut PlayerSettings,
    settings_dirty: &mut bool,
    action: &mut SettingsSheetAction,
) {
    cinepulse_section_header(
        ui,
        tokens,
        regular::SPARKLE,
        tr(lang, "D3D11 色彩均衡与画面几何", "D3D11 Color EQ & Geometry"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        let cur_aspect = draft.aspect_mode.clone();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_aspect_mode",
            tr(lang, "画面比例", "Aspect Ratio"),
            tr(lang, "覆盖视频默认宽高比或拉伸铺满窗口", "Override video aspect ratio or fill frame"),
            &cur_aspect,
            200.0,
            |ui| {
                for a in ["auto", "16:9", "21:9", "4:3", "fill"] {
                    if frosted_dropdown_item(ui, draft.aspect_mode == a, a, tokens).clicked() {
                        draft.aspect_mode = a.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
        hairline_separator(ui, tokens);

        for (lbl, sub, val) in [
            (
                tr(lang, "亮度", "Brightness"),
                tr(lang, "MPV 视频亮度偏移 (-50 ~ 50)", "MPV video brightness offset"),
                &mut draft.brightness,
            ),
            (
                tr(lang, "对比度", "Contrast"),
                tr(lang, "MPV 视频对比度偏移 (-50 ~ 50)", "MPV video contrast offset"),
                &mut draft.contrast,
            ),
            (
                tr(lang, "饱和度", "Saturation"),
                tr(lang, "MPV 视频色彩饱和度 (-50 ~ 50)", "MPV video saturation offset"),
                &mut draft.saturation,
            ),
            (
                tr(lang, "伽马", "Gamma"),
                tr(lang, "MPV 视频伽马校准 (-50 ~ 50)", "MPV video gamma calibration"),
                &mut draft.gamma,
            ),
        ] {
            if cinepulse_slider_row(ui, tokens, lbl, sub, val, -50..=50, None, "", true) {
                *settings_dirty = true;
            }
            hairline_separator(ui, tokens);
        }

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "画面缩放", "Video Zoom"),
            tr(lang, "按对数倍率微调画面裁切缩放", "Adjust video zoom scale"),
            &mut draft.video_zoom,
            -0.5..=1.5,
            Some(0.05),
            "x",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            let avail = ui.available_width();
            if avail < 460.0 {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.label(typography::title_md(
                        tr(lang, "画面旋转角度", "Video Rotation"),
                        tokens.text,
                    ));
                    ui.label(typography::body_sm(
                        tr(lang, "快速旋转竖屏或倒置片源", "Rotate portrait or inverted video sources"),
                        tokens.muted,
                    ));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        for deg in [0, 90, 180, 270] {
                            if pill_button(
                                ui,
                                tokens,
                                None,
                                &format!("{deg}°"),
                                draft.video_rotate == deg,
                            )
                            .clicked()
                            {
                                draft.video_rotate = deg;
                                *settings_dirty = true;
                            }
                        }
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_max_width((avail - 230.0).max(160.0));
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.label(typography::title_md(
                            tr(lang, "画面旋转角度", "Video Rotation"),
                            tokens.text,
                        ));
                        ui.label(typography::body_sm(
                            tr(lang, "快速旋转竖屏或倒置片源", "Rotate portrait or inverted video sources"),
                            tokens.muted,
                        ));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for deg in [270, 180, 90, 0] {
                            if pill_button(
                                ui,
                                tokens,
                                None,
                                &format!("{deg}°"),
                                draft.video_rotate == deg,
                            )
                            .clicked()
                            {
                                draft.video_rotate = deg;
                                *settings_dirty = true;
                            }
                        }
                    });
                });
            }
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    cinepulse_section_header(
        ui,
        tokens,
        regular::SUBTITLES,
        tr(lang, "主字幕与双语次字幕样式", "Primary & Secondary Subtitle Styling"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "主字幕字号", "Primary Subtitle Size"),
            tr(lang, "控制底部主字幕渲染字号 (24–96)", "Primary subtitle font size (24–96)"),
            &mut draft.sub_font_size,
            24..=96,
            None,
            "px",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "主字幕垂直位置", "Primary Subtitle Position"),
            tr(lang, "距离画面顶部的百分比位置 (50–100%)", "Vertical position percentage (50–100%)"),
            &mut draft.sub_pos,
            50..=100,
            None,
            "%",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_sub_bold",
            tr(lang, "主字幕加粗", "Bold Primary Subtitle"),
            tr(lang, "提高字幕在高亮背景下的可读性", "Increase subtitle stroke weight for bright scenes"),
            &mut draft.sub_bold,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "描边粗细", "Border Size"),
            tr(lang, "SRT / 干净字体模式下的外描边宽度", "Outline width for SRT or clean-font mode"),
            &mut draft.sub_border_size,
            0.0..=6.0,
            Some(0.1),
            "",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "阴影偏移", "Shadow Offset"),
            tr(lang, "字幕投射阴影深度", "Subtitle drop shadow offset"),
            &mut draft.sub_shadow_offset,
            0.0..=4.0,
            Some(0.1),
            "",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "次字幕字号", "Secondary Subtitle Size"),
            tr(lang, "顶部双语次字幕的渲染字号 (20–84)", "Top secondary subtitle font size (20–84)"),
            &mut draft.secondary_sub_font_size,
            20..=84,
            None,
            "px",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "次字幕顶部位置", "Secondary Subtitle Position"),
            tr(lang, "固定在画面上方的垂直百分比 (0–45%)", "Top vertical position percentage (0–45%)"),
            &mut draft.secondary_sub_pos,
            0..=45,
            None,
            "%",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        let sec_opts = secondary_ass_override_options(lang);
        let sec_lbl = sec_opts
            .iter()
            .find(|(k, _)| *k == draft.secondary_sub_ass_override)
            .map(|(_, v)| *v)
            .unwrap_or(&draft.secondary_sub_ass_override)
            .to_string();
        cinepulse_dropdown_row(
            ui,
            tokens,
            "cp_sec_sub_ass",
            tr(lang, "次字幕 ASS 防重叠策略", "Secondary Subtitle ASS Mode"),
            tr(
                lang,
                "剥离次字幕原有坐标防止与底部主字幕重叠",
                "Strip secondary ASS coordinates so dual subtitles never overlap",
            ),
            &sec_lbl,
            236.0,
            |ui| {
                for (k, v) in sec_opts {
                    if frosted_dropdown_item(
                        ui,
                        draft.secondary_sub_ass_override == k,
                        v,
                        tokens,
                    )
                    .clicked()
                    {
                        draft.secondary_sub_ass_override = k.to_string();
                        *settings_dirty = true;
                    }
                }
            },
        );
    });

    ui.add_space(spacing::GUTTER_LG);

    cinepulse_section_header(
        ui,
        tokens,
        regular::CHAT_TEXT,
        tr(lang, "弹幕默认设置", "Danmaku Defaults"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "弹幕不透明度", "Danmaku Opacity"),
            tr(lang, "调节弹幕图层透明度 (0.2–1.0)", "Overlay opacity (0.2–1.0)"),
            &mut draft.danmaku_opacity,
            0.2..=1.0,
            Some(0.05),
            "",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "弹幕字号", "Danmaku Font Size"),
            tr(lang, "弹幕渲染像素大小 (14–42)", "Danmaku font size in px"),
            &mut draft.danmaku_font_size,
            14..=42,
            None,
            "px",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "弹幕显示区域占比", "Danmaku Screen Area"),
            tr(lang, "限制弹幕占据画面顶部的最大比例", "Maximum screen height fraction used for danmaku"),
            &mut draft.danmaku_area,
            0.2..=1.0,
            Some(0.05),
            "",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "弹幕滚动速度", "Danmaku Speed"),
            tr(lang, "水平滚动弹幕的移动倍率 (0.5x–2.0x)", "Scroll speed multiplier (0.5x–2.0x)"),
            &mut draft.danmaku_speed,
            0.5..=2.0,
            Some(0.1),
            "x",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "弹幕时间偏移", "Danmaku Time Offset"),
            tr(lang, "默认提前或延后弹幕时间轴 (-30s ~ +30s)", "Default danmaku sync offset"),
            &mut draft.danmaku_offset_sec,
            -30.0..=30.0,
            Some(0.5),
            "s",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
                ui.label(typography::title_md(
                    tr(lang, "允许的弹幕轨道类型", "Visible Danmaku Types"),
                    tokens.text,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if pill_button(
                        ui,
                        tokens,
                        None,
                        tr(lang, "底部", "Bottom"),
                        draft.danmaku_show_bottom,
                    )
                    .clicked()
                    {
                        draft.danmaku_show_bottom = !draft.danmaku_show_bottom;
                        *settings_dirty = true;
                    }
                    if pill_button(
                        ui,
                        tokens,
                        None,
                        tr(lang, "顶部", "Top"),
                        draft.danmaku_show_top,
                    )
                    .clicked()
                    {
                        draft.danmaku_show_top = !draft.danmaku_show_top;
                        *settings_dirty = true;
                    }
                    if pill_button(
                        ui,
                        tokens,
                        None,
                        tr(lang, "滚动", "Scroll"),
                        draft.danmaku_show_scroll,
                    )
                    .clicked()
                    {
                        draft.danmaku_show_scroll = !draft.danmaku_show_scroll;
                        *settings_dirty = true;
                    }
                });
            });
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    cinepulse_section_header(
        ui,
        tokens,
        regular::MAGNIFYING_GLASS,
        tr(lang, "OpenSubtitles 远程字幕配置", "OpenSubtitles Remote Search"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.label(typography::title_md("API Key", tokens.text));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.sub_config.has_open_subtitles_api_key {
                        badge_pill(
                            ui,
                            tokens.success.gamma_multiply(0.18),
                            tokens.success,
                            tr(lang, "已配置", "Configured"),
                        );
                    } else {
                        badge_pill(
                            ui,
                            tokens.surface,
                            tokens.muted,
                            tr(lang, "未配置", "Not Set"),
                        );
                    }
                });
            });
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.os_api_key_draft,
                tr(
                    lang,
                    "输入新 API Key（留空保留当前配置）",
                    "Enter new API key (leave blank to keep existing)",
                ),
                true,
                true,
            );

            ui.label(typography::body_sm("Base URL", tokens.muted));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.os_base_url_draft,
                "https://api.opensubtitles.com/api/v1",
                false,
                true,
            );

            ui.label(typography::body_sm(
                tr(lang, "默认检索语言 (逗号分隔 ISO 码)", "Preferred Languages"),
                tokens.muted,
            ));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.os_lang_draft,
                "zh,zho,chi,en",
                false,
                true,
            );

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if ui
                    .add_enabled_ui(!state.saving_sub_config, |ui| {
                        primary_cta_button(
                            ui,
                            tokens,
                            Some(regular::FLOPPY_DISK),
                            tr(lang, "保存字幕配置", "Save Subtitle Config"),
                        )
                    })
                    .inner
                    .clicked()
                {
                    state.saving_sub_config = true;
                    let k = state.os_api_key_draft.trim().to_string();
                    *action = SettingsSheetAction::SaveSubtitleSearchConfig(SaveSubConfigRequest {
                        open_subtitles_api_key: if k.is_empty() { None } else { Some(k) },
                        clear_api_key: false,
                        open_subtitles_base_url: state.os_base_url_draft.trim().to_string(),
                        preferred_language: state.os_lang_draft.trim().to_string(),
                    });
                }
                if state.sub_config.has_open_subtitles_api_key
                    && danger_maintenance_button(
                        ui,
                        tokens,
                        regular::TRASH,
                        tr(lang, "清除密钥", "Clear Key"),
                    )
                    .clicked()
                {
                    state.saving_sub_config = true;
                    *action = SettingsSheetAction::SaveSubtitleSearchConfig(SaveSubConfigRequest {
                        open_subtitles_api_key: None,
                        clear_api_key: true,
                        open_subtitles_base_url: state.os_base_url_draft.trim().to_string(),
                        preferred_language: state.os_lang_draft.trim().to_string(),
                    });
                }
            });
        });
    });
}

fn render_disk_cache_tab(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    draft: &mut PlayerSettings,
    settings_dirty: &mut bool,
    action: &mut SettingsSheetAction,
) {
    // Card 1: Multi-Range Ring Buffer Proxy
    cinepulse_section_header(
        ui,
        tokens,
        regular::NETWORK,
        tr(lang, "多线程环形预读代理与预览", "Multi-Range Proxy & Seek Preview"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.horizontal(|ui| {
                let mode_lbl = match state
                    .proxy_stats
                    .as_ref()
                    .map(|s| s.origin_mode.as_str())
                {
                    Some("cdn_multi_range") => tr(lang, "跨域 302 多分片并发", "CDN Multi-Range"),
                    Some("origin_single_fallback") => {
                        tr(lang, "源站单连接防封保护", "Origin 1-Conn Guard")
                    }
                    Some("passthrough_single") => tr(lang, "单连接直通", "Single Passthrough"),
                    _ => tr(lang, "空闲待机", "Idle"),
                };
                let active_suffix = state
                    .proxy_stats
                    .as_ref()
                    .filter(|s| s.active)
                    .map(|s| format!(" · {}x", s.effective_concurrency))
                    .unwrap_or_default();
                badge_pill(
                    ui,
                    tokens.primary.gamma_multiply(0.18),
                    tokens.primary,
                    &format!("{mode_lbl}{active_suffix}"),
                );
                if let Some(ref ps) = state.proxy_stats {
                    if ps.active {
                        ui.label(
                            RichText::new(format!(
                                "{} · {} workers",
                                format_bytes_human(ps.buffered_bytes),
                                ps.active_workers
                            ))
                            .font(FontId::new(12.0, FontFamily::Monospace))
                            .color(tokens.muted),
                        );
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_circle_button(
                        ui,
                        tokens,
                        28.0,
                        regular::ARROWS_CLOCKWISE,
                        state.loading_proxy_stats,
                        Some(tr(lang, "刷新代理状态", "Refresh proxy stats")),
                    )
                    .clicked()
                    {
                        state.loading_proxy_stats = true;
                        *action = SettingsSheetAction::RefreshProxyStats;
                    }
                });
            });
        });
        hairline_separator(ui, tokens);

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_multi_range_proxy",
            tr(lang, "启用 127.0.0.1 多线程环形预读代理", "Enable Multi-Range Ring Buffer Proxy"),
            tr(
                lang,
                "针对 302 跨域网盘并发 Range 分片预读，源站直出回退单连接防封",
                "Concurrent Range chunks for 302 CDN; 1-conn safe fallback on origin",
            ),
            &mut draft.multi_range_proxy_enabled,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        let mut conc = draft.multi_range_concurrency as u32;
        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "跨域 302 并发分片数 (2–4)", "CDN Concurrent Workers (2–4)"),
            tr(
                lang,
                "同时请求 302 CDN 直链的 Range 工作协程数量",
                "Number of concurrent Range workers for 302 CDN streams",
            ),
            &mut conc,
            2..=4,
            None,
            "x",
            draft.multi_range_proxy_enabled,
        ) {
            draft.multi_range_concurrency = conc as u8;
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "进度条悬停预览防抖", "Seek Preview Debounce"),
            tr(
                lang,
                "悬停进度条触发 Trickplay / Range 缩略图解码前的防抖等待时间",
                "Debounce delay before decoding hover seek preview thumbnails",
            ),
            &mut draft.seek_preview_debounce_ms,
            150..=1000,
            None,
            " ms",
            true,
        ) {
            *settings_dirty = true;
        }
    });

    ui.add_space(spacing::GUTTER_LG);

    // Card 2: MPV Video Disk Cache
    cinepulse_section_header(
        ui,
        tokens,
        regular::HARD_DRIVE,
        tr(lang, "MPV 磁盘视频缓存", "MPV Video Disk Cache"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        if cinepulse_switch_row(
            ui,
            tokens,
            "cp_disk_cache_enabled",
            tr(lang, "启用磁盘缓存", "Enable Video Disk Cache"),
            tr(
                lang,
                "将流媒体前向缓冲写入本地磁盘，提升高码率文件拖动体验",
                "Write forward stream buffer to local disk for large remux files",
            ),
            &mut draft.disk_cache_enabled,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(typography::title_md(
                tr(lang, "缓存目录（留空使用默认）", "Cache Directory (blank = default)"),
                tokens.text,
            ));
            if cinepulse_text_input(
                ui,
                tokens,
                &mut draft.disk_cache_dir,
                tr(lang, "默认保存在应用配置目录下的 cache/mpv", "Defaults to app config cache/mpv"),
                false,
                true,
            )
            .changed()
            {
                *settings_dirty = true;
            }
        });
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "磁盘视频缓存配额 (MB)", "Disk Video Cache Quota (MB)"),
            tr(lang, "允许占用的最大磁盘缓冲空间 (256 MB – 32 GB)", "Maximum disk cache quota"),
            &mut draft.disk_cache_max_mb,
            256..=32768,
            None,
            " MB",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let disk_pct = state
                .disk_stats
                .as_ref()
                .map(|s| {
                    (s.used_bytes as f32 / ((s.max_mb.max(1) as f32) * 1024.0 * 1024.0))
                        .clamp(0.0, 1.0)
                })
                .unwrap_or(0.0);
            ui.add(
                ProgressBar::new(disk_pct)
                    .fill(tokens.primary)
                    .show_percentage(),
            );
            if let Some(ref ds) = state.disk_stats {
                ui.label(
                    RichText::new(format!(
                        "{} / {} MB · {} files",
                        format_bytes_human(ds.used_bytes),
                        ds.max_mb,
                        ds.file_count
                    ))
                    .font(FontId::new(12.0, FontFamily::Monospace))
                    .color(tokens.muted),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::ARROWS_CLOCKWISE),
                    tr(lang, "刷新状态", "Refresh"),
                    false,
                )
                .clicked()
                {
                    state.loading_disk_stats = true;
                    *action = SettingsSheetAction::RefreshDiskCacheStats;
                }
                if danger_maintenance_button(
                    ui,
                    tokens,
                    regular::TRASH,
                    tr(lang, "清理视频缓存", "Clear Video Cache"),
                )
                .clicked()
                {
                    state.clearing_disk_cache = true;
                    *action = SettingsSheetAction::ClearDiskCache;
                }
            });
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    // Card 3: Poster LRU & SQLite Catalog DB
    cinepulse_section_header(
        ui,
        tokens,
        regular::DATABASE,
        tr(lang, "海报 LRU 与 SQLite 片库索引", "Poster LRU & SQLite Catalog Cache"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "海报缓存配额 (MB)", "Poster Cache Quota (MB)"),
            tr(lang, "本地高分辨率海报与背景图 LRU 上限", "Local LRU cache limit for posters & backdrops"),
            &mut draft.poster_cache_max_mb,
            64..=8192,
            None,
            " MB",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        if cinepulse_slider_row(
            ui,
            tokens,
            tr(lang, "增量同步节流间隔 (ms)", "Sync Throttle (ms)"),
            tr(lang, "后台增量同步 Emby 媒体库时的请求节流间隔", "Request throttle interval for background library sync"),
            &mut draft.sync_throttle_ms,
            400..=5000,
            None,
            " ms",
            true,
        ) {
            *settings_dirty = true;
        }
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            let poster_pct = state
                .poster_stats
                .as_ref()
                .map(|s| {
                    (s.used_bytes as f32 / ((s.max_mb.max(1) as f32) * 1024.0 * 1024.0))
                        .clamp(0.0, 1.0)
                })
                .unwrap_or(0.0);
            ui.add(
                ProgressBar::new(poster_pct)
                    .fill(tokens.primary)
                    .show_percentage(),
            );
            if let Some(ref ps) = state.poster_stats {
                ui.label(
                    RichText::new(format!(
                        "{} / {} MB · {} posters · DB {} · {} items",
                        format_bytes_human(ps.used_bytes),
                        ps.max_mb,
                        ps.file_count,
                        format_bytes_human(ps.catalog_db_bytes),
                        ps.cached_items_count
                    ))
                    .font(FontId::new(12.0, FontFamily::Monospace))
                    .color(tokens.muted),
                );
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::ARROWS_CLOCKWISE),
                    tr(lang, "刷新", "Refresh"),
                    false,
                )
                .clicked()
                {
                    state.loading_poster_stats = true;
                    *action = SettingsSheetAction::RefreshPosterCacheStats;
                }
                if danger_maintenance_button(
                    ui,
                    tokens,
                    regular::IMAGE,
                    tr(lang, "清理海报缓存", "Clear Posters"),
                )
                .clicked()
                {
                    state.clearing_poster_cache = true;
                    *action = SettingsSheetAction::ClearPosterCache;
                }
                if danger_maintenance_button(
                    ui,
                    tokens,
                    regular::TRASH,
                    tr(lang, "重置片库索引", "Clear Catalog DB"),
                )
                .clicked()
                {
                    state.clearing_catalog_cache = true;
                    *action = SettingsSheetAction::ClearCatalogCache;
                }
            });
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    // Card 4: External Player Paths
    cinepulse_section_header(
        ui,
        tokens,
        regular::ARROW_SQUARE_OUT,
        tr(lang, "外部播放器可执行文件路径", "External Player Executable Paths"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (lbl, field) in [
                ("PotPlayer Path", &mut draft.potplayer_path),
                ("External MPV Path", &mut draft.mpv_external_path),
                ("VLC Path", &mut draft.vlc_path),
            ] {
                ui.label(typography::body_sm(lbl, tokens.muted));
                if cinepulse_text_input(
                    ui,
                    tokens,
                    field,
                    tr(lang, "留空自动探测默认安装路径", "Leave blank for auto-detection"),
                    false,
                    true,
                )
                .changed()
                {
                    *settings_dirty = true;
                }
            }
        });
    });
}

fn render_trakt_tab(
    ctx: &egui::Context,
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    action: &mut SettingsSheetAction,
) {
    cinepulse_section_header(
        ui,
        tokens,
        regular::LINK,
        tr(lang, "Trakt.tv 设备授权与实时上报", "Trakt.tv Device Auth & Scrobble"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                if state.trakt_status.connected {
                    let lbl = if state.trakt_status.username.is_empty() {
                        tr(lang, "已连接 Trakt", "Connected")
                    } else {
                        "Connected"
                    };
                    badge_pill(
                        ui,
                        tokens.success.gamma_multiply(0.18),
                        tokens.success,
                        &if state.trakt_status.username.is_empty() {
                            lbl.to_string()
                        } else {
                            format!("@{} · {lbl}", state.trakt_status.username)
                        },
                    );
                } else {
                    badge_pill(
                        ui,
                        tokens.surface,
                        tokens.muted,
                        tr(lang, "未连接", "Disconnected"),
                    );
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.trakt_status.last_synced_at > 0 {
                        let rel = format_relative_watched_compact(
                            state.trakt_status.last_synced_at as u64,
                            lang,
                        );
                        ui.label(typography::body_sm(rel, tokens.muted));
                    }
                });
            });

            ui.label(typography::body_sm("Client ID", tokens.muted));
            cinepulse_text_input(ui, tokens, &mut state.trakt_client_id_draft, "", false, true);

            ui.label(typography::body_sm(
                if state.trakt_status.has_client_secret {
                    tr(
                        lang,
                        "Client Secret（已保存，留空不变）",
                        "Client Secret (saved, blank to keep)",
                    )
                } else {
                    "Client Secret"
                },
                tokens.muted,
            ));
            cinepulse_text_input(ui, tokens, &mut state.trakt_secret_draft, "", true, true);

            ui.label(typography::body_sm("API Base URL", tokens.muted));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.trakt_api_base_draft,
                "https://api.trakt.tv",
                false,
                true,
            );
        });
        hairline_separator(ui, tokens);

        let _ = cinepulse_switch_row(
            ui,
            tokens,
            "cp_trakt_auto_scrobble",
            tr(lang, "播放期间自动 Scrobble 上报", "Auto Scrobble During Playback"),
            tr(
                lang,
                "在起播、暂停、停播时自动向 Trakt 上报观看状态 (start/pause/stop)",
                "Automatically scrobble playback events (start/pause/stop) to Trakt",
            ),
            &mut state.trakt_auto_scrobble_draft,
        );
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::FLOPPY_DISK),
                    tr(lang, "保存配置", "Save Config"),
                    false,
                )
                .clicked()
                {
                    state.saving_trakt = true;
                    *action = SettingsSheetAction::SaveTraktConfig(state.build_trakt_save_req(false));
                }

                if !state.trakt_status.connected {
                    if ui
                        .add_enabled_ui(!state.starting_device_flow, |ui| {
                            primary_cta_button(
                                ui,
                                tokens,
                                Some(regular::KEY),
                                tr(lang, "开始设备码授权", "Start Device Auth"),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        state.starting_device_flow = true;
                        state.trakt_poll_note = None;
                        *action =
                            SettingsSheetAction::TraktStartAuth(state.build_trakt_save_req(false));
                    }
                } else {
                    if ui
                        .add_enabled_ui(!state.syncing_trakt, |ui| {
                            primary_cta_button(
                                ui,
                                tokens,
                                Some(regular::CLOCK_COUNTER_CLOCKWISE),
                                tr(lang, "同步观看历史", "Sync History"),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        state.syncing_trakt = true;
                        *action = SettingsSheetAction::TraktSyncHistory;
                    }
                    if danger_maintenance_button(
                        ui,
                        tokens,
                        regular::LINK_BREAK,
                        tr(lang, "断开连接", "Disconnect"),
                    )
                    .clicked()
                    {
                        *action = SettingsSheetAction::TraktDisconnect;
                    }
                }
            });

            if let Some(ref flow) = state.device_flow {
                hairline_separator(ui, tokens);
                ui.horizontal(|ui| {
                    ui.label(typography::body_sm(
                        tr(lang, "激活码：", "User Code: "),
                        tokens.muted,
                    ));
                    badge_pill(
                        ui,
                        tokens.primary.gamma_multiply(0.22),
                        tokens.primary,
                        &flow.user_code,
                    );
                    if pill_button(
                        ui,
                        tokens,
                        Some(regular::COPY),
                        tr(lang, "复制", "Copy"),
                        false,
                    )
                    .clicked()
                    {
                        ctx.copy_text(flow.user_code.clone());
                    }
                });
                ui.hyperlink_to(
                    format!("{}  {}", regular::ARROW_SQUARE_OUT, flow.verification_url),
                    &flow.verification_url,
                )
                .on_hover_cursor(CursorIcon::PointingHand);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
                    if pill_button(
                        ui,
                        tokens,
                        Some(regular::ARROWS_CLOCKWISE),
                        tr(lang, "轮询确认", "Verify Now"),
                        false,
                    )
                    .clicked()
                        && !state.polling_trakt
                    {
                        state.polling_trakt = true;
                        state.last_trakt_poll_at = Some(Instant::now());
                        *action = SettingsSheetAction::TraktPollAuth(flow.device_code.clone());
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let _ = cinepulse_switch(
                            ui,
                            tokens,
                            "cp_trakt_auto_poll",
                            &mut state.auto_poll_trakt,
                        );
                        ui.label(typography::body_sm(
                            tr(lang, "自动轮询直到完成", "Auto-poll until authorized"),
                            tokens.text,
                        ));
                    });
                });
            }

            if let Some(ref note) = state.trakt_poll_note {
                ui.label(typography::body_sm(note, tokens.muted));
            }
        });
    });
}

fn render_webdav_tab(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    action: &mut SettingsSheetAction,
) {
    cinepulse_section_header(
        ui,
        tokens,
        regular::CLOUD_ARROW_UP,
        tr(
            lang,
            "WebDAV 配置与 AES-256-GCM 加密备份",
            "WebDAV & AES-256-GCM Encrypted Backup",
        ),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(typography::body_sm("WebDAV URL", tokens.muted));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.wd_url_draft,
                "https://dav.example.com/dav",
                false,
                true,
            );

            {
                let avail_w = ui.available_width();
                let gap = 12.0_f32;
                let left_w = ((avail_w - gap) * 0.5).floor();
                let right_w = (avail_w - gap - left_w).max(120.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        vec2(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            ui.label(typography::body_sm(
                                tr(lang, "用户名", "Username"),
                                tokens.muted,
                            ));
                            cinepulse_text_input(
                                ui,
                                tokens,
                                &mut state.wd_username_draft,
                                "",
                                false,
                                false,
                            );
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        vec2(right_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(right_w);
                            ui.label(typography::body_sm(
                                if state.webdav_config.has_password {
                                    tr(lang, "密码（已保存，留空不变）", "Password (saved)")
                                } else {
                                    tr(lang, "密码", "Password")
                                },
                                tokens.muted,
                            ));
                            cinepulse_text_input(
                                ui,
                                tokens,
                                &mut state.wd_password_draft,
                                "",
                                true,
                                false,
                            );
                        },
                    );
                });
            }

            ui.label(typography::body_sm(
                tr(lang, "远端备份目录", "Backup Path"),
                tokens.muted,
            ));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.wd_backup_path_draft,
                "/nerv-cinema",
                false,
                true,
            );
        });
        hairline_separator(ui, tokens);

        let _ = cinepulse_switch_row(
            ui,
            tokens,
            "cp_wd_auto_sync",
            tr(
                lang,
                "停播时自动同步跨端观看进度到 WebDAV",
                "Auto-Sync Watch Progress to WebDAV",
            ),
            tr(
                lang,
                "结束播放时将当前进度增量同步到远端 WebDAV 存储",
                "Sync playback progress to WebDAV whenever playback stops",
            ),
            &mut state.wd_auto_sync_draft,
        );
        hairline_separator(ui, tokens);

        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                let build_wd_save = |clear_pw: bool| SaveWebDavConfigRequest {
                    url: state.wd_url_draft.trim().to_string(),
                    username: state.wd_username_draft.trim().to_string(),
                    password: if clear_pw || state.wd_password_draft.is_empty() {
                        None
                    } else {
                        Some(state.wd_password_draft.clone())
                    },
                    clear_password: clear_pw,
                    backup_path: if state.wd_backup_path_draft.trim().is_empty() {
                        "/nerv-cinema".to_string()
                    } else {
                        state.wd_backup_path_draft.trim().to_string()
                    },
                    auto_sync_watch: state.wd_auto_sync_draft,
                };

                if pill_button(
                    ui,
                    tokens,
                    Some(regular::FLOPPY_DISK),
                    tr(lang, "保存配置", "Save"),
                    false,
                )
                .clicked()
                {
                    state.saving_webdav = true;
                    *action = SettingsSheetAction::SaveWebDavConfig(build_wd_save(false));
                }
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::WIFI_HIGH),
                    tr(lang, "测试连通", "Test"),
                    false,
                )
                .clicked()
                {
                    state.testing_webdav = true;
                    state.wd_test_result = None;
                    *action = SettingsSheetAction::TestWebDav(WebDavTestDraft {
                        url: Some(state.wd_url_draft.trim().to_string()).filter(|s| !s.is_empty()),
                        username: Some(state.wd_username_draft.trim().to_string())
                            .filter(|s| !s.is_empty()),
                        password: Some(state.wd_password_draft.clone()).filter(|s| !s.is_empty()),
                    });
                }
                if state.webdav_config.has_password
                    && danger_maintenance_button(
                        ui,
                        tokens,
                        regular::TRASH,
                        tr(lang, "清除密码", "Clear Password"),
                    )
                    .clicked()
                {
                    state.saving_webdav = true;
                    *action = SettingsSheetAction::SaveWebDavConfig(build_wd_save(true));
                }
            });

            if let Some(ref res) = state.wd_test_result {
                let c = if res.ok {
                    tokens.success
                } else {
                    tokens.danger
                };
                badge_pill(ui, c.gamma_multiply(0.18), c, &res.message);
            }
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    cinepulse_section_header(
        ui,
        tokens,
        regular::SHIELD_CHECK,
        tr(lang, "配置备份与恢复", "Backup & Restore"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(typography::body_sm(
                tr(
                    lang,
                    "AES-256-GCM 加密口令（可选；留空则导出脱敏备份）",
                    "AES-256-GCM Passphrase (optional; blank exports redacted backup)",
                ),
                tokens.muted,
            ));
            cinepulse_text_input(
                ui,
                tokens,
                &mut state.backup_passphrase,
                "",
                true,
                false,
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                if ui
                    .add_enabled_ui(!state.backing_up, |ui| {
                        primary_cta_button(
                            ui,
                            tokens,
                            Some(regular::CLOUD_ARROW_UP),
                            tr(lang, "立即备份", "Backup Now"),
                        )
                    })
                    .inner
                    .clicked()
                {
                    state.backing_up = true;
                    let pass = state.backup_passphrase.trim().to_string();
                    *action = SettingsSheetAction::BackupWebDav {
                        passphrase: if pass.is_empty() { None } else { Some(pass) },
                    };
                }
                if pill_button(
                    ui,
                    tokens,
                    Some(regular::ARROWS_CLOCKWISE),
                    tr(lang, "刷新备份列表", "List Backups"),
                    false,
                )
                .clicked()
                {
                    state.loading_backups = true;
                    *action = SettingsSheetAction::ListWebDavBackups;
                }
            });

            for entry in state.backups.clone() {
                hairline_separator(ui, tokens);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&entry.name)
                                    .font(FontId::new(12.0, FontFamily::Monospace))
                                    .color(tokens.text),
                            );
                            badge_pill(
                                ui,
                                if entry.encrypted {
                                    tokens.primary.gamma_multiply(0.2)
                                } else {
                                    tokens.surface
                                },
                                if entry.encrypted {
                                    tokens.primary
                                } else {
                                    tokens.muted
                                },
                                if entry.encrypted {
                                    "AES-256"
                                } else {
                                    tr(lang, "脱敏", "Redacted")
                                },
                            );
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} · {}",
                                format_bytes_human(entry.size_bytes),
                                entry.last_modified
                            ))
                            .font(FontId::new(11.0, FontFamily::Monospace))
                            .color(tokens.muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let busy = state.restoring_path.is_some();
                        if ui
                            .add_enabled_ui(!busy, |ui| {
                                pill_button(
                                    ui,
                                    tokens,
                                    None,
                                    tr(lang, "恢复", "Restore"),
                                    false,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            state.restoring_path = Some(entry.path.clone());
                            let pass = state.backup_passphrase.trim().to_string();
                            *action = SettingsSheetAction::RestoreWebDavBackup {
                                remote_path: entry.path,
                                passphrase: if pass.is_empty() { None } else { Some(pass) },
                            };
                        }
                    });
                });
            }
        });
    });

    ui.add_space(spacing::GUTTER_LG);

    cinepulse_section_header(
        ui,
        tokens,
        regular::CLOCK_COUNTER_CLOCKWISE,
        tr(lang, "跨端观看时间同步", "Cross-Device Watch Sync"),
    );
    cinepulse_grouped_card(tokens).show(ui, |ui| {
        Frame::new().inner_margin(cinepulse_row_padding()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(typography::title_md(
                        match lang {
                            UiLang::Zh => {
                                format!("本地已记录 {} 条观看进度", state.watch_sync_count)
                            }
                            UiLang::En => {
                                format!("{} watch entries synced locally", state.watch_sync_count)
                            }
                        },
                        tokens.text,
                    ));
                    if state.webdav_config.last_sync_at > 0 {
                        ui.label(typography::body_sm(
                            format_relative_watched_compact(
                                state.webdav_config.last_sync_at as u64,
                                lang,
                            ),
                            tokens.muted,
                        ));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!state.syncing_watch, |ui| {
                            primary_cta_button(
                                ui,
                                tokens,
                                Some(regular::ARROWS_CLOCKWISE),
                                tr(lang, "立即同步", "Sync Now"),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        state.syncing_watch = true;
                        *action = SettingsSheetAction::SyncWatchHistory;
                    }
                });
            });
        });
    });
}

fn poll_trakt_if_due(ctx: &egui::Context, state: &mut SettingsSheetState, action: &mut SettingsSheetAction) {
    if state.auto_poll_trakt && !state.polling_trakt {
        if let Some(ref flow) = state.device_flow {
            let interval = Duration::from_secs(flow.interval.max(2));
            let due = state
                .last_trakt_poll_at
                .map(|t| t.elapsed() >= interval)
                .unwrap_or(true);
            if due {
                state.polling_trakt = true;
                state.last_trakt_poll_at = Some(Instant::now());
                *action = SettingsSheetAction::TraktPollAuth(flow.device_code.clone());
            } else if let Some(last) = state.last_trakt_poll_at {
                ctx.request_repaint_after(interval.saturating_sub(last.elapsed()));
            }
        }
    }
}

fn render_active_tab_content(
    ctx: &egui::Context,
    ui: &mut Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    state: &mut SettingsSheetState,
    draft: &mut PlayerSettings,
    settings_dirty: &mut bool,
    action: &mut SettingsSheetAction,
) {
    match state.active_tab {
        SettingsTab::Playback => {
            render_playback_tab(ui, tokens, lang, state, draft, settings_dirty, action);
        }
        SettingsTab::SubtitlesVideo => {
            render_subtitles_video_tab(ui, tokens, lang, state, draft, settings_dirty, action);
        }
        SettingsTab::DiskCache => {
            render_disk_cache_tab(ui, tokens, lang, state, draft, settings_dirty, action);
        }
        SettingsTab::TraktSync => {
            render_trakt_tab(ctx, ui, tokens, lang, state, action);
        }
        SettingsTab::WebDavSync => {
            render_webdav_tab(ui, tokens, lang, state, action);
        }
    }
}

/// Full-page CinePulse `_4` Player Settings view inside `CentralPanel` for `AppRoute::Settings`.
pub fn render_settings_page(
    ui: &mut Ui,
    state: &mut SettingsSheetState,
    tokens: &ThemeTokens,
    lang: UiLang,
    topbar_collapsed: bool,
) -> SettingsSheetAction {
    let mut action = SettingsSheetAction::None;
    let ctx = ui.ctx().clone();
    poll_trakt_if_due(&ctx, state, &mut action);

    let mut draft = state.player_settings.clone();
    let mut settings_dirty = false;

    let avail_w = ui.available_width().max(320.0);
    let narrow = avail_w < 900.0;
    let pad_x = if narrow { 20.0 } else { spacing::PAGE_MARGIN };
    let pad_y = if narrow { 20.0 } else { spacing::GUTTER_XL };
    let top_pad: f32 = if topbar_collapsed {
        if narrow { 18.0 } else { 22.0 }
    } else {
        62.0
    };
    let content_max_w = (avail_w - pad_x * 2.0).clamp(280.0, 896.0); // max-w-4xl = 896px

    ScrollArea::vertical()
        .id_salt(("settings_page_scroll", state.active_tab as u8))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let full_w = ui.available_width().max(content_max_w);
            let side_margin = ((full_w - content_max_w) * 0.5).max(pad_x);

            Frame::new()
                .inner_margin(Margin {
                    left: side_margin.round() as i8,
                    right: side_margin.round() as i8,
                    top: top_pad.round() as i8,
                    bottom: (pad_y + 16.0).round() as i8,
                })
                .show(ui, |ui| {
                    ui.set_width((full_w - side_margin * 2.0).max(260.0));
                    ui.spacing_mut().item_spacing.y = spacing::GUTTER_MD;

                    // Page Header (`21px` bold desktop heading + subtitle + saved status pill)
                    ui.horizontal_top(|ui| {
                        let header_w = (ui.available_width() - 160.0).max(220.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(header_w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            ui.label(typography::headline_lg(
                                tr(lang, "播放器设置", "Player Settings"),
                                tokens.text,
                            ));
                            ui.label(typography::body_md(
                                tr(
                                    lang,
                                    "配置硬件解码引擎、HDR 动态范围映射、默认字幕及本地缓存策略。",
                                    "Configure hardware decoding, HDR tone mapping, default subtitles & local cache.",
                                ),
                                tokens.muted,
                            ));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            saved_status_pill(ui, tokens, state, lang);
                        });
                    });

                    // Section Tab Pills
                    render_tab_bar(ui, tokens, state, lang);
                    hairline_separator(ui, tokens);

                    render_active_tab_content(
                        &ctx,
                        ui,
                        tokens,
                        lang,
                        state,
                        &mut draft,
                        &mut settings_dirty,
                        &mut action,
                    );
                });
        });

    if settings_dirty {
        draft.clamp_in_place();
        state.player_settings = draft.clone();
        state.mark_saved(tr(lang, "设置已保存", "Settings saved"));
        return SettingsSheetAction::PlayerSettingsChanged(draft);
    }

    if !matches!(action, SettingsSheetAction::None | SettingsSheetAction::Close) {
        state.mark_saved(tr(lang, "偏好已更新", "Preferences updated"));
    }

    action
}

/// Kawase frosted drawer/modal overlay when `settings_sheet.open == true` (e.g., Theater playback).
pub fn render_settings_sheet(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    _theme: ThemeMode,
    state: &mut SettingsSheetState,
    settings: &PlayerSettings,
    resolved_sub_font: &str,
) -> SettingsSheetAction {
    let fade_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("settings_sheet_backdrop_fade"),
        state.open,
        0.15,
    ));
    let drawer_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("settings_sheet_drawer_slide"),
        state.open,
        0.18,
    ));

    if !state.open {
        return SettingsSheetAction::None;
    }

    state.sync_player_settings(settings, resolved_sub_font);

    let mut action = SettingsSheetAction::None;

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.close();
        return SettingsSheetAction::Close;
    }

    poll_trakt_if_due(ctx, state, &mut action);

    let screen = ctx.content_rect();
    let backdrop_alpha = (148.0 * fade_t).round().clamp(0.0, 255.0) as u8;
    Area::new(Id::unique("settings_sheet_backdrop"))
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
                action = SettingsSheetAction::Close;
            }
        });

    let drawer_w = (screen.width() * 0.50).clamp(460.0, 620.0);
    let drawer_x = screen.max.x - drawer_w * drawer_t;
    let drawer_rect = egui::Rect::from_min_max(
        pos2(drawer_x, screen.min.y),
        pos2(drawer_x + drawer_w, screen.max.y),
    );

    let mut draft = settings.clone();
    let mut settings_dirty = false;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;

    Area::new(Id::unique("settings_sheet_drawer"))
        .order(Order::Foreground)
        .fixed_pos(drawer_rect.min)
        .show(ctx, |ui| {
            frosted_glass_frame(
                ui,
                tokens,
                0.0,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| {
                        ui.set_width(drawer_w - 40.0);
                        ui.set_height((drawer_rect.height() - 40.0).max(320.0));
                        ui.spacing_mut().item_spacing.y = 10.0;

                        // Header
                        ui.horizontal(|ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                ui.label(
                                    RichText::new(regular::GEAR_SIX)
                                        .size(20.0)
                                        .color(tokens.primary),
                                );
                                ui.label(typography::headline_lg(
                                    tr(lang, "播放器设置", "Player Settings"),
                                    tokens.text,
                                ));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                                    action = SettingsSheetAction::Close;
                                }
                                saved_status_pill(ui, tokens, state, lang);
                            });
                        });

                        ui.label(typography::body_sm(
                            tr(
                                lang,
                                "内置 MPV D3D11 渲染、双语次字幕、磁盘缓存、Trakt 同步与 WebDAV 跨端恢复。",
                                "Built-in MPV D3D11 rendering, dual subtitles, disk cache, Trakt scrobbling & WebDAV sync.",
                            ),
                            tokens.muted,
                        ));

                        render_tab_bar(ui, tokens, state, lang);
                        hairline_separator(ui, tokens);

                        let scroll_h = (ui.available_height() - 6.0).max(180.0);
                        ScrollArea::vertical()
                            .id_salt(("settings_tab_scroll", state.active_tab as u8))
                            .max_height(scroll_h)
                            .show(ui, |ui| {
                                ui.set_width((ui.available_width() - 8.0).max(240.0));
                                ui.spacing_mut().item_spacing.y = 10.0;

                                render_active_tab_content(
                                    ctx,
                                    ui,
                                    tokens,
                                    lang,
                                    state,
                                    &mut draft,
                                    &mut settings_dirty,
                                    &mut action,
                                );
                            });
                    });
                },
            );
        });

    if settings_dirty {
        draft.clamp_in_place();
        state.player_settings = draft.clone();
        state.mark_saved(tr(lang, "设置已保存", "Settings saved"));
        return SettingsSheetAction::PlayerSettingsChanged(draft);
    }

    if !matches!(action, SettingsSheetAction::None | SettingsSheetAction::Close) {
        state.mark_saved(tr(lang, "偏好已更新", "Preferences updated"));
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Shape};

    fn collect_texts(shape: &Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            Shape::Text(ts) => {
                out.push((
                    ts.galley.text().to_string(),
                    egui::Rect::from_min_size(ts.pos, ts.galley.size()),
                ));
            }
            Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn render_settings_page_all_tabs_dark_and_light_render_without_overlap() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let tokens = ThemeTokens::for_mode(mode);
            for tab in [
                SettingsTab::Playback,
                SettingsTab::SubtitlesVideo,
                SettingsTab::DiskCache,
                SettingsTab::TraktSync,
                SettingsTab::WebDavSync,
            ] {
                let ctx = Context::default();
                let mut state = SettingsSheetState::default();
                state.active_tab = tab;
                state.resolved_sub_font = "Noto Sans SC Medium".to_string();
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        pos2(0.0, 0.0),
                        vec2(1040.0, 2600.0),
                    )),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    let act = render_settings_page(ui, &mut state, &tokens, UiLang::Zh, false);
                    assert!(
                        matches!(act, SettingsSheetAction::None),
                        "unexpected action on {mode:?} {tab:?}: {act:?}"
                    );
                });
                out.textures_delta.clear();

                let mut texts = Vec::new();
                for cs in &out.shapes {
                    collect_texts(&cs.shape, &mut texts);
                }
                let heading_rect = texts
                    .iter()
                    .find(|(t, _)| t.contains("播放器设置"))
                    .map(|(_, r)| *r)
                    .unwrap_or_else(|| panic!("{mode:?} {tab:?} must display header"));
                assert!(
                    heading_rect.min.y >= 62.0,
                    "{mode:?} {tab:?} heading min.y must clear expanded 52px topbar (>= 62.0), got {:?}",
                    heading_rect
                );
                if tab == SettingsTab::Playback {
                    assert!(texts.iter().any(|(t, _)| t == "解码与画质"));
                    assert!(texts.iter().any(|(t, _)| t == "音频与字幕偏好"));
                    assert!(texts.iter().any(|(t, _)| t == "播放行为与缓存"));
                    assert!(texts.iter().any(|(t, _)| t.contains("清理缓存")));
                }
                for (txt, r) in &texts {
                    assert!(
                        r.min.x >= -1.0 && r.max.x <= 1041.0,
                        "text {txt:?} overflowed viewport horizontally: {r:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn render_settings_page_narrow_840px_stays_inside_viewport() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = SettingsSheetState::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(840.0, 620.0),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let _ = render_settings_page(ui, &mut state, &tokens, UiLang::En, false);
        });
        out.textures_delta.clear();
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(texts.iter().any(|(t, _)| t == "Player Settings"));
        for (txt, r) in &texts {
            assert!(
                r.min.x >= -1.0 && r.max.x <= 841.0,
                "narrow text {txt:?} overflowed 840px viewport: {r:?}"
            );
        }
    }

    #[test]
    fn render_settings_page_respects_topbar_collapsed_top_margin() {
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        for (width, collapsed, expected_expanded) in [
            (1280.0_f32, false, true),
            (1280.0_f32, true, false),
            (840.0_f32, false, true),
            (840.0_f32, true, false),
        ] {
            let ctx = Context::default();
            let mut state = SettingsSheetState::default();
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    pos2(0.0, 0.0),
                    vec2(width, 900.0),
                )),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let _ = render_settings_page(ui, &mut state, &tokens, UiLang::Zh, collapsed);
            });
            out.textures_delta.clear();

            let mut texts = Vec::new();
            for cs in &out.shapes {
                collect_texts(&cs.shape, &mut texts);
            }
            let (_, heading_rect) = texts
                .iter()
                .find(|(t, _)| t == "播放器设置")
                .expect("settings heading must be rendered");
            if expected_expanded {
                assert!(
                    heading_rect.min.y >= 62.0,
                    "width={width} collapsed={collapsed}: expected min.y >= 62.0, got {heading_rect:?}"
                );
            } else {
                assert!(
                    heading_rect.min.y <= 32.0,
                    "width={width} collapsed={collapsed}: expected min.y <= 32.0, got {heading_rect:?}"
                );
            }
        }
    }

    #[test]
    fn render_settings_sheet_drawer_renders_and_closes_on_escape() {
        let ctx = Context::default();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut state = SettingsSheetState::default();
        state.open_drawer();
        let settings = PlayerSettings::default();

        let raw1 = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut out1 = ctx.run_ui(raw1, |ui| {
            let act = render_settings_sheet(
                ui.ctx(),
                &tokens,
                UiLang::Zh,
                ThemeMode::Dark,
                &mut state,
                &settings,
                "",
            );
            assert!(matches!(act, SettingsSheetAction::None));
        });
        out1.textures_delta.clear();
        assert!(state.open);

        let raw2 = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                pos2(0.0, 0.0),
                vec2(1280.0, 800.0),
            )),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let mut out2 = ctx.run_ui(raw2, |ui| {
            let act = render_settings_sheet(
                ui.ctx(),
                &tokens,
                UiLang::Zh,
                ThemeMode::Dark,
                &mut state,
                &settings,
                "",
            );
            assert!(matches!(act, SettingsSheetAction::Close));
        });
        out2.textures_delta.clear();
        assert!(!state.open);
    }

    #[test]
    fn anime4k_options_include_all_10_presets() {
        let expected = [
            "off",
            "mode_a",
            "mode_b",
            "mode_c",
            "mode_aa",
            "mode_bb",
            "mode_ca",
            "mode_a_hq",
            "mode_b_hq",
            "mode_c_hq",
        ];
        for lang in [UiLang::Zh, UiLang::En] {
            let opts = anime4k_options(lang);
            assert_eq!(opts.len(), 10);
            for key in expected {
                assert!(
                    opts.iter().any(|(k, v)| *k == key && !v.trim().is_empty()),
                    "missing or empty Anime4K preset {key:?} for {lang:?}"
                );
            }
        }
    }

    #[test]
    fn settings_sheet_state_close_clears_sensitive_drafts() {
        let mut state = SettingsSheetState::default();
        state.open_drawer();
        state.os_api_key_draft = "dummy-key".to_string();
        state.trakt_secret_draft = "dummy-secret".to_string();
        state.wd_password_draft = "dummy-pw".to_string();
        state.backup_passphrase = "dummy-pass".to_string();
        state.close();
        assert!(!state.open);
        assert!(state.os_api_key_draft.is_empty());
        assert!(state.trakt_secret_draft.is_empty());
        assert!(state.wd_password_draft.is_empty());
        assert!(state.backup_passphrase.is_empty());
    }
}
