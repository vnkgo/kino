use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TestMpvState {
    pub time_pos: f64,
    pub duration: f64,
    pub video_width: i64,
    pub video_height: i64,
    pub video_fps: f64,
    pub cache_speed: f64,
    pub primary_sid: Option<i64>,
    pub secondary_sid: Option<i64>,
    pub sub_text: String,
    pub secondary_sub_text: String,
    #[serde(default)]
    pub hwdec_current: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TestHwndRects {
    pub main: [i32; 4],
    pub video: [i32; 4],
    pub overlay: [i32; 4],
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedTestState {
    pub route: String,
    pub theme: String,
    pub lang: String,
    pub topbar_collapsed: bool,
    pub sidebar_mode: String,
    pub libraries_open: bool,
    pub servers_count: usize,
    pub active_server_id: Option<String>,
    #[serde(default)]
    pub active_ping_ms: Option<u32>,
    pub home_loaded: bool,
    pub home_row_count: usize,
    pub library_items_count: usize,
    pub detail_item_id: Option<String>,
    pub detail_loaded: bool,
    pub mpv_running: bool,
    #[serde(default)]
    pub mpv_backend: String,
    pub mpv_state: TestMpvState,
    pub hwnd_rects: TestHwndRects,
    pub frame_count: u64,
    pub rss_bytes: u64,
    pub private_bytes: u64,
    pub transparency_supported: bool,
    pub popout_mpv: bool,
    #[serde(default)]
    pub settings_open: bool,
    #[serde(default)]
    pub episodes_drawer_open: bool,
    #[serde(default)]
    pub sidebar_drawer_open: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestActionPayload {
    pub action: String,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub collapsed: Option<bool>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub open: Option<bool>,
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub library_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub tab: Option<String>,
    #[serde(default)]
    pub sid: Option<Value>,
    #[serde(default)]
    pub index: Option<i64>,
    #[serde(default)]
    pub start_seconds: Option<f64>,
    #[serde(default)]
    pub pause: Option<bool>,
    #[serde(default)]
    pub loop_file: Option<bool>,
    #[serde(default)]
    pub seconds: Option<f64>,
    #[serde(default)]
    pub relative: Option<f64>,
    #[serde(default)]
    pub fraction: Option<f64>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub out_path: Option<String>,
    #[serde(default)]
    pub composite_mpv: Option<bool>,
    #[serde(default, alias = "y", alias = "scrollY")]
    pub offset_y: Option<f32>,
    #[serde(default)]
    pub ping_ms: Option<u32>,
    #[serde(default)]
    pub lock: Option<bool>,
    #[serde(default)]
    pub width: Option<f32>,
    #[serde(default)]
    pub height: Option<f32>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub drawer: Option<bool>,
}

pub struct PendingTestAction {
    pub payload: TestActionPayload,
    pub reply: oneshot::Sender<Result<Value, String>>,
}

#[derive(Clone)]
pub struct TestDriverHandle {
    state_snapshot: Arc<Mutex<SanitizedTestState>>,
    action_queue: Arc<Mutex<VecDeque<PendingTestAction>>>,
    repaint_cb: Arc<Mutex<Option<egui::Context>>>,
    enabled: Arc<AtomicBool>,
}

impl Default for TestDriverHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl TestDriverHandle {
    pub fn new() -> Self {
        Self {
            state_snapshot: Arc::new(Mutex::new(SanitizedTestState::default())),
            action_queue: Arc::new(Mutex::new(VecDeque::new())),
            repaint_cb: Arc::new(Mutex::new(None)),
            enabled: Arc::new(AtomicBool::new(false)),
        }
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn set_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_cb.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn update_state(&self, mut state: SanitizedTestState) {
        let (rss, priv_b) = query_process_memory_bytes();
        state.rss_bytes = rss;
        state.private_bytes = priv_b;
        if let Ok(mut guard) = self.state_snapshot.lock() {
            *guard = state;
        }
    }

    pub fn get_state(&self) -> SanitizedTestState {
        let mut st = self
            .state_snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let (rss, priv_b) = query_process_memory_bytes();
        st.rss_bytes = rss;
        st.private_bytes = priv_b;
        st
    }

    pub fn pop_action(&self) -> Option<PendingTestAction> {
        self.action_queue.lock().ok()?.pop_front()
    }

    pub async fn dispatch_action(&self, payload: TestActionPayload) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        {
            let mut q = self
                .action_queue
                .lock()
                .map_err(|_| "test action queue lock poisoned".to_string())?;
            q.push_back(PendingTestAction { payload, reply: tx });
        }
        if let Ok(guard) = self.repaint_cb.lock() {
            if let Some(ref ctx) = *guard {
                ctx.request_repaint();
            }
        }
        match tokio::time::timeout(std::time::Duration::from_secs(10), rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err("UI thread dropped test action reply".to_string()),
            Err(_) => Err("Timed out waiting for UI thread to execute test action".to_string()),
        }
    }

    /// Starts the loopback-only test HTTP server ONLY if `NERV_NATIVE_TEST_HTTP=127.0.0.1:<port>` is set.
    pub fn maybe_start(&self, rt: &tokio::runtime::Handle) {
        let Ok(bind_addr) = std::env::var("NERV_NATIVE_TEST_HTTP") else {
            return;
        };
        let trimmed = bind_addr.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let Ok(addr) = trimmed.parse::<std::net::SocketAddr>() else {
            eprintln!("[test_driver] Ignoring invalid NERV_NATIVE_TEST_HTTP address");
            return;
        };
        if !addr.ip().is_loopback() {
            eprintln!("[test_driver] Refusing non-loopback NERV_NATIVE_TEST_HTTP address");
            return;
        }

        self.enabled.store(true, Ordering::Release);
        let handle = self.clone();
        rt.spawn(async move {
            let listener = match TcpListener::bind(addr).await {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("[test_driver] Failed to bind {addr}: {e}");
                    return;
                }
            };
            loop {
                let Ok((stream, _peer)) = listener.accept().await else {
                    break;
                };
                let h = handle.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, h).await;
                });
            }
        });
    }
}

async fn handle_connection(mut stream: TcpStream, handle: TestDriverHandle) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];

    // Read until header terminator `\r\n\r\n`
    let header_end = loop {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = find_double_crlf(&buf) {
            break pos;
        }
        if buf.len() > 64 * 1024 {
            write_http_json(&mut stream, 413, "Payload Too Large", &json!({ "error": "headers too large" })).await?;
            return Ok(());
        }
    };

    let (method, path, content_length) = {
        let header_bytes = &buf[..header_end];
        let header_str = String::from_utf8_lossy(header_bytes);
        let mut lines = header_str.split("\r\n");
        let request_line = lines.next().unwrap_or("");
        let mut req_parts = request_line.split_whitespace();
        let method = req_parts.next().unwrap_or("").to_string();
        let raw_target = req_parts.next().unwrap_or("/");
        let path = raw_target.split('?').next().unwrap_or("/").to_string();

        let mut content_length: usize = 0;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }
        (method, path, content_length)
    };

    if content_length > 1024 * 1024 {
        write_http_json(&mut stream, 413, "Payload Too Large", &json!({ "error": "body too large" })).await?;
        return Ok(());
    }

    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let n = stream.read(&mut tmp).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body_end = (body_start + content_length).min(buf.len());
    let body = &buf[body_start..body_end];

    match (method.as_str(), path.as_str()) {
        ("GET", "/__test/state") => {
            let st = handle.get_state();
            let val = serde_json::to_value(&st).unwrap_or_else(|_| json!({}));
            write_http_json(&mut stream, 200, "OK", &val).await?;
        }
        ("POST", "/__test/action") => {
            let parsed: Result<TestActionPayload, _> = serde_json::from_slice(body);
            match parsed {
                Ok(payload) => match handle.dispatch_action(payload).await {
                    Ok(res) => {
                        write_http_json(&mut stream, 200, "OK", &json!({ "ok": true, "result": res })).await?;
                    }
                    Err(err) => {
                        write_http_json(&mut stream, 400, "Bad Request", &json!({ "ok": false, "error": err })).await?;
                    }
                },
                Err(e) => {
                    write_http_json(
                        &mut stream,
                        400,
                        "Bad Request",
                        &json!({ "ok": false, "error": format!("invalid json: {e}") }),
                    )
                    .await?;
                }
            }
        }
        _ => {
            write_http_json(
                &mut stream,
                404,
                "Not Found",
                &json!({ "error": "unknown endpoint" }),
            )
            .await?;
        }
    }

    Ok(())
}

fn find_double_crlf(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http_json(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    body: &Value,
) -> std::io::Result<()> {
    let payload = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&payload).await?;
    stream.flush().await?;
    Ok(())
}

#[cfg(windows)]
pub fn query_process_memory_bytes() -> (u64, u64) {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
        PrivateUsage: usize,
    }

    extern "system" {
        fn K32GetProcessMemoryInfo(
            process: HANDLE,
            ppsmem_counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    unsafe {
        let mut pmc: ProcessMemoryCountersEx = std::mem::zeroed();
        pmc.cb = std::mem::size_of::<ProcessMemoryCountersEx>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
            (pmc.WorkingSetSize as u64, pmc.PrivateUsage as u64)
        } else {
            (0, 0)
        }
    }
}

#[cfg(not(windows))]
pub fn query_process_memory_bytes() -> (u64, u64) {
    (0, 0)
}

pub fn query_process_rss_bytes() -> u64 {
    query_process_memory_bytes().0
}

#[cfg(windows)]
pub fn trim_process_working_set() {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    extern "system" {
        fn SetProcessWorkingSetSizeEx(
            h_process: HANDLE,
            dw_minimum_working_set_size: usize,
            dw_maximum_working_set_size: usize,
            flags: u32,
        ) -> i32;
    }

    unsafe {
        let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

#[cfg(not(windows))]
pub fn trim_process_working_set() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_state_serialization_omits_secrets() {
        let st = SanitizedTestState {
            route: "home".into(),
            theme: "dark".into(),
            lang: "zh".into(),
            topbar_collapsed: false,
            sidebar_mode: "hover".into(),
            libraries_open: false,
            servers_count: 1,
            active_server_id: Some("srv-1".into()),
            active_ping_ms: Some(42),
            home_loaded: true,
            home_row_count: 18,
            library_items_count: 0,
            detail_item_id: None,
            detail_loaded: false,
            mpv_running: false,
            mpv_backend: "libmpv-opengl".into(),
            mpv_state: TestMpvState {
                hwdec_current: "d3d11va".into(),
                ..Default::default()
            },
            hwnd_rects: TestHwndRects::default(),
            frame_count: 10,
            rss_bytes: 42_000_000,
            private_bytes: 38_000_000,
            transparency_supported: true,
            popout_mpv: false,
            settings_open: true,
            episodes_drawer_open: true,
            sidebar_drawer_open: true,
        };
        let s = serde_json::to_string(&st).unwrap();
        assert!(!s.contains("accessToken"));
        assert!(!s.contains("password"));
        assert!(s.contains("\"homeRowCount\":18"));
        assert!(s.contains("\"privateBytes\":38000000"));
        assert!(s.contains("\"detailLoaded\":false"));
        assert!(s.contains("\"activePingMs\":42"));
        assert!(s.contains("\"settingsOpen\":true"));
        assert!(s.contains("\"episodesDrawerOpen\":true"));
        assert!(s.contains("\"sidebarDrawerOpen\":true"));
        assert!(s.contains("\"mpvBackend\":\"libmpv-opengl\""));
        assert!(s.contains("\"hwdecCurrent\":\"d3d11va\""));
    }

    #[test]
    fn test_action_payload_parses_m3_actions() {
        let p_sel: TestActionPayload =
            serde_json::from_str(r#"{"action":"select_server","serverId":"srv-b"}"#).unwrap();
        assert_eq!(p_sel.action, "select_server");
        assert_eq!(p_sel.server_id.as_deref(), Some("srv-b"));

        let p_scroll: TestActionPayload =
            serde_json::from_str(r#"{"action":"scroll_to","offsetY":180.5}"#).unwrap();
        assert_eq!(p_scroll.action, "scroll_to");
        assert_eq!(p_scroll.offset_y, Some(180.5));

        let p_scroll_alias: TestActionPayload =
            serde_json::from_str(r#"{"action":"scroll_to","y":240}"#).unwrap();
        assert_eq!(p_scroll_alias.offset_y, Some(240.0));

        let p_ping: TestActionPayload =
            serde_json::from_str(r#"{"action":"set_ping_ms","pingMs":1411,"lock":true}"#)
                .unwrap();
        assert_eq!(p_ping.action, "set_ping_ms");
        assert_eq!(p_ping.ping_ms, Some(1411));
        assert_eq!(p_ping.lock, Some(true));

        let p_resize: TestActionPayload =
            serde_json::from_str(r#"{"action":"set_window_size","width":960,"height":620}"#)
                .unwrap();
        assert_eq!(p_resize.width, Some(960.0));
        assert_eq!(p_resize.height, Some(620.0));

        let p_search: TestActionPayload =
            serde_json::from_str(r#"{"action":"navigate_search","query":"4K"}"#).unwrap();
        assert_eq!(p_search.query.as_deref(), Some("4K"));

        let p_ep: TestActionPayload =
            serde_json::from_str(r#"{"action":"open_episodes_drawer","drawer":true}"#).unwrap();
        assert_eq!(p_ep.drawer, Some(true));

        let p_more: TestActionPayload =
            serde_json::from_str(r#"{"action":"open_more_menu","open":true}"#).unwrap();
        assert_eq!(p_more.action, "open_more_menu");
        assert_eq!(p_more.open, Some(true));

        let p_vc: TestActionPayload =
            serde_json::from_str(r#"{"action":"open_video_controls","open":false}"#).unwrap();
        assert_eq!(p_vc.action, "open_video_controls");
        assert_eq!(p_vc.open, Some(false));

        let p_stats: TestActionPayload =
            serde_json::from_str(r#"{"action":"toggle_stats","open":true}"#).unwrap();
        assert_eq!(p_stats.action, "toggle_stats");
        assert_eq!(p_stats.open, Some(true));

        let p_sb_drawer: TestActionPayload =
            serde_json::from_str(r#"{"action":"set_sidebar_drawer","open":true}"#).unwrap();
        assert_eq!(p_sb_drawer.action, "set_sidebar_drawer");
        assert_eq!(p_sb_drawer.open, Some(true));

        let p_preplay: TestActionPayload =
            serde_json::from_str(r#"{"action":"set_preplay_expanded","open":true}"#).unwrap();
        assert_eq!(p_preplay.action, "set_preplay_expanded");
        assert_eq!(p_preplay.open, Some(true));
    }

    #[tokio::test]
    async fn test_http_parses_content_length_and_responds() {
        let handle = TestDriverHandle::new();
        handle.update_state(SanitizedTestState {
            route: "home".into(),
            theme: "dark".into(),
            lang: "en".into(),
            home_loaded: true,
            home_row_count: 3,
            ..Default::default()
        });

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let h_srv = handle.clone();
        tokio::spawn(async move {
            for _ in 0..2 {
                if let Ok((s, _)) = listener.accept().await {
                    let hc = h_srv.clone();
                    tokio::spawn(async move {
                        let _ = handle_connection(s, hc).await;
                    });
                }
            }
        });

        let mut c1 = TcpStream::connect(addr).await.unwrap();
        c1.write_all(b"GET /__test/state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut resp1 = String::new();
        c1.read_to_string(&mut resp1).await.unwrap();
        assert!(resp1.contains("200 OK"));
        assert!(resp1.contains("\"homeRowCount\":3"));

        let h_ui = handle.clone();
        tokio::spawn(async move {
            for _ in 0..20 {
                if let Some(pending) = h_ui.pop_action() {
                    assert_eq!(pending.payload.action, "set_theme");
                    let _ = pending.reply.send(Ok(json!({ "theme": "light" })));
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });

        let body = br#"{"action":"set_theme","theme":"light"}"#;
        let req2 = format!(
            "POST /__test/action HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut c2 = TcpStream::connect(addr).await.unwrap();
        c2.write_all(req2.as_bytes()).await.unwrap();
        c2.write_all(body).await.unwrap();
        let mut resp2 = String::new();
        c2.read_to_string(&mut resp2).await.unwrap();
        assert!(resp2.contains("200 OK"));
        assert!(resp2.contains("\"ok\":true"));
    }
}
