use crate::core::emby::{
    emby_request_json, normalize_base_url, redact_urls_and_sensitive,
};
use crate::core::http_pool::{HttpPool, RedirectMode};
use crate::core::store::{
    ConfigStore, PlayerSettings, PublicServerProfile, PublicSubtitleSearchConfig,
    PublicTraktStatus, PublicWebDavConfig, SeriesPlaybackPrefs, ServerProfile,
    SubtitleSearchConfig, TraktConfig, WebDavConfig,
};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use quick_xml::events::Event;
use quick_xml::Reader;
use rand::rngs::OsRng;
use rand::RngCore;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use url::Url;

const PBKDF2_ITERATIONS: u32 = 210_000;
const BACKUP_FORMAT_REDACTED: &str = "nerv-cinema-backup-v1";
const BACKUP_FORMAT_ENCRYPTED: &str = "nerv-cinema-backup-enc-v1";

static SYNC_STATE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn sync_state_lock() -> &'static Mutex<()> {
    SYNC_STATE_LOCK.get_or_init(|| Mutex::new(()))
}

// ==================== Watch Sync State ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSyncEntry {
    pub sync_key: String,
    pub server_id: String,
    pub server_name: String,
    pub item_id: String,
    pub item_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode_number: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub position_ticks: i64,
    #[serde(default)]
    pub played: bool,
    #[serde(default)]
    pub last_watched_at_ms: i64,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WatchSyncState {
    #[serde(default)]
    pub entries: HashMap<String, WatchSyncEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchSyncResult {
    pub merged_count: usize,
    pub pushed_to_web_dav: bool,
    pub last_sync_at: i64,
    pub entries: Vec<WatchSyncEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordWatchProgressInput {
    pub server_id: String,
    pub item_id: String,
    pub item_name: String,
    #[serde(default)]
    pub series_name: Option<String>,
    #[serde(default)]
    pub season_number: Option<u32>,
    #[serde(default)]
    pub episode_number: Option<u32>,
    #[serde(default)]
    pub tmdb_id: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub position_ticks: i64,
    #[serde(default)]
    pub played: bool,
    #[serde(default)]
    pub last_watched_at_ms: Option<i64>,
}

pub fn sync_state_path(config_dir: &Path) -> PathBuf {
    config_dir.join("sync_state.json")
}

pub fn load_watch_sync_state(config_dir: &Path) -> WatchSyncState {
    let path = sync_state_path(config_dir);
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<WatchSyncState>(&s).ok())
        .unwrap_or_default()
}

pub fn save_watch_sync_state(config_dir: &Path, state: &WatchSyncState) -> Result<(), String> {
    fs::create_dir_all(config_dir).map_err(|e| format!("创建同步状态目录失败: {e}"))?;
    let path = sync_state_path(config_dir);
    let tmp = path.with_extension("json.tmp");
    let json =
        serde_json::to_string_pretty(state).map_err(|e| format!("序列化观看同步状态失败: {e}"))?;
    fs::write(&tmp, json).map_err(|e| format!("写入观看同步状态失败: {e}"))?;
    fs::rename(&tmp, &path).map_err(|e| format!("保存观看同步状态失败: {e}"))?;
    Ok(())
}

pub fn compute_sync_key(
    server_url: &str,
    item_id: &str,
    imdb_id: Option<&str>,
    tmdb_id: Option<&str>,
    season: Option<u32>,
    episode: Option<u32>,
) -> String {
    let se_suffix = match (season, episode) {
        (Some(s), Some(e)) => format!(":s{s}e{e}"),
        _ => String::new(),
    };
    if let Some(imdb) = imdb_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return format!("imdb:{imdb}{se_suffix}");
    }
    if let Some(tmdb) = tmdb_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return format!("tmdb:{tmdb}{se_suffix}");
    }
    format!("{}::{item_id}", normalize_base_url(server_url))
}

pub fn merge_watch_entry(state: &mut WatchSyncState, incoming: WatchSyncEntry) {
    match state.entries.get_mut(&incoming.sync_key) {
        Some(existing) => {
            if incoming.last_watched_at_ms > existing.last_watched_at_ms
                || (incoming.last_watched_at_ms == existing.last_watched_at_ms
                    && (incoming.position_ticks > existing.position_ticks
                        || (incoming.played && !existing.played)))
            {
                *existing = incoming;
            }
        }
        None => {
            state.entries.insert(incoming.sync_key.clone(), incoming);
        }
    }
}

pub fn sorted_watch_entries(state: &WatchSyncState) -> Vec<WatchSyncEntry> {
    let mut entries: Vec<WatchSyncEntry> = state.entries.values().cloned().collect();
    entries.sort_by(|a, b| b.last_watched_at_ms.cmp(&a.last_watched_at_ms));
    entries
}

pub fn record_watch_progress(
    store: &ConfigStore,
    input: RecordWatchProgressInput,
) -> Result<WatchSyncEntry, String> {
    let config_dir = store.config_dir();
    let now_ms = input
        .last_watched_at_ms
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());
    let (server_name, server_url, device_id, device_name) = {
        let mut cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        let meta = cfg
            .servers
            .iter_mut()
            .find(|s| s.id == input.server_id)
            .map(|s| {
                let updated = if now_ms > 0 && (now_ms as u64) > s.last_watched_at {
                    s.last_watched_at = now_ms as u64;
                    true
                } else {
                    false
                };
                (
                    updated,
                    s.name.clone(),
                    s.url.clone(),
                    s.device_id.clone(),
                    s.device_name.clone(),
                )
            });
        match meta {
            Some((updated, name, url, did, dname)) => {
                if updated {
                    let _ = store.save_locked(&cfg);
                }
                (name, url, did, dname)
            }
            None => (
                "Local".to_string(),
                "local".to_string(),
                "nerv-desktop".to_string(),
                "Windows Desktop".to_string(),
            ),
        }
    };

    let sync_key = compute_sync_key(
        &server_url,
        &input.item_id,
        input.imdb_id.as_deref(),
        input.tmdb_id.as_deref(),
        input.season_number,
        input.episode_number,
    );

    let entry = WatchSyncEntry {
        sync_key,
        server_id: input.server_id,
        server_name,
        item_id: input.item_id,
        item_name: input.item_name,
        series_name: input.series_name,
        season_number: input.season_number,
        episode_number: input.episode_number,
        tmdb_id: input.tmdb_id,
        imdb_id: input.imdb_id,
        position_ticks: input.position_ticks.max(0),
        played: input.played,
        last_watched_at_ms: now_ms,
        device_id,
        device_name,
    };

    let _sync_guard = sync_state_lock()
        .lock()
        .map_err(|_| "观看同步状态锁异常".to_string())?;
    let mut state = load_watch_sync_state(&config_dir);
    merge_watch_entry(&mut state, entry.clone());
    save_watch_sync_state(&config_dir, &state)?;
    Ok(entry)
}

fn parse_emby_item_to_watch_entry(srv: &ServerProfile, item: &Value) -> Option<WatchSyncEntry> {
    let item_id = item.get("Id").and_then(|v| v.as_str())?.trim().to_string();
    if item_id.is_empty() {
        return None;
    }
    let user_data = item.get("UserData")?;
    let last_played_str = user_data
        .get("LastPlayedDate")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let last_watched_at_ms = last_played_str
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0);
    let position_ticks = user_data
        .get("PlaybackPositionTicks")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let played = user_data
        .get("Played")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if last_watched_at_ms <= 0 && position_ticks <= 0 && !played {
        return None;
    }

    let pids = item.get("ProviderIds").and_then(|v| v.as_object());
    let imdb_id = pids
        .and_then(|m| m.get("Imdb").or_else(|| m.get("imdb")))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let tmdb_id = pids
        .and_then(|m| m.get("Tmdb").or_else(|| m.get("tmdb")))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let season_number = item
        .get("ParentIndexNumber")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);
    let episode_number = item
        .get("IndexNumber")
        .and_then(|v| v.as_u64())
        .map(|n| n as u32);

    let sync_key = compute_sync_key(
        &srv.url,
        &item_id,
        imdb_id.as_deref(),
        tmdb_id.as_deref(),
        season_number,
        episode_number,
    );

    Some(WatchSyncEntry {
        sync_key,
        server_id: srv.id.clone(),
        server_name: srv.name.clone(),
        item_id,
        item_name: item
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        series_name: item
            .get("SeriesName")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        season_number,
        episode_number,
        tmdb_id,
        imdb_id,
        position_ticks,
        played,
        last_watched_at_ms: if last_watched_at_ms > 0 {
            last_watched_at_ms
        } else {
            chrono::Utc::now().timestamp_millis()
        },
        device_id: srv.device_id.clone(),
        device_name: srv.device_name.clone(),
    })
}

pub async fn sync_watch_history(
    store: &ConfigStore,
    server_id: Option<&str>,
) -> Result<WatchSyncResult, String> {
    let config_dir = store.config_dir();
    let (servers, webdav_cfg) = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        let srvs: Vec<ServerProfile> = cfg
            .servers
            .iter()
            .filter(|s| {
                !s.access_token.trim().is_empty()
                    && !s.user_id.trim().is_empty()
                    && server_id.map(|id| id == s.id).unwrap_or(true)
            })
            .cloned()
            .collect();
        (srvs, cfg.webdav_config.clone())
    };

    let mut state = {
        let _sync_guard = sync_state_lock()
            .lock()
            .map_err(|_| "观看同步状态锁异常".to_string())?;
        load_watch_sync_state(&config_dir)
    };

    for srv in &servers {
        let uid = &srv.user_id;
        let resume_path = format!(
            "/Users/{uid}/Items/Resume?Limit=24&Recursive=true&Fields=UserData,ProviderIds&MediaTypes=Video"
        );
        let played_path = format!(
            "/Users/{uid}/Items?Filters=IsPlayed&Recursive=true&IncludeItemTypes=Movie,Episode&SortBy=DatePlayed&SortOrder=Descending&Limit=24&Fields=UserData,ProviderIds"
        );
        let (r_res, p_res) = tokio::join!(
            emby_request_json(srv, Method::GET, &resume_path, None),
            emby_request_json(srv, Method::GET, &played_path, None),
        );
        for res in [r_res, p_res] {
            if let Ok(val) = res {
                if let Some(arr) = val.get("Items").and_then(|v| v.as_array()) {
                    for it in arr {
                        if let Some(entry) = parse_emby_item_to_watch_entry(srv, it) {
                            merge_watch_entry(&mut state, entry);
                        }
                    }
                }
            }
        }
    }

    let mut pushed_to_web_dav = false;
    let now_ms = chrono::Utc::now().timestamp_millis();

    if !webdav_cfg.url.trim().is_empty() {
        let dir_url = ensure_webdav_backup_dir(&webdav_cfg).await?;
        let remote_watch_url = format!("{}/watch-sync.json", dir_url.trim_end_matches('/'));
        let client = build_webdav_client()?;
        if let Ok(resp) = apply_webdav_auth(client.get(&remote_watch_url), &webdav_cfg)
            .timeout(Duration::from_secs(20))
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(remote_state) = resp.json::<WatchSyncState>().await {
                    for (_, entry) in remote_state.entries {
                        merge_watch_entry(&mut state, entry);
                    }
                }
            }
        }

        let body = serde_json::to_vec_pretty(&state)
            .map_err(|e| format!("序列化跨端同步状态失败: {e}"))?;
        let put_resp = apply_webdav_auth(client.put(&remote_watch_url), &webdav_cfg)
            .timeout(Duration::from_secs(20))
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| redact_urls_and_sensitive(&format!("推送 WebDAV 观看同步失败: {e}"), &[]))?;
        if !put_resp.status().is_success() {
            return Err(format!(
                "推送 WebDAV 观看同步返回 HTTP {}",
                put_resp.status().as_u16()
            ));
        }
        pushed_to_web_dav = true;

        if let Ok(mut cfg) = store.inner.lock() {
            cfg.webdav_config.last_sync_at = now_ms;
            let _ = store.save_locked(&cfg);
        }
    }

    let entries = {
        let _sync_guard = sync_state_lock()
            .lock()
            .map_err(|_| "观看同步状态锁异常".to_string())?;
        let mut latest_disk_state = load_watch_sync_state(&config_dir);
        for (_, entry) in state.entries {
            merge_watch_entry(&mut latest_disk_state, entry);
        }
        save_watch_sync_state(&config_dir, &latest_disk_state)?;
        sorted_watch_entries(&latest_disk_state)
    };
    Ok(WatchSyncResult {
        merged_count: entries.len(),
        pushed_to_web_dav,
        last_sync_at: now_ms,
        entries,
    })
}

// ==================== WebDAV Backup & Restore ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavBackupEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub last_modified: String,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavTestResult {
    pub ok: bool,
    pub status: u16,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavBackupResult {
    pub file_name: String,
    pub remote_path: String,
    pub encrypted: bool,
    pub bytes: usize,
    pub last_backup_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebDavRestoreResult {
    pub restored_servers: usize,
    pub restored_watch_entries: usize,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RedactedBackupPayload {
    pub format: String,
    pub encrypted: bool,
    pub exported_at_ms: i64,
    pub servers: Vec<PublicServerProfile>,
    pub active_server_id: Option<String>,
    pub player_settings: PlayerSettings,
    pub series_intro_skip: HashMap<String, u32>,
    pub series_prefs: HashMap<String, SeriesPlaybackPrefs>,
    #[serde(default)]
    pub watch_history: Vec<WatchSyncEntry>,
    pub subtitle_search_meta: PublicSubtitleSearchConfig,
    pub trakt_meta: PublicTraktStatus,
    pub webdav_meta: PublicWebDavConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FullBackupPayload {
    pub format: String,
    pub exported_at_ms: i64,
    pub servers: Vec<ServerProfile>,
    pub active_server_id: Option<String>,
    pub player_settings: PlayerSettings,
    pub series_intro_skip: HashMap<String, u32>,
    pub series_prefs: HashMap<String, SeriesPlaybackPrefs>,
    #[serde(default)]
    pub watch_history: Vec<WatchSyncEntry>,
    pub subtitle_search_config: SubtitleSearchConfig,
    pub trakt_config: TraktConfig,
    pub webdav_config: WebDavConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedBackupEnvelope {
    pub format: String,
    pub encrypted: bool,
    pub kdf: String,
    pub iterations: u32,
    pub cipher: String,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

pub fn encrypt_backup_payload(
    payload: &FullBackupPayload,
    passphrase: &str,
) -> Result<EncryptedBackupEnvelope, String> {
    if passphrase.is_empty() {
        return Err("加密口令不能为空".to_string());
    }
    let plaintext = serde_json::to_vec(payload).map_err(|e| format!("序列化备份失败: {e}"))?;
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce_bytes);

    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(
        passphrase.as_bytes(),
        &salt,
        PBKDF2_ITERATIONS,
        &mut key,
    );
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化 AES 失败: {e}"))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), plaintext.as_ref())
        .map_err(|e| format!("加密备份失败: {e}"))?;

    Ok(EncryptedBackupEnvelope {
        format: BACKUP_FORMAT_ENCRYPTED.to_string(),
        encrypted: true,
        kdf: "pbkdf2-hmac-sha256".to_string(),
        iterations: PBKDF2_ITERATIONS,
        cipher: "aes-256-gcm".to_string(),
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(ciphertext),
    })
}

pub fn decrypt_backup_payload(
    env: &EncryptedBackupEnvelope,
    passphrase: &str,
) -> Result<FullBackupPayload, String> {
    if passphrase.is_empty() {
        return Err("此备份已加密，请输入恢复口令".to_string());
    }
    let salt = B64
        .decode(env.salt_b64.trim())
        .map_err(|_| "备份 salt 格式损坏".to_string())?;
    let nonce_bytes = B64
        .decode(env.nonce_b64.trim())
        .map_err(|_| "备份 nonce 格式损坏".to_string())?;
    if nonce_bytes.len() != 12 {
        return Err("备份 nonce 长度非法".to_string());
    }
    let ciphertext = B64
        .decode(env.ciphertext_b64.trim())
        .map_err(|_| "备份密文格式损坏".to_string())?;

    let iters = if env.iterations == 0 {
        PBKDF2_ITERATIONS
    } else {
        env.iterations
    };
    let mut key = [0u8; 32];
    pbkdf2::pbkdf2_hmac::<sha2::Sha256>(passphrase.as_bytes(), &salt, iters, &mut key);
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| format!("初始化 AES 失败: {e}"))?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), ciphertext.as_ref())
        .map_err(|_| "备份解密失败，请检查恢复口令是否正确".to_string())?;

    serde_json::from_slice::<FullBackupPayload>(&plaintext)
        .map_err(|e| format!("解析解密后的备份数据失败: {e}"))
}

fn build_webdav_client() -> Result<Client, String> {
    HttpPool::global().client_for_custom(
        "webdav",
        "",
        false,
        RedirectMode::Default,
        "Kino/1.0",
    )
}

fn apply_webdav_auth(
    req: reqwest::RequestBuilder,
    cfg: &WebDavConfig,
) -> reqwest::RequestBuilder {
    if !cfg.username.trim().is_empty() || !cfg.password.is_empty() {
        req.basic_auth(cfg.username.trim(), Some(&cfg.password))
    } else {
        req
    }
}

pub fn resolve_webdav_dir_url(base_url: &str, backup_path: &str) -> Result<String, String> {
    let base = normalize_base_url(base_url);
    if base.is_empty() {
        return Err("WebDAV 服务器地址不能为空".to_string());
    }
    let clean_sub = backup_path.trim().trim_matches('/');
    if clean_sub.is_empty() {
        Ok(base)
    } else {
        Ok(format!("{base}/{clean_sub}"))
    }
}

pub fn resolve_webdav_href(base_url: &str, href: &str) -> Result<String, String> {
    let trimmed = href.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Ok(trimmed.to_string());
    }
    let base_parsed = Url::parse(base_url.trim())
        .map_err(|e| format!("WebDAV URL 无效: {e}"))?;
    base_parsed
        .join(trimmed)
        .map(|u| u.to_string())
        .map_err(|e| format!("解析 WebDAV 路径失败: {e}"))
}

async fn mkcol_single(client: &Client, cfg: &WebDavConfig, url: &str) -> Result<u16, String> {
    let mkcol_method = Method::from_bytes(b"MKCOL").unwrap();
    let resp = apply_webdav_auth(client.request(mkcol_method, url), cfg)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("WebDAV MKCOL 失败: {e}"), &[]))?;
    Ok(resp.status().as_u16())
}

async fn ensure_webdav_backup_dir(cfg: &WebDavConfig) -> Result<String, String> {
    let client = build_webdav_client()?;
    let target_url = resolve_webdav_dir_url(&cfg.url, &cfg.backup_path)?;
    let status = mkcol_single(&client, cfg, &target_url).await?;
    if matches!(status, 200 | 201 | 204 | 405) {
        return Ok(target_url);
    }
    if status == 409 {
        let base = normalize_base_url(&cfg.url);
        let segments: Vec<&str> = cfg
            .backup_path
            .trim()
            .trim_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        let mut current = base;
        for seg in segments {
            current = format!("{current}/{seg}");
            let st = mkcol_single(&client, cfg, &current).await?;
            if !matches!(st, 200 | 201 | 204 | 405) {
                return Err(format!("WebDAV 创建目录失败 HTTP {st}"));
            }
        }
        return Ok(target_url);
    }
    Err(format!("WebDAV MKCOL 返回 HTTP {status}"))
}

pub fn parse_propfind_entries(xml_body: &str, base_url: &str) -> Result<Vec<WebDavBackupEntry>, String> {
    let mut reader = Reader::from_str(xml_body);
    reader.config_mut().trim_text(true);

    let mut entries = Vec::new();
    let mut in_response = false;
    let mut current_tag: Option<String> = None;
    let mut href = String::new();
    let mut size_bytes = 0u64;
    let mut last_modified = String::new();
    let mut is_collection = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "response" {
                    in_response = true;
                    href.clear();
                    size_bytes = 0;
                    last_modified.clear();
                    is_collection = false;
                } else if in_response {
                    if name == "collection" {
                        is_collection = true;
                    }
                    current_tag = Some(name);
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if in_response && name == "collection" {
                    is_collection = true;
                }
            }
            Ok(Event::Text(e)) => {
                if in_response {
                    if let Some(ref tag) = current_tag {
                        let txt = e.unescape().map(|c| c.into_owned()).unwrap_or_default();
                        match tag.as_str() {
                            "href" => href.push_str(&txt),
                            "getcontentlength" => {
                                if let Ok(n) = txt.trim().parse::<u64>() {
                                    size_bytes = n;
                                }
                            }
                            "getlastmodified" => last_modified.push_str(txt.trim()),
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).to_ascii_lowercase();
                if name == "response" && in_response {
                    in_response = false;
                    if !is_collection && !href.trim().is_empty() {
                        if let Ok(resolved_url) = resolve_webdav_href(base_url, &href) {
                            if let Ok(parsed) = Url::parse(&resolved_url) {
                                let file_name = parsed
                                    .path_segments()
                                    .and_then(|mut s| s.next_back())
                                    .unwrap_or("")
                                    .to_string();
                                if file_name.starts_with("nerv-backup-")
                                    && file_name.ends_with(".json")
                                {
                                    let encrypted = file_name.ends_with(".enc.json");
                                    entries.push(WebDavBackupEntry {
                                        name: file_name,
                                        path: parsed.path().to_string(),
                                        size_bytes,
                                        last_modified: last_modified.clone(),
                                        encrypted,
                                    });
                                }
                            }
                        }
                    }
                }
                current_tag = None;
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 WebDAV PROPFIND XML 失败: {e}")),
            _ => {}
        }
    }

    entries.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(entries)
}

pub async fn webdav_test(cfg: &WebDavConfig) -> Result<WebDavTestResult, String> {
    let base = normalize_base_url(&cfg.url);
    if base.is_empty() {
        return Err("WebDAV 地址不能为空".to_string());
    }
    let client = build_webdav_client()?;
    let propfind = Method::from_bytes(b"PROPFIND").unwrap();
    let resp = apply_webdav_auth(client.request(propfind, format!("{base}/")), cfg)
        .timeout(Duration::from_secs(20))
        .header("Depth", "0")
        .send()
        .await;

    let final_resp = match resp {
        Ok(r) if matches!(r.status().as_u16(), 405 | 501) => {
            apply_webdav_auth(client.request(Method::OPTIONS, format!("{base}/")), cfg)
                .timeout(Duration::from_secs(20))
                .send()
                .await
                .map_err(|e| redact_urls_and_sensitive(&format!("WebDAV 测试连接失败: {e}"), &[]))?
        }
        Ok(r) => r,
        Err(e) => {
            return Err(redact_urls_and_sensitive(
                &format!("WebDAV 测试连接失败: {e}"),
                &[],
            ))
        }
    };

    let status = final_resp.status().as_u16();
    let ok = final_resp.status().is_success() || status == 207;
    let message = if ok {
        format!("WebDAV 连接正常 (HTTP {status})")
    } else {
        format!("WebDAV 返回 HTTP {status}")
    };
    Ok(WebDavTestResult { ok, status, message })
}

pub async fn webdav_backup(
    store: &ConfigStore,
    passphrase: Option<&str>,
) -> Result<WebDavBackupResult, String> {
    let config_dir = store.config_dir();
    let watch_state = load_watch_sync_state(&config_dir);
    let watch_history = sorted_watch_entries(&watch_state);
    let now_ms = chrono::Utc::now().timestamp_millis();

    let (cfg_clone, webdav_cfg) = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        (cfg.clone(), cfg.webdav_config.clone())
    };
    if webdav_cfg.url.trim().is_empty() {
        return Err("请先配置 WebDAV 服务器地址".to_string());
    }

    let dir_url = ensure_webdav_backup_dir(&webdav_cfg).await?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let clean_pass = passphrase.map(|s| s.trim()).filter(|s| !s.is_empty());

    let (file_name, encrypted, body) = if let Some(pass) = clean_pass {
        let full = FullBackupPayload {
            format: BACKUP_FORMAT_ENCRYPTED.to_string(),
            exported_at_ms: now_ms,
            servers: cfg_clone.servers,
            active_server_id: cfg_clone.active_server_id,
            player_settings: cfg_clone.player_settings,
            series_intro_skip: cfg_clone.series_intro_skip,
            series_prefs: cfg_clone.series_prefs,
            watch_history,
            subtitle_search_config: cfg_clone.subtitle_search_config,
            trakt_config: cfg_clone.trakt_config,
            webdav_config: cfg_clone.webdav_config,
        };
        let env = encrypt_backup_payload(&full, pass)?;
        let bytes = serde_json::to_vec_pretty(&env)
            .map_err(|e| format!("序列化加密备份失败: {e}"))?;
        (format!("nerv-backup-{stamp}.enc.json"), true, bytes)
    } else {
        let redacted = RedactedBackupPayload {
            format: BACKUP_FORMAT_REDACTED.to_string(),
            encrypted: false,
            exported_at_ms: now_ms,
            servers: cfg_clone
                .servers
                .iter()
                .map(PublicServerProfile::from)
                .collect(),
            active_server_id: cfg_clone.active_server_id,
            player_settings: cfg_clone.player_settings,
            series_intro_skip: cfg_clone.series_intro_skip,
            series_prefs: cfg_clone.series_prefs,
            watch_history,
            subtitle_search_meta: PublicSubtitleSearchConfig::from(
                &cfg_clone.subtitle_search_config,
            ),
            trakt_meta: PublicTraktStatus::from(&cfg_clone.trakt_config),
            webdav_meta: PublicWebDavConfig::from(&cfg_clone.webdav_config),
        };
        let bytes = serde_json::to_vec_pretty(&redacted)
            .map_err(|e| format!("序列化脱敏备份失败: {e}"))?;
        (format!("nerv-backup-{stamp}.json"), false, bytes)
    };

    let put_url = format!("{}/{}", dir_url.trim_end_matches('/'), file_name);
    let bytes_len = body.len();
    let client = build_webdav_client()?;
    let resp = apply_webdav_auth(client.put(&put_url), &webdav_cfg)
        .timeout(Duration::from_secs(20))
        .header(CONTENT_TYPE, "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("上传 WebDAV 备份失败: {e}"), &[]))?;

    if !resp.status().is_success() {
        return Err(format!(
            "上传 WebDAV 备份返回 HTTP {}",
            resp.status().as_u16()
        ));
    }

    if let Ok(mut cfg) = store.inner.lock() {
        cfg.webdav_config.last_backup_at = now_ms;
        let _ = store.save_locked(&cfg);
    }

    let remote_path = Url::parse(&put_url)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| put_url);

    Ok(WebDavBackupResult {
        file_name,
        remote_path,
        encrypted,
        bytes: bytes_len,
        last_backup_at: now_ms,
    })
}

pub async fn webdav_list_backups(cfg: &WebDavConfig) -> Result<Vec<WebDavBackupEntry>, String> {
    if cfg.url.trim().is_empty() {
        return Err("请先配置 WebDAV 服务器地址".to_string());
    }
    let dir_url = ensure_webdav_backup_dir(cfg).await?;
    let propfind_url = format!("{}/", dir_url.trim_end_matches('/'));
    let client = build_webdav_client()?;
    let propfind = Method::from_bytes(b"PROPFIND").unwrap();
    let xml_req = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:getcontentlength/><D:getlastmodified/><D:resourcetype/></D:prop></D:propfind>"#;

    let resp = apply_webdav_auth(client.request(propfind, &propfind_url), cfg)
        .timeout(Duration::from_secs(20))
        .header("Depth", "1")
        .header(CONTENT_TYPE, "application/xml")
        .body(xml_req)
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("读取 WebDAV 备份列表失败: {e}"), &[]))?;

    if !resp.status().is_success() && resp.status().as_u16() != 207 {
        return Err(format!(
            "读取 WebDAV 备份列表返回 HTTP {}",
            resp.status().as_u16()
        ));
    }
    let xml_body = resp
        .text()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("读取 WebDAV PROPFIND 响应失败: {e}"), &[]))?;
    parse_propfind_entries(&xml_body, &propfind_url)
}

pub fn apply_redacted_backup_to_store(
    store: &ConfigStore,
    backup: RedactedBackupPayload,
) -> Result<WebDavRestoreResult, String> {
    let config_dir = store.config_dir();
    let restored_servers = backup.servers.len();
    let restored_watch_entries = backup.watch_history.len();

    {
        let mut cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        let existing_servers = cfg.servers.clone();
        let mut merged_servers = Vec::with_capacity(backup.servers.len());

        for pub_srv in backup.servers {
            let norm_url = normalize_base_url(&pub_srv.url);
            let existing = existing_servers.iter().find(|e| {
                e.id == pub_srv.id
                    || (normalize_base_url(&e.url) == norm_url && e.username == pub_srv.username)
            });
            let (access_token, user_id) = match existing {
                Some(ex) => (
                    ex.access_token.clone(),
                    if pub_srv.user_id.trim().is_empty() {
                        ex.user_id.clone()
                    } else {
                        pub_srv.user_id.clone()
                    },
                ),
                None => (String::new(), pub_srv.user_id.clone()),
            };
            merged_servers.push(ServerProfile {
                id: pub_srv.id,
                name: pub_srv.name,
                url: pub_srv.url,
                backup_urls: pub_srv.backup_urls,
                username: pub_srv.username,
                user_id,
                access_token,
                device_id: pub_srv.device_id,
                client_preset: pub_srv.client_preset,
                client_name: pub_srv.client_name,
                device_name: pub_srv.device_name,
                client_version: pub_srv.client_version,
                user_agent: pub_srv.user_agent,
                proxy_url: pub_srv.proxy_url,
                allow_invalid_certs: pub_srv.allow_invalid_certs,
                disable_transcoding: pub_srv.disable_transcoding,
                server_version: pub_srv.server_version,
                last_connected_at: pub_srv.last_connected_at,
                last_watched_at: pub_srv.last_watched_at,
            });
        }

        cfg.servers = merged_servers;
        if let Some(aid) = backup.active_server_id {
            if cfg.servers.iter().any(|s| s.id == aid) {
                cfg.active_server_id = Some(aid);
            } else {
                cfg.active_server_id = cfg.servers.first().map(|s| s.id.clone());
            }
        } else {
            cfg.active_server_id = cfg.servers.first().map(|s| s.id.clone());
        }
        cfg.player_settings = backup.player_settings;
        cfg.player_settings.clamp_in_place();
        cfg.series_intro_skip = backup.series_intro_skip;
        cfg.series_prefs = backup.series_prefs;

        if !backup.subtitle_search_meta.open_subtitles_base_url.trim().is_empty() {
            cfg.subtitle_search_config.open_subtitles_base_url =
                backup.subtitle_search_meta.open_subtitles_base_url;
        }
        if !backup.subtitle_search_meta.preferred_language.trim().is_empty() {
            cfg.subtitle_search_config.preferred_language =
                backup.subtitle_search_meta.preferred_language;
        }
        if !backup.trakt_meta.client_id.trim().is_empty() {
            cfg.trakt_config.client_id = backup.trakt_meta.client_id;
        }
        if !backup.trakt_meta.api_base_url.trim().is_empty() {
            cfg.trakt_config.api_base_url = backup.trakt_meta.api_base_url;
        }
        cfg.trakt_config.auto_scrobble = backup.trakt_meta.auto_scrobble;

        if !backup.webdav_meta.url.trim().is_empty() {
            cfg.webdav_config.url = backup.webdav_meta.url;
        }
        if !backup.webdav_meta.username.trim().is_empty() {
            cfg.webdav_config.username = backup.webdav_meta.username;
        }
        if !backup.webdav_meta.backup_path.trim().is_empty() {
            cfg.webdav_config.backup_path = backup.webdav_meta.backup_path;
        }
        cfg.webdav_config.auto_sync_watch = backup.webdav_meta.auto_sync_watch;

        store.save_locked(&cfg)?;
    }

    {
        let _sync_guard = sync_state_lock()
            .lock()
            .map_err(|_| "观看同步状态锁异常".to_string())?;
        let mut watch_state = load_watch_sync_state(&config_dir);
        for entry in backup.watch_history {
            merge_watch_entry(&mut watch_state, entry);
        }
        save_watch_sync_state(&config_dir, &watch_state)?;
    }

    Ok(WebDavRestoreResult {
        restored_servers,
        restored_watch_entries,
        encrypted: false,
    })
}

pub fn apply_full_backup_to_store(
    store: &ConfigStore,
    backup: FullBackupPayload,
) -> Result<WebDavRestoreResult, String> {
    let config_dir = store.config_dir();
    let restored_servers = backup.servers.len();
    let restored_watch_entries = backup.watch_history.len();

    {
        let mut cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.servers = backup.servers;
        cfg.active_server_id = backup.active_server_id;
        cfg.player_settings = backup.player_settings;
        cfg.player_settings.clamp_in_place();
        cfg.series_intro_skip = backup.series_intro_skip;
        cfg.series_prefs = backup.series_prefs;
        cfg.subtitle_search_config = backup.subtitle_search_config;
        cfg.trakt_config = backup.trakt_config;
        cfg.webdav_config = backup.webdav_config;
        store.save_locked(&cfg)?;
    }

    {
        let _sync_guard = sync_state_lock()
            .lock()
            .map_err(|_| "观看同步状态锁异常".to_string())?;
        let mut watch_state = load_watch_sync_state(&config_dir);
        for entry in backup.watch_history {
            merge_watch_entry(&mut watch_state, entry);
        }
        save_watch_sync_state(&config_dir, &watch_state)?;
    }

    Ok(WebDavRestoreResult {
        restored_servers,
        restored_watch_entries,
        encrypted: true,
    })
}

pub async fn webdav_restore(
    store: &ConfigStore,
    remote_path: &str,
    passphrase: Option<&str>,
) -> Result<WebDavRestoreResult, String> {
    let webdav_cfg = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.webdav_config.clone()
    };
    if webdav_cfg.url.trim().is_empty() {
        return Err("请先配置 WebDAV 服务器地址".to_string());
    }
    let target_url = resolve_webdav_href(&webdav_cfg.url, remote_path)?;
    let client = build_webdav_client()?;
    let resp = apply_webdav_auth(client.get(&target_url), &webdav_cfg)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("下载 WebDAV 备份失败: {e}"), &[]))?;
    if !resp.status().is_success() {
        return Err(format!(
            "下载 WebDAV 备份返回 HTTP {}",
            resp.status().as_u16()
        ));
    }
    let text = resp
        .text()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("读取 WebDAV 备份失败: {e}"), &[]))?;

    let probe: Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 WebDAV 备份 JSON 失败: {e}"))?;
    let is_enc = probe
        .get("encrypted")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || probe.get("format").and_then(|v| v.as_str()) == Some(BACKUP_FORMAT_ENCRYPTED);

    if is_enc {
        let env: EncryptedBackupEnvelope =
            serde_json::from_value(probe).map_err(|e| format!("加密备份结构无效: {e}"))?;
        let full = decrypt_backup_payload(&env, passphrase.unwrap_or(""))?;
        apply_full_backup_to_store(store, full)
    } else {
        let redacted: RedactedBackupPayload =
            serde_json::from_value(probe).map_err(|e| format!("脱敏备份结构无效: {e}"))?;
        apply_redacted_backup_to_store(store, redacted)
    }
}

// ==================== Trakt Sync ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraktDeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraktDevicePollResponse {
    pub status: String, // "pending" | "authorized" | "expired" | "denied"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trakt_status: Option<PublicTraktStatus>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraktScrobbleRequest {
    pub action: String, // "start" | "pause" | "stop"
    pub title: String,
    #[serde(default)]
    pub year: Option<u32>,
    pub item_type: String, // "Movie" | "Episode" | string
    #[serde(default)]
    pub series_name: Option<String>,
    #[serde(default)]
    pub season_number: Option<u32>,
    #[serde(default)]
    pub episode_number: Option<u32>,
    #[serde(default)]
    pub tmdb_id: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    pub progress_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraktSyncHistoryResult {
    pub pushed_movies: usize,
    pub pushed_episodes: usize,
    pub last_synced_at: i64,
}

fn build_trakt_client() -> Result<Client, String> {
    HttpPool::global().client_for_custom(
        "trakt",
        "",
        false,
        RedirectMode::Default,
        "Kino/1.0",
    )
}

fn trakt_base_url(cfg: &TraktConfig) -> String {
    let base = normalize_base_url(&cfg.api_base_url);
    if base.is_empty() {
        "https://api.trakt.tv".to_string()
    } else {
        base
    }
}

pub async fn trakt_start_device_auth(store: &ConfigStore) -> Result<TraktDeviceCodeResponse, String> {
    let trakt_cfg = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.trakt_config.clone()
    };
    if trakt_cfg.client_id.trim().is_empty() {
        return Err("请先配置 Trakt Client ID".to_string());
    }
    let base = trakt_base_url(&trakt_cfg);
    let client = build_trakt_client()?;
    let resp = client
        .post(format!("{base}/oauth/device/code"))
        .timeout(Duration::from_secs(20))
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .header("trakt-api-version", "2")
        .header("trakt-api-key", trakt_cfg.client_id.trim())
        .json(&json!({ "client_id": trakt_cfg.client_id.trim() }))
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("请求 Trakt 设备码失败: {e}"), &[]))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("读取 Trakt 设备码响应失败: {e}"), &[]))?;
    if !status.is_success() {
        return Err(redact_urls_and_sensitive(&format!(
            "Trakt 设备码返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(160).collect::<String>()
        ), &[]));
    }
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| redact_urls_and_sensitive(&format!("解析 Trakt 设备码 JSON 失败: {e}"), &[]))?;
    Ok(TraktDeviceCodeResponse {
        device_code: val
            .get("device_code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        user_code: val
            .get("user_code")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        verification_url: val
            .get("verification_url")
            .and_then(|v| v.as_str())
            .unwrap_or("https://trakt.tv/activate")
            .to_string(),
        expires_in: val.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(600),
        interval: val.get("interval").and_then(|v| v.as_u64()).unwrap_or(5),
    })
}

pub async fn trakt_poll_device_auth(
    store: &ConfigStore,
    device_code: &str,
) -> Result<TraktDevicePollResponse, String> {
    let trakt_cfg = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.trakt_config.clone()
    };
    if trakt_cfg.client_id.trim().is_empty() || trakt_cfg.client_secret.trim().is_empty() {
        return Err("请先配置 Trakt Client ID 和 Client Secret".to_string());
    }
    let base = trakt_base_url(&trakt_cfg);
    let client = build_trakt_client()?;
    let resp = client
        .post(format!("{base}/oauth/device/token"))
        .timeout(Duration::from_secs(20))
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .header("trakt-api-version", "2")
        .header("trakt-api-key", trakt_cfg.client_id.trim())
        .json(&json!({
            "code": device_code.trim(),
            "client_id": trakt_cfg.client_id.trim(),
            "client_secret": trakt_cfg.client_secret.trim(),
        }))
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("轮询 Trakt 授权失败: {e}"), &[]))?;

    let code = resp.status().as_u16();
    if code == 400 {
        return Ok(TraktDevicePollResponse {
            status: "pending".to_string(),
            trakt_status: None,
        });
    }
    if code == 404 || code == 410 {
        return Ok(TraktDevicePollResponse {
            status: "expired".to_string(),
            trakt_status: None,
        });
    }
    if code == 418 || code == 403 {
        return Ok(TraktDevicePollResponse {
            status: "denied".to_string(),
            trakt_status: None,
        });
    }
    if !resp.status().is_success() {
        let txt = resp.text().await.unwrap_or_default();
        return Err(redact_urls_and_sensitive(&format!(
            "Trakt 授权返回 HTTP {code}：{}",
            txt.chars().take(160).collect::<String>()
        ), &[]));
    }

    let tok_val: Value = resp
        .json()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("解析 Trakt Token 失败: {e}"), &[]))?;
    let access_token = tok_val
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Trakt 响应缺少 access_token".to_string())?
        .to_string();
    let refresh_token = tok_val
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let expires_in = tok_val
        .get("expires_in")
        .and_then(|v| v.as_i64())
        .unwrap_or(7_776_000);
    let created_at = tok_val
        .get("created_at")
        .and_then(|v| v.as_i64())
        .unwrap_or_else(|| chrono::Utc::now().timestamp());
    let expires_at = created_at + expires_in;

    let mut username = String::new();
    for endpoint in ["/users/me", "/users/settings"] {
        if let Ok(u_resp) = client
            .get(format!("{base}{endpoint}"))
            .timeout(Duration::from_secs(20))
            .header(ACCEPT, "application/json")
            .header("trakt-api-version", "2")
            .header("trakt-api-key", trakt_cfg.client_id.trim())
            .header(AUTHORIZATION, format!("Bearer {access_token}"))
            .send()
            .await
        {
            if u_resp.status().is_success() {
                if let Ok(uv) = u_resp.json::<Value>().await {
                    username = uv
                        .get("username")
                        .or_else(|| uv.pointer("/user/username"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !username.is_empty() {
                        break;
                    }
                }
            }
        }
    }

    let public_status = {
        let mut cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.trakt_config.access_token = access_token;
        cfg.trakt_config.refresh_token = refresh_token;
        cfg.trakt_config.expires_at = expires_at;
        cfg.trakt_config.username = username;
        store.save_locked(&cfg)?;
        PublicTraktStatus::from(&cfg.trakt_config)
    };

    Ok(TraktDevicePollResponse {
        status: "authorized".to_string(),
        trakt_status: Some(public_status),
    })
}

async fn ensure_valid_trakt_token(store: &ConfigStore) -> Result<TraktConfig, String> {
    let trakt_cfg = {
        let cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.trakt_config.clone()
    };
    if trakt_cfg.access_token.trim().is_empty() {
        return Err("Trakt 尚未授权连接".to_string());
    }
    let now_secs = chrono::Utc::now().timestamp();
    if trakt_cfg.expires_at > 0
        && now_secs >= trakt_cfg.expires_at - 60
        && !trakt_cfg.refresh_token.trim().is_empty()
    {
        let base = trakt_base_url(&trakt_cfg);
        let client = build_trakt_client()?;
        let resp = client
            .post(format!("{base}/oauth/token"))
            .timeout(Duration::from_secs(20))
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .header("trakt-api-version", "2")
            .header("trakt-api-key", trakt_cfg.client_id.trim())
            .json(&json!({
                "refresh_token": trakt_cfg.refresh_token.trim(),
                "client_id": trakt_cfg.client_id.trim(),
                "client_secret": trakt_cfg.client_secret.trim(),
                "redirect_uri": "urn:ietf:wg:oauth:2.0:oob",
                "grant_type": "refresh_token",
            }))
            .send()
            .await
            .map_err(|e| redact_urls_and_sensitive(&format!("刷新 Trakt Token 失败: {e}"), &[]))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let txt = resp.text().await.unwrap_or_default();
            return Err(redact_urls_and_sensitive(&format!(
                "刷新 Trakt Token 返回 HTTP {status}：{}",
                txt.chars().take(160).collect::<String>()
            ), &[]));
        }

        let val: Value = resp
            .json()
            .await
            .map_err(|e| redact_urls_and_sensitive(&format!("解析 Trakt 刷新 Token 失败: {e}"), &[]))?;
        let new_access = val
            .get("access_token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Trakt 刷新响应缺少 access_token".to_string())?
            .to_string();
        let new_refresh = val
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| trakt_cfg.refresh_token.clone());
        let expires_in = val
            .get("expires_in")
            .and_then(|v| v.as_i64())
            .unwrap_or(7_776_000);
        let created_at = val
            .get("created_at")
            .and_then(|v| v.as_i64())
            .unwrap_or(now_secs);

        let mut cfg = store.inner.lock().map_err(|_| "配置锁异常".to_string())?;
        cfg.trakt_config.access_token = new_access;
        cfg.trakt_config.refresh_token = new_refresh;
        cfg.trakt_config.expires_at = created_at + expires_in;
        store.save_locked(&cfg)?;
        return Ok(cfg.trakt_config.clone());
    }

    Ok(trakt_cfg)
}

fn build_trakt_ids(tmdb_id: Option<&str>, imdb_id: Option<&str>) -> Value {
    let mut map = serde_json::Map::new();
    if let Some(imdb) = imdb_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        map.insert("imdb".to_string(), json!(imdb));
    }
    if let Some(tmdb) = tmdb_id.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if let Ok(n) = tmdb.parse::<i64>() {
            map.insert("tmdb".to_string(), json!(n));
        } else {
            map.insert("tmdb".to_string(), json!(tmdb));
        }
    }
    Value::Object(map)
}

pub async fn trakt_scrobble(
    store: &ConfigStore,
    req: &TraktScrobbleRequest,
) -> Result<bool, String> {
    let trakt_cfg = ensure_valid_trakt_token(store).await?;
    let action = match req.action.trim().to_ascii_lowercase().as_str() {
        "start" => "start",
        "pause" => "pause",
        "stop" => "stop",
        other => return Err(format!("不支持的 Trakt Scrobble 动作: {other}")),
    };
    let ids = build_trakt_ids(req.tmdb_id.as_deref(), req.imdb_id.as_deref());
    let progress = req.progress_percent.clamp(0.0, 100.0);

    let payload = if req.item_type.eq_ignore_ascii_case("Episode") {
        let mut show = json!({
            "title": req.series_name.as_deref().unwrap_or(&req.title),
        });
        if let Some(y) = req.year {
            show["year"] = json!(y);
        }
        let mut ep = json!({
            "title": req.title,
            "season": req.season_number.unwrap_or(1),
            "number": req.episode_number.unwrap_or(1),
        });
        if !ids.as_object().map(|m| m.is_empty()).unwrap_or(true) {
            ep["ids"] = ids;
        }
        json!({
            "show": show,
            "episode": ep,
            "progress": progress,
        })
    } else {
        let mut movie = json!({
            "title": req.title,
        });
        if let Some(y) = req.year {
            movie["year"] = json!(y);
        }
        if !ids.as_object().map(|m| m.is_empty()).unwrap_or(true) {
            movie["ids"] = ids;
        }
        json!({
            "movie": movie,
            "progress": progress,
        })
    };

    let base = trakt_base_url(&trakt_cfg);
    let client = build_trakt_client()?;
    let resp = client
        .post(format!("{base}/scrobble/{action}"))
        .timeout(Duration::from_secs(20))
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .header("trakt-api-version", "2")
        .header("trakt-api-key", trakt_cfg.client_id.trim())
        .header(AUTHORIZATION, format!("Bearer {}", trakt_cfg.access_token.trim()))
        .json(&payload)
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("Trakt Scrobble 上报失败: {e}"), &[]))?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let txt = resp.text().await.unwrap_or_default();
        return Err(redact_urls_and_sensitive(&format!(
            "Trakt Scrobble 返回 HTTP {status}：{}",
            txt.chars().take(160).collect::<String>()
        ), &[]));
    }
    Ok(true)
}

pub async fn trakt_sync_history(
    store: &ConfigStore,
    server_id: Option<&str>,
) -> Result<TraktSyncHistoryResult, String> {
    let trakt_cfg = ensure_valid_trakt_token(store).await?;
    let config_dir = store.config_dir();
    let state = load_watch_sync_state(&config_dir);

    let mut movies = Vec::new();
    let mut episodes = Vec::new();

    for entry in state.entries.values() {
        if !entry.played {
            continue;
        }
        if let Some(sid) = server_id {
            if entry.server_id != sid {
                continue;
            }
        }
        let watched_at = chrono::DateTime::from_timestamp_millis(entry.last_watched_at_ms)
            .unwrap_or_else(chrono::Utc::now)
            .to_rfc3339();
        let ids = build_trakt_ids(entry.tmdb_id.as_deref(), entry.imdb_id.as_deref());

        if entry.series_name.is_some()
            || (entry.season_number.is_some() && entry.episode_number.is_some())
        {
            let mut obj = json!({
                "title": entry.item_name,
                "watched_at": watched_at,
                "season": entry.season_number.unwrap_or(1),
                "number": entry.episode_number.unwrap_or(1),
            });
            if !ids.as_object().map(|m| m.is_empty()).unwrap_or(true) {
                obj["ids"] = ids;
            }
            episodes.push(obj);
        } else {
            let mut obj = json!({
                "title": entry.item_name,
                "watched_at": watched_at,
            });
            if !ids.as_object().map(|m| m.is_empty()).unwrap_or(true) {
                obj["ids"] = ids;
            }
            movies.push(obj);
        }
    }

    let pushed_movies = movies.len();
    let pushed_episodes = episodes.len();
    let base = trakt_base_url(&trakt_cfg);
    let client = build_trakt_client()?;
    let resp = client
        .post(format!("{base}/sync/history"))
        .timeout(Duration::from_secs(20))
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json")
        .header("trakt-api-version", "2")
        .header("trakt-api-key", trakt_cfg.client_id.trim())
        .header(AUTHORIZATION, format!("Bearer {}", trakt_cfg.access_token.trim()))
        .json(&json!({
            "movies": movies,
            "episodes": episodes,
        }))
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("Trakt 历史同步失败: {e}"), &[]))?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let txt = resp.text().await.unwrap_or_default();
        return Err(redact_urls_and_sensitive(&format!(
            "Trakt 历史同步返回 HTTP {status}：{}",
            txt.chars().take(160).collect::<String>()
        ), &[]));
    }

    let now_ms = chrono::Utc::now().timestamp_millis();
    if let Ok(mut cfg) = store.inner.lock() {
        cfg.trakt_config.last_synced_at = now_ms;
        let _ = store.save_locked(&cfg);
    }

    Ok(TraktSyncHistoryResult {
        pushed_movies,
        pushed_episodes,
        last_synced_at: now_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn encrypted_backup_aes_gcm_roundtrip_and_wrong_passphrase_rejected() {
        let payload = FullBackupPayload {
            format: BACKUP_FORMAT_ENCRYPTED.into(),
            exported_at_ms: 1700000000000,
            servers: vec![ServerProfile {
                id: "s1".into(),
                name: "Test".into(),
                url: "http://127.0.0.1:8096".into(),
                backup_urls: vec![],
                username: "u".into(),
                user_id: "uid1".into(),
                access_token: "super_secret_emby_tok".into(),
                device_id: "dev1".into(),
                client_preset: "senplayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Win".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: "".into(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            }],
            active_server_id: Some("s1".into()),
            player_settings: PlayerSettings::default(),
            series_intro_skip: HashMap::new(),
            series_prefs: HashMap::new(),
            watch_history: vec![],
            subtitle_search_config: SubtitleSearchConfig {
                open_subtitles_api_key: "os_secret_123".into(),
                ..Default::default()
            },
            trakt_config: TraktConfig {
                client_id: "cid".into(),
                client_secret: "csec_secret_456".into(),
                access_token: "tatk_secret_789".into(),
                refresh_token: "trtk_secret_000".into(),
                ..Default::default()
            },
            webdav_config: WebDavConfig {
                password: "wd_secret_pass".into(),
                ..Default::default()
            },
        };

        let env = encrypt_backup_payload(&payload, "my-strong-passphrase").unwrap();
        let env_json = serde_json::to_string(&env).unwrap();
        for secret in [
            "super_secret_emby_tok",
            "os_secret_123",
            "csec_secret_456",
            "tatk_secret_789",
            "trtk_secret_000",
            "wd_secret_pass",
        ] {
            assert!(!env_json.contains(secret), "plaintext secret leaked in envelope");
        }
        assert_eq!(env.iterations, 210_000);
        assert_eq!(env.cipher, "aes-256-gcm");

        let decrypted = decrypt_backup_payload(&env, "my-strong-passphrase").unwrap();
        assert_eq!(decrypted.servers[0].access_token, "super_secret_emby_tok");
        assert_eq!(decrypted.trakt_config.refresh_token, "trtk_secret_000");

        let bad = decrypt_backup_payload(&env, "wrong-passphrase");
        assert!(bad.is_err());
    }

    #[test]
    fn redacted_backup_restore_preserves_existing_secrets() {
        let tmp = std::env::temp_dir().join(format!("nerv_restore_test_{}", Uuid::new_v4().simple()));
        let store = ConfigStore::load_from_dir(tmp.clone());
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers.push(ServerProfile {
                id: "s1".into(),
                name: "Old".into(),
                url: "http://127.0.0.1:8096".into(),
                backup_urls: vec![],
                username: "alice".into(),
                user_id: "uid-old".into(),
                access_token: "existing_tok_keep_me".into(),
                device_id: "dev1".into(),
                client_preset: "senplayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Win".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: "".into(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8".into(),
                last_connected_at: 0,
                last_watched_at: 0,
            });
            cfg.subtitle_search_config.open_subtitles_api_key = "keep_os_key".into();
            cfg.trakt_config.client_secret = "keep_trakt_secret".into();
            cfg.trakt_config.access_token = "keep_trakt_token".into();
            cfg.webdav_config.password = "keep_wd_pass".into();
            store.save_locked(&cfg).unwrap();
        }

        let redacted_backup = RedactedBackupPayload {
            format: BACKUP_FORMAT_REDACTED.into(),
            encrypted: false,
            exported_at_ms: 1700000000000,
            servers: vec![PublicServerProfile {
                id: "s1".into(),
                name: "Renamed Server".into(),
                url: "http://127.0.0.1:8096".into(),
                backup_urls: vec!["http://127.0.0.1:8097".into()],
                username: "alice".into(),
                user_id: "uid-old".into(),
                authenticated: true,
                device_id: "dev1".into(),
                client_preset: "senplayer".into(),
                client_name: "SenPlayer".into(),
                device_name: "Win".into(),
                client_version: "5.5.0".into(),
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: "".into(),
                allow_invalid_certs: false,
                disable_transcoding: true,
                server_version: "4.8".into(),
                last_connected_at: 100,
                last_watched_at: 200,
            }],
            active_server_id: Some("s1".into()),
            player_settings: PlayerSettings {
                auto_skip_intro: true,
                ..Default::default()
            },
            series_intro_skip: HashMap::new(),
            series_prefs: HashMap::new(),
            watch_history: vec![],
            subtitle_search_meta: PublicSubtitleSearchConfig {
                has_open_subtitles_api_key: true,
                open_subtitles_base_url: "https://api.opensubtitles.com/api/v1".into(),
                preferred_language: "chi".into(),
            },
            trakt_meta: PublicTraktStatus {
                connected: true,
                username: "alice".into(),
                client_id: "cid".into(),
                has_client_secret: true,
                api_base_url: "https://api.trakt.tv".into(),
                auto_scrobble: true,
                expires_at: 0,
                last_synced_at: 0,
            },
            webdav_meta: PublicWebDavConfig {
                url: "http://127.0.0.1:9900/dav".into(),
                username: "alice".into(),
                has_password: true,
                backup_path: "/nerv-cinema".into(),
                auto_sync_watch: true,
                last_backup_at: 0,
                last_sync_at: 0,
            },
        };

        let res = apply_redacted_backup_to_store(&store, redacted_backup).unwrap();
        assert_eq!(res.restored_servers, 1);
        let cfg = store.inner.lock().unwrap();
        assert_eq!(cfg.servers[0].name, "Renamed Server");
        assert_eq!(cfg.servers[0].access_token, "existing_tok_keep_me");
        assert_eq!(cfg.subtitle_search_config.open_subtitles_api_key, "keep_os_key");
        assert_eq!(cfg.trakt_config.client_secret, "keep_trakt_secret");
        assert_eq!(cfg.trakt_config.access_token, "keep_trakt_token");
        assert_eq!(cfg.webdav_config.password, "keep_wd_pass");
        assert!(cfg.player_settings.auto_skip_intro);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn propfind_xml_and_url_join_avoid_base_path_duplication() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <D:multistatus xmlns:D="DAV:">
          <D:response>
            <D:href>/dav/nerv-cinema/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/nerv-cinema/nerv-backup-20261228-120000.json</D:href>
            <D:propstat><D:prop><D:getcontentlength>1234</D:getcontentlength><D:getlastmodified>Mon, 28 Dec 2026 12:00:00 GMT</D:getlastmodified><D:resourcetype/></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/nerv-cinema/nerv-backup-20261228-120500.enc.json</D:href>
            <D:propstat><D:prop><D:getcontentlength>2345</D:getcontentlength><D:resourcetype/></D:prop></D:propstat>
          </D:response>
        </D:multistatus>"#;

        let base = "http://127.0.0.1:9900/dav";
        let entries = parse_propfind_entries(xml, "http://127.0.0.1:9900/dav/nerv-cinema/").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "nerv-backup-20261228-120500.enc.json");
        assert!(entries[0].encrypted);
        assert_eq!(entries[0].path, "/dav/nerv-cinema/nerv-backup-20261228-120500.enc.json");
        let resolved = resolve_webdav_href(base, &entries[0].path).unwrap();
        assert_eq!(
            resolved,
            "http://127.0.0.1:9900/dav/nerv-cinema/nerv-backup-20261228-120500.enc.json"
        );
    }

    #[test]
    fn watch_sync_merges_by_latest_timestamp() {
        let mut state = WatchSyncState::default();
        merge_watch_entry(
            &mut state,
            WatchSyncEntry {
                sync_key: "tmdb:550".into(),
                server_id: "s1".into(),
                server_name: "S1".into(),
                item_id: "m1".into(),
                item_name: "Fight Club".into(),
                series_name: None,
                season_number: None,
                episode_number: None,
                tmdb_id: Some("550".into()),
                imdb_id: None,
                position_ticks: 1000,
                played: false,
                last_watched_at_ms: 1000,
                device_id: "d1".into(),
                device_name: "PC".into(),
            },
        );
        merge_watch_entry(
            &mut state,
            WatchSyncEntry {
                sync_key: "tmdb:550".into(),
                server_id: "s2".into(),
                server_name: "S2".into(),
                item_id: "m2".into(),
                item_name: "Fight Club".into(),
                series_name: None,
                season_number: None,
                episode_number: None,
                tmdb_id: Some("550".into()),
                imdb_id: None,
                position_ticks: 5000,
                played: true,
                last_watched_at_ms: 900,
                device_id: "d2".into(),
                device_name: "TV".into(),
            },
        );
        assert_eq!(state.entries["tmdb:550"].position_ticks, 1000);
        merge_watch_entry(
            &mut state,
            WatchSyncEntry {
                sync_key: "tmdb:550".into(),
                server_id: "s2".into(),
                server_name: "S2".into(),
                item_id: "m2".into(),
                item_name: "Fight Club".into(),
                series_name: None,
                season_number: None,
                episode_number: None,
                tmdb_id: Some("550".into()),
                imdb_id: None,
                position_ticks: 9000,
                played: true,
                last_watched_at_ms: 2000,
                device_id: "d2".into(),
                device_name: "TV".into(),
            },
        );
        assert_eq!(state.entries["tmdb:550"].position_ticks, 9000);
        assert!(state.entries["tmdb:550"].played);
    }

    #[test]
    fn backup_restore_clamps_out_of_range_player_settings() {
        let tmp = std::env::temp_dir().join(format!("nerv_clamp_restore_{}", Uuid::new_v4().simple()));
        let store = ConfigStore::load_from_dir(tmp.clone());

        let extreme = PlayerSettings {
            poster_cache_max_mb: 1,
            sync_throttle_ms: 10,
            multi_range_concurrency: 99,
            seek_preview_debounce_ms: 99999,
            ..Default::default()
        };
        let full = FullBackupPayload {
            format: BACKUP_FORMAT_ENCRYPTED.into(),
            exported_at_ms: 1,
            servers: vec![],
            active_server_id: None,
            player_settings: extreme,
            series_intro_skip: HashMap::new(),
            series_prefs: HashMap::new(),
            watch_history: vec![],
            subtitle_search_config: SubtitleSearchConfig::default(),
            trakt_config: TraktConfig::default(),
            webdav_config: WebDavConfig::default(),
        };
        apply_full_backup_to_store(&store, full).unwrap();
        let cfg = store.inner.lock().unwrap();
        assert_eq!(cfg.player_settings.poster_cache_max_mb, 64);
        assert_eq!(cfg.player_settings.sync_throttle_ms, 400);
        assert_eq!(cfg.player_settings.multi_range_concurrency, 4);
        assert_eq!(cfg.player_settings.seek_preview_debounce_ms, 1000);
        let _ = fs::remove_dir_all(&tmp);
    }
}
