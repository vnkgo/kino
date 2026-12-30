use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use kino_lib::core::db::CatalogDb;
use kino_lib::core::emby::{
    authenticate_by_name, federated_favorites, federated_home, federated_search,
    fetch_cached_image_with_db, get_home_bundle_and_persist, get_item_detail, get_items,
    get_media_segments, get_person, get_playback_plan, preload_next_episode, probe_server_info,
    redact_sensitive, search_other_sources, test_server_lines, ImageCache, LibraryQuery,
    NextEpisodePreloadCache, OtherSourcesQuery,
};
use kino_lib::core::http_pool::{HttpPool, RedirectMode};
use kino_lib::core::local_media::inspect_local_media_path;
use kino_lib::core::mpv_engine::{
    clear_disk_cache, compute_secondary_sub_scale, get_disk_cache_stats, resolve_clean_sub_font,
    MpvEngine, MpvEventCallback, MpvLaunchContext, MpvPlayRequest, MpvStateSnapshot,
    SecondarySubRequest, SubtitleStyleRequest, TrackSelectionSpec,
};
use kino_lib::core::store::{
    ConfigStore, NativeUiPrefs, PlayerSettings, PublicServerProfile, PublicSubtitleSearchConfig,
    PublicTraktStatus, PublicWebDavConfig, SeriesPlaybackPrefs, ServerProfile,
    SubtitleSearchConfig,
};
use kino_lib::core::emby::SharedImageCache;
use kino_lib::core::stream_proxy::{
    ProxyRegisterRequest, StreamProxyManager, CHUNK_SIZE,
};
use kino_lib::core::subtitles::{
    download_remote_subtitle, search_remote_subtitles, SubtitleDownloadRequest,
    SubtitleSearchRequest,
};
use kino_lib::core::sync::{
    record_watch_progress, sync_watch_history, trakt_poll_device_auth, trakt_scrobble,
    trakt_start_device_auth, trakt_sync_history, webdav_backup, webdav_list_backups,
    webdav_restore, webdav_test, RecordWatchProgressInput, TraktScrobbleRequest,
};
use kino_lib::core::thumbnails::{PrepareSeekPreviewRequest, ThumbnailManager};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use uuid::Uuid;

const MOCK_USER_ID: &str = "user-tester-01";
const MOCK_TOKEN_A: &str = "mock-token-uhd-cinema-001";
const MOCK_TOKEN_B: &str = "mock-token-anime-hub-002";
const MOCK_OS_API_KEY: &str = "mock-os-api-key-001";
const MOCK_DAV_USER: &str = "davuser";
const MOCK_DAV_PASS: &str = "mock-dav-password";
const MOCK_TRAKT_CID: &str = "mock-trakt-client-id";
const MOCK_TRAKT_SECRET: &str = "mock-trakt-client-secret";
const MOCK_TRAKT_ACCESS: &str = "mock-trakt-access-token-001";
const MOCK_TRAKT_REFRESH: &str = "mock-trakt-refresh-token-001";

struct MockCluster {
    child: Child,
    server_a_url: String,
    server_b_url: String,
    cdn_url: String,
    services_url: String,
    open_subtitles_url: String,
    webdav_url: String,
    trakt_url: String,
    fixtures_dir: PathBuf,
}

impl Drop for MockCluster {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn start_mock_cluster_with_libs(server_a_libs: u32) -> MockCluster {
    static START_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let root = repo_root();
    let script = root.join("tests").join("mock-emby").join("server.mjs");
    let libs_arg = format!("--server-a-libs={server_a_libs}");
    let mut cmd = Command::new("node");
    cmd.arg(&script)
        .args([
            "--port-a=0",
            "--port-b=0",
            "--cdn-port=0",
            "--ddp-port=0",
            "--services-port=0",
            &libs_arg,
        ])
        .current_dir(&root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    let mut child = cmd.spawn().expect("failed to spawn node mock-emby server");
    let stdout = child.stdout.take().expect("mock server stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .expect("failed to read mock server startup JSON");

    let info: Value =
        serde_json::from_str(line.trim()).expect("invalid JSON from mock-emby/server.mjs");
    MockCluster {
        child,
        server_a_url: info["serverAUrl"].as_str().unwrap().to_string(),
        server_b_url: info["serverBUrl"].as_str().unwrap().to_string(),
        cdn_url: info["cdnUrl"].as_str().unwrap().to_string(),
        services_url: info["servicesUrl"].as_str().unwrap().to_string(),
        open_subtitles_url: info["openSubtitlesUrl"].as_str().unwrap().to_string(),
        webdav_url: info["webdavUrl"].as_str().unwrap().to_string(),
        trakt_url: info["traktUrl"].as_str().unwrap().to_string(),
        fixtures_dir: PathBuf::from(info["fixturesDir"].as_str().unwrap()),
    }
}

fn start_mock_cluster() -> MockCluster {
    start_mock_cluster_with_libs(0)
}

fn make_profile(id: &str, name: &str, url: &str, backup_urls: Vec<String>, token: &str) -> ServerProfile {
    ServerProfile {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        backup_urls,
        username: "tester".into(),
        user_id: MOCK_USER_ID.into(),
        access_token: token.into(),
        device_id: format!("dev-{id}"),
        client_preset: "senplayer".into(),
        client_name: "SenPlayer".into(),
        device_name: "Windows Desktop".into(),
        client_version: "5.5.0".into(),
        user_agent: "SenPlayer/5.5.0".into(),
        proxy_url: String::new(),
        allow_invalid_certs: false,
        disable_transcoding: true,
        server_version: "4.8.10.0".into(),
        last_connected_at: 0,
        last_watched_at: 0,
    }
}

#[test]
fn redact_sensitive_covers_all_secret_fields() {
    let sample = concat!(
        r#"GET http://127.0.0.1/emby/Videos/1/stream.mkv?api_key=abc123secret&X-Emby-Token=tok999 "#,
        r#"Token="bearer_secret" {"password":"p1","accessToken":"atk_secret","Pw":"p2","#,
        r#""clientSecret":"cs_secret","refreshToken":"rt_secret","webdavPassword":"wd_secret","openSubtitlesApiKey":"os_secret"} "#,
        r#"Authorization: Bearer trakt_bearer_tok Authorization: Basic dXNlcjpwYXNz Api-Key: os_hdr_key X-Api-Key=xapi_val trakt-api-key: trakt_hdr_val"#
    );
    let out = redact_sensitive(sample);
    for secret in [
        "abc123secret",
        "tok999",
        "bearer_secret",
        "p1",
        "atk_secret",
        "p2",
        "cs_secret",
        "rt_secret",
        "wd_secret",
        "os_secret",
        "trakt_bearer_tok",
        "dXNlcjpwYXNz",
        "os_hdr_key",
        "xapi_val",
        "trakt_hdr_val",
    ] {
        assert!(!out.contains(secret), "secret '{secret}' leaked in: {out}");
    }
    assert!(out.contains("Authorization: Bearer ***"), "out={out}");
    assert!(out.contains("Authorization: Basic ***"), "out={out}");
}

#[test]
fn config_store_env_dir_isolation_and_native_ui_prefs_separation() {
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tmp = std::env::temp_dir().join(format!("nerv_native_cfg_test_{}", Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    std::env::set_var("NERV_CINEMA_CONFIG_DIR", &tmp);
    {
        let store = ConfigStore::load();
        let mut cfg = store.inner.lock().unwrap();
        cfg.series_prefs.insert(
            "ser-b-01".into(),
            SeriesPlaybackPrefs {
                intro_skip_sec: Some(85),
                outro_skip_sec: Some(90),
                preferred_audio_lang: Some("jpn".into()),
                preferred_audio_title: Some("Japanese AAC 2.0".into()),
                preferred_sub_lang: Some("chi".into()),
                preferred_sub_title: Some("内嵌繁简特效 ASS".into()),
                sub_disabled: Some(false),
            },
        );
        store.save_locked(&cfg).unwrap();

        let prefs = NativeUiPrefs {
            ui_lang: "en".into(),
            theme: "light".into(),
            sidebar_mode: "pinned".into(),
            topbar_collapsed: true,
        };
        store.save_native_ui_prefs(&prefs).unwrap();
    }

    // Verify config.json remains 100% Tauri-compatible (NO native-only fields!)
    let config_raw = std::fs::read_to_string(tmp.join("config.json")).unwrap();
    let config_val: Value = serde_json::from_str(&config_raw).unwrap();
    assert!(config_val.get("uiLang").is_none() && config_val.get("ui_lang").is_none());
    assert!(config_val.get("sidebarMode").is_none() && config_val.get("sidebar_mode").is_none());
    assert!(config_val.get("topbarCollapsed").is_none() && config_val.get("topbar_collapsed").is_none());

    // Verify native_ui_prefs.json persists separately
    let prefs_raw = std::fs::read_to_string(tmp.join("native_ui_prefs.json")).unwrap();
    let prefs_loaded: NativeUiPrefs = serde_json::from_str(&prefs_raw).unwrap();
    assert_eq!(prefs_loaded.ui_lang, "en");
    assert_eq!(prefs_loaded.theme, "light");
    assert_eq!(prefs_loaded.sidebar_mode, "pinned");
    assert!(prefs_loaded.topbar_collapsed);

    let reloaded = ConfigStore::load();
    {
        let cfg = reloaded.inner.lock().unwrap();
        let prefs = cfg.series_prefs.get("ser-b-01").expect("series_prefs persisted");
        assert_eq!(prefs.intro_skip_sec, Some(85));
        assert_eq!(prefs.preferred_audio_lang.as_deref(), Some("jpn"));
    }
    let reloaded_ui = reloaded.load_native_ui_prefs();
    assert_eq!(reloaded_ui.ui_lang, "en");
    assert_eq!(reloaded_ui.theme, "light");

    std::env::remove_var("NERV_CINEMA_CONFIG_DIR");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn catalog_db_sqlite_wal_swr_offline_and_poster_lru_cache() {
    let cluster = start_mock_cluster_with_libs(18);
    let tmp = std::env::temp_dir().join(format!("nerv_native_db_test_{}", Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let db = Arc::new(CatalogDb::open(&tmp).expect("CatalogDb::open"));
    assert_eq!(db.journal_mode().unwrap().to_lowercase(), "wal");

    let store = ConfigStore::load_from_dir(tmp.clone());
    let srv_b = make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B);
    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.servers.push(srv_b.clone());
        store.save_locked(&cfg).unwrap();
    }

    // Online fetch + persist -> populates views_cache, home_snapshots, media_items
    let home_bundle = get_home_bundle_and_persist(&srv_b, &db)
        .await
        .expect("get_home_bundle_and_persist");
    assert!(home_bundle["views"].as_array().unwrap().len() >= 18);

    // SWR cold read from SQLite (works even if server is stopped/offline)
    let cached_home = db
        .get_home_cached("srv-b")
        .expect("get_home_cached")
        .expect("cached home must exist");
    assert!(cached_home.from_cache);
    assert!(cached_home.bundle["views"].as_array().unwrap().len() >= 18);

    // Fetch library items & persist into media_items / library_items
    let items_res = get_items(
        &srv_b,
        &LibraryQuery {
            parent_id: Some("lib-b-anime".into()),
            limit: Some(50),
            ..Default::default()
        },
    )
    .await
    .expect("get_items");
    let items_arr = items_res["Items"].as_array().unwrap();
    db.upsert_media_items("srv-b", "lib-b-anime", items_arr)
        .expect("upsert_media_items");

    // Offline query filtering (favorites + genre + sort)
    let offline_favs = db
        .query_items_cached(
            "srv-b",
            &LibraryQuery {
                parent_id: Some("lib-b-anime".into()),
                filters: Some("IsFavorite".into()),
                ..Default::default()
            },
        )
        .expect("query_items_cached favorites");
    assert!(offline_favs.from_cache);
    assert!(offline_favs.items.iter().any(|it| it["Id"] == "ser-b-01"));

    // Poster LRU disk cache
    let img_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::default()));
    let (ctype1, bytes1) = fetch_cached_image_with_db(
        &store,
        &img_cache,
        Some(&db),
        "srv-b",
        "ser-b-01",
        "Primary",
        "maxWidth=320&tag=tag-ser-b-01",
    )
    .await
    .expect("fetch_cached_image_with_db");
    assert_eq!(ctype1, "image/png");
    assert!(bytes1.starts_with(b"\x89PNG"));

    let stats = db.get_poster_cache_stats(256).expect("poster cache stats");
    assert!(stats.file_count >= 1);
    assert!(stats.used_bytes >= bytes1.len() as u64);

    let cleared = db.clear_poster_cache(256).expect("clear_poster_cache");
    assert_eq!(cleared.file_count, 0);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn http_pool_reuse_semaphore_and_concurrent_poster_fetch() {
    let cluster = start_mock_cluster_with_libs(18);
    let http = reqwest::Client::new();
    let tmp = std::env::temp_dir().join(format!("nerv_native_pool_test_{}", Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let pool = HttpPool::default();
    let store = Arc::new(ConfigStore::load_from_dir(tmp.clone()));
    let srv_a = make_profile("srv-a", "UHD 影院", &cluster.server_a_url, vec![], MOCK_TOKEN_A);
    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.servers.push(srv_a.clone());
        store.save_locked(&cfg).unwrap();
    }

    // 1. Client pooling reuse for identical profile & redirect policy
    let c1 = pool.client_for_server(&srv_a, RedirectMode::Default).unwrap();
    let c2 = pool.client_for_server(&srv_a, RedirectMode::Default).unwrap();
    // Different redirect mode gets distinct cached client
    let c_no_redir = pool.client_for_server(&srv_a, RedirectMode::None).unwrap();

    // Verify both c1 and c2 work and share the pool, and invalidation drops cached entries cleanly
    let info1 = c1
        .get(format!("{}/System/Info/Public", cluster.server_a_url))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let info2 = c2
        .get(format!("{}/System/Info/Public", cluster.server_a_url))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert_eq!(info1["ServerName"], "UHD 影院");
    assert_eq!(info2["ServerName"], "UHD 影院");

    // RedirectMode::None must NOT follow 302
    let r302 = c_no_redir
        .get(format!(
            "{}/emby/Videos/mov-a-4k-01/stream.mkv?Static=true&MediaSourceId=ms-a-4k-hdr&api_key={}",
            cluster.server_a_url, MOCK_TOKEN_A
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r302.status().as_u16(), 302);

    pool.invalidate_server("srv-a");

    // 2. Per-server image semaphore bounded concurrency (8..=12 permits)
    let sem = pool.image_semaphore("srv-a");
    let initial_permits = sem.available_permits();
    assert!(
        (8..=12).contains(&initial_permits),
        "expected per-server image semaphore permits in 8..=12, got {initial_permits}"
    );

    // 3. Concurrent poster downloads (18 library covers) + second pass hits L1/L2 cache with 0 API calls
    let db = Arc::new(CatalogDb::open(&tmp).unwrap());
    let img_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::default()));
    let views = kino_lib::core::emby::get_views(&srv_a).await.unwrap();
    let view_ids: Vec<String> = views["Items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["Id"].as_str().map(String::from))
        .collect();
    assert!(view_ids.len() >= 18, "expected >= 18 libraries on Server A");

    let mut handles = Vec::new();
    for vid in &view_ids {
        let store_c = store.clone();
        let cache_c = img_cache.clone();
        let db_c = db.clone();
        let vid_c = vid.clone();
        handles.push(tokio::spawn(async move {
            fetch_cached_image_with_db(&store_c, &cache_c, Some(&db_c), "srv-a", &vid_c, "Primary", "maxWidth=320").await
        }));
    }
    for h in handles {
        let (ctype, bytes) = h.await.unwrap().expect("concurrent poster fetch");
        assert_eq!(ctype, "image/png");
        assert!(bytes.starts_with(b"\x89PNG"));
    }

    let stats_before: Value = http
        .get(format!("{}/__mock/stats", cluster.server_a_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let api_before = stats_before["apiCalls"].as_u64().unwrap();

    // Second fetch for all 18 library covers must hit RAM/Disk cache with 0 server API calls
    for vid in &view_ids {
        let (_, bytes) = fetch_cached_image_with_db(&store, &img_cache, Some(&db), "srv-a", vid, "Primary", "maxWidth=320")
            .await
            .unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
    }

    let stats_after: Value = http
        .get(format!("{}/__mock/stats", cluster.server_a_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        stats_after["apiCalls"].as_u64().unwrap(),
        api_before + 1, // only the /__mock/stats query
        "expected cached images to skip network requests"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn mock_emby_302_failover_federated_and_real_mpv_e2e() {
    let cluster = start_mock_cluster();
    let http = reqwest::Client::new();

    let srv_a = make_profile("srv-a", "UHD 影院", &cluster.server_a_url, vec![], MOCK_TOKEN_A);
    let srv_b = make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B);

    // 0. AuthenticateByName (401 invalid password vs 200 valid password)
    assert!(authenticate_by_name(&srv_a, "tester", "wrong-pass").await.is_err());
    let auth_ok = authenticate_by_name(&srv_a, "tester", "mock-pass")
        .await
        .expect("valid auth");
    assert_eq!(auth_ok.access_token, MOCK_TOKEN_A);

    // 1. BoxSet, Person, MediaSegments
    let boxes = get_items(
        &srv_a,
        &LibraryQuery {
            include_item_types: Some("BoxSet".into()),
            ..Default::default()
        },
    )
    .await
    .expect("BoxSet query");
    assert_eq!(boxes["Items"][0]["Id"], "box-a-01");

    let person_bundle = get_person(&srv_b, "person-b-dir")
        .await
        .expect("get_person");
    assert_eq!(person_bundle.person["Name"], "庵野秀明");
    assert!(!person_bundle.items.is_empty());

    let segs = get_media_segments(&srv_b, "ep-b-01")
        .await
        .expect("get_media_segments");
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].segment_type, "Intro");
    assert!((segs[0].end_seconds - 3.0).abs() < 1e-6);

    // 2. Federated Vision (Home, Search, Favorites)
    let servers = vec![srv_a.clone(), srv_b.clone()];
    let fed_home = federated_home(&servers).await;
    assert!(fed_home.errors.is_empty(), "errors={:?}", fed_home.errors);
    assert!(fed_home.resume.iter().any(|x| x.server_id == "srv-a"));
    assert!(fed_home.resume.iter().any(|x| x.server_id == "srv-b"));
    assert!(fed_home.next_up.iter().any(|x| x.item["Id"] == "ep-b-02"));

    let fed_search = federated_search(&servers, "银翼杀手", 10).await;
    assert!(fed_search.iter().any(|x| x.item["Id"] == "mov-a-4k-01"));

    let fed_favs = federated_favorites(&servers, 10).await;
    assert!(fed_favs.iter().any(|x| x.server_id == "srv-a"));
    assert!(fed_favs.iter().any(|x| x.server_id == "srv-b"));

    // 3. Failover on 5xx vs NO failover on 401
    let failover_profile = make_profile(
        "srv-fail",
        "Failover Test",
        &cluster.server_a_url,
        vec![cluster.server_b_url.clone()],
        MOCK_TOKEN_A,
    );

    http.post(format!("{}/__mock/fault", cluster.server_a_url))
        .json(&json!({ "status": 503, "remaining": 1 }))
        .send()
        .await
        .unwrap();
    let info_after_503 = probe_server_info(&failover_profile)
        .await
        .expect("503 should fail over to backup URL");
    assert_eq!(info_after_503.server_name, "Anime 动漫服");

    http.post(format!("{}/__mock/fault", cluster.server_a_url))
        .json(&json!({ "status": 401, "remaining": 1 }))
        .send()
        .await
        .unwrap();
    let err_401 = probe_server_info(&failover_profile)
        .await
        .expect_err("401 must NOT fail over to backup URL");
    assert!(err_401.contains("401"), "unexpected 401 error: {err_401}");

    // 4. HTTP 302 pre-resolution + header stripping
    let plan = get_playback_plan(&srv_b, "ep-b-01", Some("ms-b-4k"), 0)
        .await
        .expect("get_playback_plan");
    let src = &plan.sources[0];
    assert!(src.resolved_headers_stripped, "expected 302 to strip Emby auth headers");
    assert!(
        src.stream_url.starts_with(&cluster.cdn_url),
        "expected resolved CDN URL, got {}",
        src.stream_url
    );

    // 5. Real bundled mpv.exe playing resolved CDN stream + Anime4K + EQ/Zoom/Rotate + Screenshot + External Sub
    let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
    let shaders_dir = MpvEngine::find_shaders_dir();
    let engine = MpvEngine::default();
    let settings = PlayerSettings::default();
    let req = MpvPlayRequest {
        url: src.stream_url.clone(),
        title: "EVA Ep01 Mock 302".into(),
        start_seconds: 0.0,
        embedded: false,
        external_subtitles: src.external_subtitles.clone(),
        resolved_headers_stripped: src.resolved_headers_stripped,
        anime4k_preset: Some("mode_a".into()),
        tone_mapping: Some("bt.2446a".into()),
        aspect_mode: Some("auto".into()),
        video_zoom: Some(0.2),
        video_rotate: Some(90),
        sub_font_size: Some(55),
        sub_pos: Some(96),
        brightness: Some(10),
        contrast: Some(5),
        saturation: Some(5),
        gamma: Some(5),
        ..Default::default()
    };

    engine
        .start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin,
                shaders_dir,
                parent_hwnd: None,
                video_hwnd: None,
                headless: false,
                event_bus: None,
                event_sink: None,
            },
            Some(&srv_b),
            &settings,
            req,
        )
        .await
        .expect("mpv start_and_play_with_context");

    let mut loaded_ok = false;
    for _ in 0..100 {
        let st = engine.get_state();
        if st.running
            && st.duration > 5.0
            && !st.chapter_list.is_empty()
            && st.video_width > 0
            && st.time_pos > 0.05
        {
            loaded_ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    assert!(loaded_ok, "MPV failed to load mock CDN stream and render initial frame");

    engine.set_anime4k("mode_ca").expect("set_anime4k mode_ca");
    engine.set_anime4k("off").expect("set_anime4k off");

    let srt_path = cluster.fixtures_dir.join("external_zh.srt");
    engine
        .add_subtitle(srt_path.to_str().unwrap())
        .expect("add_subtitle external_zh.srt");

    // Allow MPV VO to settle after Anime4K shader toggle and subtitle load before screenshot.
    tokio::time::sleep(Duration::from_millis(300)).await;

    let shot_path = engine.screenshot().expect("mpv screenshot command");
    let mut shot_len = 0u64;
    for attempt in 0..40 {
        if let Ok(meta) = std::fs::metadata(&shot_path) {
            if meta.len() > 0 {
                shot_len = meta.len();
                break;
            }
        }
        if attempt > 0 && attempt % 5 == 0 {
            let _ = engine.screenshot_to_path(std::path::Path::new(&shot_path));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let st_diag = engine.get_state();
    assert!(
        shot_len > 0,
        "expected screenshot PNG > 0 bytes at {shot_path} (running={}, vo_size={}x{}, time_pos={:.2}, fps={:.1})",
        st_diag.running,
        st_diag.video_width,
        st_diag.video_height,
        st_diag.time_pos,
        st_diag.video_fps
    );
    let _ = std::fs::remove_file(&shot_path);

    engine.stop_with_bus(None, None);
    assert!(!engine.get_state().running);

    let stats: Value = http
        .get(format!("{}/__mock/stats", cluster.server_b_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(stats["redirects"].as_u64().unwrap_or(0) >= 1);
    assert!(stats["cdn"]["cdnHits"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(stats["cdn"]["cdnRejectedAuthLeak"].as_u64().unwrap_or(0), 0);
}

#[tokio::test]
async fn other_sources_routing_detail_seasons_and_preload_cache_e2e() {
    let cluster = start_mock_cluster();
    let http = reqwest::Client::new();

    let srv_a = make_profile(
        "srv-a",
        "UHD 影院",
        &cluster.server_a_url,
        vec![cluster.server_b_url.clone()],
        MOCK_TOKEN_A,
    );
    let srv_b = make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B);
    let servers = vec![srv_a.clone(), srv_b.clone()];

    let ep_detail = get_item_detail(&srv_b, "ep-b-01")
        .await
        .expect("get_item_detail for Episode");
    let seasons = ep_detail["seasons"].as_array().expect("seasons array");
    assert!(!seasons.is_empty(), "Episode detail must populate seasons");

    let mut mov_pids = std::collections::HashMap::new();
    mov_pids.insert("Tmdb".to_string(), "335984".to_string());
    mov_pids.insert("Imdb".to_string(), "tt1856101".to_string());
    let mov_matches = search_other_sources(
        &servers,
        OtherSourcesQuery {
            exclude_server_id: Some("srv-a".into()),
            item_id: Some("mov-a-4k-01".into()),
            title: "银翼杀手 2049：4K 典藏版".into(),
            original_title: Some("Blade Runner 2049 (Mock UHD)".into()),
            year: Some(2017),
            item_type: Some("Movie".into()),
            series_name: None,
            parent_index_number: None,
            index_number: None,
            provider_ids: Some(mov_pids),
        },
    )
    .await;
    assert!(mov_matches
        .iter()
        .any(|m| m.server_id == "srv-b" && m.match_reason == "provider_id" && !m.sources.is_empty()));

    let mut ep_pids = std::collections::HashMap::new();
    ep_pids.insert("Tvdb".to_string(), "11001".to_string());
    let ep_matches = search_other_sources(
        &servers,
        OtherSourcesQuery {
            exclude_server_id: Some("srv-b".into()),
            item_id: Some("ep-b-01".into()),
            title: "初号机出击".into(),
            original_title: None,
            year: Some(2024),
            item_type: Some("Episode".into()),
            series_name: Some("新世纪福音战士：终极测试篇".into()),
            parent_index_number: Some(1),
            index_number: Some(1),
            provider_ids: Some(ep_pids),
        },
    )
    .await;
    assert!(ep_matches
        .iter()
        .any(|m| m.server_id == "srv-a" && m.item["Id"] == "ep-a-eva-01" && !m.sources.is_empty()));

    let line_results = test_server_lines(&srv_a).await.expect("test_server_lines");
    assert_eq!(line_results.len(), 2);
    assert!(line_results.iter().all(|r| r.ok));

    let cache = NextEpisodePreloadCache::default();
    let pre = preload_next_episode(&cache, &srv_b, "ep-b-02")
        .await
        .expect("preload_next_episode");
    assert!(pre.cached);
    assert!(pre.media_source_count >= 1);

    let stats_before: Value = http
        .get(format!("{}/__mock/stats", cluster.server_b_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let api_calls_before = stats_before["apiCalls"].as_u64().unwrap();

    assert!(cache.get_plan("srv-b", &srv_b.url, "ep-b-02", None).is_some());
    assert_eq!(cache.get_segments("srv-b", &srv_b.url, "ep-b-02").unwrap().len(), 2);

    let stats_after: Value = http
        .get(format!("{}/__mock/stats", cluster.server_b_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats_after["apiCalls"].as_u64().unwrap(), api_calls_before + 1);

    cache.invalidate_server("srv-b");
    assert!(cache.get_plan("srv-b", &srv_b.url, "ep-b-02", None).is_none());
}

#[tokio::test]
async fn stream_proxy_multi_range_seek_abort_and_origin_protection_e2e() {
    let cluster = start_mock_cluster();
    let http = reqwest::Client::new();
    let proxy = StreamProxyManager::default();

    // 1. Cross-origin 302 CDN -> multi-range active (2..=4 workers)
    let cdn_target = format!("{}/cdn/anime_ep01.mkv?sig=mock-valid", cluster.cdn_url);
    let reg_cdn = proxy
        .register_session(ProxyRegisterRequest {
            target_url: cdn_target,
            origin_server_url: Some(cluster.server_b_url.clone()),
            resolved_headers_stripped: true,
            emby_headers: vec![("X-Emby-Token".into(), MOCK_TOKEN_B.into())],
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            requested_concurrency: 3,
            external_subtitles: vec![],
        })
        .await
        .expect("register_session cdn_multi");

    assert_eq!(reg_cdn.origin_mode, "cdn_multi_range");
    assert!(reg_cdn.effective_concurrency >= 2);

    // Sequential initial Range read
    let head_res = http
        .get(&reg_cdn.stream_url)
        .header("Range", "bytes=0-1023")
        .send()
        .await
        .unwrap();
    assert_eq!(head_res.status().as_u16(), 206);
    assert_eq!(head_res.bytes().await.unwrap().len(), 1024);

    // Jump far forward (> ring window) to trigger Seek epoch cancellation
    let stats_pre = proxy.get_stats();
    if stats_pre.total_bytes > CHUNK_SIZE * 2 {
        let seek_off = stats_pre.total_bytes.saturating_sub(4096);
        let seek_res = http
            .get(&reg_cdn.stream_url)
            .header("Range", format!("bytes={seek_off}-{}", stats_pre.total_bytes - 1))
            .send()
            .await
            .unwrap();
        assert_eq!(seek_res.status().as_u16(), 206);
        let _ = seek_res.bytes().await.unwrap();
    }

    let stats_cdn = proxy.get_stats();
    assert!(stats_cdn.active);
    assert!(stats_cdn.bytes_downloaded > 0);
    assert_eq!(
        http.get(format!("{}/__mock/stats", cluster.cdn_url))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()["cdnRejectedAuthLeak"]
            .as_u64()
            .unwrap(),
        0
    );

    proxy.stop_session().await;

    // 2. Origin direct (same-origin Range endpoint without 302 redirect) -> forced single connection protection (effective_concurrency == 1)
    let same_origin_target = format!("{}/cdn/anime_ep01.mkv?sig=mock-valid", cluster.cdn_url);
    let reg_origin = proxy
        .register_session(ProxyRegisterRequest {
            target_url: same_origin_target,
            origin_server_url: Some(cluster.cdn_url.clone()),
            resolved_headers_stripped: false,
            emby_headers: vec![],
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            requested_concurrency: 4,
            external_subtitles: vec![],
        })
        .await
        .expect("register_session origin_single_fallback");

    assert_eq!(reg_origin.origin_mode, "origin_single_fallback");
    assert_eq!(reg_origin.effective_concurrency, 1);
    proxy.stop_session().await;
}

#[tokio::test]
async fn thumbnails_trickplay_bif_and_range_extraction_e2e() {
    let cluster = start_mock_cluster();
    let tmp = std::env::temp_dir().join(format!("nerv_native_thumbs_{}", Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let mgr = ThumbnailManager::with_config_dir(tmp.clone());
    let port = mgr.ensure_started().await.expect("ThumbnailManager::ensure_started");
    assert!(port > 0);

    let store = ConfigStore::load_from_dir(tmp.clone());
    let srv_a = make_profile("srv-a", "UHD 影院", &cluster.server_a_url, vec![], MOCK_TOKEN_A);
    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.servers.push(srv_a.clone());
        cfg.player_settings.seek_preview_debounce_ms = 300;
        store.save_locked(&cfg).unwrap();
    }
    let detail_tp = get_item_detail(&srv_a, "mov-a-4k-01").await.unwrap();

    // 1. Trickplay sprite plan + thumbnail coordinates
    let plan_tp = mgr
        .prepare_seek_preview(
            &store,
            PrepareSeekPreviewRequest {
                server_id: Some("srv-a".into()),
                item_id: Some("mov-a-4k-01".into()),
                media_source_id: Some("ms-a-4k-hdr".into()),
                stream_url: Some(format!("{}/cdn/anime_ep01.mkv?sig=mock-valid", cluster.cdn_url)),
                duration_sec: Some(12.0),
                resolved_headers_stripped: Some(true),
                trickplay: detail_tp["item"].get("Trickplay").cloned(),
                bluray_device: None,
            },
        )
        .await
        .expect("prepare Trickplay");
    assert_eq!(plan_tp.mode, "trickplay");

    let frame_tp = mgr
        .get_seek_thumbnail(None, &plan_tp.session_key, 2.5)
        .await
        .expect("get_seek_thumbnail Trickplay");
    assert!(frame_tp.ready);
    assert_eq!(frame_tp.mode, "trickplay");
    assert!(frame_tp.crop_x.is_some() && frame_tp.crop_y.is_some());

    // 2. BIF binary index plan (mov-a-4k-02 has _hasBif: true and no Trickplay)
    let plan_bif = mgr
        .prepare_seek_preview(
            &store,
            PrepareSeekPreviewRequest {
                server_id: Some("srv-a".into()),
                item_id: Some("mov-a-4k-02".into()),
                media_source_id: Some("ms-a-gits-4k".into()),
                stream_url: Some(format!("{}/cdn/movie_4k_mock.mp4?sig=mock-valid", cluster.cdn_url)),
                duration_sec: Some(6.0),
                resolved_headers_stripped: Some(true),
                trickplay: None,
                bluray_device: None,
            },
        )
        .await
        .expect("prepare BIF");
    assert_eq!(plan_bif.mode, "bif");

    let frame_bif = mgr
        .get_seek_thumbnail(None, &plan_bif.session_key, 2.0)
        .await
        .expect("get_seek_thumbnail BIF");
    assert!(frame_bif.ready);
    assert_eq!(frame_bif.mode, "bif");

    // 3. Origin protection: origin-direct stream without Trickplay/BIF MUST disable Range extraction ("none")
    let plan_origin = mgr
        .prepare_seek_preview(
            &store,
            PrepareSeekPreviewRequest {
                server_id: Some("srv-a".into()),
                item_id: Some("ep-a-eva-01".into()),
                media_source_id: Some("ms-a-eva-uhd".into()),
                stream_url: Some(format!(
                    "{}/emby/Videos/ep-a-eva-01/stream.mkv?Static=true",
                    cluster.server_a_url
                )),
                duration_sec: Some(12.0),
                resolved_headers_stripped: Some(false),
                trickplay: None,
                bluray_device: None,
            },
        )
        .await
        .expect("prepare origin protection");
    assert_eq!(plan_origin.mode, "none");

    // 4. Cross-origin CDN stream without Trickplay/BIF -> "range_keyframe"
    let plan_range = mgr
        .prepare_seek_preview(
            &store,
            PrepareSeekPreviewRequest {
                server_id: Some("srv-a".into()),
                item_id: Some("ep-a-eva-01".into()),
                media_source_id: Some("ms-a-eva-uhd".into()),
                stream_url: Some(format!("{}/cdn/anime_ep01.mkv?sig=mock-valid", cluster.cdn_url)),
                duration_sec: Some(12.0),
                resolved_headers_stripped: Some(true),
                trickplay: None,
                bluray_device: None,
            },
        )
        .await
        .expect("prepare range_keyframe");
    assert_eq!(plan_range.mode, "range_keyframe");

    mgr.clear_all();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn subtitles_secondary_sub_and_disk_cache_e2e() {
    let cluster = start_mock_cluster();
    let http = reqwest::Client::new();
    let tmp = std::env::temp_dir().join(format!("nerv_native_sub_cache_{}", Uuid::new_v4().simple()));
    let user_cache_parent = tmp.join("user_cache_root");
    std::fs::create_dir_all(&user_cache_parent).unwrap();
    let unrelated_file = user_cache_parent.join("keep_my_movie.mkv");
    std::fs::write(&unrelated_file, b"do-not-delete").unwrap();

    let srv_b = make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B);
    let sub_cfg = SubtitleSearchConfig {
        open_subtitles_api_key: MOCK_OS_API_KEY.into(),
        open_subtitles_base_url: cluster.open_subtitles_url.clone(),
        preferred_language: "zh,zho,chi,en".into(),
    };

    let results = search_remote_subtitles(
        Some(&srv_b),
        &sub_cfg,
        &SubtitleSearchRequest {
            server_id: Some("srv-b".into()),
            item_id: Some("ep-b-01".into()),
            query: "EVA S01E01".into(),
            language: "zh".into(),
            provider: "all".into(),
            tmdb_id: Some("61932".into()),
            imdb_id: None,
            season: Some(1),
            episode: Some(1),
        },
    )
    .await
    .expect("search_remote_subtitles");
    assert!(results.iter().any(|r| r.provider == "emby"));
    assert!(results.iter().any(|r| r.provider == "opensubtitles"));

    let emby_sub = results.iter().find(|r| r.provider == "emby").unwrap();
    let dl_emby = download_remote_subtitle(
        &tmp,
        Some(&srv_b),
        &sub_cfg,
        &SubtitleDownloadRequest {
            server_id: Some("srv-b".into()),
            item_id: Some("ep-b-01".into()),
            provider: "emby".into(),
            subtitle_id: emby_sub.id.clone(),
            file_id: None,
            format: Some(emby_sub.format.clone()),
            file_name_hint: Some(emby_sub.name.clone()),
        },
    )
    .await
    .expect("download_remote_subtitle emby");
    assert!(Path::new(&dl_emby.local_path).is_file());

    let os_sub = results.iter().find(|r| r.provider == "opensubtitles").unwrap();
    let dl_os = download_remote_subtitle(
        &tmp,
        Some(&srv_b),
        &sub_cfg,
        &SubtitleDownloadRequest {
            server_id: Some("srv-b".into()),
            item_id: Some("ep-b-01".into()),
            provider: "opensubtitles".into(),
            subtitle_id: os_sub.id.clone(),
            file_id: os_sub.file_id,
            format: Some(os_sub.format.clone()),
            file_name_hint: Some(os_sub.name.clone()),
        },
    )
    .await
    .expect("download_remote_subtitle opensubtitles");
    assert!(Path::new(&dl_os.local_path).is_file());

    let svc_stats: Value = http
        .get(format!("{}/__mock/stats", cluster.services_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(svc_stats["openSubtitles"]["authFailures"].as_u64().unwrap(), 0);

    let emby_stats: Value = http
        .get(format!("{}/__mock/stats", cluster.server_b_url))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(emby_stats["cdn"]["cdnRejectedAuthLeak"].as_u64().unwrap(), 0);

    let plan = get_playback_plan(&srv_b, "ep-b-01", Some("ms-b-4k"), 0)
        .await
        .expect("get_playback_plan");
    let src = &plan.sources[0];

    let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
    let shaders_dir = MpvEngine::find_shaders_dir();
    let engine = MpvEngine::default();
    let settings = PlayerSettings {
        disk_cache_enabled: true,
        disk_cache_dir: user_cache_parent.to_string_lossy().to_string(),
        disk_cache_max_mb: 512,
        secondary_sub_enabled: true,
        secondary_sub_pos: 14,
        ..Default::default()
    };

    let req = MpvPlayRequest {
        url: src.stream_url.clone(),
        title: "EVA DualSub & DiskCache E2E".into(),
        start_seconds: 0.0,
        embedded: false,
        external_subtitles: src.external_subtitles.clone(),
        resolved_headers_stripped: src.resolved_headers_stripped,
        audio_selection: Some(TrackSelectionSpec {
            mode: "embedded".into(),
            ordinal: Some(1),
            ..Default::default()
        }),
        primary_sub_selection: Some(TrackSelectionSpec {
            mode: "embedded".into(),
            ordinal: Some(1),
            ..Default::default()
        }),
        secondary_sub_selection: Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some(dl_os.local_path.clone()),
            title: Some(dl_os.file_name.clone()),
            ..Default::default()
        }),
        secondary_sub_pos: Some(14),
        secondary_sub_visibility: Some(true),
        disk_cache_enabled: Some(true),
        disk_cache_dir: Some(user_cache_parent.to_string_lossy().to_string()),
        disk_cache_max_mb: Some(512),
        ..Default::default()
    };

    engine
        .start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin,
                shaders_dir,
                parent_hwnd: None,
                video_hwnd: None,
                headless: true,
                event_bus: None,
                event_sink: None,
            },
            Some(&srv_b),
            &settings,
            req,
        )
        .await
        .expect("mpv start with secondary sub and disk cache");

    let mut sec_ready = false;
    let mut primary_id: Option<i64> = None;
    for _ in 0..45 {
        let st = engine.get_state();
        primary_id = st
            .track_list
            .iter()
            .find(|t| {
                t.get("type").and_then(|v| v.as_str()) == Some("sub")
                    && t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false)
            })
            .and_then(|t| t.get("id").and_then(|v| v.as_i64()));
        if st.running && st.secondary_sid.is_some() && primary_id.is_some() {
            sec_ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
    assert!(sec_ready, "MPV failed to resolve secondary_sid: {:?}", engine.get_state());

    if let Some(pid) = primary_id {
        let dup_res = engine
            .set_secondary_sub(SecondarySubRequest {
                sid: Some(json!(pid)),
                path: None,
            })
            .await;
        assert!(dup_res.is_err(), "duplicate primary/secondary sub must be rejected");
    }

    engine
        .set_secondary_sub(SecondarySubRequest {
            sid: None,
            path: Some(dl_emby.local_path.clone()),
        })
        .await
        .expect("dynamic set_secondary_sub by path");

    engine.stop_with_bus(None, None);

    let managed_dir = user_cache_parent.join("nerv-mpv-cache");
    assert!(managed_dir.join(".nerv-cache").is_file());
    let dummy_cache_file = managed_dir.join("mpv-cache-test-01");
    std::fs::write(&dummy_cache_file, vec![7u8; 2048]).unwrap();

    let stats_before = get_disk_cache_stats(&tmp, &settings);
    assert!(stats_before.used_bytes >= 2048);
    let stats_after = clear_disk_cache(&tmp, &settings).expect("clear_disk_cache");
    assert_eq!(stats_after.file_count, 0);
    assert!(unrelated_file.is_file(), "unrelated user file must remain untouched");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn trakt_webdav_encrypted_backup_and_watch_sync_e2e() {
    let cluster = start_mock_cluster();
    let http = reqwest::Client::new();
    let tmp = std::env::temp_dir().join(format!("nerv_native_sync_e2e_{}", Uuid::new_v4().simple()));
    let tmp_fresh = std::env::temp_dir().join(format!("nerv_native_sync_fresh_{}", Uuid::new_v4().simple()));
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&tmp_fresh);

    let store = ConfigStore::load_from_dir(tmp.clone());
    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.servers.push(make_profile("srv-a", "UHD 影院", &cluster.server_a_url, vec![], MOCK_TOKEN_A));
        cfg.servers.push(make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B));
        cfg.active_server_id = Some("srv-a".into());
        cfg.subtitle_search_config.open_subtitles_api_key = MOCK_OS_API_KEY.into();
        cfg.subtitle_search_config.open_subtitles_base_url = cluster.open_subtitles_url.clone();
        cfg.trakt_config.client_id = MOCK_TRAKT_CID.into();
        cfg.trakt_config.client_secret = MOCK_TRAKT_SECRET.into();
        cfg.trakt_config.api_base_url = cluster.trakt_url.clone();
        cfg.trakt_config.auto_scrobble = true;
        cfg.webdav_config.url = cluster.webdav_url.clone();
        cfg.webdav_config.username = MOCK_DAV_USER.into();
        cfg.webdav_config.password = MOCK_DAV_PASS.into();
        cfg.webdav_config.backup_path = "/nerv-cinema".into();
        cfg.webdav_config.auto_sync_watch = true;
        store.save_locked(&cfg).unwrap();
    }

    let code_res = trakt_start_device_auth(&store).await.expect("trakt_start_device_auth");
    assert_eq!(code_res.user_code, "NERV-2026");

    let poll1 = trakt_poll_device_auth(&store, &code_res.device_code).await.expect("poll 1");
    assert_eq!(poll1.status, "pending");

    let poll2 = trakt_poll_device_auth(&store, &code_res.device_code).await.expect("poll 2");
    assert_eq!(poll2.status, "authorized");
    assert!(poll2.trakt_status.unwrap().connected);

    for act in ["start", "pause", "stop"] {
        assert!(trakt_scrobble(
            &store,
            &TraktScrobbleRequest {
                action: act.into(),
                title: "银翼杀手 2049".into(),
                year: Some(2017),
                item_type: "Movie".into(),
                series_name: None,
                season_number: None,
                episode_number: None,
                tmdb_id: Some("335984".into()),
                imdb_id: Some("tt1856101".into()),
                progress_percent: 42.0,
            },
        )
        .await
        .expect("trakt_scrobble"));
    }

    record_watch_progress(
        &store,
        RecordWatchProgressInput {
            server_id: "srv-a".into(),
            item_id: "mov-a-4k-01".into(),
            item_name: "银翼杀手 2049：4K 典藏版".into(),
            series_name: None,
            season_number: None,
            episode_number: None,
            tmdb_id: Some("335984".into()),
            imdb_id: Some("tt1856101".into()),
            position_ticks: 30_000_000,
            played: true,
            last_watched_at_ms: Some(chrono::Utc::now().timestamp_millis()),
        },
    )
    .expect("record_watch_progress");

    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.trakt_config.expires_at = chrono::Utc::now().timestamp() - 30;
        store.save_locked(&cfg).unwrap();
    }
    let sync_res = trakt_sync_history(&store, None).await.expect("trakt_sync_history");
    assert!(sync_res.pushed_movies >= 1);

    let refreshed_tokens = {
        let cfg = store.inner.lock().unwrap();
        (cfg.trakt_config.access_token.clone(), cfg.trakt_config.refresh_token.clone())
    };
    assert_ne!(refreshed_tokens.0, MOCK_TRAKT_ACCESS);

    let dav_cfg = { store.inner.lock().unwrap().webdav_config.clone() };
    assert!(webdav_test(&dav_cfg).await.expect("webdav_test").ok);

    let watch_sync = sync_watch_history(&store, None).await.expect("sync_watch_history");
    assert!(watch_sync.pushed_to_web_dav);

    let redacted_bk = webdav_backup(&store, None).await.expect("redacted webdav_backup");
    assert!(!redacted_bk.encrypted);

    let dav_auth = format!("Basic {}", B64.encode(format!("{MOCK_DAV_USER}:{MOCK_DAV_PASS}")));
    let raw_redacted_body = http
        .get(format!("{}/nerv-cinema/{}", cluster.webdav_url, redacted_bk.file_name))
        .header("Authorization", &dav_auth)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    for secret in [
        MOCK_TOKEN_A,
        MOCK_TOKEN_B,
        MOCK_OS_API_KEY,
        MOCK_TRAKT_SECRET,
        MOCK_TRAKT_ACCESS,
        MOCK_TRAKT_REFRESH,
        MOCK_DAV_PASS,
        refreshed_tokens.0.as_str(),
        refreshed_tokens.1.as_str(),
    ] {
        assert!(!raw_redacted_body.contains(secret), "Secret '{secret}' leaked!");
    }

    let listed = webdav_list_backups(&dav_cfg).await.expect("webdav_list_backups");
    assert!(listed.iter().any(|b| b.name == redacted_bk.file_name && !b.encrypted));

    let restored_redacted = webdav_restore(&store, &redacted_bk.remote_path, None)
        .await
        .expect("webdav_restore redacted");
    assert_eq!(restored_redacted.restored_servers, 2);

    let enc_bk = webdav_backup(&store, Some("nerv-vault-2026"))
        .await
        .expect("encrypted webdav_backup");
    assert!(enc_bk.encrypted);

    let fresh_store = ConfigStore::load_from_dir(tmp_fresh.clone());
    {
        let mut cfg = fresh_store.inner.lock().unwrap();
        cfg.webdav_config.url = cluster.webdav_url.clone();
        cfg.webdav_config.username = MOCK_DAV_USER.into();
        cfg.webdav_config.password = MOCK_DAV_PASS.into();
        fresh_store.save_locked(&cfg).unwrap();
    }

    assert!(webdav_restore(&fresh_store, &enc_bk.remote_path, Some("wrong-pass")).await.is_err());
    let ok_enc_restore = webdav_restore(&fresh_store, &enc_bk.remote_path, Some("nerv-vault-2026"))
        .await
        .expect("encrypted webdav_restore");
    assert!(ok_enc_restore.encrypted);
    assert_eq!(ok_enc_restore.restored_servers, 2);

    let public_json = {
        let cfg = fresh_store.inner.lock().unwrap();
        let pub_srvs: Vec<PublicServerProfile> = cfg.servers.iter().map(PublicServerProfile::from).collect();
        let pub_sub = PublicSubtitleSearchConfig::from(&cfg.subtitle_search_config);
        let pub_trakt = PublicTraktStatus::from(&cfg.trakt_config);
        let pub_dav = PublicWebDavConfig::from(&cfg.webdav_config);
        serde_json::to_string(&json!({
            "servers": pub_srvs,
            "subtitleSearchConfig": pub_sub,
            "traktStatus": pub_trakt,
            "webdavConfig": pub_dav,
        }))
        .unwrap()
    };
    for secret in [
        MOCK_TOKEN_A,
        MOCK_TOKEN_B,
        MOCK_OS_API_KEY,
        MOCK_TRAKT_SECRET,
        MOCK_DAV_PASS,
        refreshed_tokens.0.as_str(),
        refreshed_tokens.1.as_str(),
    ] {
        assert!(!public_json.contains(secret), "Secret '{secret}' leaked in Public* JSON!");
    }

    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&tmp_fresh);
}

#[test]
fn local_media_bdmv_iso_smb_unc_and_clean_sub_font() {
    let tmp = std::env::temp_dir().join(format!("nerv_native_local_{}", Uuid::new_v4().simple()));
    let bdmv_dir = tmp.join("AnimeDisc").join("BDMV");
    std::fs::create_dir_all(&bdmv_dir).unwrap();
    let index_bdmv = bdmv_dir.join("index.bdmv");
    std::fs::write(&index_bdmv, b"INDX0200").unwrap();
    let iso_file = tmp.join("AnimeMovie.iso");
    std::fs::write(&iso_file, b"MOCKISO").unwrap();

    // 1. Local BDMV folder & index.bdmv -> bd://
    let res_bdmv_dir = inspect_local_media_path(bdmv_dir.to_str().unwrap()).expect("BDMV dir");
    assert_eq!(res_bdmv_dir.kind, "bluray_bdmv");
    assert_eq!(res_bdmv_dir.mpv_url, "bd://");
    assert!(res_bdmv_dir.bluray_device.is_some());
    assert!(!res_bdmv_dir.is_smb);

    let res_bdmv_idx = inspect_local_media_path(index_bdmv.to_str().unwrap()).expect("index.bdmv");
    assert_eq!(res_bdmv_idx.kind, "bluray_bdmv");
    assert_eq!(res_bdmv_idx.mpv_url, "bd://");

    // 2. Local ISO -> bd://
    let res_iso = inspect_local_media_path(iso_file.to_str().unwrap()).expect("ISO");
    assert_eq!(res_iso.kind, "bluray_iso");
    assert_eq!(res_iso.mpv_url, "bd://");

    // 3. smb:// -> \\host\share\... UNC preservation
    let res_smb = inspect_local_media_path("smb://192.168.1.10/Media/4K/Eva.mkv").expect("smb://");
    assert_eq!(res_smb.kind, "video_file");
    assert_eq!(res_smb.normalized_path, r"\\192.168.1.10\Media\4K\Eva.mkv");
    assert_eq!(res_smb.mpv_url, r"\\192.168.1.10\Media\4K\Eva.mkv");
    assert!(res_smb.is_smb);

    // 4. UNC BDMV -> bd:// with UNC bluray_device
    let res_unc_bdmv = inspect_local_media_path(r"\\nas\BD\EVA\BDMV\index.bdmv").expect("UNC BDMV");
    assert_eq!(res_unc_bdmv.kind, "bluray_bdmv");
    assert_eq!(res_unc_bdmv.mpv_url, "bd://");
    assert_eq!(res_unc_bdmv.bluray_device.as_deref(), Some(r"\\nas\BD\EVA"));
    assert!(res_unc_bdmv.is_smb);

    // 5. Clean subtitle font resolution
    let (auto_font, auto_bold) = resolve_clean_sub_font("auto");
    assert!(!auto_font.trim().is_empty());
    assert_ne!(auto_bold, Some(true));

    let (msyh_font, msyh_bold) = resolve_clean_sub_font("Microsoft YaHei");
    assert_eq!(msyh_font, "Microsoft YaHei");
    assert_eq!(msyh_bold, Some(true), "Microsoft YaHei must force bold to prevent contour bleed");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn m1_real_mpv_dual_sub_ass_srt_ass_ass_swap_and_http_telemetry_e2e() {
    use std::sync::Mutex;

    let cluster = start_mock_cluster();
    let srv_b = make_profile("srv-b", "Anime 动漫服", &cluster.server_b_url, vec![], MOCK_TOKEN_B);
    let plan = get_playback_plan(&srv_b, "ep-b-01", Some("ms-b-4k"), 0)
        .await
        .expect("get_playback_plan");
    let src = &plan.sources[0];

    let ext_srt_url = format!("{}/cdn/external_zh.srt?sig=mock-valid", cluster.cdn_url);
    let ext_ass_url = format!("{}/cdn/external_sec.ass?sig=mock-valid", cluster.cdn_url);

    let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
    let shaders_dir = MpvEngine::find_shaders_dir();
    let engine = MpvEngine::default();
    let settings = PlayerSettings {
        secondary_sub_enabled: true,
        secondary_sub_pos: 12,
        secondary_sub_font_size: 46,
        secondary_sub_ass_override: "strip".into(),
        ..Default::default()
    };

    let telemetry_samples: Arc<Mutex<Vec<MpvStateSnapshot>>> = Arc::new(Mutex::new(Vec::new()));
    let samples_clone = telemetry_samples.clone();
    let sink: MpvEventCallback = Arc::new(move |ev, payload| {
        if ev == "mpv://state" {
            if let Ok(snap) = serde_json::from_value::<MpvStateSnapshot>(payload) {
                if let Ok(mut guard) = samples_clone.lock() {
                    guard.push(snap);
                }
            }
        }
    });

    let throttled_http_url = format!("{}&throttle_kbps=350", src.stream_url);
    let req_ass_srt = MpvPlayRequest {
        url: throttled_http_url,
        title: "M1 DualSub ASS+SRT HTTP Telemetry".into(),
        start_seconds: 1.5,
        embedded: false,
        external_subtitles: vec![],
        resolved_headers_stripped: true,
        sub_font_size: Some(55),
        sub_pos: Some(96),
        primary_sub_selection: Some(TrackSelectionSpec {
            mode: "embedded".into(),
            ordinal: Some(1),
            ..Default::default()
        }),
        secondary_sub_selection: Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some(ext_srt_url),
            title: Some("外挂简中 SRT".into()),
            language: Some("zh".into()),
            ..Default::default()
        }),
        secondary_sub_pos: Some(12),
        secondary_sub_visibility: Some(true),
        secondary_sub_font_size: Some(46),
        secondary_sub_ass_override: Some("strip".into()),
        ..Default::default()
    };

    engine
        .start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin: mpv_bin.clone(),
                shaders_dir: shaders_dir.clone(),
                parent_hwnd: None,
                video_hwnd: None,
                headless: false,
                event_bus: None,
                event_sink: Some(sink),
            },
            Some(&srv_b),
            &settings,
            req_ass_srt,
        )
        .await
        .expect("start ASS+SRT HTTP stream");

    let mut both_ass_srt_visible = false;
    let mut snap_ass_srt = MpvStateSnapshot::default();
    for _ in 0..80 {
        let st = engine.get_state();
        if st.running
            && st.primary_sid.is_some()
            && st.secondary_sid.is_some()
            && st.primary_sid != st.secondary_sid
            && !st.sub_text.trim().is_empty()
            && !st.secondary_sub_text.trim().is_empty()
        {
            both_ass_srt_visible = true;
            snap_ass_srt = st;
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(both_ass_srt_visible, "ASS+SRT dual subtitles must render simultaneously");
    assert!((snap_ass_srt.secondary_sub_scale - compute_secondary_sub_scale(46, 55)).abs() < 0.02);

    let samples = telemetry_samples.lock().unwrap().clone();
    let max_cache_speed = samples
        .iter()
        .map(|s| s.cache_speed)
        .chain(std::iter::once(snap_ass_srt.cache_speed))
        .fold(0.0f64, f64::max);
    assert!(max_cache_speed > 0.0, "expected live cache_speed > 0 over throttled HTTP stream");

    let orig_pri = snap_ass_srt.primary_sid.unwrap();
    let orig_sec = snap_ass_srt.secondary_sid.unwrap();
    engine.swap_subtitles().expect("swap_subtitles ASS<->SRT");

    let mut swapped_ok = false;
    for _ in 0..40 {
        let st = engine.get_state();
        if st.primary_sid == Some(orig_sec)
            && st.secondary_sid == Some(orig_pri)
            && !st.sub_text.trim().is_empty()
            && !st.secondary_sub_text.trim().is_empty()
        {
            swapped_ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(swapped_ok, "swap_subtitles failed");

    engine.stop_with_bus(None, None);

    // Phase C: ASS + ASS
    let req_ass_ass = MpvPlayRequest {
        url: src.stream_url.clone(),
        title: "M1 DualSub ASS+ASS HTTP".into(),
        start_seconds: 1.5,
        embedded: false,
        external_subtitles: vec![],
        resolved_headers_stripped: true,
        sub_font_size: Some(55),
        sub_pos: Some(96),
        primary_sub_selection: Some(TrackSelectionSpec {
            mode: "embedded".into(),
            ordinal: Some(1),
            ..Default::default()
        }),
        secondary_sub_selection: Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some(ext_ass_url),
            title: Some("外挂日语 ASS".into()),
            language: Some("jpn".into()),
            ..Default::default()
        }),
        secondary_sub_pos: Some(12),
        secondary_sub_visibility: Some(true),
        secondary_sub_font_size: Some(46),
        secondary_sub_ass_override: Some("strip".into()),
        ..Default::default()
    };

    engine
        .start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin,
                shaders_dir,
                parent_hwnd: None,
                video_hwnd: None,
                headless: false,
                event_bus: None,
                event_sink: None,
            },
            Some(&srv_b),
            &settings,
            req_ass_ass,
        )
        .await
        .expect("start ASS+ASS HTTP stream");

    let mut both_ass_ass_visible = false;
    for _ in 0..80 {
        let st = engine.get_state();
        if st.running
            && st.primary_sid.is_some()
            && st.secondary_sid.is_some()
            && st.primary_sid != st.secondary_sid
            && !st.sub_text.trim().is_empty()
            && !st.secondary_sub_text.trim().is_empty()
        {
            both_ass_ass_visible = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
    assert!(both_ass_ass_visible, "ASS+ASS dual subtitles must render simultaneously");

    engine.stop_with_bus(None, None);
}

#[tokio::test]
async fn cjk_subtitle_clean_font_and_ass_contour_override_e2e() {
    let tmp = std::env::temp_dir().join(format!("nerv_native_cjk_sub_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp).unwrap();

    let ass_path = tmp.join("broken_contour.ass");
    let ass_content = "\
[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,DengXian,66,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,3.0,1.0,2,20,20,42,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.00,0:00:10.00,Default,,0,0,0,,半小时内我要去教钢琴课
";
    std::fs::write(&ass_path, ass_content).unwrap();

    let (expected_auto_font, _) = resolve_clean_sub_font("auto");
    let mpv_bin = MpvEngine::find_mpv_binary().expect("bundled mpv.exe must exist");
    let shaders_dir = MpvEngine::find_shaders_dir();
    let engine = MpvEngine::default();
    let settings = PlayerSettings {
        sub_font: "auto".into(),
        sub_bold: false,
        sub_border_size: 2.4,
        sub_shadow_offset: 1.0,
        sub_ass_override: "clean_font".into(),
        ..Default::default()
    };

    let req = MpvPlayRequest {
        url: "av://lavfi:color=c=0x1e293b:s=1280x720:d=4".into(),
        title: "CJK Clean Font & ASS Override E2E".into(),
        start_seconds: 0.0,
        embedded: false,
        primary_sub_selection: Some(TrackSelectionSpec {
            mode: "external".into(),
            url: Some(ass_path.to_string_lossy().to_string()),
            title: Some("简中 ASS".into()),
            language: Some("zh".into()),
            ..Default::default()
        }),
        ..Default::default()
    };

    engine
        .start_and_play_with_context(
            MpvLaunchContext {
                mpv_bin,
                shaders_dir,
                parent_hwnd: None,
                video_hwnd: None,
                headless: true,
                event_bus: None,
                event_sink: None,
            },
            None,
            &settings,
            req,
        )
        .await
        .expect("start_and_play_with_context CJK ASS");

    let mut sub_rendered = false;
    for _ in 0..50 {
        let st = engine.get_state();
        if st.running && st.sub_text.contains("半小时内我要去教钢琴课") {
            sub_rendered = true;
            assert_eq!(st.resolved_sub_font, expected_auto_font);
            assert_eq!(st.sub_ass_override, "clean_font");
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(sub_rendered, "expected CJK subtitle text to load in MPV");

    let yahei_res = engine
        .apply_subtitle_style(&SubtitleStyleRequest {
            sub_font: "Microsoft YaHei".into(),
            sub_bold: false,
            sub_border_size: 2.6,
            sub_shadow_offset: 1.0,
            sub_ass_override: "clean_font".into(),
        })
        .expect("live switch to Microsoft YaHei");
    assert!(yahei_res.applied_to_running_mpv);
    assert_eq!(yahei_res.resolved_font, "Microsoft YaHei");
    assert!(yahei_res.effective_bold);

    let reset_res = engine
        .apply_subtitle_style(&SubtitleStyleRequest {
            sub_font: "auto".into(),
            sub_bold: false,
            sub_border_size: 2.4,
            sub_shadow_offset: 1.0,
            sub_ass_override: "no".into(),
        })
        .expect("live switch back to auto + no");
    assert!(reset_res.applied_to_running_mpv);
    assert_eq!(reset_res.resolved_font, expected_auto_font);

    engine.stop_with_bus(None, None);
    let _ = std::fs::remove_dir_all(&tmp);
}
