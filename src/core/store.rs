use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub backup_urls: Vec<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub access_token: String,
    pub device_id: String,
    #[serde(default = "default_preset")]
    pub client_preset: String,
    #[serde(default = "default_client_name")]
    pub client_name: String,
    #[serde(default = "default_device_name")]
    pub device_name: String,
    #[serde(default = "default_client_version")]
    pub client_version: String,
    #[serde(default = "default_user_agent")]
    pub user_agent: String,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub allow_invalid_certs: bool,
    #[serde(default = "default_true")]
    pub disable_transcoding: bool,
    #[serde(default)]
    pub server_version: String,
    #[serde(default)]
    pub last_connected_at: i64,
    #[serde(default)]
    pub last_watched_at: u64,
}

fn default_preset() -> String {
    "senplayer".to_string()
}
fn default_client_name() -> String {
    "SenPlayer".to_string()
}
fn default_device_name() -> String {
    "Windows Desktop".to_string()
}
fn default_client_version() -> String {
    "5.5.0".to_string()
}
fn default_user_agent() -> String {
    "SenPlayer/5.5.0".to_string()
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSettings {
    #[serde(default)]
    pub hdr_passthrough: bool,
    #[serde(default = "default_true")]
    pub deband: bool,
    #[serde(default = "default_hwdec")]
    pub hwdec: String,
    #[serde(default = "default_cache_mb")]
    pub cache_mb: u32,
    #[serde(default = "default_skip_intro")]
    pub skip_intro_sec: u32,
    #[serde(default = "default_volume")]
    pub default_volume: f64,
    #[serde(default = "default_speed")]
    pub default_speed: f64,
    #[serde(default = "default_true")]
    pub danmaku_enabled: bool,
    #[serde(default = "default_dm_opacity")]
    pub danmaku_opacity: f64,
    #[serde(default = "default_dm_font")]
    pub danmaku_font_size: u32,
    #[serde(default = "default_dm_area")]
    pub danmaku_area: f64,
    #[serde(default = "default_dm_speed")]
    pub danmaku_speed: f64,
    #[serde(default)]
    pub popout_mpv: bool,
    #[serde(default = "default_true")]
    pub auto_play_next: bool,
    #[serde(default = "default_anime4k")]
    pub anime4k_preset: String,
    #[serde(default = "default_tone_mapping")]
    pub tone_mapping: String,
    #[serde(default)]
    pub brightness: i32,
    #[serde(default)]
    pub contrast: i32,
    #[serde(default)]
    pub saturation: i32,
    #[serde(default)]
    pub gamma: i32,
    #[serde(default = "default_aspect_mode")]
    pub aspect_mode: String,
    #[serde(default)]
    pub video_zoom: f64,
    #[serde(default)]
    pub video_rotate: i32,
    #[serde(default = "default_sub_font_size")]
    pub sub_font_size: u32,
    #[serde(default = "default_sub_pos")]
    pub sub_pos: u32,
    #[serde(default = "default_sub_font")]
    pub sub_font: String,
    #[serde(default)]
    pub sub_bold: bool,
    #[serde(default = "default_sub_border_size")]
    pub sub_border_size: f64,
    #[serde(default = "default_sub_shadow_offset")]
    pub sub_shadow_offset: f64,
    #[serde(default = "default_sub_ass_override")]
    pub sub_ass_override: String,
    #[serde(default = "default_true")]
    pub danmaku_show_scroll: bool,
    #[serde(default = "default_true")]
    pub danmaku_show_top: bool,
    #[serde(default = "default_true")]
    pub danmaku_show_bottom: bool,
    #[serde(default)]
    pub danmaku_offset_sec: f64,
    #[serde(default)]
    pub potplayer_path: String,
    #[serde(default)]
    pub mpv_external_path: String,
    #[serde(default)]
    pub vlc_path: String,
    #[serde(default)]
    pub auto_skip_intro: bool,
    #[serde(default)]
    pub auto_skip_outro: bool,
    #[serde(default = "default_skip_outro")]
    pub skip_outro_sec: u32,
    #[serde(default = "default_true")]
    pub next_episode_preload: bool,
    #[serde(default)]
    pub disk_cache_enabled: bool,
    #[serde(default)]
    pub disk_cache_dir: String,
    #[serde(default = "default_disk_cache_max_mb")]
    pub disk_cache_max_mb: u32,
    #[serde(default)]
    pub secondary_sub_enabled: bool,
    #[serde(default = "default_secondary_sub_pos")]
    pub secondary_sub_pos: u32,
    #[serde(default = "default_secondary_sub_font_size")]
    pub secondary_sub_font_size: u32,
    #[serde(default = "default_secondary_sub_ass_override")]
    pub secondary_sub_ass_override: String,
    #[serde(default = "default_external_player")]
    pub default_external_player: String,
    #[serde(default = "default_poster_cache_max_mb")]
    pub poster_cache_max_mb: u32,
    #[serde(default = "default_sync_throttle_ms")]
    pub sync_throttle_ms: u64,
    #[serde(default = "default_true")]
    pub multi_range_proxy_enabled: bool,
    #[serde(default = "default_multi_range_concurrency")]
    pub multi_range_concurrency: u8,
    #[serde(default = "default_seek_preview_debounce_ms")]
    pub seek_preview_debounce_ms: u32,
}

fn default_hwdec() -> String {
    "auto-safe".to_string()
}
fn default_cache_mb() -> u32 {
    256
}
fn default_skip_intro() -> u32 {
    85
}
fn default_volume() -> f64 {
    100.0
}
fn default_speed() -> f64 {
    1.0
}
fn default_dm_opacity() -> f64 {
    0.85
}
fn default_dm_font() -> u32 {
    24
}
fn default_dm_area() -> f64 {
    0.55
}
fn default_dm_speed() -> f64 {
    1.0
}
fn default_anime4k() -> String {
    "off".to_string()
}
fn default_tone_mapping() -> String {
    "bt.2446a".to_string()
}
fn default_aspect_mode() -> String {
    "auto".to_string()
}
fn default_sub_font_size() -> u32 {
    55
}
fn default_sub_pos() -> u32 {
    96
}
fn default_sub_font() -> String {
    "auto".to_string()
}
fn default_sub_border_size() -> f64 {
    2.4
}
fn default_sub_shadow_offset() -> f64 {
    1.0
}
fn default_sub_ass_override() -> String {
    "no".to_string()
}
fn default_skip_outro() -> u32 {
    85
}
fn default_disk_cache_max_mb() -> u32 {
    2048
}
fn default_secondary_sub_pos() -> u32 {
    12
}
fn default_secondary_sub_font_size() -> u32 {
    46
}
fn default_secondary_sub_ass_override() -> String {
    "strip".to_string()
}
fn default_external_player() -> String {
    "potplayer".to_string()
}
fn default_poster_cache_max_mb() -> u32 {
    512
}
fn default_sync_throttle_ms() -> u64 {
    650
}
fn default_multi_range_concurrency() -> u8 {
    3
}
fn default_seek_preview_debounce_ms() -> u32 {
    300
}

impl PlayerSettings {
    pub fn clamp_in_place(&mut self) {
        self.poster_cache_max_mb = self.poster_cache_max_mb.clamp(64, 8192);
        self.sync_throttle_ms = self.sync_throttle_ms.clamp(400, 5000);
        self.multi_range_concurrency = self.multi_range_concurrency.clamp(2, 4);
        self.seek_preview_debounce_ms = self.seek_preview_debounce_ms.clamp(150, 1000);
    }

    pub fn clamped(mut self) -> Self {
        self.clamp_in_place();
        self
    }
}

impl Default for PlayerSettings {
    fn default() -> Self {
        Self {
            hdr_passthrough: false,
            deband: true,
            hwdec: default_hwdec(),
            cache_mb: default_cache_mb(),
            skip_intro_sec: default_skip_intro(),
            default_volume: default_volume(),
            default_speed: default_speed(),
            danmaku_enabled: true,
            danmaku_opacity: default_dm_opacity(),
            danmaku_font_size: default_dm_font(),
            danmaku_area: default_dm_area(),
            danmaku_speed: default_dm_speed(),
            popout_mpv: false,
            auto_play_next: true,
            anime4k_preset: default_anime4k(),
            tone_mapping: default_tone_mapping(),
            brightness: 0,
            contrast: 0,
            saturation: 0,
            gamma: 0,
            aspect_mode: default_aspect_mode(),
            video_zoom: 0.0,
            video_rotate: 0,
            sub_font_size: default_sub_font_size(),
            sub_pos: default_sub_pos(),
            sub_font: default_sub_font(),
            sub_bold: false,
            sub_border_size: default_sub_border_size(),
            sub_shadow_offset: default_sub_shadow_offset(),
            sub_ass_override: default_sub_ass_override(),
            danmaku_show_scroll: true,
            danmaku_show_top: true,
            danmaku_show_bottom: true,
            danmaku_offset_sec: 0.0,
            potplayer_path: String::new(),
            mpv_external_path: String::new(),
            vlc_path: String::new(),
            auto_skip_intro: false,
            auto_skip_outro: false,
            skip_outro_sec: default_skip_outro(),
            next_episode_preload: true,
            disk_cache_enabled: false,
            disk_cache_dir: String::new(),
            disk_cache_max_mb: default_disk_cache_max_mb(),
            secondary_sub_enabled: false,
            secondary_sub_pos: default_secondary_sub_pos(),
            secondary_sub_font_size: default_secondary_sub_font_size(),
            secondary_sub_ass_override: default_secondary_sub_ass_override(),
            default_external_player: default_external_player(),
            poster_cache_max_mb: default_poster_cache_max_mb(),
            sync_throttle_ms: default_sync_throttle_ms(),
            multi_range_proxy_enabled: true,
            multi_range_concurrency: default_multi_range_concurrency(),
            seek_preview_debounce_ms: default_seek_preview_debounce_ms(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SeriesPlaybackPrefs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intro_skip_sec: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outro_skip_sec: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_audio_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_audio_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_sub_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_sub_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_disabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchConfig {
    #[serde(default)]
    pub open_subtitles_api_key: String,
    #[serde(default = "default_opensubtitles_base_url")]
    pub open_subtitles_base_url: String,
    #[serde(default = "default_preferred_sub_lang")]
    pub preferred_language: String,
}

fn default_opensubtitles_base_url() -> String {
    "https://api.opensubtitles.com/api/v1".to_string()
}
fn default_preferred_sub_lang() -> String {
    "zh,zho,chi,en".to_string()
}

impl Default for SubtitleSearchConfig {
    fn default() -> Self {
        Self {
            open_subtitles_api_key: String::new(),
            open_subtitles_base_url: default_opensubtitles_base_url(),
            preferred_language: default_preferred_sub_lang(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicSubtitleSearchConfig {
    pub has_open_subtitles_api_key: bool,
    pub open_subtitles_base_url: String,
    pub preferred_language: String,
}

impl From<&SubtitleSearchConfig> for PublicSubtitleSearchConfig {
    fn from(c: &SubtitleSearchConfig) -> Self {
        Self {
            has_open_subtitles_api_key: !c.open_subtitles_api_key.trim().is_empty(),
            open_subtitles_base_url: if c.open_subtitles_base_url.trim().is_empty() {
                default_opensubtitles_base_url()
            } else {
                c.open_subtitles_base_url.clone()
            },
            preferred_language: if c.preferred_language.trim().is_empty() {
                default_preferred_sub_lang()
            } else {
                c.preferred_language.clone()
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraktConfig {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub client_secret: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_trakt_api_base_url")]
    pub api_base_url: String,
    #[serde(default = "default_true")]
    pub auto_scrobble: bool,
    #[serde(default)]
    pub last_synced_at: i64,
}

fn default_trakt_api_base_url() -> String {
    "https://api.trakt.tv".to_string()
}

impl Default for TraktConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            client_secret: String::new(),
            access_token: String::new(),
            refresh_token: String::new(),
            expires_at: 0,
            username: String::new(),
            api_base_url: default_trakt_api_base_url(),
            auto_scrobble: true,
            last_synced_at: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicTraktStatus {
    pub connected: bool,
    pub username: String,
    pub client_id: String,
    pub has_client_secret: bool,
    pub api_base_url: String,
    pub auto_scrobble: bool,
    pub expires_at: i64,
    pub last_synced_at: i64,
}

impl From<&TraktConfig> for PublicTraktStatus {
    fn from(c: &TraktConfig) -> Self {
        Self {
            connected: !c.access_token.trim().is_empty(),
            username: c.username.clone(),
            client_id: c.client_id.clone(),
            has_client_secret: !c.client_secret.trim().is_empty(),
            api_base_url: if c.api_base_url.trim().is_empty() {
                default_trakt_api_base_url()
            } else {
                c.api_base_url.clone()
            },
            auto_scrobble: c.auto_scrobble,
            expires_at: c.expires_at,
            last_synced_at: c.last_synced_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavConfig {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_webdav_backup_path")]
    pub backup_path: String,
    #[serde(default)]
    pub auto_sync_watch: bool,
    #[serde(default)]
    pub last_backup_at: i64,
    #[serde(default)]
    pub last_sync_at: i64,
}

fn default_webdav_backup_path() -> String {
    "/nerv-cinema".to_string()
}

impl Default for WebDavConfig {
    fn default() -> Self {
        Self {
            url: String::new(),
            username: String::new(),
            password: String::new(),
            backup_path: default_webdav_backup_path(),
            auto_sync_watch: false,
            last_backup_at: 0,
            last_sync_at: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicWebDavConfig {
    pub url: String,
    pub username: String,
    pub has_password: bool,
    pub backup_path: String,
    pub auto_sync_watch: bool,
    pub last_backup_at: i64,
    pub last_sync_at: i64,
}

impl From<&WebDavConfig> for PublicWebDavConfig {
    fn from(c: &WebDavConfig) -> Self {
        Self {
            url: c.url.clone(),
            username: c.username.clone(),
            has_password: !c.password.trim().is_empty(),
            backup_path: if c.backup_path.trim().is_empty() {
                default_webdav_backup_path()
            } else {
                c.backup_path.clone()
            },
            auto_sync_watch: c.auto_sync_watch,
            last_backup_at: c.last_backup_at,
            last_sync_at: c.last_sync_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    #[serde(default)]
    pub servers: Vec<ServerProfile>,
    #[serde(default)]
    pub active_server_id: Option<String>,
    #[serde(default)]
    pub player_settings: PlayerSettings,
    #[serde(default)]
    pub series_intro_skip: HashMap<String, u32>,
    #[serde(default)]
    pub series_prefs: HashMap<String, SeriesPlaybackPrefs>,
    #[serde(default)]
    pub subtitle_search_config: SubtitleSearchConfig,
    #[serde(default)]
    pub trakt_config: TraktConfig,
    #[serde(default)]
    pub webdav_config: WebDavConfig,
}

/// Safe public view of a ServerProfile that never leaks raw accessToken to logs
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicServerProfile {
    pub id: String,
    pub name: String,
    pub url: String,
    pub backup_urls: Vec<String>,
    pub username: String,
    pub user_id: String,
    pub authenticated: bool,
    pub device_id: String,
    pub client_preset: String,
    pub client_name: String,
    pub device_name: String,
    pub client_version: String,
    pub user_agent: String,
    pub proxy_url: String,
    pub allow_invalid_certs: bool,
    pub disable_transcoding: bool,
    pub server_version: String,
    pub last_connected_at: i64,
    pub last_watched_at: u64,
}

impl From<&ServerProfile> for PublicServerProfile {
    fn from(s: &ServerProfile) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            url: s.url.clone(),
            backup_urls: s.backup_urls.clone(),
            username: s.username.clone(),
            user_id: s.user_id.clone(),
            authenticated: !s.access_token.is_empty() && !s.user_id.is_empty(),
            device_id: s.device_id.clone(),
            client_preset: s.client_preset.clone(),
            client_name: s.client_name.clone(),
            device_name: s.device_name.clone(),
            client_version: s.client_version.clone(),
            user_agent: s.user_agent.clone(),
            proxy_url: s.proxy_url.clone(),
            allow_invalid_certs: s.allow_invalid_certs,
            disable_transcoding: s.disable_transcoding,
            server_version: s.server_version.clone(),
            last_connected_at: s.last_connected_at,
            last_watched_at: s.last_watched_at,
        }
    }
}

/// Native-only UI preferences persisted separately in `native_ui_prefs.json`
/// so `config.json` remains 100% compatible with Tauri NERV-Cinema.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NativeUiPrefs {
    #[serde(default = "default_ui_lang")]
    pub ui_lang: String, // "zh" | "en"
    #[serde(default = "default_theme")]
    pub theme: String, // "dark" | "light"
    #[serde(default = "default_sidebar_mode")]
    pub sidebar_mode: String, // "hover" | "pinned" | "collapsed"
    #[serde(default)]
    pub topbar_collapsed: bool,
}

fn default_ui_lang() -> String {
    "zh".to_string()
}
fn default_theme() -> String {
    "dark".to_string()
}
fn default_sidebar_mode() -> String {
    "hover".to_string()
}

impl Default for NativeUiPrefs {
    fn default() -> Self {
        Self {
            ui_lang: default_ui_lang(),
            theme: default_theme(),
            sidebar_mode: default_sidebar_mode(),
            topbar_collapsed: false,
        }
    }
}

impl NativeUiPrefs {
    pub fn normalized(mut self) -> Self {
        self.ui_lang = if self.ui_lang.eq_ignore_ascii_case("en") {
            "en".to_string()
        } else {
            "zh".to_string()
        };
        self.theme = if self.theme.eq_ignore_ascii_case("light") {
            "light".to_string()
        } else {
            "dark".to_string()
        };
        self.sidebar_mode = match self.sidebar_mode.to_ascii_lowercase().as_str() {
            "pinned" => "pinned".to_string(),
            "collapsed" => "collapsed".to_string(),
            _ => "hover".to_string(),
        };
        self
    }
}

pub struct ConfigStore {
    path: PathBuf,
    pub inner: Mutex<AppConfig>,
}

impl ConfigStore {
    pub(crate) fn resolve_config_dir_with(
        env_dir: Option<&OsStr>,
        local_data_dir: Option<&Path>,
        roaming_config_dir: Option<&Path>,
    ) -> PathBuf {
        if let Some(dir) = env_dir {
            let p = PathBuf::from(dir);
            if !p.as_os_str().is_empty() {
                return p;
            }
        }

        if let Some(local_base) = local_data_dir {
            let kino_dir = local_base.join("kino");
            if kino_dir.join("config.json").is_file() {
                return kino_dir;
            }
            let legacy_cinema_dir = local_base.join("nerv-cinema");
            if legacy_cinema_dir.join("config.json").is_file() {
                return legacy_cinema_dir;
            }
        }

        if let Some(roaming_base) = roaming_config_dir {
            let legacy_tauri_dir = roaming_base.join("nerv-emby-player");
            if legacy_tauri_dir.join("config.json").is_file() {
                return legacy_tauri_dir;
            }
        }

        local_data_dir
            .map(|b| b.join("kino"))
            .or_else(|| roaming_config_dir.map(|b| b.join("kino")))
            .unwrap_or_else(|| PathBuf::from(".").join("kino"))
    }

    pub fn resolve_config_dir() -> PathBuf {
        let env_dir = std::env::var_os("KINO_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .or_else(|| std::env::var_os("NERV_CINEMA_CONFIG_DIR"));
        let local_dir = dirs::data_local_dir();
        let roaming_dir = dirs::config_dir();
        Self::resolve_config_dir_with(
            env_dir.as_deref(),
            local_dir.as_deref(),
            roaming_dir.as_deref(),
        )
    }

    pub fn load() -> Self {
        Self::load_from_dir(Self::resolve_config_dir())
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(Self::resolve_config_dir)
    }

    pub fn load_from_dir(base: PathBuf) -> Self {
        let _ = fs::create_dir_all(&base);
        let path = base.join("config.json");
        let mut cfg = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<AppConfig>(&s).ok())
            .unwrap_or_default();
        cfg.player_settings.clamp_in_place();
        Self {
            path,
            inner: Mutex::new(cfg),
        }
    }

    pub fn save_locked(&self, cfg: &AppConfig) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
        fs::write(&tmp, json).map_err(|e| format!("写入配置失败: {e}"))?;
        fs::rename(&tmp, &self.path).map_err(|e| format!("保存配置失败: {e}"))?;
        Ok(())
    }

    pub fn load_native_ui_prefs_from_dir(dir: &Path) -> NativeUiPrefs {
        let path = dir.join("native_ui_prefs.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<NativeUiPrefs>(&s).ok())
            .map(NativeUiPrefs::normalized)
            .unwrap_or_default()
    }

    pub fn save_native_ui_prefs_to_dir(dir: &Path, prefs: &NativeUiPrefs) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|e| format!("创建 UI 配置目录失败: {e}"))?;
        let path = dir.join("native_ui_prefs.json");
        let tmp = path.with_extension("json.tmp");
        let norm = prefs.clone().normalized();
        let json =
            serde_json::to_string_pretty(&norm).map_err(|e| format!("序列化 UI 配置失败: {e}"))?;
        fs::write(&tmp, json).map_err(|e| format!("写入 UI 配置失败: {e}"))?;
        fs::rename(&tmp, &path).map_err(|e| format!("保存 UI 配置失败: {e}"))?;
        Ok(())
    }

    pub fn load_native_ui_prefs(&self) -> NativeUiPrefs {
        Self::load_native_ui_prefs_from_dir(&self.config_dir())
    }

    pub fn save_native_ui_prefs(&self, prefs: &NativeUiPrefs) -> Result<(), String> {
        Self::save_native_ui_prefs_to_dir(&self.config_dir(), prefs)
    }

    pub fn get_server(&self, server_id: &str) -> Result<ServerProfile, String> {
        let cfg = self.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.servers
            .iter()
            .find(|s| s.id == server_id)
            .cloned()
            .ok_or_else(|| "未找到对应的 Emby 服务器配置".to_string())
    }

    pub fn new_device_id() -> String {
        format!("kino-{}", Uuid::new_v4().simple())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_config_dir_follows_four_tier_priority() {
        let root = std::env::temp_dir().join(format!("nerv_dir_prio_{}", Uuid::new_v4().simple()));
        let local_base = root.join("local");
        let roaming_base = root.join("roaming");
        let env_custom = root.join("env_override");
        fs::create_dir_all(&local_base).unwrap();
        fs::create_dir_all(&roaming_base).unwrap();

        // 5. Fresh install fallback -> local/kino
        let p_fresh = ConfigStore::resolve_config_dir_with(None, Some(&local_base), Some(&roaming_base));
        assert_eq!(p_fresh, local_base.join("kino"));

        // 4. Roaming nerv-emby-player exists -> picks roaming/nerv-emby-player
        fs::create_dir_all(roaming_base.join("nerv-emby-player")).unwrap();
        fs::write(roaming_base.join("nerv-emby-player").join("config.json"), "{}").unwrap();
        let p_roaming = ConfigStore::resolve_config_dir_with(None, Some(&local_base), Some(&roaming_base));
        assert_eq!(p_roaming, roaming_base.join("nerv-emby-player"));

        // 3. Local legacy nerv-cinema exists -> beats roaming/nerv-emby-player (seamless migration)
        fs::create_dir_all(local_base.join("nerv-cinema")).unwrap();
        fs::write(local_base.join("nerv-cinema").join("config.json"), "{}").unwrap();
        let p_legacy = ConfigStore::resolve_config_dir_with(None, Some(&local_base), Some(&roaming_base));
        assert_eq!(p_legacy, local_base.join("nerv-cinema"));

        // 2. Local kino exists -> beats legacy local/nerv-cinema
        fs::create_dir_all(local_base.join("kino")).unwrap();
        fs::write(local_base.join("kino").join("config.json"), "{}").unwrap();
        let p_local = ConfigStore::resolve_config_dir_with(None, Some(&local_base), Some(&roaming_base));
        assert_eq!(p_local, local_base.join("kino"));

        // 1. KINO_CONFIG_DIR / NERV_CINEMA_CONFIG_DIR -> beats everything
        let p_env = ConfigStore::resolve_config_dir_with(
            Some(env_custom.as_os_str()),
            Some(&local_base),
            Some(&roaming_base),
        );
        assert_eq!(p_env, env_custom);

        // Empty env var falls through to local/kino
        let p_empty_env = ConfigStore::resolve_config_dir_with(
            Some(OsStr::new("")),
            Some(&local_base),
            Some(&roaming_base),
        );
        assert_eq!(p_empty_env, local_base.join("kino"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn native_ui_prefs_saved_separately_without_touching_config_json() {
        let tmp = std::env::temp_dir().join(format!("nerv_uiprefs_{}", Uuid::new_v4().simple()));
        let store = ConfigStore::load_from_dir(tmp.clone());
        {
            let cfg = store.inner.lock().unwrap();
            store.save_locked(&cfg).unwrap();
        }
        let prefs = NativeUiPrefs {
            ui_lang: "en".into(),
            theme: "light".into(),
            sidebar_mode: "pinned".into(),
            topbar_collapsed: true,
        };
        store.save_native_ui_prefs(&prefs).unwrap();

        let cfg_raw = fs::read_to_string(tmp.join("config.json")).unwrap();
        assert!(!cfg_raw.contains("uiLang"));
        assert!(!cfg_raw.contains("sidebarMode"));
        assert!(!cfg_raw.contains("topbarCollapsed"));

        let loaded = store.load_native_ui_prefs();
        assert_eq!(loaded, prefs);

        // Fresh/omitted sidebarMode defaults to "hover" for unobstructed hero/topbar launch
        let default_prefs = NativeUiPrefs::default();
        assert_eq!(default_prefs.sidebar_mode, "hover");
        let omitted_json = r#"{"uiLang":"en","theme":"light"}"#;
        let parsed_omitted: NativeUiPrefs = serde_json::from_str(omitted_json).unwrap();
        assert_eq!(parsed_omitted.normalized().sidebar_mode, "hover");
        for valid in ["hover", "pinned", "collapsed"] {
            let p = NativeUiPrefs {
                sidebar_mode: valid.into(),
                ..Default::default()
            }
            .normalized();
            assert_eq!(p.sidebar_mode, valid);
        }
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn legacy_config_deserializes_with_new_defaults() {
        let legacy = r#"{
          "servers": [{
            "id": "s1",
            "name": "Legacy",
            "url": "http://127.0.0.1:8096",
            "accessToken": "secret_tok",
            "userId": "u1",
            "deviceId": "dev1"
          }],
          "activeServerId": "s1",
          "playerSettings": {
            "hdrPassthrough": true,
            "deband": false
          }
        }"#;
        let cfg: AppConfig = serde_json::from_str(legacy).expect("deserialize legacy config");
        assert_eq!(cfg.servers.len(), 1);
        assert_eq!(cfg.servers[0].last_watched_at, 0);
        assert!(cfg.player_settings.hdr_passthrough);
        assert!(!cfg.player_settings.deband);
        assert_eq!(cfg.player_settings.anime4k_preset, "off");
        assert_eq!(cfg.player_settings.tone_mapping, "bt.2446a");
        assert_eq!(cfg.player_settings.aspect_mode, "auto");
        assert_eq!(cfg.player_settings.sub_font_size, 55);
        assert_eq!(cfg.player_settings.sub_pos, 96);
        assert_eq!(cfg.player_settings.sub_font, "auto");
        assert!(!cfg.player_settings.sub_bold);
        assert!((cfg.player_settings.sub_border_size - 2.4).abs() < 1e-6);
        assert!((cfg.player_settings.sub_shadow_offset - 1.0).abs() < 1e-6);
        assert_eq!(cfg.player_settings.sub_ass_override, "no");
        assert!(cfg.player_settings.danmaku_show_scroll);
        assert!(cfg.player_settings.danmaku_show_top);
        assert!(cfg.player_settings.danmaku_show_bottom);
        assert_eq!(cfg.player_settings.danmaku_offset_sec, 0.0);
        assert!(!cfg.player_settings.auto_skip_intro);
        assert!(!cfg.player_settings.auto_skip_outro);
        assert_eq!(cfg.player_settings.skip_outro_sec, 85);
        assert!(cfg.player_settings.next_episode_preload);
        assert!(!cfg.player_settings.disk_cache_enabled);
        assert_eq!(cfg.player_settings.disk_cache_max_mb, 2048);
        assert!(!cfg.player_settings.secondary_sub_enabled);
        assert_eq!(cfg.player_settings.secondary_sub_pos, 12);
        assert_eq!(cfg.player_settings.secondary_sub_font_size, 46);
        assert_eq!(cfg.player_settings.secondary_sub_ass_override, "strip");
        assert_eq!(cfg.player_settings.default_external_player, "potplayer");
        assert_eq!(cfg.player_settings.poster_cache_max_mb, 512);
        assert_eq!(cfg.player_settings.sync_throttle_ms, 650);
        assert!(cfg.player_settings.multi_range_proxy_enabled);
        assert_eq!(cfg.player_settings.multi_range_concurrency, 3);
        assert_eq!(cfg.player_settings.seek_preview_debounce_ms, 300);

        let mut extreme = cfg.player_settings.clone();
        extreme.poster_cache_max_mb = 1;
        extreme.sync_throttle_ms = 50;
        extreme.multi_range_concurrency = 99;
        extreme.seek_preview_debounce_ms = 10;
        let clamped = extreme.clamped();
        assert_eq!(clamped.poster_cache_max_mb, 64);
        assert_eq!(clamped.sync_throttle_ms, 400);
        assert_eq!(clamped.multi_range_concurrency, 4);
        assert_eq!(clamped.seek_preview_debounce_ms, 150);

        let mut high = PlayerSettings::default();
        high.poster_cache_max_mb = 99999;
        high.sync_throttle_ms = 99999;
        high.multi_range_concurrency = 0;
        high.seek_preview_debounce_ms = 99999;
        high.clamp_in_place();
        assert_eq!(high.poster_cache_max_mb, 8192);
        assert_eq!(high.sync_throttle_ms, 5000);
        assert_eq!(high.multi_range_concurrency, 2);
        assert_eq!(high.seek_preview_debounce_ms, 1000);

        let pub_srv = PublicServerProfile::from(&cfg.servers[0]);
        let pub_json = serde_json::to_string(&pub_srv).unwrap();
        assert!(!pub_json.contains("secret_tok"));
        assert!(!pub_json.contains("accessToken"));
    }

    #[test]
    fn public_secret_projections_never_leak_plaintext_secrets() {
        let sub_cfg = SubtitleSearchConfig {
            open_subtitles_api_key: "os_key_super_secret".into(),
            ..Default::default()
        };
        let pub_sub = PublicSubtitleSearchConfig::from(&sub_cfg);
        let pub_sub_json = serde_json::to_string(&pub_sub).unwrap();
        assert!(pub_sub.has_open_subtitles_api_key);
        assert!(!pub_sub_json.contains("os_key_super_secret"));
        assert!(!pub_sub_json.contains("openSubtitlesApiKey"));

        let trakt_cfg = TraktConfig {
            client_id: "trakt_cid".into(),
            client_secret: "trakt_csec_secret".into(),
            access_token: "trakt_atk_secret".into(),
            refresh_token: "trakt_rtk_secret".into(),
            username: "shinji".into(),
            ..Default::default()
        };
        let pub_trakt = PublicTraktStatus::from(&trakt_cfg);
        let pub_trakt_json = serde_json::to_string(&pub_trakt).unwrap();
        assert!(pub_trakt.connected);
        assert!(pub_trakt.has_client_secret);
        for s in ["trakt_csec_secret", "trakt_atk_secret", "trakt_rtk_secret", "clientSecret", "accessToken", "refreshToken"] {
            assert!(!pub_trakt_json.contains(s), "leaked {s} in {pub_trakt_json}");
        }

        let wd_cfg = WebDavConfig {
            url: "https://dav.example.com".into(),
            username: "user".into(),
            password: "wd_pass_secret".into(),
            ..Default::default()
        };
        let pub_wd = PublicWebDavConfig::from(&wd_cfg);
        let pub_wd_json = serde_json::to_string(&pub_wd).unwrap();
        assert!(pub_wd.has_password);
        assert!(!pub_wd_json.contains("wd_pass_secret"));
        assert!(!pub_wd_json.contains("password\""));
    }

    #[test]
    fn config_store_roundtrip_in_custom_dir() {
        let tmp = std::env::temp_dir().join(format!("nerv_store_test_{}", Uuid::new_v4().simple()));
        let store = ConfigStore::load_from_dir(tmp.clone());
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.series_prefs.insert(
                "series_42".into(),
                SeriesPlaybackPrefs {
                    intro_skip_sec: Some(90),
                    preferred_audio_lang: Some("jpn".into()),
                    sub_disabled: Some(false),
                    ..Default::default()
                },
            );
            store.save_locked(&cfg).unwrap();
        }
        let reloaded = ConfigStore::load_from_dir(tmp.clone());
        let cfg = reloaded.inner.lock().unwrap();
        let pref = cfg.series_prefs.get("series_42").unwrap();
        assert_eq!(pref.intro_skip_sec, Some(90));
        assert_eq!(pref.preferred_audio_lang.as_deref(), Some("jpn"));
        let _ = fs::remove_dir_all(tmp);
    }
}
