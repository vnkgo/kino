use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use kino_lib::core::db::CatalogDb;
use kino_lib::core::emby::{
    fetch_cached_image_with_db, redact_sensitive, redact_urls_and_sensitive, ImageCache,
    LibraryQuery, SharedImageCache,
};
use kino_lib::core::http_pool::{HttpPool, RedirectMode};
use kino_lib::core::store::{
    ConfigStore, NativeUiPrefs, PlayerSettings, ServerProfile, SubtitleSearchConfig, TraktConfig,
    WebDavConfig,
};
use kino_lib::core::stream_proxy::{ProxyRegisterRequest, StreamProxyManager};
use kino_lib::core::sync::{
    decrypt_backup_payload, encrypt_backup_payload, FullBackupPayload,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use uuid::Uuid;

fn make_profile(id: &str, url: &str) -> ServerProfile {
    ServerProfile {
        id: id.into(),
        name: format!("Srv-{id}"),
        url: url.into(),
        backup_urls: vec![],
        username: "tester".into(),
        user_id: "uid-1".into(),
        access_token: "tok-secret-123".into(),
        device_id: "dev-1".into(),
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

async fn spawn_mock_range_origin(
    payload: Arc<Vec<u8>>,
    chunk_delay_ms: u64,
    stall_chunk0: Arc<AtomicBool>,
) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let if_c = in_flight.clone();
    let max_c = max_in_flight.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            let if_c = if_c.clone();
            let max_c = max_c.clone();
            let stall_c = stall_chunk0.clone();
            let data = payload.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    return;
                }
                let req_str = String::from_utf8_lossy(&buf[..n]);
                let first_line = req_str.lines().next().unwrap_or("");
                let method = first_line.split_whitespace().next().unwrap_or("GET");
                let mut range_val = None;
                for l in req_str.lines().skip(1) {
                    if let Some((k, v)) = l.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("range") {
                            range_val = Some(v.trim().to_string());
                        }
                    }
                }
                let total_len = data.len() as u64;
                if method == "HEAD" {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {total_len}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    return;
                }
                if range_val.as_deref() == Some("bytes=0-0") {
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes 0-0/{total_len}\r\nContent-Length: 1\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(&data[0..1]).await;
                    return;
                }

                let cur = if_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_c.fetch_max(cur, Ordering::SeqCst);

                if let Some(ref rng) = range_val {
                    if rng.starts_with("bytes=0-") && stall_c.load(Ordering::SeqCst) {
                        let spec = rng.strip_prefix("bytes=").unwrap();
                        let (s_str, e_str) = spec.split_once('-').unwrap();
                        let s: usize = s_str.parse().unwrap();
                        let e: usize = e_str.parse().unwrap();
                        let slice = &data[s..=e];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes {s}-{e}/{total_len}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&slice[..1024.min(slice.len())]).await;
                        for _ in 0..80 {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                            let mut tmp = [0u8; 1];
                            match sock.try_read(&mut tmp) {
                                Ok(0) => break,
                                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                                _ => break,
                            }
                        }
                        if_c.fetch_sub(1, Ordering::SeqCst);
                        return;
                    }
                }

                if chunk_delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(chunk_delay_ms)).await;
                }
                if let Some(ref rng) = range_val {
                    let spec = rng.strip_prefix("bytes=").unwrap();
                    let (s_str, e_str) = spec.split_once('-').unwrap();
                    let s: usize = s_str.parse().unwrap();
                    let e: usize = e_str.parse().unwrap();
                    let slice = &data[s..=e];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes {s}-{e}/{total_len}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes()).await;
                    let _ = sock.write_all(slice).await;
                }
                if_c.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });

    (format!("http://127.0.0.1:{port}"), max_in_flight, handle)
}

#[test]
fn probe_config_store_env_priority_and_legacy_compat() {
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let tmp = std::env::temp_dir().join(format!("adv_cfg_env_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&tmp).unwrap();

    let old_tauri_config = r#"{
      "servers": [
        {
          "id": "legacy-1",
          "name": "Old Tauri Emby",
          "url": "http://127.0.0.1:8096",
          "backupUrls": [],
          "username": "alice",
          "userId": "u-alice",
          "accessToken": "tok-old-tauri",
          "deviceId": "dev-old",
          "clientPreset": "yamby",
          "clientName": "Yamby",
          "deviceName": "Windows Desktop",
          "clientVersion": "1.0.0",
          "userAgent": "Yamby/1.0.0",
          "proxyUrl": "",
          "allowInvalidCerts": false,
          "disableTranscoding": true,
          "serverVersion": "4.7.14.0",
          "lastConnectedAt": 1700000000
        }
      ],
      "activeServerId": "legacy-1",
      "playerSettings": {
        "hdrPassthrough": false,
        "deband": true,
        "hwdec": "auto-safe",
        "cacheMb": 512,
        "skipIntroSec": 90,
        "defaultVolume": 85.0,
        "defaultSpeed": 1.25
      },
      "seriesIntroSkip": {
        "ser-1": 88
      }
    }"#;

    let cfg_path = tmp.join("config.json");
    std::fs::write(&cfg_path, old_tauri_config).unwrap();

    let prev = std::env::var_os("NERV_CINEMA_CONFIG_DIR");
    std::env::set_var("NERV_CINEMA_CONFIG_DIR", &tmp);
    assert_eq!(ConfigStore::resolve_config_dir(), tmp);

    let store = ConfigStore::load();
    assert_eq!(store.config_dir(), tmp);
    {
        let cfg = store.inner.lock().unwrap();
        assert_eq!(cfg.servers.len(), 1);
        assert_eq!(cfg.servers[0].id, "legacy-1");
        assert_eq!(cfg.servers[0].access_token, "tok-old-tauri");
        assert_eq!(cfg.player_settings.cache_mb, 512);
    }

    let prefs = NativeUiPrefs {
        ui_lang: "en".into(),
        theme: "light".into(),
        sidebar_mode: "collapsed".into(),
        topbar_collapsed: true,
    };
    store.save_native_ui_prefs(&prefs).unwrap();
    let after_raw = std::fs::read_to_string(&cfg_path).unwrap();
    assert_eq!(after_raw, old_tauri_config);

    if let Some(p) = prev {
        std::env::set_var("NERV_CINEMA_CONFIG_DIR", p);
    } else {
        std::env::remove_var("NERV_CINEMA_CONFIG_DIR");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn probe_http_pool_burst_50_coalescing_semaphore_and_reuse() {
    let dir = std::env::temp_dir().join(format!("adv_pool_all_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();

    let tcp_accepts = Arc::new(AtomicUsize::new(0));
    let http_requests = Arc::new(AtomicUsize::new(0));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let delay_ms = Arc::new(AtomicUsize::new(0));

    let tcp_c = tcp_accepts.clone();
    let req_c = http_requests.clone();
    let if_c = in_flight.clone();
    let max_c = max_in_flight.clone();
    let d_c = delay_ms.clone();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let srv_task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                break;
            };
            tcp_c.fetch_add(1, Ordering::SeqCst);
            let req_c = req_c.clone();
            let if_c = if_c.clone();
            let max_c = max_c.clone();
            let d_c = d_c.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    let n = match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    let _ = n;
                    let cur = if_c.fetch_add(1, Ordering::SeqCst) + 1;
                    max_c.fetch_max(cur, Ordering::SeqCst);
                    req_c.fetch_add(1, Ordering::SeqCst);
                    let d = d_c.load(Ordering::SeqCst);
                    if d > 0 {
                        tokio::time::sleep(Duration::from_millis(d as u64)).await;
                    }
                    let body = b"PNG_BYTES_MOCK";
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                        body.len()
                    );
                    if sock.write_all(hdr.as_bytes()).await.is_err() {
                        if_c.fetch_sub(1, Ordering::SeqCst);
                        break;
                    }
                    if sock.write_all(body).await.is_err() {
                        if_c.fetch_sub(1, Ordering::SeqCst);
                        break;
                    }
                    if_c.fetch_sub(1, Ordering::SeqCst);
                }
            });
        }
    });

    let srv_id = format!("adv-srv-{}", Uuid::new_v4().simple());
    let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
    {
        let mut cfg = store.inner.lock().unwrap();
        cfg.servers
            .push(make_profile(&srv_id, &format!("http://127.0.0.1:{port}")));
        store.save_locked(&cfg).unwrap();
    }
    let cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(512)));

    delay_ms.store(60, Ordering::SeqCst);
    let mut set_same = JoinSet::new();
    for _ in 0..50 {
        let st = store.clone();
        let ca = cache.clone();
        let sid = srv_id.clone();
        set_same.spawn(async move {
            fetch_cached_image_with_db(&st, &ca, None, &sid, "burst-same", "Primary", "q=88").await
        });
    }
    while let Some(r) = set_same.join_next().await {
        assert_eq!(r.unwrap().unwrap().1, b"PNG_BYTES_MOCK");
    }
    assert_eq!(http_requests.load(Ordering::SeqCst), 1);

    http_requests.store(0, Ordering::SeqCst);
    tcp_accepts.store(0, Ordering::SeqCst);
    max_in_flight.store(0, Ordering::SeqCst);
    delay_ms.store(40, Ordering::SeqCst);

    let mut set_dist = JoinSet::new();
    for i in 0..50 {
        let st = store.clone();
        let ca = cache.clone();
        let sid = srv_id.clone();
        set_dist.spawn(async move {
            fetch_cached_image_with_db(
                &st,
                &ca,
                None,
                &sid,
                &format!("distinct-{i}"),
                "Primary",
                "q=88",
            )
            .await
        });
    }
    while let Some(r) = set_dist.join_next().await {
        assert_eq!(r.unwrap().unwrap().1, b"PNG_BYTES_MOCK");
    }
    assert_eq!(http_requests.load(Ordering::SeqCst), 50);
    assert!(max_in_flight.load(Ordering::SeqCst) <= 10);
    assert!(tcp_accepts.load(Ordering::SeqCst) <= 12);

    let prof = make_profile(&srv_id, &format!("http://127.0.0.1:{port}"));
    let _ = HttpPool::global()
        .client_for_server(&prof, RedirectMode::Default)
        .unwrap();
    let _ = HttpPool::global()
        .client_for_server(&prof, RedirectMode::None)
        .unwrap();
    HttpPool::global().invalidate_server(&srv_id);

    srv_task.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn probe_stream_proxy_seek_abort_latency() {
    let total = 14 * 1024 * 1024usize;
    let payload: Arc<Vec<u8>> = Arc::new((0..total).map(|i| ((i * 29 + 11) % 251) as u8).collect());
    let stall = Arc::new(AtomicBool::new(true));
    let (base_url, _max_if, handle) = spawn_mock_range_origin(payload.clone(), 0, stall).await;

    let mgr = StreamProxyManager::default();
    let cdn_reg = mgr
        .register_session(ProxyRegisterRequest {
            target_url: format!("{base_url}/cdn/movie.mkv"),
            origin_server_url: Some("http://origin.example.com:8096".into()),
            resolved_headers_stripped: true,
            emby_headers: vec![],
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            requested_concurrency: 3,
            external_subtitles: vec![],
        })
        .await
        .unwrap();

    let client = reqwest::Client::new();
    let u0 = cdn_reg.stream_url.clone();
    let c0 = client.clone();
    let h0 = tokio::spawn(async move {
        let _ = c0.get(&u0).header("Range", "bytes=0-1048575").send().await;
    });
    tokio::time::sleep(Duration::from_millis(80)).await;

    let seek_start = Instant::now();
    let seek_off = 10 * 1024 * 1024usize;
    let seek_resp = client
        .get(&cdn_reg.stream_url)
        .header("Range", format!("bytes={seek_off}-{}", seek_off + 65535))
        .send()
        .await
        .unwrap();
    assert_eq!(seek_resp.status().as_u16(), 206);
    let seek_bytes = seek_resp.bytes().await.unwrap();
    assert_eq!(seek_bytes.as_ref(), &payload[seek_off..seek_off + 65536]);
    assert!(seek_start.elapsed() < Duration::from_millis(600));

    h0.abort();
    mgr.stop_session().await;
    handle.abort();
}

#[tokio::test]
async fn probe_stream_proxy_origin_concurrent_in_window_ranges() {
    let total = 10 * 1024 * 1024usize;
    let payload: Arc<Vec<u8>> = Arc::new((0..total).map(|i| ((i * 29 + 11) % 251) as u8).collect());
    let stall = Arc::new(AtomicBool::new(false));
    let (base_url, max_in_flight, handle) = spawn_mock_range_origin(payload.clone(), 60, stall).await;

    let mgr = StreamProxyManager::default();
    let origin_reg = mgr
        .register_session(ProxyRegisterRequest {
            target_url: format!("{base_url}/emby/Videos/1/stream.mkv"),
            origin_server_url: Some(base_url.clone()),
            resolved_headers_stripped: false,
            emby_headers: vec![("X-Emby-Token".into(), "tok".into())],
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            requested_concurrency: 4,
            external_subtitles: vec![],
        })
        .await
        .unwrap();

    let client = reqwest::Client::new();
    let mut range_set = JoinSet::new();
    for chunk_idx in 0..4usize {
        let cli = client.clone();
        let u = origin_reg.stream_url.clone();
        let start = chunk_idx * 1_048_576;
        let end = start + 4095;
        range_set.spawn(async move {
            let r = cli
                .get(&u)
                .header("Range", format!("bytes={start}-{end}"))
                .send()
                .await
                .unwrap();
            assert_eq!(r.status().as_u16(), 206);
            let b = r.bytes().await.map_err(|e| format!("chunk {chunk_idx}: {e}"))?;
            Ok::<_, String>((start, end, b))
        });
    }

    let joined = tokio::time::timeout(Duration::from_secs(4), async {
        let mut out = Vec::new();
        while let Some(res) = range_set.join_next().await {
            out.push(res.unwrap());
        }
        out
    })
    .await
    .expect("concurrent in-window range requests hung >4s!");

    for item in joined {
        let (s, e, b) = item.expect("concurrent in-window range request failed");
        assert_eq!(b.as_ref(), &payload[s..=e]);
    }
    assert_eq!(max_in_flight.load(Ordering::SeqCst), 1);

    mgr.stop_session().await;
    handle.abort();
}

#[tokio::test]
async fn probe_stream_proxy_origin_rapid_seek_concurrency_cap() {
    let total = 14 * 1024 * 1024usize;
    let payload: Arc<Vec<u8>> = Arc::new((0..total).map(|i| ((i * 19 + 5) % 251) as u8).collect());
    let stall = Arc::new(AtomicBool::new(false));
    let (base_url, max_in_flight, handle) = spawn_mock_range_origin(payload.clone(), 120, stall).await;

    let mgr = StreamProxyManager::default();
    let origin_reg = mgr
        .register_session(ProxyRegisterRequest {
            target_url: format!("{base_url}/emby/Videos/1/stream.mkv"),
            origin_server_url: Some(base_url.clone()),
            resolved_headers_stripped: false,
            emby_headers: vec![("X-Emby-Token".into(), "tok".into())],
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            requested_concurrency: 4,
            external_subtitles: vec![],
        })
        .await
        .unwrap();

    let client = reqwest::Client::new();
    let cli_a = client.clone();
    let u_a = origin_reg.stream_url.clone();
    let h_a = tokio::spawn(async move {
        let _ = cli_a
            .get(&u_a)
            .header("Range", "bytes=0-1048575")
            .send()
            .await;
    });
    tokio::time::sleep(Duration::from_millis(20)).await;

    let seek_off = 10 * 1024 * 1024usize;
    let r_b = client
        .get(&origin_reg.stream_url)
        .header("Range", format!("bytes={seek_off}-{}", seek_off + 65535))
        .send()
        .await
        .unwrap();
    let b_b = r_b.bytes().await.unwrap();
    assert_eq!(b_b.as_ref(), &payload[seek_off..seek_off + 65536]);
    let _ = h_a.await;

    let origin_max = max_in_flight.load(Ordering::SeqCst);
    assert_eq!(
        origin_max, 1,
        "origin had >1 concurrent connections during rapid seek: {origin_max}"
    );

    mgr.stop_session().await;
    handle.abort();
}

#[test]
fn probe_secret_redaction_and_aes_gcm_tamper_rejection() {
    let payload = FullBackupPayload {
        format: "nerv-cinema-backup-enc-v1".into(),
        exported_at_ms: 1700000000000,
        servers: vec![make_profile("s1", "http://127.0.0.1:8096")],
        active_server_id: Some("s1".into()),
        player_settings: PlayerSettings::default(),
        series_intro_skip: HashMap::new(),
        series_prefs: HashMap::new(),
        watch_history: vec![],
        subtitle_search_config: SubtitleSearchConfig {
            open_subtitles_api_key: "os-secret-xyz".into(),
            ..Default::default()
        },
        trakt_config: TraktConfig {
            client_id: "cid".into(),
            client_secret: "csec-xyz".into(),
            access_token: "tatk-xyz".into(),
            refresh_token: "trtk-xyz".into(),
            ..Default::default()
        },
        webdav_config: WebDavConfig {
            password: "wd-secret-xyz".into(),
            ..Default::default()
        },
    };

    assert!(encrypt_backup_payload(&payload, "").is_err());
    let env = encrypt_backup_payload(&payload, "CorrectHorseBatteryStaple!").unwrap();

    assert!(decrypt_backup_payload(&env, "").is_err());
    assert!(decrypt_backup_payload(&env, "WrongPassphrase").is_err());
    assert!(decrypt_backup_payload(&env, "correcthorsebatterystaple!").is_err());

    let mut ct_bad_head = env.clone();
    let mut ct_bytes = B64.decode(&env.ciphertext_b64).unwrap();
    ct_bytes[0] ^= 0x01;
    ct_bad_head.ciphertext_b64 = B64.encode(&ct_bytes);
    assert!(decrypt_backup_payload(&ct_bad_head, "CorrectHorseBatteryStaple!").is_err());

    let mut ct_bad_tag = env.clone();
    let mut ct_bytes2 = B64.decode(&env.ciphertext_b64).unwrap();
    let last = ct_bytes2.len() - 1;
    ct_bytes2[last] ^= 0x80;
    ct_bad_tag.ciphertext_b64 = B64.encode(&ct_bytes2);
    assert!(decrypt_backup_payload(&ct_bad_tag, "CorrectHorseBatteryStaple!").is_err());

    let mut bad_nonce = env.clone();
    let mut n_bytes = B64.decode(&env.nonce_b64).unwrap();
    n_bytes[0] ^= 0x01;
    bad_nonce.nonce_b64 = B64.encode(&n_bytes);
    assert!(decrypt_backup_payload(&bad_nonce, "CorrectHorseBatteryStaple!").is_err());

    let mut bad_salt = env.clone();
    let mut s_bytes = B64.decode(&env.salt_b64).unwrap();
    s_bytes[0] ^= 0x01;
    bad_salt.salt_b64 = B64.encode(&s_bytes);
    assert!(decrypt_backup_payload(&bad_salt, "CorrectHorseBatteryStaple!").is_err());

    let unquoted_token_url =
        "https://private.example.com:8443/emby/Items?Token=unquoted_secret_tok_99&api_key=ak_88";
    let masked_url = redact_urls_and_sensitive(unquoted_token_url, &["private.example.com:8443"]);
    assert!(!masked_url.contains("private.example.com"));
    assert!(!masked_url.contains("ak_88"));
    assert!(
        !masked_url.contains("unquoted_secret_tok_99"),
        "unquoted Token= leaked in redact_urls_and_sensitive: {masked_url}"
    );

    let raw_unquoted =
        "X-Emby-Token=etok_11 Token=utok_22 Authorization: Bearer btok_33 password=pw_44";
    let masked_raw = redact_sensitive(raw_unquoted);
    for sec in ["etok_11", "utok_22", "btok_33", "pw_44"] {
        assert!(!masked_raw.contains(sec), "secret {sec} leaked in {masked_raw}");
    }
}

#[test]
fn probe_catalog_db_single_vs_multi_connection_wal_contention() {
    let dir1 = std::env::temp_dir().join(format!("adv_wal_single_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir1).unwrap();
    let db1 = Arc::new(CatalogDb::open(&dir1).unwrap());
    let seed: Vec<Value> = (0..50)
        .map(|i| {
            json!({
                "Id": format!("wal-{i:03}"),
                "Name": format!("WAL {i:03}"),
                "Type": "Movie",
                "UserData": { "IsFavorite": false, "Played": false }
            })
        })
        .collect();
    db1.upsert_media_items("srv-w", "lib-w", &seed).unwrap();

    let mut h1 = Vec::new();
    for w in 0..8 {
        let dbc = db1.clone();
        h1.push(std::thread::spawn(move || {
            for iter in 0..30 {
                dbc.update_item_user_data(
                    "srv-w",
                    &format!("wal-{:03}", (w * 7 + iter) % 50),
                    Some(true),
                    None,
                )
                .unwrap();
            }
        }));
    }
    for _ in 0..8 {
        let dbc = db1.clone();
        h1.push(std::thread::spawn(move || {
            for _ in 0..50 {
                let r = dbc
                    .query_items_cached("srv-w", &LibraryQuery::default())
                    .unwrap();
                assert_eq!(r.total_record_count, 50);
            }
        }));
    }
    for h in h1 {
        h.join().unwrap();
    }
    drop(db1);
    let _ = std::fs::remove_dir_all(&dir1);

    let dir2 = std::env::temp_dir().join(format!("adv_wal_multi_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir2).unwrap();
    let db_a = Arc::new(CatalogDb::open(&dir2).unwrap());
    let db_b = Arc::new(CatalogDb::open(&dir2).unwrap());
    db_a.upsert_media_items("srv-w", "lib-w", &seed).unwrap();

    let a_c = db_a.clone();
    let b_c = db_b.clone();
    let t1 = std::thread::spawn(move || {
        for iter in 0..40 {
            a_c.update_item_user_data("srv-w", &format!("wal-{:03}", iter % 50), Some(true), None)
                .expect("db_a update_item_user_data");
        }
    });
    let t2 = std::thread::spawn(move || {
        for iter in 0..40 {
            b_c.update_item_user_data(
                "srv-w",
                &format!("wal-{:03}", (iter + 1) % 50),
                Some(false),
                None,
            )
            .expect("db_b update_item_user_data");
        }
    });
    t1.join().unwrap();
    t2.join().unwrap();
    drop(db_a);
    drop(db_b);
    let _ = std::fs::remove_dir_all(&dir2);
}

// =========================================================================
// Gate 2 Shard 1: UI Layout, GL Bounds & Interaction Edge Cases
// =========================================================================

fn collect_text_shapes(
    shapes: &[egui::epaint::ClippedShape],
) -> Vec<(egui::Rect, String, egui::Color32, egui::Rect)> {
    fn walk(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(egui::Rect, String, egui::Color32, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    walk(s, clip, out);
                }
            }
            egui::epaint::Shape::Text(ts) => {
                let b = ts.visual_bounding_rect();
                let col = ts
                    .override_text_color
                    .or_else(|| ts.galley.job.sections.first().map(|s| s.format.color))
                    .unwrap_or(egui::Color32::TRANSPARENT);
                out.push((b, ts.galley.text().to_string(), col, clip));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        walk(&cs.shape, cs.clip_rect, &mut out);
    }
    out
}

fn collect_circle_shapes(
    shapes: &[egui::epaint::ClippedShape],
) -> Vec<(egui::Pos2, f32, egui::Color32, egui::epaint::Stroke, egui::Rect)> {
    fn walk(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(egui::Pos2, f32, egui::Color32, egui::epaint::Stroke, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    walk(s, clip, out);
                }
            }
            egui::epaint::Shape::Circle(cs) => {
                out.push((cs.center, cs.radius, cs.fill, cs.stroke, clip));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        walk(&cs.shape, cs.clip_rect, &mut out);
    }
    out
}

fn collect_rect_shapes(
    shapes: &[egui::epaint::ClippedShape],
) -> Vec<(egui::Rect, egui::Color32, egui::Rect)> {
    fn walk(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(egui::Rect, egui::Color32, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    walk(s, clip, out);
                }
            }
            egui::epaint::Shape::Rect(rs) => {
                out.push((rs.rect, rs.fill, clip));
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        walk(&cs.shape, cs.clip_rect, &mut out);
    }
    out
}

#[test]
fn probe_glass_blur_bounds_extreme_dpi_and_caps() {
    use kino_lib::ui::glass_blur::{clamp_uv_bounds, compute_gl_blur_region};

    let clip = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1920.0, 1080.0));

    for ppp in [1.0_f32, 1.25, 1.5, 2.0] {
        let screen = [
            (1360.0 * ppp).round() as u32,
            (860.0 * ppp).round() as u32,
        ];
        // Normal center card
        let card = egui::Rect::from_min_size(egui::pos2(880.0, 260.0), egui::vec2(372.0, 210.0));
        let reg = compute_gl_blur_region(card, clip, ppp, screen, 30.0 * ppp, 4096).unwrap();
        assert!(reg.src_x0 >= 0 && reg.src_y0 >= 0);
        assert!(reg.src_x0 + reg.src_w <= screen[0] as i32);
        assert!(reg.src_y0 + reg.src_h <= screen[1] as i32);
        assert!(reg.used_w >= 64 && reg.used_w <= 4096);
        assert!(reg.used_h >= 64 && reg.used_h <= 4096);

        // Partially offscreen top-left & bottom-right
        let partial_tl = egui::Rect::from_min_max(egui::pos2(-40.0, -30.0), egui::pos2(120.0, 60.0));
        let r_tl = compute_gl_blur_region(partial_tl, clip, ppp, screen, 24.0 * ppp, 4096).unwrap();
        assert_eq!(r_tl.src_x0, 0);
        assert_eq!(r_tl.src_y0 + r_tl.src_h, screen[1] as i32);

        let partial_br =
            egui::Rect::from_min_max(egui::pos2(1300.0, 820.0), egui::pos2(1500.0, 960.0));
        let r_br = compute_gl_blur_region(partial_br, clip, ppp, screen, 24.0 * ppp, 4096).unwrap();
        assert_eq!(r_br.src_x0 + r_br.src_w, screen[0] as i32);
        assert_eq!(r_br.src_y0, 0);

        // Fully offscreen beyond margin -> None
        let far_off = egui::Rect::from_min_size(egui::pos2(-300.0, -300.0), egui::vec2(100.0, 100.0));
        assert!(compute_gl_blur_region(far_off, clip, ppp, screen, 24.0 * ppp, 4096).is_none());

        // Zero-dimension rects -> None
        let zero_w = egui::Rect::from_min_size(egui::pos2(50.0, 50.0), egui::vec2(0.0, 100.0));
        let zero_h = egui::Rect::from_min_size(egui::pos2(50.0, 50.0), egui::vec2(100.0, 0.0));
        let neg_w = egui::Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(80.0, 90.0));
        assert!(compute_gl_blur_region(zero_w, clip, ppp, screen, 24.0, 4096).is_none());
        assert!(compute_gl_blur_region(zero_h, clip, ppp, screen, 24.0, 4096).is_none());
        assert!(compute_gl_blur_region(neg_w, clip, ppp, screen, 24.0, 4096).is_none());

        // max_tex_side cap respected (64, 128, 256)
        for max_side in [64_i32, 128, 256] {
            let full = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1360.0, 860.0));
            let r_cap =
                compute_gl_blur_region(full, clip, ppp, screen, 24.0 * ppp, max_side).unwrap();
            assert!(r_cap.used_w <= max_side && r_cap.used_w >= 64);
            assert!(r_cap.used_h <= max_side && r_cap.used_h >= 64);

            let b = clamp_uv_bounds(r_cap.used_w, r_cap.used_h, max_side, max_side);
            assert!(b.uv_min[0] > 0.0 && b.uv_min[0] <= b.uv_max[0]);
            assert!(b.uv_max[0] < b.used_uv[0] && b.used_uv[0] <= 1.0);
            assert!(b.uv_min[1] > 0.0 && b.uv_min[1] <= b.uv_max[1]);
            assert!(b.uv_max[1] < b.used_uv[1] && b.used_uv[1] <= 1.0);
        }
    }

    // Degenerate clamp_uv_bounds cases
    let b1 = clamp_uv_bounds(1, 1, 64, 64);
    assert!(b1.uv_min[0] <= b1.uv_max[0]);
    assert!(b1.uv_max[0] <= b1.used_uv[0]);
    let b_over = clamp_uv_bounds(512, 512, 256, 128);
    assert!((b_over.used_uv[0] - 1.0).abs() < 1e-6);
    assert!((b_over.used_uv[1] - 1.0).abs() < 1e-6);
}

#[test]
fn probe_topbar_5digit_latency_960px_long_name_zh_and_en() {
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::i18n::UiLang;
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};
    use kino_lib::ui::topbar::{
        render_topbar, TopbarNavTab, TopbarState, TOPBAR_EXPANDED_HEIGHT,
    };

    let ctx = egui::Context::default();
    install_fonts(&ctx);

    let long_name = "超长测试服务器名称-SuperLongEmbyClusterServerName-0123456789".to_string();
    let long_host = "https://ultra-long-streaming-edge-node.example.invalid:8443".to_string();

    for lang in [UiLang::Zh, UiLang::En] {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for (win_w, can_back) in [(960.0_f32, true), (960.0_f32, false), (1280.0_f32, true)] {
                let tokens = ThemeTokens::for_mode(mode);
                let canvas_rect = egui::Rect::from_min_size(
                    egui::pos2(60.0, 0.0),
                    egui::vec2(win_w - 60.0, 620.0),
                );
                let state = TopbarState {
                    can_go_back: can_back,
                    show_sidebar_toggle: true,
                    active_nav: TopbarNavTab::Home,
                    has_any_server: true,
                    active_server_name: Some(long_name.clone()),
                    active_server_host: Some(long_host.clone()),
                    active_ping_ms: Some(12345),
                    mpv_available: true,
                    top_scrolled: true,
                    lang,
                    theme: mode,
                    ..Default::default()
                };

                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(win_w, 620.0),
                    )),
                    time: Some(0.0),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    let _ = render_topbar(ui, &tokens, &state, canvas_rect);
                });
                out.textures_delta.clear();

                let texts = collect_text_shapes(&out.shapes);
                let rects = collect_rect_shapes(&out.shapes);

                // Verify `[ 中 | EN ]` texts never overlap each other and stay inside topbar height
                let zh_box = texts
                    .iter()
                    .find(|(_, t, _, _)| t == "中")
                    .map(|(r, ..)| *r)
                    .expect("中 segment rendered");
                let en_box = texts
                    .iter()
                    .find(|(_, t, _, _)| t == "EN")
                    .map(|(r, ..)| *r)
                    .expect("EN segment rendered");
                assert!(
                    zh_box.max.x < en_box.min.x,
                    "中 ({zh_box:?}) overlapped EN ({en_box:?}) at win_w={win_w}"
                );
                assert!(
                    en_box.max.y <= TOPBAR_EXPANDED_HEIGHT && zh_box.min.y >= 0.0,
                    "lang segments escaped 52px topbar"
                );

                // Verify compact right cluster: Search (32x32) -> DOTS_THREE (32x32) -> [ 中 | EN ] (72x32) -> Theme (54x28) -> Window Capsule (128x32)
                let win_capsule = rects
                    .iter()
                    .find(|(r, _, _)| (r.width() - 128.0).abs() < 0.5 && (r.height() - 32.0).abs() < 0.5)
                    .map(|(r, ..)| *r)
                    .expect("window capsule rendered");
                let theme_track = rects
                    .iter()
                    .find(|(r, _, _)| (r.width() - 54.0).abs() < 0.5 && (r.height() - 28.0).abs() < 0.5)
                    .map(|(r, ..)| *r)
                    .expect("theme toggle track rendered");
                let lang_capsule = rects
                    .iter()
                    .find(|(r, _, _)| (r.width() - 72.0).abs() < 0.5 && (r.height() - 32.0).abs() < 0.5)
                    .map(|(r, ..)| *r)
                    .expect("lang capsule rendered");
                let util_btn = rects
                    .iter()
                    .find(|(r, _, _)| {
                        (r.width() - 32.0).abs() < 0.5
                            && (r.height() - 32.0).abs() < 0.5
                            && r.max.x <= lang_capsule.min.x
                            && r.min.x >= lang_capsule.min.x - 45.0
                    })
                    .map(|(r, ..)| *r)
                    .expect("DOTS_THREE utility circle button rendered left of lang capsule");
                let search_btn = rects
                    .iter()
                    .find(|(r, _, _)| {
                        (r.width() - 32.0).abs() < 0.5
                            && (r.height() - 32.0).abs() < 0.5
                            && r.max.x <= util_btn.min.x
                            && r.min.x >= util_btn.min.x - 45.0
                    })
                    .map(|(r, ..)| *r)
                    .expect("search frosted-glass circle button rendered left of utility button");

                assert!(
                    search_btn.max.x + 5.0 <= util_btn.min.x,
                    "search button ({search_btn:?}) collided with utility button ({util_btn:?})"
                );
                assert!(
                    util_btn.max.x + 5.0 <= lang_capsule.min.x,
                    "utility button ({util_btn:?}) collided with lang capsule ({lang_capsule:?})"
                );
                assert!(
                    lang_capsule.max.x + 5.0 <= theme_track.min.x,
                    "lang capsule ({lang_capsule:?}) collided with theme toggle ({theme_track:?})"
                );
                assert!(
                    theme_track.max.x + 5.0 <= win_capsule.min.x,
                    "theme toggle ({theme_track:?}) collided with window capsule ({win_capsule:?})"
                );
                assert!(
                    win_capsule.max.x <= canvas_rect.max.x - 17.5,
                    "window capsule ({win_capsule:?}) overflowed canvas right edge ({canvas_rect:?})"
                );

                // Frameless text nav items must render in order and stay strictly left of search_btn
                let expected_nav: [&str; 5] = match lang {
                    UiLang::Zh => ["首页", "媒体库", "跨服", "收藏", "未看"],
                    UiLang::En => ["Home", "Libraries", "Federated", "Favorites", "Unplayed"],
                };
                let left_bound_x = if canvas_rect.width() < 1080.0 {
                    // Compact 32x32 route badge shows initial "超"
                    let init_r = texts
                        .iter()
                        .find(|(_, t, _, _)| t == "超")
                        .map(|(r, ..)| *r)
                        .expect("compact route badge initial '超' rendered at <1080px");
                    init_r.max.x
                } else {
                    canvas_rect.min.x + 18.0 + 32.0 * 2.0 + 8.0 * 2.0 + 135.0
                };
                let mut prev_nav_max_x = left_bound_x;
                for nav_lbl in expected_nav {
                    let nav_r = texts
                        .iter()
                        .find(|(_, t, _, _)| t == nav_lbl)
                        .map(|(r, ..)| *r)
                        .unwrap_or_else(|| {
                            panic!("frameless nav item '{nav_lbl}' missing at win_w={win_w} ({lang:?})")
                        });
                    assert!(
                        nav_r.min.x > prev_nav_max_x,
                        "nav item '{nav_lbl}' ({nav_r:?}) overlapped prior element (max.x={prev_nav_max_x}) at win_w={win_w}"
                    );
                    assert!(
                        nav_r.max.x + 7.5 <= search_btn.min.x,
                        "nav item '{nav_lbl}' ({nav_r:?}) collided with search circle ({search_btn:?}) at win_w={win_w}"
                    );
                    prev_nav_max_x = nav_r.max.x;
                }

                // Persistent topbar must NOT show raw host or telemetry pill when popover is closed
                let expected_ping = match lang {
                    UiLang::Zh => "延迟 12345ms",
                    UiLang::En => "Ping 12345ms",
                };
                assert!(
                    !texts.iter().any(|(_, t, _, _)| t == expected_ping),
                    "persistent topbar must not display '{expected_ping}' outside utility popover"
                );
                assert!(
                    !texts.iter().any(|(_, t, _, _)| t.contains("ultra-long-streaming-edge-node")),
                    "persistent route pill must not expose raw server host"
                );

                // Open topbar_utility_popover and verify 5-digit ping + MPV status render cleanly inside bounds without overlap
                let open_state = TopbarState {
                    utility_popover_open: true,
                    ..state
                };
                let mut open_out = None;
                for t in [0.05, 0.10] {
                    let mut o = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::pos2(0.0, 0.0),
                                egui::vec2(win_w, 620.0),
                            )),
                            time: Some(t),
                            ..Default::default()
                        },
                        |ui| {
                            let _ = render_topbar(ui, &tokens, &open_state, canvas_rect);
                        },
                    );
                    o.textures_delta.clear();
                    open_out = Some(o);
                }
                let open_shapes = open_out.unwrap().shapes;
                let open_texts = collect_text_shapes(&open_shapes);
                let open_rects = collect_rect_shapes(&open_shapes);

                let ping_rect = open_texts
                    .iter()
                    .find(|(_, t, _, _)| t == expected_ping)
                    .map(|(r, ..)| *r)
                    .unwrap_or_else(|| {
                        panic!("utility popover missing '{expected_ping}' at win_w={win_w}")
                    });
                let mpv_rect = open_texts
                    .iter()
                    .find(|(_, t, _, _)| t.contains("MPV"))
                    .map(|(r, ..)| *r)
                    .unwrap_or_else(|| panic!("utility popover missing 'MPV' status at win_w={win_w}"));
                assert!(
                    ping_rect.max.x < mpv_rect.min.x,
                    "5-digit ping ({ping_rect:?}) overlapped MPV label ({mpv_rect:?}) inside utility popover"
                );

                let pop_box = open_rects
                    .iter()
                    .filter(|(r, _, _)| {
                        r.min.y >= TOPBAR_EXPANDED_HEIGHT
                            && r.width() >= 220.0
                            && r.width() <= 290.0
                            && r.height() >= 160.0
                    })
                    .map(|(r, ..)| *r)
                    .max_by(|a, b| a.area().total_cmp(&b.area()))
                    .expect("topbar_utility_popover container rect rendered");
                assert!(
                    pop_box.min.x >= canvas_rect.min.x && pop_box.max.x <= win_w - 7.5,
                    "utility popover ({pop_box:?}) escaped window bounds at win_w={win_w}"
                );
                assert!(
                    ping_rect.min.x >= pop_box.min.x && mpv_rect.max.x <= pop_box.max.x,
                    "5-digit ping ({ping_rect:?}) or MPV ({mpv_rect:?}) escaped popover ({pop_box:?})"
                );
            }
        }
    }
}

#[test]
fn probe_sidebar_12_servers_collapsed_ring_and_expanded_hit_priority_scroll() {
    use kino_lib::core::store::PublicServerProfile;
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::i18n::UiLang;
    use kino_lib::ui::sidebar::{
        render_sidebar, SidebarAction, SidebarActiveRoute, SidebarInput, SidebarMode,
        SidebarState, SIDEBAR_RAIL_WIDTH,
    };
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};

    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

    let servers: Vec<PublicServerProfile> = (0..12)
        .map(|i| PublicServerProfile {
            id: format!("srv-{i:02}"),
            name: format!("Server-{i:02}"),
            url: format!("http://127.0.0.1:{}", 8100 + i),
            backup_urls: vec![],
            username: "user".into(),
            user_id: format!("u-{i}"),
            authenticated: true,
            device_id: format!("dev-{i}"),
            client_preset: "senplayer".into(),
            client_name: "NERV".into(),
            device_name: "PC".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        })
        .collect();

    let views: Vec<Value> = (0..18)
        .map(|i| {
            json!({
                "Id": format!("lib-{i:02}"),
                "Name": format!("Library {i:02}"),
                "CollectionType": if i % 2 == 0 { "movies" } else { "tvshows" }
            })
        })
        .collect();

    // 1. Collapsed rail with 12 servers: active server ring & glow never horizontally clipped
    let mut collapsed_state = SidebarState {
        mode: SidebarMode::Collapsed,
        libs_open: false,
        hovered_server_menu_id: None,
        drawer_open: false,
    };
    let input_collapsed = SidebarInput {
        servers: &servers,
        active_server_id: Some("srv-02"),
        views: &views,
        active_route: SidebarActiveRoute::Home,
        unwatched_count: Some(5),
        mpv_available: true,
        lang: UiLang::Zh,
    };
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(960.0, 620.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| {
        let _ = render_sidebar(&ctx, ui, &tokens, &mut collapsed_state, &input_collapsed);
    });
    out.textures_delta.clear();

    let circles = collect_circle_shapes(&out.shapes);
    let active_ring = circles
        .iter()
        .find(|(_, r, _, stroke, _)| (*r - 16.5).abs() < 0.2 && stroke.width >= 1.5)
        .expect("collapsed active outer ring rendered");
    let active_glow = circles
        .iter()
        .find(|(_, r, _, _, _)| (*r - 18.5).abs() < 0.2)
        .expect("collapsed active outer glow rendered");
    for (label, (center, r, _, stroke, clip)) in
        [("ring", active_ring), ("glow", active_glow)]
    {
        let outer = r + stroke.width * 0.5;
        assert!(
            center.x - outer >= 0.0 && center.x + outer <= SIDEBAR_RAIL_WIDTH,
            "{label} clipped horizontally against rail [0, {SIDEBAR_RAIL_WIDTH}]: center={center:?}, outer={outer}"
        );
        assert!(
            center.x - outer >= clip.min.x - 0.5 && center.x + outer <= clip.max.x + 0.5,
            "{label} clipped by ScrollArea clip_rect {clip:?}: center={center:?}, outer={outer}"
        );
    }

    // 2. Desktop >= 1024px (1280x620) expanded 240px Pinned sidebar with 12 servers + 18 libraries:
    // Verify ScrollArea layout, "播放器设置" bottom row, & full-card click vs `...` button hit-test priority
    let mut pinned_state = SidebarState {
        mode: SidebarMode::Pinned,
        libs_open: true,
        hovered_server_menu_id: None,
        drawer_open: false,
    };
    let input_pinned = SidebarInput {
        servers: &servers,
        active_server_id: Some("srv-00"),
        views: &views,
        active_route: SidebarActiveRoute::Home,
        unwatched_count: Some(5),
        mpv_available: true,
        lang: UiLang::Zh,
    };
    let mut last_out = None;
    for step in 0..8 {
        let raw_step = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 620.0),
            )),
            time: Some(step as f64 * 0.1),
            ..Default::default()
        };
        let mut o = ctx.run_ui(raw_step, |ui| {
            let _ = render_sidebar(&ctx, ui, &tokens, &mut pinned_state, &input_pinned);
        });
        o.textures_delta.clear();
        last_out = Some(o);
    }
    let out_pinned = last_out.unwrap();
    let texts_pinned = collect_text_shapes(&out_pinned.shapes);
    let srv1_text_rect = texts_pinned
        .iter()
        .find(|(_, t, _, _)| t == "Server-01")
        .map(|(r, ..)| *r)
        .expect("Server-01 visible in expanded 240px desktop sidebar");
    let settings_text_rect = texts_pinned
        .iter()
        .find(|(_, t, _, _)| t == "播放器设置")
        .map(|(r, ..)| *r)
        .expect("bottom pinned 播放器设置 button visible");
    assert!(
        settings_text_rect.max.y <= 620.0,
        "bottom settings row overflowed 620px window: {settings_text_rect:?}"
    );
    assert!(
        srv1_text_rect.max.x <= 240.0,
        "Server-01 overflowed 240px sidebar: {srv1_text_rect:?}"
    );

    // Click right-hand area of Server-01 card (inside card, left of `...` button at x = 210.0)
    let click_card_pos = egui::pos2(170.0, srv1_text_rect.center().y + 6.0);
    let mut card_act = SidebarAction::None;
    for (dt, pressed) in [(0.9, true), (0.95, false)] {
        let raw_click = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 620.0),
            )),
            time: Some(dt),
            events: vec![
                egui::Event::PointerMoved(click_card_pos),
                egui::Event::PointerButton {
                    pos: click_card_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut o = ctx.run_ui(raw_click, |ui| {
            let a = render_sidebar(&ctx, ui, &tokens, &mut pinned_state, &input_pinned);
            if a != SidebarAction::None {
                card_act = a;
            }
        });
        o.textures_delta.clear();
    }
    assert_eq!(
        card_act,
        SidebarAction::SelectServer("srv-01".into()),
        "clicking expanded server card right padding must select srv-01"
    );

    // Click `...` menu button inside Server-01 card (center x = 240 - 12 - 18 = 210.0)
    let click_menu_pos = egui::pos2(210.0, srv1_text_rect.center().y + 6.0);
    let mut menu_act = SidebarAction::None;
    for (dt, pressed) in [(1.1, true), (1.15, false)] {
        let raw_click = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 620.0),
            )),
            time: Some(dt),
            events: vec![
                egui::Event::PointerMoved(click_menu_pos),
                egui::Event::PointerButton {
                    pos: click_menu_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let mut o = ctx.run_ui(raw_click, |ui| {
            let a = render_sidebar(&ctx, ui, &tokens, &mut pinned_state, &input_pinned);
            if a != SidebarAction::None {
                menu_act = a;
            }
        });
        o.textures_delta.clear();
    }
    assert_ne!(
        menu_act,
        SidebarAction::SelectServer("srv-01".into()),
        "clicking `...` button must not fire SelectServer"
    );
    assert_eq!(
        pinned_state.hovered_server_menu_id.as_deref(),
        Some("srv-01"),
        "clicking `...` button must open srv-01 menu"
    );

    // 3. Narrow (960x620): Default Hover mode with pointer outside drawer keeps 60px rail
    // (no main canvas overlap, CentralPanel stays at x=60) and opens 240px overlay drawer when drawer_open == true without reflowing CentralPanel.
    let mut narrow_state = SidebarState {
        mode: SidebarMode::Hover,
        libs_open: false,
        hovered_server_menu_id: None,
        drawer_open: false,
    };
    let mut canvas_x_closed = 0.0_f32;
    let mut out_narrow_closed = None;
    let away_pos = egui::pos2(520.0, 300.0);
    for step in 0..5 {
        let raw_narrow = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(960.0, 620.0),
            )),
            time: Some(1.5 + step as f64 * 0.1),
            events: vec![egui::Event::PointerMoved(away_pos)],
            ..Default::default()
        };
        let mut o = ctx.run_ui(raw_narrow, |ui| {
            let _ = render_sidebar(&ctx, ui, &tokens, &mut narrow_state, &input_pinned);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    canvas_x_closed = ui.max_rect().min.x;
                });
        });
        o.textures_delta.clear();
        out_narrow_closed = Some(o);
    }
    assert!(
        (canvas_x_closed - SIDEBAR_RAIL_WIDTH).abs() < 1.0,
        "narrow 960px Hover must keep 60px rail: canvas_x={canvas_x_closed}"
    );
    let texts_narrow_closed = collect_text_shapes(&out_narrow_closed.unwrap().shapes);
    assert!(
        !texts_narrow_closed.iter().any(|(_, t, _, _)| t == "Server-01"),
        "Server-01 expanded label must NOT render over main canvas when drawer is closed"
    );

    narrow_state.drawer_open = true;
    let mut canvas_x_open = 0.0_f32;
    let mut out_drawer_opt = None;
    for step in 0..6 {
        let raw_drawer = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(960.0, 620.0),
            )),
            time: Some(2.0 + step as f64 * 0.1),
            ..Default::default()
        };
        let mut o = ctx.run_ui(raw_drawer, |ui| {
            let _ = render_sidebar(&ctx, ui, &tokens, &mut narrow_state, &input_pinned);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    canvas_x_open = ui.max_rect().min.x;
                });
        });
        o.textures_delta.clear();
        out_drawer_opt = Some(o);
    }
    let out_drawer = out_drawer_opt.unwrap();
    assert!(
        (canvas_x_open - SIDEBAR_RAIL_WIDTH).abs() < 1.0,
        "opening narrow drawer must NOT reflow CentralPanel: canvas_x={canvas_x_open}"
    );
    let texts_drawer = collect_text_shapes(&out_drawer.shapes);
    let drawer_srv1 = texts_drawer
        .iter()
        .find(|(_, t, _, _)| t == "Server-01")
        .map(|(r, ..)| *r)
        .expect("Server-01 visible inside 240px overlay drawer");
    assert!(
        drawer_srv1.max.x <= 240.0,
        "drawer Server-01 exceeded 240px drawer bounds: {drawer_srv1:?}"
    );
    assert!(
        texts_drawer.iter().any(|(_, t, _, _)| t == "播放器设置"),
        "drawer missing bottom 播放器设置 button"
    );
}

#[test]
fn probe_frosted_dropdown_bottom_flip_and_dismissal() {
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};
    use kino_lib::ui::widgets::{frosted_dropdown_item, frosted_select_dropdown};

    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let dark = ThemeTokens::for_mode(ThemeMode::Dark);

    // 1. Bottom-edge upward flip, outside-click dismissal, and Escape dismissal
    let run_dropdown_frame =
        |ctx: &egui::Context,
         time: f64,
         trigger_y: f32,
         item_count: usize,
         events: Vec<egui::Event>|
         -> (egui::Rect, Option<egui::Rect>) {
            let mut trig_rect = egui::Rect::NOTHING;
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1024.0, 720.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::Area::new(egui::Id::unique(("dd_host", trigger_y as i32, item_count)))
                    .constrain(false)
                    .fixed_pos(egui::pos2(400.0, trigger_y))
                    .show(ui.ctx(), |ui| {
                        frosted_select_dropdown(
                            ui,
                            ("probe_dd", trigger_y as i32, item_count),
                            "Option 0",
                            240.0,
                            32.0,
                            true,
                            &dark,
                            |ui| {
                                for i in 0..item_count {
                                    let _ = frosted_dropdown_item(
                                        ui,
                                        i == 0,
                                        &format!("Option {i}"),
                                        &dark,
                                    );
                                }
                            },
                        );
                        trig_rect = ui.min_rect();
                    });
            });
            out.textures_delta.clear();
            let texts = collect_text_shapes(&out.shapes);
            let popup_opt_box = texts
                .iter()
                .filter(|(_, t, _, _)| t == "Option 1")
                .map(|(r, ..)| *r)
                .next();
            (trig_rect, popup_opt_box)
        };

    // Case 1a: Near bottom edge (trigger at y = 660 => space_below = 16px)
    let _trig = run_dropdown_frame(&ctx, 0.0, 660.0, 4, vec![]);
    let (trig, _) = run_dropdown_frame(&ctx, 0.05, 660.0, 4, vec![]);
    let click_trig = trig.center();
    for (dt, pressed) in [(0.1, true), (0.15, false)] {
        run_dropdown_frame(
            &ctx,
            dt,
            660.0,
            4,
            vec![
                egui::Event::PointerMoved(click_trig),
                egui::Event::PointerButton {
                    pos: click_trig,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let (trig_open, opt1_open) = run_dropdown_frame(&ctx, 0.25, 660.0, 4, vec![]);
    let opt1_rect = opt1_open.expect("dropdown popup must be open");
    assert!(
        opt1_rect.max.y <= trig_open.min.y,
        "bottom-edge dropdown must flip upward above trigger: opt1={opt1_rect:?}, trig={trig_open:?}"
    );

    // Escape closes dropdown
    let (_, after_esc) = run_dropdown_frame(
        &ctx,
        0.35,
        660.0,
        4,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(after_esc.is_none(), "Escape must dismiss frosted_select_dropdown");

    // Case 1b: Re-open and dismiss with outside-click
    for (dt, pressed) in [(0.45, true), (0.50, false)] {
        run_dropdown_frame(
            &ctx,
            dt,
            660.0,
            4,
            vec![
                egui::Event::PointerMoved(click_trig),
                egui::Event::PointerButton {
                    pos: click_trig,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    let (_, reopened) = run_dropdown_frame(&ctx, 0.55, 660.0, 4, vec![]);
    assert!(reopened.is_some());
    let outside_pos = egui::pos2(50.0, 50.0);
    let _ = run_dropdown_frame(
        &ctx,
        0.65,
        660.0,
        4,
        vec![
            egui::Event::PointerMoved(outside_pos),
            egui::Event::PointerButton {
                pos: outside_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let (_, after_outside) = run_dropdown_frame(
        &ctx,
        0.70,
        660.0,
        4,
        vec![
            egui::Event::PointerMoved(outside_pos),
            egui::Event::PointerButton {
                pos: outside_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        after_outside.is_none(),
        "outside click must dismiss frosted_select_dropdown"
    );

    // Case 1c: Tall 9-item dropdown (~270px) with 195px space below (y = 481 on 720px screen)
    // MUST flip upward instead of clamping upward over the trigger button!
    let _trig_tall = run_dropdown_frame(&ctx, 1.0, 481.0, 9, vec![]);
    let (trig_tall, _) = run_dropdown_frame(&ctx, 1.05, 481.0, 9, vec![]);
    let tall_click = trig_tall.center();
    for (dt, pressed) in [(1.1, true), (1.15, false)] {
        run_dropdown_frame(
            &ctx,
            dt,
            481.0,
            9,
            vec![
                egui::Event::PointerMoved(tall_click),
                egui::Event::PointerButton {
                    pos: tall_click,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    run_dropdown_frame(&ctx, 1.25, 481.0, 9, vec![]);
    let (trig_tall_settled, opt1_tall) = run_dropdown_frame(&ctx, 1.35, 481.0, 9, vec![]);
    let opt1_tall_rect = opt1_tall.expect("tall dropdown open");
    assert!(
        opt1_tall_rect.max.y <= trig_tall_settled.min.y || opt1_tall_rect.min.y >= trig_tall_settled.max.y,
        "tall dropdown overlapped trigger button instead of flipping upward: opt1={opt1_tall_rect:?}, trigger={trig_tall_settled:?}"
    );
}

#[test]
fn probe_detail_view_narrow_light_and_960px_min_width_preplay_visible() {
    use kino_lib::core::emby::SharedImageCache;
    use kino_lib::core::event_bus::CoreEventBus;
    use kino_lib::core::store::ConfigStore;
    use kino_lib::ui::detail_view::{render_detail_view, DetailViewState};
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::i18n::UiLang;
    use kino_lib::ui::texture_cache::TextureCache;
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};

    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let light = ThemeTokens::for_mode(ThemeMode::Light);

    // 2. DetailView narrow < 900px Light mode readability + 960px min window width selector visibility
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("adv_detail_ui_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
    let bus = CoreEventBus::noop();
    let image_cache: SharedImageCache = Arc::new(Mutex::new(
        kino_lib::core::emby::ImageCache::new(64),
    ));
    let mut textures = TextureCache::default();

    let sample_item = json!({
        "Id": "ep-1",
        "Name": "Test Episode",
        "Type": "Movie",
        "Overview": "Sample overview",
        "MediaSources": [{
            "Id": "src-1",
            "Name": "1080p HEVC",
            "Container": "mkv",
            "Bitrate": 8_000_000u64,
            "Size": 420_000_000u64,
            "MediaStreams": [
                { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 1920, "Height": 1080 },
                { "Type": "Audio", "Index": 1, "Codec": "aac", "DisplayTitle": "Japanese AAC" },
                { "Type": "Subtitle", "Index": 2, "Codec": "ass", "DisplayTitle": "简体中文" }
            ]
        }]
    });

    for (win_w, label) in [
        (840.0_f32, "narrow_840px"),
        (960.0_f32, "min_window_960px"),
        (990.0_f32, "mid_window_990px"),
    ] {
        // 1. Collapsed by default: right-side hero stays unobstructed, compact capsule summary visible
        let mut collapsed_state = DetailViewState {
            server_id: "srv-1".into(),
            item_id: "ep-1".into(),
            item: Some(sample_item.clone()),
            preplay_expanded: false,
            ..Default::default()
        };
        let mut out_collapsed = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(win_w, 960.0),
                )),
                time: Some(0.0),
                ..Default::default()
            },
            |ui| {
                egui::Panel::left("test_rail")
                    .exact_size(60.0)
                    .frame(egui::Frame::NONE)
                    .show(ui, |_| {});
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(light.canvas))
                    .show(ui, |ui| {
                        let _ = render_detail_view(
                            ui,
                            &light,
                            UiLang::Zh,
                            &mut collapsed_state,
                            "off",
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
        out_collapsed.textures_delta.clear();
        let texts_collapsed = collect_text_shapes(&out_collapsed.shapes);
        assert!(
            !texts_collapsed.iter().any(|(_, t, _, _)| t == "片源版本"),
            "[{label}] collapsed pre-play state must not render expanded '片源版本' selector over hero"
        );
        let expected_cap = if win_w < 960.0 {
            "片源与字幕: 1080p · Japanese · 自动字幕"
        } else {
            "1080p · Japanese · 自动字幕"
        };
        assert!(
            texts_collapsed
                .iter()
                .any(|(_, t, _, _)| t == expected_cap),
            "[{label}] collapsed DetailView missing compact capsule '{expected_cap}'"
        );

        // 2. Expanded pre-play selector (inline bar <900px, Order::Foreground glass overlay >=900px)
        let mut detail_state = DetailViewState {
            server_id: "srv-1".into(),
            item_id: "ep-1".into(),
            item: Some(sample_item.clone()),
            preplay_expanded: true,
            ..Default::default()
        };
        let mut out_det_opt = None;
        for step in 0..2 {
            let mut o = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(win_w, 960.0),
                    )),
                    time: Some(0.1 + step as f64 * 0.05),
                    ..Default::default()
                },
                |ui| {
                    egui::Panel::left("test_rail")
                        .exact_size(60.0)
                        .frame(egui::Frame::NONE)
                        .show(ui, |_| {});
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(light.canvas))
                        .show(ui, |ui| {
                            let _ = render_detail_view(
                                ui,
                                &light,
                                UiLang::Zh,
                                &mut detail_state,
                                "off",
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
            o.textures_delta.clear();
            out_det_opt = Some(o);
        }
        let out_det = out_det_opt.unwrap();

        let texts = collect_text_shapes(&out_det.shapes);
        for req_label in [
            "片源版本",
            "音轨",
            "主字幕",
            "次字幕",
            "字幕搜索",
            "外部播放器",
            "Anime4K",
            "跳过标记",
        ] {
            assert!(
                texts.iter().any(|(_, t, _, _)| t == req_label),
                "[{label}] expanded DetailView missing pre-play control '{req_label}'"
            );
        }
        // In Apple silver-white Light mode, both inline (<900px) and Order::Foreground glass overlay (>=900px)
        // use dark-on-light Apple monochrome tokens (`light.muted` labels + `light.text` pill ink).
        let ver_color = texts
            .iter()
            .find(|(_, t, _, _)| t == "片源版本")
            .map(|(_, _, c, _)| *c)
            .unwrap();
        assert_eq!(
            ver_color, light.muted,
            "[{label}] Light mode pre-play label '片源版本' must use light.muted"
        );
        let sub_btn_color = texts
            .iter()
            .find(|(_, t, _, _)| t == "字幕搜索")
            .map(|(_, _, c, _)| *c)
            .unwrap();
        assert_eq!(
            sub_btn_color, light.text,
            "[{label}] Light mode pre-play pill '字幕搜索' must use light.text"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn probe_federated_alert_banner_bounds_and_redacted_tooltip() {
    use kino_lib::core::emby::{
        FederatedHomeBundle, FederatedServerError, ImageCache, SharedImageCache,
    };
    use kino_lib::core::event_bus::CoreEventBus;
    use kino_lib::core::store::{ConfigStore, PublicServerProfile};
    use kino_lib::ui::federated_view::{render_federated_view, FederatedViewState};
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::i18n::UiLang;
    use kino_lib::ui::texture_cache::TextureCache;
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("adv_fed_ui_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
    let bus = CoreEventBus::noop();
    let image_cache: SharedImageCache = Arc::new(Mutex::new(ImageCache::new(64)));

    let servers = vec![
        PublicServerProfile {
            id: "srv-1".into(),
            name: "Anime 动漫服".into(),
            url: "https://secret.private-emby.example:8096".into(),
            backup_urls: vec!["http://backup.private-emby.example:8097".into()],
            username: "user".into(),
            user_id: "u1".into(),
            authenticated: true,
            device_id: "dev-1".into(),
            client_preset: "senplayer".into(),
            client_name: "NERV".into(),
            device_name: "PC".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        },
        PublicServerProfile {
            id: "srv-bare".into(),
            name: "Bare + Proxy Node".into(),
            url: "bare-secret.internal:8096".into(),
            backup_urls: vec![],
            username: "user".into(),
            user_id: "u2".into(),
            authenticated: true,
            device_id: "dev-2".into(),
            client_preset: "senplayer".into(),
            client_name: "NERV".into(),
            device_name: "PC".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: "socks5://proxy-secret.internal:1080".into(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        },
        PublicServerProfile {
            id: "srv-v6".into(),
            name: "IPv6 Node".into(),
            url: "https://[2001:db8:cafe::1]:8096".into(),
            backup_urls: vec![],
            username: "user".into(),
            user_id: "u3".into(),
            authenticated: true,
            device_id: "dev-3".into(),
            client_preset: "senplayer".into(),
            client_name: "NERV".into(),
            device_name: "PC".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.10".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        },
    ];

    // (a) 250+ char error with unredacted URL + query secret
    let long_url_err = "http://secret.private-emby.example:8096/emby/Users/u1/Items/Latest?Limit=12&Fields=PrimaryImageAspectRatio,Overview,ProductionYear,CommunityRating,OfficialRating,Genres,MediaSources,MediaStreams,UserData&EnableImageTypes=Primary,Backdrop,Thumb&api_key=supersecret_tok";
    assert!(long_url_err.len() >= 250);

    // (b) bare-hostname error matching url/backup_urls + newline
    let bare_host_err = "DNS lookup failed for secret.private-emby.example\nfallback backup.private-emby.example:8097 unreachable";
    // (c) long server_name edge case + newline error
    let long_server_name =
        "UltraLongFederatedClusterNodeServerName-EdgeCase-0123456789-AlphaBetaGammaDeltaEpsilon";

    let forbidden_leaks = [
        "secret.private-emby.example",
        "backup.private-emby.example",
        "bare-secret.internal",
        "proxy-secret.internal",
        "2001:db8:cafe::1",
        "supersecret_tok",
    ];

    for win_w in [960.0_f32, 1280.0_f32] {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut textures = TextureCache::default();

        let mut fed_state = FederatedViewState {
            home_bundle: Some(FederatedHomeBundle {
                resume: vec![],
                next_up: vec![],
                latest: vec![],
                errors: vec![
                    FederatedServerError {
                        server_id: "srv-1".into(),
                        server_name: "Anime 动漫服".into(),
                        message: long_url_err.into(),
                    },
                    FederatedServerError {
                        server_id: "srv-2".into(),
                        server_name: "Backup Node".into(),
                        message: bare_host_err.into(),
                    },
                    FederatedServerError {
                        server_id: "srv-3".into(),
                        server_name: long_server_name.into(),
                        message: "Line1 timeout\nLine2 upstream reset".into(),
                    },
                    FederatedServerError {
                        server_id: "srv-bare".into(),
                        server_name: "Bare + Proxy Node".into(),
                        message: "Connect bare-secret.internal:8096 via proxy-secret.internal failed"
                            .into(),
                    },
                    FederatedServerError {
                        server_id: "srv-v6".into(),
                        server_name: "IPv6 Node".into(),
                        message: "Dial tcp 2001:db8:cafe::1 connection refused".into(),
                    },
                    FederatedServerError {
                        server_id: "srv-fallback".into(),
                        server_name: String::new(),
                        message: "Fallback ID badge check".into(),
                    },
                    FederatedServerError {
                        server_id: String::new(),
                        server_name: String::new(),
                        message: "No-badge error row check".into(),
                    },
                ],
            }),
            ..Default::default()
        };

        let run_frame = |time: f64, events: Vec<egui::Event>, state: &mut FederatedViewState, tex: &mut TextureCache| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(win_w, 720.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::Panel::left("test_rail")
                    .exact_size(60.0)
                    .frame(egui::Frame::NONE)
                    .show(ui, |_| {});
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(tokens.canvas))
                    .show(ui, |ui| {
                        let _ = render_federated_view(
                            ui,
                            &tokens,
                            UiLang::Zh,
                            state,
                            &servers,
                            false,
                            tex,
                            rt.handle(),
                            &bus,
                            &store,
                            &image_cache,
                            None,
                        );
                    });
            });
            out.textures_delta.clear();
            out
        };

        // 1. Non-hovered frame assertions
        let out_idle = run_frame(0.0, vec![], &mut fed_state, &mut textures);
        let rects = collect_rect_shapes(&out_idle.shapes);
        let texts = collect_text_shapes(&out_idle.shapes);

        let expected_banner_fill = tokens.warn.gamma_multiply(0.14);
        let banner_rect = rects
            .iter()
            .find(|(r, fill, _)| *fill == expected_banner_fill && r.width() > 200.0)
            .map(|(r, ..)| *r)
            .unwrap_or_else(|| panic!("[win_w={win_w}] amber warning banner Frame not found"));

        assert!(
            banner_rect.min.x >= 60.0,
            "[win_w={win_w}] banner overlapped 60px rail: {banner_rect:?}"
        );
        assert!(
            banner_rect.max.x <= win_w - 24.0 + 1.0,
            "[win_w={win_w}] banner overflowed right margin ({}): {banner_rect:?}",
            win_w - 24.0
        );

        let mut banner_text_count = 0usize;
        for (text_rect, text, _, _) in &texts {
            for leak in forbidden_leaks {
                assert!(
                    !text.contains(leak),
                    "[win_w={win_w}] unredacted '{leak}' leaked in non-hovered text: {text}"
                );
            }
            if text_rect.center().y >= banner_rect.min.y
                && text_rect.center().y <= banner_rect.max.y
            {
                banner_text_count += 1;
                assert!(
                    !text.trim().is_empty(),
                    "[win_w={win_w}] unexpected empty text shape inside banner: {text_rect:?}"
                );
                assert!(
                    text_rect.max.x <= banner_rect.max.x - 13.0,
                    "[win_w={win_w}] banner text '{text}' overflowed SPEC banner margin (max.x <= banner.max.x - 13): text={text_rect:?}, banner={banner_rect:?}"
                );
            }
        }
        assert!(
            banner_text_count >= 14,
            "[win_w={win_w}] expected header + 7 error rows inside banner, saw {banner_text_count} text shapes"
        );
        assert!(
            texts
                .iter()
                .any(|(_, t, _, _)| t.contains("DNS lookup failed for <redacted-host>")),
            "[win_w={win_w}] bare-hostname error row not found or not redacted"
        );
        assert!(
            texts
                .iter()
                .any(|(_, t, _, _)| t.starts_with("UltraLongFederatedClusterNode")),
            "[win_w={win_w}] long server_name edge-case badge not found"
        );
        assert!(
            texts
                .iter()
                .any(|(_, t, _, _)| t.contains("Connect <redacted-host> via <redacted-host> failed")),
            "[win_w={win_w}] scheme-less bare-secret.internal / socks5 proxy-secret.internal redaction missing"
        );
        assert!(
            texts
                .iter()
                .any(|(_, t, _, _)| t.contains("Dial tcp <redacted-host> connection refused")),
            "[win_w={win_w}] unbracketed IPv6 2001:db8:cafe::1 redaction missing"
        );
        assert!(
            texts.iter().any(|(_, t, _, _)| t == "srv-fallback"),
            "[win_w={win_w}] server_id fallback badge 'srv-fallback' not rendered"
        );

        let badge_pills_in_banner: Vec<egui::Rect> = rects
            .iter()
            .filter(|(r, fill, _)| {
                *fill == tokens.well
                    && r.center().y >= banner_rect.min.y
                    && r.center().y <= banner_rect.max.y
            })
            .map(|(r, ..)| *r)
            .collect();
        assert_eq!(
            badge_pills_in_banner.len(),
            6,
            "[win_w={win_w}] expected 6 badge pills (skipping empty server_name+server_id row), got {}: {badge_pills_in_banner:?}",
            badge_pills_in_banner.len()
        );
        let no_badge_msg_rect = texts
            .iter()
            .find(|(_, t, _, _)| t == "No-badge error row check")
            .map(|(r, ..)| *r)
            .expect("No-badge error row check rendered");
        assert!(
            badge_pills_in_banner
                .iter()
                .all(|pill| no_badge_msg_rect.center().y < pill.min.y
                    || no_badge_msg_rect.center().y > pill.max.y),
            "[win_w={win_w}] empty-server row must not render a badge pill: msg={no_badge_msg_rect:?}, pills={badge_pills_in_banner:?}"
        );

        let idle_url_matches = texts
            .iter()
            .filter(|(_, t, _, _)| t.contains("/emby/Users/u1/Items/Latest"))
            .count();
        assert_eq!(
            idle_url_matches, 1,
            "[win_w={win_w}] expected exactly 1 inline URL error shape before hover, got {idle_url_matches}"
        );

        let truncated_msg_rect = texts
            .iter()
            .find(|(_, t, _, _)| t.starts_with("http://<redacted-host>/emby/Users/u1"))
            .map(|(r, ..)| *r)
            .unwrap_or_else(|| {
                panic!("[win_w={win_w}] redacted long URL error label not found in banner")
            });

        // 2. Hovered frame assertions: tooltip opens with full redacted error path, zero raw host/secret
        ctx.all_styles_mut(|s| s.interaction.tooltip_delay = 0.0);
        let hover_pos = truncated_msg_rect.center();
        let _ = run_frame(
            0.1,
            vec![egui::Event::PointerMoved(hover_pos)],
            &mut fed_state,
            &mut textures,
        );
        let _ = run_frame(0.20, vec![], &mut fed_state, &mut textures);
        let out_hover = run_frame(0.75, vec![], &mut fed_state, &mut textures);
        let hover_rects = collect_rect_shapes(&out_hover.shapes);
        let hover_texts = collect_text_shapes(&out_hover.shapes);

        for (_, text, _, _) in &hover_texts {
            for leak in forbidden_leaks {
                assert!(
                    !text.contains(leak),
                    "[win_w={win_w}] unredacted '{leak}' leaked in hovered frame/tooltip: {text}"
                );
            }
        }
        let tooltip_matches: Vec<_> = hover_texts
            .iter()
            .filter(|(r, t, _, _)| {
                t.contains("<redacted-host>")
                    && t.contains("/emby/Users/u1/Items/Latest")
                    && t.contains("OfficialRating")
                    && t.contains("api_key=***")
                    && (*r != truncated_msg_rect)
            })
            .collect();
        assert!(
            !tooltip_matches.is_empty(),
            "[win_w={win_w}] tooltip did not open with full redacted error path; hover_pos={hover_pos:?}, truncated_msg_rect={truncated_msg_rect:?}, texts={:?}",
            hover_texts.iter().map(|(r, t, _, _)| (r, t.as_str())).collect::<Vec<_>>()
        );
        for (tooltip_text_rect, ..) in &tooltip_matches {
            assert!(
                tooltip_text_rect.max.x <= win_w,
                "[win_w={win_w}] tooltip text overflowed window right edge: {tooltip_text_rect:?}"
            );
            let tooltip_rect = hover_rects
                .iter()
                .filter(|(bg, fill, _)| {
                    *fill != egui::Color32::TRANSPARENT
                        && *fill != expected_banner_fill
                        && *fill != tokens.canvas
                        && *fill != tokens.well
                        && bg.min.x <= tooltip_text_rect.min.x + 1.0
                        && bg.max.x >= tooltip_text_rect.max.x - 1.0
                        && bg.min.y <= tooltip_text_rect.min.y + 1.0
                        && bg.max.y >= tooltip_text_rect.max.y - 1.0
                })
                .map(|(bg, ..)| *bg)
                .min_by(|a, b| a.area().total_cmp(&b.area()))
                .unwrap_or_else(|| {
                    panic!("[win_w={win_w}] tooltip popup frame rect not found for {tooltip_text_rect:?}")
                });
            assert!(
                tooltip_rect.max.x <= win_w,
                "[win_w={win_w}] tooltip frame overflowed window right edge: {tooltip_rect:?}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// =========================================================================
// Gate 1 Milestone 3: Plan B (libmpv + Liquid Glass) & Plan A (Theater UI)
// =========================================================================

fn has_callback_shape(shape: &egui::epaint::Shape) -> bool {
    match shape {
        egui::epaint::Shape::Callback(_) => true,
        egui::epaint::Shape::Vec(v) => v.iter().any(has_callback_shape),
        _ => false,
    }
}

#[test]
fn probe_plan_b_libmpv_abi_discovery_env_bypass_and_liquid_glass_contracts() {
    use kino_lib::core::libmpv_sys::{
        find_libmpv_candidates, find_libmpv_candidates_with, has_libmpv_candidate,
        is_external_mpv_forced, mpv_opengl_fbo, mpv_opengl_init_params, mpv_render_param,
        LibmpvApi, MPV_CLIENT_API_MIN_MAJOR,
    };
    use kino_lib::core::mpv_engine::{MpvBackendKind, MpvEngine};
    use kino_lib::ui::glass_blur::{
        build_frosted_backdrop_shapes, DEFAULT_GLASS_NOISE, DEFAULT_GLASS_SATURATION,
    };
    use std::path::PathBuf;

    // 1. 16-byte C ABI layouts for mpv_render_param / mpv_opengl_fbo / mpv_opengl_init_params
    assert_eq!(std::mem::size_of::<mpv_render_param>(), 16);
    assert_eq!(std::mem::size_of::<mpv_opengl_fbo>(), 16);
    assert_eq!(std::mem::size_of::<mpv_opengl_init_params>(), 16);

    // 2. 4-step DLL search order
    let exe = PathBuf::from(r"C:\Apps\Kino");
    let cwd = PathBuf::from(r"D:\Workspace");
    let manifest = PathBuf::from(r"E:\Repo\kino");
    let ordered = find_libmpv_candidates_with(Some(&exe), Some(&cwd), Some(&manifest));
    assert_eq!(ordered[0], exe.join("libmpv-2.dll"));
    assert_eq!(ordered[1], exe.join("mpv").join("libmpv-2.dll"));
    assert_eq!(
        ordered[2],
        exe.join("resources").join("mpv").join("libmpv-2.dll")
    );
    assert_eq!(
        ordered[3],
        manifest.join("resources").join("mpv").join("libmpv-2.dll")
    );
    assert!(
        find_libmpv_candidates()
            .iter()
            .any(|p| p.ends_with(PathBuf::from("resources").join("mpv").join("libmpv-2.dll"))),
        "default candidate list must include resources/mpv/libmpv-2.dll"
    );

    // 3. Real bundled resources/mpv/libmpv-2.dll dynamic load & ABI check
    let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("resources")
        .join("mpv")
        .join("libmpv-2.dll");
    assert!(
        bundled.is_file(),
        "resources/mpv/libmpv-2.dll must exist for Gate 1"
    );
    let api = LibmpvApi::load_from_candidates(std::slice::from_ref(&bundled))
        .expect("bundled resources/mpv/libmpv-2.dll must load via LoadLibraryW");
    let api_ver = unsafe { (api.mpv_client_api_version)() };
    assert!(
        api_ver >= MPV_CLIENT_API_MIN_MAJOR,
        "libmpv client API version too old: 0x{api_ver:x}"
    );
    drop(api);

    // 4. KINO_FORCE_EXTERNAL_MPV=1 bypass / fallback + missing DLL error
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev = std::env::var_os("KINO_FORCE_EXTERNAL_MPV");

    std::env::remove_var("KINO_FORCE_EXTERNAL_MPV");
    assert!(!is_external_mpv_forced());
    assert!(has_libmpv_candidate());
    assert!(MpvEngine::default().can_use_inprocess_libmpv());

    std::env::set_var("KINO_FORCE_EXTERNAL_MPV", "1");
    assert!(is_external_mpv_forced());
    assert!(!has_libmpv_candidate());
    let bypass_err = LibmpvApi::load()
        .err()
        .expect("KINO_FORCE_EXTERNAL_MPV=1 must block LibmpvApi::load()");
    assert!(bypass_err.contains("KINO_FORCE_EXTERNAL_MPV"));
    let engine = MpvEngine::default();
    assert!(!engine.can_use_inprocess_libmpv());
    assert_eq!(engine.backend_kind(), MpvBackendKind::ExternalMpv);

    if let Some(p) = prev {
        std::env::set_var("KINO_FORCE_EXTERNAL_MPV", p);
    } else {
        std::env::remove_var("KINO_FORCE_EXTERNAL_MPV");
    }

    let missing_err = LibmpvApi::load_from_candidates(&[PathBuf::from(
        r"Z:\definitely_missing_dir\libmpv-2.dll",
    )])
    .err()
    .expect("missing libmpv path must return Err");
    assert!(missing_err.contains("libmpv-2.dll"));

    // 5. Liquid Glass constants & COMPOSITE_FRAG_SRC noise/rim uniforms + callback emission
    assert!(
        (1.25..=1.35).contains(&DEFAULT_GLASS_SATURATION),
        "DEFAULT_GLASS_SATURATION={DEFAULT_GLASS_SATURATION} out of [1.25, 1.35]"
    );
    assert!(
        (0.012..=0.018).contains(&DEFAULT_GLASS_NOISE),
        "DEFAULT_GLASS_NOISE={DEFAULT_GLASS_NOISE} out of [0.012, 0.018]"
    );
    let glass_src = include_str!("../src/ui/glass_blur.rs");
    for needle in [
        "uniform float u_saturation;",
        "uniform float u_noise_strength;",
        "uniform vec4 u_specular_rim;",
        "if (cov > 0.0 && u_noise_strength > 0.0)",
        "top_fade * u_specular_rim.a",
        "0.22 * u_specular_rim.a",
    ] {
        assert!(
            glass_src.contains(needle),
            "glass_blur.rs COMPOSITE_FRAG_SRC missing '{needle}'"
        );
    }

    let ctx = egui::Context::default();
    let mut root_has_cb = false;
    let mut fallback_has_cb = true;
    let mut out = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        },
        |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(320.0, 180.0));
            let cb_shapes = build_frosted_backdrop_shapes(
                ui,
                rect,
                16.0,
                egui::Color32::from_rgba_unmultiplied(16, 16, 20, 184),
                24.0,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                DEFAULT_GLASS_SATURATION,
                true,
            );
            root_has_cb = cb_shapes.iter().any(has_callback_shape);

            let fb_shapes = build_frosted_backdrop_shapes(
                ui,
                rect,
                16.0,
                egui::Color32::from_rgba_unmultiplied(16, 16, 20, 244),
                24.0,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 38),
                DEFAULT_GLASS_SATURATION,
                false,
            );
            fallback_has_cb = fb_shapes.iter().any(has_callback_shape);
        },
    );
    out.textures_delta.clear();
    assert!(root_has_cb, "on_opaque_canvas=true must emit Liquid Glass PaintCallback");
    assert!(!fallback_has_cb, "on_opaque_canvas=false must emit vector fallback only");
}

#[test]
fn probe_plan_a_more_menu_clamping_esc_telemetry_isolation_and_topbar_widths() {
    use kino_lib::core::event_bus::CoreEventBus;
    use kino_lib::core::mpv_engine::MpvStateSnapshot;
    use kino_lib::core::store::{PlayerSettings, PublicServerProfile};
    use kino_lib::core::thumbnails::ThumbnailManager;
    use kino_lib::ui::fonts::install_fonts;
    use kino_lib::ui::i18n::UiLang;
    use kino_lib::ui::texture_cache::TextureCache;
    use kino_lib::ui::theater_player::{
        handle_theater_hotkeys, render_theater_overlay, TheaterPlayerState, TheaterPopover,
    };
    use kino_lib::ui::theme::{ThemeMode, ThemeTokens};

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let dir = std::env::temp_dir().join(format!("adv_plan_a_{}", Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let bus = CoreEventBus::noop();
    let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
    let mut textures = TextureCache::default();
    let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

    let server = PublicServerProfile {
        id: "srv-uhd".into(),
        name: "UHD 影院集群".into(),
        url: "http://127.0.0.1:8096".into(),
        backup_urls: vec![],
        username: "viewer".into(),
        user_id: "u-1".into(),
        authenticated: true,
        device_id: "dev-1".into(),
        client_preset: "senplayer".into(),
        client_name: "Kino".into(),
        device_name: "PC".into(),
        client_version: "1.0.1".into(),
        user_agent: "Kino/1.0.1".into(),
        proxy_url: String::new(),
        allow_invalid_certs: false,
        disable_transcoding: true,
        server_version: "4.8.10".into(),
        last_connected_at: 0,
        last_watched_at: 0,
    };

    let base_mpv = MpvStateSnapshot {
        running: true,
        embedded: true,
        pause: false,
        time_pos: 42.0,
        duration: 1800.0,
        volume: 100.0,
        speed: 1.0,
        video_width: 1920,
        video_height: 1080,
        video_fps: 29.97,
        video_codec: "H.265 / HEVC (High Efficiency Video Coding)".into(),
        hwdec_current: "d3d11va".into(),
        video_primaries: "bt.709".into(),
        video_gamma: "bt.1886".into(),
        audio_codec: "ac3".into(),
        audio_channels: "5.1(side)".into(),
        audio_bitrate: 640_000.0,
        cache_duration: 60.0,
        cache_speed: 321_536.0,
        demuxer_cache_bytes: 22_020_096,
        frame_drop_count: 0,
        decoder_frame_drop_count: 0,
        sub_delay: 0.0,
        secondary_sub_delay: 0.0,
        audio_delay: 0.0,
        track_list: vec![
            json!({ "id": 1, "type": "audio", "title": "English AC3", "lang": "eng", "codec": "ac3", "selected": true }),
            json!({ "id": 1, "type": "sub", "title": "简繁特效", "lang": "chi", "codec": "ass", "selected": true }),
            json!({ "id": 2, "type": "sub", "title": "English", "lang": "eng", "codec": "srt", "selected": false }),
        ],
        primary_sid: Some(1),
        secondary_sid: Some(2),
        secondary_sub_visibility: true,
        ..Default::default()
    };

    // 1. MoreMenu clamping left of open episodes drawer + Escape dismissal
    {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut settings = PlayerSettings::default();
        let mut state = TheaterPlayerState {
            active: true,
            server_id: server.id.clone(),
            item_id: "ep-1".into(),
            title: "双城之战 · S02E05 - 荆棘与玫瑰".into(),
            subtitle: server.name.clone(),
            episodes_drawer_open: true,
            active_popover: TheaterPopover::MoreMenu,
            mpv_state: base_mpv.clone(),
            server_ping_ms: Some(28),
            episodes: vec![json!({ "Id": "ep-1", "Name": "Ep 1", "IndexNumber": 1, "UserData": {} })],
            ..Default::default()
        };

        let mut last_shapes = Vec::new();
        for step in 0..=6 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1280.0, 720.0),
                    )),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_theater_overlay(
                        ui,
                        &tokens,
                        UiLang::Zh,
                        &mut settings,
                        Some(&server),
                        &mut state,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &thumbnails,
                    );
                },
            );
            out.textures_delta.clear();
            last_shapes = out.shapes;
        }
        assert!(
            last_shapes.iter().any(|cs| has_callback_shape(&cs.shape)),
            "MoreMenu on ROOT must emit Liquid Glass callback"
        );
        let drawer_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("theater_episodes_drawer")))
            .expect("episodes drawer rect");
        let more_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("theater_more_menu_popover")))
            .expect("MoreMenu popover rect");
        assert!(
            more_rect.max.x < drawer_rect.min.x,
            "MoreMenu ({more_rect:?}) overlapped episodes drawer ({drawer_rect:?})"
        );

        let mut out_esc = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(1280.0, 720.0),
                )),
                time: Some(0.40),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| {
                let _ = handle_theater_hotkeys(&ctx, &mut state);
            },
        );
        out_esc.textures_delta.clear();
        assert_eq!(
            state.active_popover,
            TheaterPopover::None,
            "Escape must dismiss TheaterPopover::MoreMenu"
        );
    }

    // 2. Telemetry card & floating HUD: zero debug strings + strict CN/EN isolation + no phosphor in Monospace
    let telemetry_cases: &[(UiLang, Option<i64>, &[&str], &[&str])] = &[
        (
            UiLang::Zh,
            Some(2),
            &[
                "实时遥测",
                "1920×1080 · HEVC · 29.97 fps",
                "D3D11VA · BT.709 / BT.1886",
                "AC3 5.1 · 640 kbps",
                "主 #1 · 次 #2 (防重叠)",
                "主 0.0s · 次 0.0s · 音 0.0s",
                "原始画质 · BT.2446a · 100%",
                "FPS 30.0",
            ],
            &["Live Telemetry", "HWDec", "Dual Sub", "Primary", "Secondary", "drops"],
        ),
        (
            UiLang::Zh,
            None,
            &["主 #1 · 次 关", "314 KB/s · 60.0s (21 MB) · 0 丢帧"],
            &["Live Telemetry", "Secondary Off", "0 drops"],
        ),
        (
            UiLang::En,
            Some(2),
            &[
                "Live Telemetry",
                "1920×1080 · HEVC · 29.97 fps",
                "D3D11VA · BT.709 / BT.1886",
                "AC3 5.1 · 640 kbps",
                "Primary #1 · Secondary #2 (Clean)",
                "Pri 0.0s · Sec 0.0s · Aud 0.0s",
                "Original · BT.2446a · 100%",
                "Speed 314 KB/s",
            ],
            &["实时遥测", "硬解", "双字幕", "防重叠", "丢帧", "原始画质", "网速", "缓冲"],
        ),
        (
            UiLang::En,
            None,
            &["Primary #1 · Secondary Off", "314 KB/s · 60.0s (21 MB) · 0 drops"],
            &["实时遥测", "次 关", "丢帧"],
        ),
    ];

    for (lang, sec_sid, required_strs, forbidden_lang_strs) in telemetry_cases {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut settings = PlayerSettings::default();
        let mut mpv = base_mpv.clone();
        mpv.secondary_sid = *sec_sid;
        let mut state = TheaterPlayerState {
            active: true,
            server_id: server.id.clone(),
            item_id: "ep-1".into(),
            title: "Blade Runner 2049".into(),
            show_stats: true,
            mpv_state: mpv,
            server_ping_ms: Some(42),
            ..Default::default()
        };

        let mut shapes = Vec::new();
        for step in 0..=3 {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::pos2(0.0, 0.0),
                        egui::vec2(1280.0, 720.0),
                    )),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                },
                |ui| {
                    let _ = render_theater_overlay(
                        ui,
                        &tokens,
                        *lang,
                        &mut settings,
                        Some(&server),
                        &mut state,
                        &mut textures,
                        rt.handle(),
                        &bus,
                        &thumbnails,
                    );
                },
            );
            out.textures_delta.clear();
            shapes = out.shapes;
        }

        let stats_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("theater_nerd_stats_panel")))
            .expect("telemetry card rect");
        let hud_rect = ctx
            .memory(|m| m.area_rect(egui::Id::unique("theater_permanent_telemetry_hud")))
            .expect("telemetry hud rect");

        let telemetry_texts: Vec<String> = collect_text_shapes(&shapes)
            .into_iter()
            .filter(|(r, ..)| stats_rect.intersects(*r) || hud_rect.intersects(*r))
            .map(|(_, t, ..)| t)
            .collect();

        for req in *required_strs {
            assert!(
                telemetry_texts.iter().any(|t| t.contains(req)),
                "[{lang:?} sec={sec_sid:?}] missing expected telemetry text '{req}' in {telemetry_texts:?}"
            );
        }
        for txt in &telemetry_texts {
            for debug_noise in ["Some(", "None", "(strip)", "(side)", "Zoom", "High Efficiency"] {
                assert!(
                    !txt.contains(debug_noise),
                    "[{lang:?}] telemetry text '{txt}' leaked Rust debug/clutter '{debug_noise}'"
                );
            }
            for bad_lang in *forbidden_lang_strs {
                assert!(
                    !txt.contains(bad_lang),
                    "[{lang:?}] cross-language leak '{bad_lang}' in telemetry text '{txt}'"
                );
            }
        }

        // Verify zero egui_phosphor glyphs in Monospace shapes
        fn assert_no_phosphor_in_mono(shape: &egui::epaint::Shape) {
            match shape {
                egui::epaint::Shape::Vec(v) => v.iter().for_each(assert_no_phosphor_in_mono),
                egui::epaint::Shape::Text(ts) => {
                    let is_mono = ts
                        .galley
                        .job
                        .sections
                        .iter()
                        .any(|s| s.format.font_id.family == egui::FontFamily::Monospace);
                    if is_mono {
                        for ch in ts.galley.text().chars() {
                            assert!(
                                !('\u{E000}'..='\u{F8FF}').contains(&ch),
                                "Phosphor PUA glyph U+{:04X} found in Monospace text '{}'",
                                ch as u32,
                                ts.galley.text()
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        for cs in &shapes {
            assert_no_phosphor_in_mono(&cs.shape);
        }
    }

    // 3. Top bar non-overlap at 1280px, 1440px, 1920px & single server name
    for (win_w, win_h) in [(1280.0_f32, 720.0_f32), (1440.0, 900.0), (1920.0, 1080.0)] {
        for lang in [UiLang::Zh, UiLang::En] {
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let mut settings = PlayerSettings::default();
            let mut state = TheaterPlayerState {
                active: true,
                server_id: server.id.clone(),
                item_id: "ep-1".into(),
                title: "新世纪福音战士：终极测试篇 · S01E01 - 1280/1440/1920 顶栏无重叠验收".into(),
                subtitle: server.name.clone(),
                mpv_state: base_mpv.clone(),
                server_ping_ms: Some(1411),
                ..Default::default()
            };

            let mut shapes = Vec::new();
            for step in 0..=2 {
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::pos2(0.0, 0.0),
                            egui::vec2(win_w, win_h),
                        )),
                        time: Some(step as f64 * 0.05),
                        ..Default::default()
                    },
                    |ui| {
                        let _ = render_theater_overlay(
                            ui,
                            &tokens,
                            lang,
                            &mut settings,
                            Some(&server),
                            &mut state,
                            &mut textures,
                            rt.handle(),
                            &bus,
                            &thumbnails,
                        );
                    },
                );
                out.textures_delta.clear();
                shapes = out.shapes;
            }

            let texts = collect_text_shapes(&shapes);
            let top_texts: Vec<_> = texts
                .iter()
                .filter(|(r, _, col, _)| r.max.y <= 70.0 && col.a() >= 180)
                .collect();

            let right_min_x = top_texts
                .iter()
                .filter(|(r, t, _, _)| t.contains("1411ms") || r.min.x > win_w * 0.65)
                .map(|(r, ..)| r.min.x)
                .fold(f32::INFINITY, f32::min);
            assert!(
                right_min_x.is_finite(),
                "[{win_w}x{win_h} {lang:?}] right cluster not found"
            );

            assert!(
                top_texts.iter().any(|(_, t, _, _)| t == &state.title),
                "[{win_w}x{win_h} {lang:?}] title truncated prematurely"
            );
            for (r, t, _, _) in &top_texts {
                if !t.contains("1411ms") && r.min.x < win_w * 0.65 {
                    assert!(
                        r.max.x < right_min_x - 4.0,
                        "[{win_w}x{win_h} {lang:?}] left topbar text '{t}' ({r:?}) overlapped right cluster (min_x={right_min_x})"
                    );
                }
            }

            let srv_count = top_texts
                .iter()
                .filter(|(_, t, _, _)| t.contains("UHD 影院集群"))
                .count();
            assert_eq!(
                srv_count, 1,
                "[{win_w}x{win_h} {lang:?}] server name must appear exactly ONCE in top bar, found {srv_count}"
            );
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}


