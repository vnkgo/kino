use crate::core::emby::{is_distinct_origin, redact_urls_and_sensitive, ExternalSubtitleSpec};
use crate::core::http_pool::{HttpPool, RedirectMode};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE,
    CONTENT_TYPE, LOCATION, RANGE,
};
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex as AsyncMutex, Notify};
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

pub const CHUNK_SIZE: u64 = 1_048_576; // 1 MiB
pub const RING_CHUNKS: u64 = 32; // 32 MiB read-ahead window

#[derive(Debug, Clone)]
pub struct ProxyRegisterRequest {
    pub target_url: String,
    pub origin_server_url: Option<String>,
    pub resolved_headers_stripped: bool,
    pub emby_headers: Vec<(String, String)>,
    pub user_agent: String,
    pub proxy_url: String,
    pub allow_invalid_certs: bool,
    pub requested_concurrency: u8,
    pub external_subtitles: Vec<ExternalSubtitleSpec>,
}

#[derive(Debug, Clone)]
pub struct RegisteredStream {
    pub token: String,
    pub stream_url: String,
    pub origin_mode: String,
    pub effective_concurrency: u8,
    pub subtitle_urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StreamProxyStats {
    pub active: bool,
    pub origin_mode: String,
    pub effective_concurrency: u8,
    pub requested_concurrency: u8,
    pub total_bytes: u64,
    pub buffered_bytes: u64,
    pub active_workers: u32,
    pub aborted_seeks: u64,
    pub bytes_downloaded: u64,
}

#[derive(Debug)]
struct SessionInner {
    epoch: u64,
    epoch_token: CancellationToken,
    cursor_chunk: u64,
    has_started: bool,
    next_reader_id: u64,
    active_readers: HashMap<u64, u64>,
    chunks: BTreeMap<u64, Vec<u8>>,
    in_flight: HashSet<u64>,
    active_workers: u32,
    aborted_seeks: u64,
    bytes_downloaded: u64,
    last_error: Option<String>,
    sub_cache: HashMap<usize, Vec<u8>>,
}

struct StreamSession {
    token: String,
    target_url: String,
    origin_server_url: Option<String>,
    resolved_headers_stripped: bool,
    emby_headers: Vec<(String, String)>,
    sub_emby_headers: Vec<(String, String)>,
    known_hosts: Vec<String>,
    client: Client,
    origin_mode: String,
    effective_concurrency: u8,
    requested_concurrency: u8,
    total_size: u64,
    total_chunks: u64,
    range_supported: bool,
    content_type: String,
    external_subtitles: Vec<ExternalSubtitleSpec>,
    session_token: CancellationToken,
    upstream_sem: Arc<tokio::sync::Semaphore>,
    chunk_ready: Notify,
    inner: Mutex<SessionInner>,
}

struct ReaderGuard {
    session: Arc<StreamSession>,
    reader_id: u64,
}

impl ReaderGuard {
    fn set_chunk(&self, chunk_idx: u64) {
        if let Ok(mut inner) = self.session.inner.lock() {
            inner.active_readers.insert(self.reader_id, chunk_idx);
            if let Some(min_active) = inner.active_readers.values().copied().min() {
                inner.cursor_chunk = min_active;
            }
        }
    }
}

impl Drop for ReaderGuard {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.session.inner.lock() {
            inner.active_readers.remove(&self.reader_id);
            if let Some(min_active) = inner.active_readers.values().copied().min() {
                inner.cursor_chunk = min_active;
            }
        }
        self.session.chunk_ready.notify_waiters();
    }
}

pub struct StreamProxyManager {
    port: Mutex<Option<u16>>,
    bind_lock: AsyncMutex<()>,
    active_session: Arc<Mutex<Option<Arc<StreamSession>>>>,
    shutdown_token: CancellationToken,
}

impl Default for StreamProxyManager {
    fn default() -> Self {
        Self {
            port: Mutex::new(None),
            bind_lock: AsyncMutex::new(()),
            active_session: Arc::new(Mutex::new(None)),
            shutdown_token: CancellationToken::new(),
        }
    }
}

impl Drop for StreamProxyManager {
    fn drop(&mut self) {
        self.shutdown_token.cancel();
        self.stop_session_sync();
    }
}

fn collect_known_hosts(target_url: &str, origin: Option<&str>, proxy_url: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for raw in [Some(target_url), origin, Some(proxy_url)]
        .into_iter()
        .flatten()
    {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(u) = Url::parse(t) {
            if let Some(h) = u.host_str() {
                if let Some(p) = u.port() {
                    hosts.push(format!("{h}:{p}"));
                }
                hosts.push(h.to_string());
            }
        }
    }
    hosts.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    hosts.dedup();
    hosts
}

fn is_auth_header_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "authorization" || lower.starts_with("x-emby-")
}

fn get_pooled_upstream_client(
    req: &ProxyRegisterRequest,
    known_hosts: &[String],
) -> Result<Client, String> {
    let host_refs: Vec<&str> = known_hosts.iter().map(String::as_str).collect();
    let ua = if req.user_agent.trim().is_empty() {
        "SenPlayer/5.5.0"
    } else {
        req.user_agent.trim()
    };
    HttpPool::global()
        .client_for_custom(
            "stream_proxy",
            &req.proxy_url,
            req.allow_invalid_certs,
            RedirectMode::None,
            ua,
        )
        .map_err(|e| redact_urls_and_sensitive(&e, &host_refs))
}

fn build_headers_for_url(
    target_url: &str,
    origin_server_url: Option<&str>,
    resolved_headers_stripped: bool,
    emby_headers: &[(String, String)],
) -> HeaderMap {
    let mut map = HeaderMap::new();
    if resolved_headers_stripped {
        return map;
    }
    let same_origin = origin_server_url
        .map(|o| !is_distinct_origin(target_url, o))
        .unwrap_or(true);
    if !same_origin {
        return map;
    }
    for (k, v) in emby_headers {
        if let (Ok(hn), Ok(hv)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            map.insert(hn, hv);
        }
    }
    map
}

fn strip_auth_headers_only(emby_headers: &[(String, String)]) -> Vec<(String, String)> {
    emby_headers
        .iter()
        .filter(|(k, _)| !is_auth_header_name(k))
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
async fn send_following_safe_redirects(
    client: &Client,
    method: Method,
    initial_url: &str,
    origin_server_url: Option<&str>,
    resolved_headers_stripped: bool,
    emby_headers: &[(String, String)],
    range_header: Option<&str>,
    request_timeout: Duration,
    cancel_token: &CancellationToken,
    hard_cancel: &CancellationToken,
    grace_duration: Option<Duration>,
    grace_deadline: &mut Option<tokio::time::Instant>,
    known_hosts: &[String],
) -> Result<(reqwest::Response, String), String> {
    let host_refs: Vec<&str> = known_hosts.iter().map(String::as_str).collect();
    let mut current_url = initial_url.to_string();
    let mut headers_stripped = resolved_headers_stripped;
    let origin_ref = origin_server_url.unwrap_or(initial_url);

    for hop in 0..5 {
        if cancel_token.is_cancelled() || hard_cancel.is_cancelled() {
            return Err("请求已取消".to_string());
        }
        let headers = if headers_stripped || hop > 0 && is_distinct_origin(&current_url, origin_ref)
        {
            headers_stripped = true;
            HeaderMap::new()
        } else {
            build_headers_for_url(&current_url, Some(origin_ref), headers_stripped, emby_headers)
        };

        let mut req = client
            .request(method.clone(), &current_url)
            .timeout(request_timeout)
            .headers(headers);
        if let Some(rng) = range_header {
            req = req.header(RANGE, rng);
        }

        let mut send_fut = Box::pin(req.send());
        let resp = loop {
            if let Some(dl) = *grace_deadline {
                tokio::select! {
                    _ = hard_cancel.cancelled() => return Err("请求已取消".to_string()),
                    _ = tokio::time::sleep_until(dl) => return Err("请求已取消".to_string()),
                    res = &mut send_fut => {
                        break res.map_err(|e| redact_urls_and_sensitive(&format!("上游请求失败: {e}"), &host_refs))?;
                    }
                }
            } else {
                tokio::select! {
                    _ = hard_cancel.cancelled() => return Err("请求已取消".to_string()),
                    _ = cancel_token.cancelled() => {
                        if let Some(grace) = grace_duration {
                            *grace_deadline = Some(tokio::time::Instant::now() + grace);
                            continue;
                        }
                        return Err("请求已取消".to_string());
                    }
                    res = &mut send_fut => {
                        break res.map_err(|e| redact_urls_and_sensitive(&format!("上游请求失败: {e}"), &host_refs))?;
                    }
                }
            }
        };

        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string());
            drop(resp);
            if cancel_token.is_cancelled() || hard_cancel.is_cancelled() {
                return Err("请求已取消".to_string());
            }
            if let Some(loc_str) = loc {
                if let Ok(base_parsed) = Url::parse(&current_url) {
                    if let Ok(next_url) = base_parsed.join(&loc_str) {
                        let next_str = next_url.to_string();
                        if is_distinct_origin(&next_str, origin_ref) {
                            headers_stripped = true;
                        }
                        current_url = next_str;
                        continue;
                    }
                }
            }
            return Err("重定向目标无效".to_string());
        }

        return Ok((resp, current_url));
    }

    Err("上游重定向次数过多".to_string())
}

fn parse_content_range_total(header_val: &str) -> Option<u64> {
    let slash = header_val.rfind('/')?;
    let total_part = header_val[slash + 1..].trim();
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok()
}

fn guess_extension_from_url(url: &str) -> String {
    if let Ok(u) = Url::parse(url) {
        if let Some(last) = u.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty())) {
            if let Some(ext) = std::path::Path::new(last)
                .extension()
                .and_then(|e| e.to_str())
            {
                let clean: String = ext.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
                if !clean.is_empty() && clean.len() <= 8 {
                    return clean.to_ascii_lowercase();
                }
            }
        }
    }
    "mkv".to_string()
}

fn parse_range_header(raw: Option<&str>, total_size: u64) -> Option<(u64, u64, bool)> {
    if total_size == 0 {
        return None;
    }
    let Some(hdr) = raw else {
        return Some((0, total_size - 1, false));
    };
    let trimmed = hdr.trim();
    let lower = trimmed.to_ascii_lowercase();
    let spec = lower.strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;

    if start_str.is_empty() {
        let suffix_len = end_str.trim().parse::<u64>().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = total_size.saturating_sub(suffix_len);
        return Some((start, total_size - 1, true));
    }

    let start = start_str.trim().parse::<u64>().ok()?;
    if start >= total_size {
        return None;
    }
    let end = if end_str.trim().is_empty() {
        total_size - 1
    } else {
        let parsed_end = end_str.trim().parse::<u64>().ok()?;
        parsed_end.min(total_size - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end, true))
}

impl StreamProxyManager {
    pub async fn ensure_started(&self) -> Result<u16, String> {
        {
            let guard = self.port.lock().map_err(|_| "代理端口锁异常".to_string())?;
            if let Some(p) = *guard {
                return Ok(p);
            }
        }

        let _bind_guard = self.bind_lock.lock().await;
        {
            let guard = self.port.lock().map_err(|_| "代理端口锁异常".to_string())?;
            if let Some(p) = *guard {
                return Ok(p);
            }
        }

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("绑定本地流代理端口失败: {e}"))?;
        let local_port = listener
            .local_addr()
            .map_err(|e| format!("读取本地流代理端口失败: {e}"))?
            .port();

        {
            let mut guard = self.port.lock().map_err(|_| "代理端口锁异常".to_string())?;
            *guard = Some(local_port);
        }

        let active_session = self.active_session.clone();
        let shutdown = self.shutdown_token.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    res = listener.accept() => {
                        let Ok((socket, _)) = res else {
                            break;
                        };
                        let sessions_ref = active_session.clone();
                        let shutdown_c = shutdown.clone();
                        tokio::spawn(async move {
                            let _ = handle_client_connection(socket, sessions_ref, shutdown_c).await;
                        });
                    }
                }
            }
        });

        Ok(local_port)
    }

    pub fn stop_session_sync(&self) {
        if let Ok(mut guard) = self.active_session.lock() {
            if let Some(sess) = guard.take() {
                sess.session_token.cancel();
                if let Ok(mut inner) = sess.inner.lock() {
                    inner.epoch_token.cancel();
                    inner.chunks.clear();
                    inner.in_flight.clear();
                    inner.sub_cache.clear();
                }
                sess.chunk_ready.notify_waiters();
            }
        }
    }

    pub async fn stop_session(&self) {
        self.stop_session_sync();
    }

    pub async fn register_session(
        &self,
        req: ProxyRegisterRequest,
    ) -> Result<RegisteredStream, String> {
        let port = self.ensure_started().await?;
        self.stop_session().await;

        let known_hosts = collect_known_hosts(
            &req.target_url,
            req.origin_server_url.as_deref(),
            &req.proxy_url,
        );
        let client = get_pooled_upstream_client(&req, &known_hosts)?;

        let is_origin_direct = !req.resolved_headers_stripped
            && req
                .origin_server_url
                .as_deref()
                .map(|o| !is_distinct_origin(&req.target_url, o))
                .unwrap_or(true);

        let requested_concurrency = req.requested_concurrency.clamp(2, 4);

        let emby_headers = if req.resolved_headers_stripped || !is_origin_direct {
            strip_auth_headers_only(&req.emby_headers)
        } else {
            req.emby_headers.clone()
        };

        let probe_cancel = CancellationToken::new();
        let mut final_url = req.target_url.clone();
        let mut total_size = 0u64;
        let mut range_supported = false;
        let mut content_type = "video/x-matroska".to_string();

        let mut probe_grace = None;
        let head_res = send_following_safe_redirects(
            &client,
            Method::HEAD,
            &req.target_url,
            req.origin_server_url.as_deref(),
            req.resolved_headers_stripped || !is_origin_direct,
            &emby_headers,
            None,
            Duration::from_secs(12),
            &probe_cancel,
            &probe_cancel,
            None,
            &mut probe_grace,
            &known_hosts,
        )
        .await;

        let mut need_range_probe = true;
        if let Ok((resp, resolved_url)) = head_res {
            final_url = resolved_url;
            let status = resp.status();
            if status.is_success() {
                if let Some(ct) = resp.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
                    if !ct.trim().is_empty() {
                        content_type = ct.trim().to_string();
                    }
                }
                let accept_bytes = resp
                    .headers()
                    .get(ACCEPT_RANGES)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.to_ascii_lowercase().contains("bytes"))
                    .unwrap_or(false);
                let accept_none = resp
                    .headers()
                    .get(ACCEPT_RANGES)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.eq_ignore_ascii_case("none"))
                    .unwrap_or(false);
                let clen = resp
                    .headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                if clen > 0 {
                    total_size = clen;
                }
                if accept_bytes && total_size > 0 {
                    range_supported = true;
                    need_range_probe = false;
                } else if accept_none {
                    range_supported = false;
                    need_range_probe = false;
                }
            } else if status != reqwest::StatusCode::METHOD_NOT_ALLOWED {
                need_range_probe = true;
            }
        }

        if need_range_probe {
            let mut range_probe_grace = None;
            if let Ok((resp, resolved_url)) = send_following_safe_redirects(
                &client,
                Method::GET,
                &final_url,
                req.origin_server_url.as_deref(),
                req.resolved_headers_stripped || !is_origin_direct,
                &emby_headers,
                Some("bytes=0-0"),
                Duration::from_secs(12),
                &probe_cancel,
                &probe_cancel,
                None,
                &mut range_probe_grace,
                &known_hosts,
            )
            .await
            {
                final_url = resolved_url;
                let status = resp.status();
                if let Some(ct) = resp.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
                    if !ct.trim().is_empty() {
                        content_type = ct.trim().to_string();
                    }
                }
                if status == reqwest::StatusCode::PARTIAL_CONTENT {
                    range_supported = true;
                    if let Some(cr) = resp
                        .headers()
                        .get(CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                    {
                        if let Some(tot) = parse_content_range_total(cr) {
                            total_size = tot;
                        }
                    }
                } else if status.is_success() {
                    let accept_bytes = resp
                        .headers()
                        .get(ACCEPT_RANGES)
                        .and_then(|v| v.to_str().ok())
                        .map(|s| s.to_ascii_lowercase().contains("bytes"))
                        .unwrap_or(false);
                    if let Some(clen) = resp
                        .headers()
                        .get(CONTENT_LENGTH)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.parse::<u64>().ok())
                    {
                        if total_size == 0 {
                            total_size = clen;
                        }
                    }
                    range_supported = accept_bytes && total_size > 0;
                }
                drop(resp);
            }
        }

        let final_is_origin_direct = !req.resolved_headers_stripped
            && req
                .origin_server_url
                .as_deref()
                .map(|o| !is_distinct_origin(&final_url, o))
                .unwrap_or(true);

        let (origin_mode, effective_concurrency, range_supported) =
            if !(range_supported && total_size > 0) {
                ("passthrough_single".to_string(), 1u8, false)
            } else if final_is_origin_direct {
                ("origin_single_fallback".to_string(), 1u8, true)
            } else {
                ("cdn_multi_range".to_string(), requested_concurrency, true)
            };

        let total_chunks = if total_size > 0 {
            total_size.div_ceil(CHUNK_SIZE)
        } else {
            0
        };
        let token = Uuid::new_v4().simple().to_string();
        let ext = guess_extension_from_url(&final_url);
        let stream_url = format!("http://127.0.0.1:{port}/stream/{token}/media.{ext}");
        let subtitle_urls: Vec<String> = req
            .external_subtitles
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                let sext = if s.codec.trim().is_empty() {
                    "srt"
                } else {
                    s.codec.trim()
                };
                format!("http://127.0.0.1:{port}/sub/{token}/{idx}.{sext}")
            })
            .collect();

        let final_headers_stripped = req.resolved_headers_stripped || !final_is_origin_direct;
        let final_emby_headers = if final_headers_stripped {
            strip_auth_headers_only(&emby_headers)
        } else {
            emby_headers
        };
        let sub_emby_headers = req.emby_headers;

        let session = Arc::new(StreamSession {
            token: token.clone(),
            target_url: final_url,
            origin_server_url: req.origin_server_url,
            resolved_headers_stripped: final_headers_stripped,
            emby_headers: final_emby_headers,
            sub_emby_headers,
            known_hosts,
            client,
            origin_mode: origin_mode.clone(),
            effective_concurrency,
            requested_concurrency,
            total_size,
            total_chunks,
            range_supported,
            content_type,
            external_subtitles: req.external_subtitles,
            session_token: self.shutdown_token.child_token(),
            upstream_sem: Arc::new(tokio::sync::Semaphore::new(
                effective_concurrency.max(1) as usize,
            )),
            chunk_ready: Notify::new(),
            inner: Mutex::new(SessionInner {
                epoch: 0,
                epoch_token: self.shutdown_token.child_token(),
                cursor_chunk: 0,
                has_started: false,
                next_reader_id: 1,
                active_readers: HashMap::new(),
                chunks: BTreeMap::new(),
                in_flight: HashSet::new(),
                active_workers: 0,
                aborted_seeks: 0,
                bytes_downloaded: 0,
                last_error: None,
                sub_cache: HashMap::new(),
            }),
        });

        {
            let mut guard = self
                .active_session
                .lock()
                .map_err(|_| "流代理会话锁异常".to_string())?;
            *guard = Some(session);
        }

        Ok(RegisteredStream {
            token,
            stream_url,
            origin_mode,
            effective_concurrency,
            subtitle_urls,
        })
    }

    pub fn get_stats(&self) -> StreamProxyStats {
        let guard = match self.active_session.lock() {
            Ok(g) => g,
            Err(_) => return StreamProxyStats::default(),
        };
        let Some(ref sess) = *guard else {
            return StreamProxyStats {
                active: false,
                origin_mode: "idle".to_string(),
                ..Default::default()
            };
        };
        let Ok(inner) = sess.inner.lock() else {
            return StreamProxyStats::default();
        };
        let buffered_bytes: u64 = inner.chunks.values().map(|v| v.len() as u64).sum();
        StreamProxyStats {
            active: true,
            origin_mode: sess.origin_mode.clone(),
            effective_concurrency: sess.effective_concurrency,
            requested_concurrency: sess.requested_concurrency,
            total_bytes: sess.total_size,
            buffered_bytes,
            active_workers: inner.active_workers,
            aborted_seeks: inner.aborted_seeks,
            bytes_downloaded: inner.bytes_downloaded,
        }
    }
}

async fn write_simple_http_response(
    socket: &mut TcpStream,
    status: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) {
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(header.as_bytes()).await;
    if !body.is_empty() {
        let _ = socket.write_all(body).await;
    }
}

fn schedule_workers(session: &Arc<StreamSession>) {
    if !session.range_supported || session.total_chunks == 0 {
        return;
    }
    let mut to_spawn: Vec<(u64, CancellationToken)> = Vec::new();
    {
        let Ok(mut inner) = session.inner.lock() else {
            return;
        };
        if inner.epoch_token.is_cancelled() || session.session_token.is_cancelled() {
            return;
        }
        let max_workers = session.effective_concurrency.max(1) as u32;
        let scan_start = inner
            .active_readers
            .values()
            .copied()
            .min()
            .unwrap_or(inner.cursor_chunk);
        let window_end = session
            .total_chunks
            .min(scan_start.saturating_add(RING_CHUNKS));
        let mut available_needed = 0u32;
        for idx in scan_start..window_end {
            if !inner.chunks.contains_key(&idx) && !inner.in_flight.contains(&idx) {
                available_needed += 1;
                if inner.active_workers + available_needed >= max_workers {
                    break;
                }
            }
        }
        while inner.active_workers < max_workers && to_spawn.len() < available_needed as usize {
            inner.active_workers += 1;
            to_spawn.push((inner.epoch, inner.epoch_token.clone()));
        }
    }

    for (my_epoch, token) in to_spawn {
        let sess_c = session.clone();
        tokio::spawn(async move {
            worker_loop(sess_c, my_epoch, token).await;
        });
    }
}

async fn worker_loop(session: Arc<StreamSession>, my_epoch: u64, token: CancellationToken) {
    let host_refs: Vec<&str> = session.known_hosts.iter().map(String::as_str).collect();
    loop {
        let next_chunk: Option<u64> = {
            let Ok(mut inner) = session.inner.lock() else {
                break;
            };
            if inner.epoch != my_epoch {
                break;
            }
            if token.is_cancelled() || session.session_token.is_cancelled() {
                inner.active_workers = inner.active_workers.saturating_sub(1);
                break;
            }
            let scan_start = inner
                .active_readers
                .values()
                .copied()
                .min()
                .unwrap_or(inner.cursor_chunk);
            let window_end = session
                .total_chunks
                .min(scan_start.saturating_add(RING_CHUNKS));
            let mut chosen = None;
            for idx in scan_start..window_end {
                if !inner.chunks.contains_key(&idx) && !inner.in_flight.contains(&idx) {
                    chosen = Some(idx);
                    break;
                }
            }
            match chosen {
                Some(idx) => {
                    inner.in_flight.insert(idx);
                    Some(idx)
                }
                None => {
                    inner.active_workers = inner.active_workers.saturating_sub(1);
                    break;
                }
            }
        };

        let Some(chunk_idx) = next_chunk else {
            break;
        };

        let start_byte = chunk_idx * CHUNK_SIZE;
        let end_byte = ((chunk_idx + 1) * CHUNK_SIZE - 1).min(session.total_size - 1);
        let expected_len = (end_byte - start_byte + 1) as usize;
        let range_hdr = format!("bytes={start_byte}-{end_byte}");

        let mut fetch_err: Option<String> = None;
        let mut buf = Vec::with_capacity(expected_len);

        // Enforce strict per-session upstream concurrency cap even across rapid Seek epoch cancellations.
        let permit_opt = tokio::select! {
            _ = token.cancelled() => None,
            _ = session.session_token.cancelled() => None,
            res = session.upstream_sem.acquire() => res.ok(),
        };

        if let Some(permit) = permit_opt {
            if !token.is_cancelled() && !session.session_token.is_cancelled() {
                let origin_grace = if session.effective_concurrency == 1 {
                    Some(Duration::from_millis(250))
                } else {
                    None
                };
                let mut grace_deadline: Option<tokio::time::Instant> = None;

                match send_following_safe_redirects(
                    &session.client,
                    Method::GET,
                    &session.target_url,
                    session.origin_server_url.as_deref(),
                    session.resolved_headers_stripped,
                    &session.emby_headers,
                    Some(&range_hdr),
                    Duration::from_secs(120),
                    &token,
                    &session.session_token,
                    origin_grace,
                    &mut grace_deadline,
                    &session.known_hosts,
                )
                .await
                {
                    Ok((mut resp, _)) => {
                        let status = resp.status();
                        if status != reqwest::StatusCode::PARTIAL_CONTENT
                            && status != reqwest::StatusCode::OK
                        {
                            fetch_err = Some(format!("上游分片返回 HTTP {}", status.as_u16()));
                        } else {
                            loop {
                                let chunk_res = if let Some(dl) = grace_deadline {
                                    tokio::select! {
                                        _ = session.session_token.cancelled() => {
                                            fetch_err = Some("cancelled".to_string());
                                            break;
                                        }
                                        _ = tokio::time::sleep_until(dl) => {
                                            fetch_err = Some("cancelled".to_string());
                                            break;
                                        }
                                        res = resp.chunk() => res,
                                    }
                                } else {
                                    tokio::select! {
                                        _ = session.session_token.cancelled() => {
                                            fetch_err = Some("cancelled".to_string());
                                            break;
                                        }
                                        _ = token.cancelled() => {
                                            if let Some(grace) = origin_grace {
                                                grace_deadline =
                                                    Some(tokio::time::Instant::now() + grace);
                                                continue;
                                            }
                                            fetch_err = Some("cancelled".to_string());
                                            break;
                                        }
                                        res = resp.chunk() => res,
                                    }
                                };
                                match chunk_res {
                                    Ok(Some(bytes)) => {
                                        buf.extend_from_slice(&bytes);
                                        if buf.len() >= expected_len && grace_deadline.is_none() {
                                            break;
                                        }
                                    }
                                    Ok(None) => {
                                        if grace_deadline.is_some() {
                                            fetch_err = Some("cancelled".to_string());
                                        }
                                        break;
                                    }
                                    Err(e) => {
                                        fetch_err = Some(redact_urls_and_sensitive(
                                            &format!("读取分片失败: {e}"),
                                            &host_refs,
                                        ));
                                        break;
                                    }
                                }
                            }
                            if fetch_err.is_none()
                                && status == reqwest::StatusCode::OK
                                && start_byte > 0
                            {
                                if buf.len() as u64 >= end_byte + 1 {
                                    buf = buf[start_byte as usize..=end_byte as usize].to_vec();
                                } else {
                                    fetch_err = Some(format!(
                                        "Truncated chunk {chunk_idx}: received {} of {} bytes",
                                        buf.len(),
                                        end_byte + 1
                                    ));
                                    buf.clear();
                                }
                            } else if fetch_err.is_none() && buf.len() < expected_len {
                                fetch_err = Some(format!(
                                    "Truncated chunk {chunk_idx}: received {} of {expected_len} bytes",
                                    buf.len()
                                ));
                                buf.clear();
                            } else if fetch_err.is_none() && buf.len() > expected_len {
                                buf.truncate(expected_len);
                            }
                        }
                        drop(resp);
                        if session.effective_concurrency == 1 {
                            tokio::task::yield_now().await;
                        }
                    }
                    Err(e) => {
                        fetch_err = Some(e);
                    }
                }
            }
            drop(permit);
        }

        let cancelled = token.is_cancelled() || session.session_token.is_cancelled();
        let mut should_exit = cancelled;
        {
            if let Ok(mut inner) = session.inner.lock() {
                if inner.epoch != my_epoch {
                    should_exit = true;
                } else {
                    inner.in_flight.remove(&chunk_idx);
                    if !cancelled {
                        if let Some(ref err) = fetch_err {
                            if err != "cancelled" {
                                inner.last_error = Some(redact_urls_and_sensitive(err, &host_refs));
                                should_exit = true;
                            }
                        } else if !buf.is_empty() {
                            inner.bytes_downloaded =
                                inner.bytes_downloaded.saturating_add(buf.len() as u64);
                            inner.chunks.insert(chunk_idx, buf);
                            inner.last_error = None;
                            let min_keep = inner
                                .active_readers
                                .values()
                                .copied()
                                .min()
                                .unwrap_or(inner.cursor_chunk);
                            let max_keep = inner
                                .active_readers
                                .values()
                                .copied()
                                .max()
                                .unwrap_or(inner.cursor_chunk);
                            let keep_from = min_keep.saturating_sub(2);
                            let keep_until = max_keep.saturating_add(RING_CHUNKS + 2);
                            inner
                                .chunks
                                .retain(|&k, _| k >= keep_from && k < keep_until);
                        }
                    }
                    if should_exit {
                        inner.active_workers = inner.active_workers.saturating_sub(1);
                    }
                }
            }
        }
        session.chunk_ready.notify_waiters();
        if should_exit {
            break;
        }
    }
}

async fn handle_client_connection(
    mut socket: TcpStream,
    active_session: Arc<Mutex<Option<Arc<StreamSession>>>>,
    shutdown: CancellationToken,
) -> Result<(), String> {
    let mut raw = Vec::with_capacity(2048);
    let mut tmp = [0u8; 4096];
    loop {
        let n = tokio::select! {
            _ = shutdown.cancelled() => return Ok(()),
            res = socket.read(&mut tmp) => res.map_err(|e| e.to_string())?,
        };
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&tmp[..n]);
        if raw.windows(4).any(|w| w == b"\r\n\r\n") || raw.len() >= 32 * 1024 {
            break;
        }
    }

    let req_text = String::from_utf8_lossy(&raw);
    let mut lines = req_text.lines();
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let path_only = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/");

    let mut range_hdr: Option<String> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_hdr = Some(v.trim().to_string());
            }
        }
    }

    let session = {
        let guard = active_session.lock().map_err(|_| "锁异常".to_string())?;
        guard.clone()
    };
    let Some(sess) = session else {
        write_simple_http_response(&mut socket, 404, "Not Found", "text/plain", b"No active session")
            .await;
        return Ok(());
    };

    let segs: Vec<&str> = path_only.trim_start_matches('/').split('/').collect();
    if segs.len() < 3 || segs[1] != sess.token {
        write_simple_http_response(&mut socket, 403, "Forbidden", "text/plain", b"Forbidden").await;
        return Ok(());
    }

    if segs[0] == "sub" {
        let idx_str = segs[2].split('.').next().unwrap_or("");
        let Ok(idx) = idx_str.parse::<usize>() else {
            write_simple_http_response(&mut socket, 400, "Bad Request", "text/plain", b"Invalid sub").await;
            return Ok(());
        };
        return serve_subtitle_request(&mut socket, &sess, idx).await;
    }

    if segs[0] != "stream" {
        write_simple_http_response(&mut socket, 404, "Not Found", "text/plain", b"Not Found").await;
        return Ok(());
    }

    if !sess.range_supported {
        return serve_passthrough_single(&mut socket, &sess, &method, range_hdr.as_deref()).await;
    }

    if method == "HEAD" {
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            sess.content_type, sess.total_size
        );
        let _ = socket.write_all(hdr.as_bytes()).await;
        return Ok(());
    }

    let Some((req_start, req_end, is_partial)) =
        parse_range_header(range_hdr.as_deref(), sess.total_size)
    else {
        let hdr = format!(
            "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nConnection: close\r\n\r\n",
            sess.total_size
        );
        let _ = socket.write_all(hdr.as_bytes()).await;
        return Ok(());
    };

    let start_chunk = req_start / CHUNK_SIZE;
    let reader_guard = {
        let Ok(mut inner) = sess.inner.lock() else {
            return Ok(());
        };
        let reader_id = inner.next_reader_id;
        inner.next_reader_id = inner.next_reader_id.wrapping_add(1).max(1);

        let min_active = inner
            .active_readers
            .values()
            .copied()
            .min()
            .unwrap_or(inner.cursor_chunk);
        let max_active = inner
            .active_readers
            .values()
            .copied()
            .max()
            .unwrap_or(inner.cursor_chunk);

        if inner.has_started
            && (start_chunk < min_active || start_chunk > inner.cursor_chunk.max(max_active) + 4)
        {
            inner.epoch = inner.epoch.wrapping_add(1);
            inner.epoch_token.cancel();
            inner.epoch_token = sess.session_token.child_token();
            inner.in_flight.clear();
            inner.active_workers = 0;
            inner.last_error = None;
            inner.aborted_seeks = inner.aborted_seeks.saturating_add(1);
            inner.active_readers.insert(reader_id, start_chunk);
            let new_min = inner
                .active_readers
                .values()
                .copied()
                .min()
                .unwrap_or(start_chunk);
            let new_max = inner
                .active_readers
                .values()
                .copied()
                .max()
                .unwrap_or(start_chunk);
            let keep_from = new_min.saturating_sub(2);
            let keep_until = new_max.saturating_add(RING_CHUNKS);
            inner
                .chunks
                .retain(|&k, _| k >= keep_from && k < keep_until);
            inner.cursor_chunk = new_min;
        } else {
            inner.has_started = true;
            inner.active_readers.insert(reader_id, start_chunk);
            inner.cursor_chunk = inner
                .active_readers
                .values()
                .copied()
                .min()
                .unwrap_or(start_chunk);
        }
        ReaderGuard {
            session: sess.clone(),
            reader_id,
        }
    };
    sess.chunk_ready.notify_waiters();
    schedule_workers(&sess);

    let resp_len = req_end - req_start + 1;
    let resp_hdr = if is_partial {
        format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Type: {}\r\nContent-Range: bytes {req_start}-{req_end}/{}\r\nContent-Length: {resp_len}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            sess.content_type, sess.total_size
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {resp_len}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
            sess.content_type
        )
    };
    if socket.write_all(resp_hdr.as_bytes()).await.is_err() {
        return Ok(());
    }

    let mut pos = req_start;
    while pos <= req_end {
        if sess.session_token.is_cancelled() || shutdown.is_cancelled() {
            break;
        }
        let c_idx = pos / CHUNK_SIZE;
        let offset = (pos % CHUNK_SIZE) as usize;
        let remaining = (req_end - pos + 1) as usize;

        reader_guard.set_chunk(c_idx);

        let notified = sess.chunk_ready.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();

        let slice_opt = {
            let Ok(mut inner) = sess.inner.lock() else {
                break;
            };
            let min_keep = inner
                .active_readers
                .values()
                .copied()
                .min()
                .unwrap_or(inner.cursor_chunk);
            if min_keep > inner.cursor_chunk {
                inner.cursor_chunk = min_keep;
            }
            let keep_from = min_keep.saturating_sub(2);
            inner.chunks.retain(|&k, _| k >= keep_from);
            if let Some(chunk_data) = inner.chunks.get(&c_idx) {
                if offset >= chunk_data.len() {
                    Some(Vec::new())
                } else {
                    let take = remaining.min(chunk_data.len() - offset);
                    Some(chunk_data[offset..offset + take].to_vec())
                }
            } else {
                if inner.active_workers == 0 {
                    if let Some(ref err) = inner.last_error {
                        return Err(err.clone());
                    }
                }
                None
            }
        };

        match slice_opt {
            Some(bytes) if !bytes.is_empty() => {
                if socket.write_all(&bytes).await.is_err() {
                    break;
                }
                pos += bytes.len() as u64;
                schedule_workers(&sess);
            }
            Some(_) => {
                break;
            }
            None => {
                schedule_workers(&sess);
                tokio::select! {
                    _ = &mut notified => {}
                    _ = sess.session_token.cancelled() => break,
                    _ = shutdown.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(15)) => {
                        let ready_now = sess
                            .inner
                            .lock()
                            .ok()
                            .map(|i| i.chunks.contains_key(&c_idx))
                            .unwrap_or(false);
                        if ready_now {
                            continue;
                        }
                        let has_err = sess.inner.lock().ok().and_then(|i| i.last_error.clone());
                        if let Some(e) = has_err {
                            return Err(e);
                        }
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}

async fn serve_passthrough_single(
    socket: &mut TcpStream,
    sess: &Arc<StreamSession>,
    method: &str,
    range_hdr: Option<&str>,
) -> Result<(), String> {
    let req_method = if method == "HEAD" {
        Method::HEAD
    } else {
        Method::GET
    };
    let cancel = sess.session_token.clone();
    let mut pt_grace = None;
    let (mut resp, _) = match send_following_safe_redirects(
        &sess.client,
        req_method,
        &sess.target_url,
        sess.origin_server_url.as_deref(),
        sess.resolved_headers_stripped,
        &sess.emby_headers,
        range_hdr,
        Duration::from_secs(3600),
        &cancel,
        &cancel,
        None,
        &mut pt_grace,
        &sess.known_hosts,
    )
    .await
    {
        Ok(r) => r,
        Err(_) => {
            write_simple_http_response(socket, 502, "Bad Gateway", "text/plain", b"Upstream error")
                .await;
            return Ok(());
        }
    };

    let status = resp.status();
    let reason = status.canonical_reason().unwrap_or("OK");
    let ctype = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or(&sess.content_type);
    let mut hdr = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Type: {ctype}\r\nConnection: close\r\n",
        status.as_u16()
    );
    if let Some(cl) = resp.headers().get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()) {
        hdr.push_str(&format!("Content-Length: {cl}\r\n"));
    }
    if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
        hdr.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    if let Some(ar) = resp.headers().get(ACCEPT_RANGES).and_then(|v| v.to_str().ok()) {
        hdr.push_str(&format!("Accept-Ranges: {ar}\r\n"));
    }
    hdr.push_str("\r\n");

    if socket.write_all(hdr.as_bytes()).await.is_err() || method == "HEAD" {
        return Ok(());
    }

    loop {
        let chunk_res = tokio::select! {
            _ = cancel.cancelled() => break,
            res = resp.chunk() => res,
        };
        match chunk_res {
            Ok(Some(bytes)) => {
                if let Ok(mut inner) = sess.inner.lock() {
                    inner.bytes_downloaded =
                        inner.bytes_downloaded.saturating_add(bytes.len() as u64);
                }
                if socket.write_all(&bytes).await.is_err() {
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }
    Ok(())
}

async fn serve_subtitle_request(
    socket: &mut TcpStream,
    sess: &Arc<StreamSession>,
    idx: usize,
) -> Result<(), String> {
    let Some(spec) = sess.external_subtitles.get(idx) else {
        write_simple_http_response(socket, 404, "Not Found", "text/plain", b"Subtitle not found")
            .await;
        return Ok(());
    };

    let cached_sub = sess
        .inner
        .lock()
        .ok()
        .and_then(|inner| inner.sub_cache.get(&idx).cloned());
    if let Some(cached) = cached_sub {
        write_simple_http_response(socket, 200, "OK", "text/plain; charset=utf-8", &cached).await;
        return Ok(());
    }

    let sub_url = spec.url.trim();
    if !(sub_url.starts_with("http://") || sub_url.starts_with("https://")) {
        match tokio::fs::read(sub_url).await {
            Ok(bytes) => {
                write_simple_http_response(socket, 200, "OK", "text/plain; charset=utf-8", &bytes)
                    .await;
            }
            Err(_) => {
                write_simple_http_response(socket, 404, "Not Found", "text/plain", b"File missing")
                    .await;
            }
        }
        return Ok(());
    }

    let cancel = sess.session_token.clone();
    let sub_is_distinct = sess
        .origin_server_url
        .as_deref()
        .map(|o| is_distinct_origin(sub_url, o))
        .unwrap_or(false);
    let mut sub_hosts = sess.known_hosts.clone();
    if let Ok(u) = Url::parse(sub_url) {
        if let Some(h) = u.host_str() {
            sub_hosts.push(h.to_string());
        }
    }

    let mut sub_grace = None;
    let res = send_following_safe_redirects(
        &sess.client,
        Method::GET,
        sub_url,
        sess.origin_server_url.as_deref(),
        sub_is_distinct,
        &sess.sub_emby_headers,
        None,
        Duration::from_secs(20),
        &cancel,
        &cancel,
        None,
        &mut sub_grace,
        &sub_hosts,
    )
    .await;

    match res {
        Ok((resp, _)) if resp.status().is_success() => {
            if let Ok(bytes) = resp.bytes().await {
                let data = bytes.to_vec();
                if let Ok(mut inner) = sess.inner.lock() {
                    inner.sub_cache.insert(idx, data.clone());
                }
                write_simple_http_response(socket, 200, "OK", "text/plain; charset=utf-8", &data)
                    .await;
                return Ok(());
            }
        }
        _ => {}
    }

    write_simple_http_response(socket, 502, "Bad Gateway", "text/plain", b"Subtitle fetch error")
        .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    struct MockRangeServer {
        base_url: String,
        max_in_flight: Arc<AtomicUsize>,
        saw_emby_headers: Arc<Mutex<Vec<bool>>>,
        handle: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockRangeServer {
        fn drop(&mut self) {
            self.handle.abort();
        }
    }

    async fn spawn_range_server(
        payload: Vec<u8>,
        supports_range_flag: bool,
        hold_chunk_ms: u64,
    ) -> MockRangeServer {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload = Arc::new(payload);
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let saw_emby_headers = Arc::new(Mutex::new(Vec::new()));
        let request_count = Arc::new(AtomicUsize::new(0));
        let supports_range = Arc::new(AtomicBool::new(supports_range_flag));

        let if_c = in_flight.clone();
        let max_c = max_in_flight.clone();
        let hdr_c = saw_emby_headers.clone();
        let req_c = request_count.clone();
        let rng_c = supports_range.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let data = payload.clone();
                let if_c = if_c.clone();
                let max_c = max_c.clone();
                let hdr_c = hdr_c.clone();
                let req_c = req_c.clone();
                let rng_c = rng_c.clone();

                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req_str = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req_str.lines().next().unwrap_or("");
                    let method = first_line.split_whitespace().next().unwrap_or("GET");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

                    let mut has_emby = false;
                    let mut range_val: Option<String> = None;
                    for l in req_str.lines().skip(1) {
                        if let Some((k, v)) = l.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            if kl == "x-emby-token" || kl == "x-emby-authorization" || kl == "authorization" {
                                has_emby = true;
                            }
                            if kl == "range" {
                                range_val = Some(v.trim().to_string());
                            }
                        }
                    }

                    if path.starts_with("/redirect-to-cdn") {
                        let cdn_port = port;
                        let hdr = format!(
                            "HTTP/1.1 302 Found\r\nLocation: http://localhost:{cdn_port}/cdn/media.mkv\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        return;
                    }

                    req_c.fetch_add(1, Ordering::SeqCst);
                    hdr_c.lock().unwrap().push(has_emby);

                    if path.starts_with("/sub.srt") {
                        let body = b"1\n00:00:01,000 --> 00:00:02,000\nHello Proxy Sub\n";
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(body).await;
                        return;
                    }

                    let cur = if_c.fetch_add(1, Ordering::SeqCst) + 1;
                    max_c.fetch_max(cur, Ordering::SeqCst);

                    if hold_chunk_ms > 0 && method == "GET" && range_val.as_deref() != Some("bytes=0-0") {
                        tokio::time::sleep(Duration::from_millis(hold_chunk_ms)).await;
                    }

                    let total = data.len() as u64;
                    if method == "HEAD" {
                        let ar = if rng_c.load(Ordering::SeqCst) {
                            "bytes"
                        } else {
                            "none"
                        };
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {total}\r\nAccept-Ranges: {ar}\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    } else if rng_c.load(Ordering::SeqCst) {
                        if let Some((start, end, true)) = parse_range_header(range_val.as_deref(), total) {
                            let slice = &data[start as usize..=end as usize];
                            let hdr = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes {start}-{end}/{total}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                                slice.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            for piece in slice.chunks(65536) {
                                if sock.write_all(piece).await.is_err() {
                                    break;
                                }
                            }
                        } else {
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {total}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(&data).await;
                        }
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {total}\r\nAccept-Ranges: none\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    }

                    if_c.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });

        MockRangeServer {
            base_url: format!("http://127.0.0.1:{port}"),
            max_in_flight,
            saw_emby_headers,
            handle,
        }
    }

    #[tokio::test]
    async fn cdn_multi_range_strips_auth_uses_concurrency_and_aborts_on_seek() {
        let total = 12 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| ((i * 31 + 7) % 251) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 60).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/cdn/video.mkv", srv.base_url),
                origin_server_url: Some("http://emby-origin.example.com:8096".into()),
                resolved_headers_stripped: true,
                emby_headers: vec![
                    ("X-Emby-Token".into(), "secret_tok".into()),
                    ("X-Emby-Authorization".into(), "MediaBrowser Token=\"secret\"".into()),
                    ("Authorization".into(), "Bearer secret".into()),
                ],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 3,
                external_subtitles: vec![ExternalSubtitleSpec {
                    index: 0,
                    language: "chi".into(),
                    display_title: "简中".into(),
                    codec: "srt".into(),
                    url: format!("{}/sub.srt", srv.base_url),
                    is_default: true,
                    is_forced: false,
                }],
            })
            .await
            .expect("register CDN session");

        assert_eq!(reg.origin_mode, "cdn_multi_range");
        assert_eq!(reg.effective_concurrency, 3);
        assert_eq!(reg.subtitle_urls.len(), 1);

        let client = Client::new();
        let sub_resp = client.get(&reg.subtitle_urls[0]).send().await.unwrap();
        assert_eq!(sub_resp.status(), reqwest::StatusCode::OK);
        assert!(sub_resp.text().await.unwrap().contains("Hello Proxy Sub"));

        let resp1 = client
            .get(&reg.stream_url)
            .header(RANGE, "bytes=0-2621439")
            .send()
            .await
            .unwrap();
        assert_eq!(resp1.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        let bytes1 = resp1.bytes().await.unwrap();
        assert_eq!(bytes1.len(), 2_621_440);
        assert_eq!(bytes1.as_ref(), &payload[..2_621_440]);

        assert!(
            srv.max_in_flight.load(Ordering::SeqCst) >= 2,
            "expected >= 2 concurrent Range workers, got {}",
            srv.max_in_flight.load(Ordering::SeqCst)
        );
        assert!(
            srv.saw_emby_headers.lock().unwrap().iter().all(|&b| !b),
            "Emby auth headers leaked to CDN!"
        );

        let offset = 10 * 1024 * 1024usize;
        let resp2 = client
            .get(&reg.stream_url)
            .header(RANGE, format!("bytes={offset}-{}", total - 1))
            .send()
            .await
            .unwrap();
        assert_eq!(resp2.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        let bytes2 = resp2.bytes().await.unwrap();
        assert_eq!(bytes2.as_ref(), &payload[offset..]);

        let stats = mgr.get_stats();
        assert!(stats.active);
        assert_eq!(stats.origin_mode, "cdn_multi_range");
        assert!(stats.aborted_seeks >= 1, "expected aborted_seeks >= 1");

        let resp3 = client
            .get(&reg.stream_url)
            .header(RANGE, "bytes=0-1048575")
            .send()
            .await
            .unwrap();
        assert_eq!(resp3.status(), reqwest::StatusCode::PARTIAL_CONTENT);
        let bytes3 = resp3.bytes().await.unwrap();
        assert_eq!(bytes3.as_ref(), &payload[..1_048_576]);
        assert!(mgr.get_stats().aborted_seeks >= 2);

        mgr.stop_session().await;
        assert!(!mgr.get_stats().active);
    }

    #[tokio::test]
    async fn origin_direct_falls_back_to_single_connection_and_forwards_emby_headers() {
        let total = 3 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| (i % 247) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 30).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/emby/Videos/1/stream.mkv", srv.base_url),
                origin_server_url: Some(srv.base_url.clone()),
                resolved_headers_stripped: false,
                emby_headers: vec![
                    ("X-Emby-Token".into(), "origin_tok_123".into()),
                    ("X-Emby-Authorization".into(), "MediaBrowser Token=\"origin_tok_123\"".into()),
                ],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 4,
                external_subtitles: vec![],
            })
            .await
            .expect("register origin session");

        assert_eq!(reg.origin_mode, "origin_single_fallback");
        assert_eq!(reg.effective_concurrency, 1);

        let client = Client::new();
        let resp = client.get(&reg.stream_url).send().await.unwrap();
        assert_eq!(resp.status(), reqwest::StatusCode::OK);
        let bytes = resp.bytes().await.unwrap();
        assert_eq!(bytes.as_ref(), payload.as_slice());

        assert_eq!(srv.max_in_flight.load(Ordering::SeqCst), 1);
        assert!(
            srv.saw_emby_headers.lock().unwrap().iter().all(|&b| b),
            "origin direct must preserve X-Emby-* headers"
        );
        mgr.stop_session().await;
    }

    #[tokio::test]
    async fn non_range_upstream_falls_back_to_passthrough_single() {
        let payload = b"STREAMING_NO_RANGE_PAYLOAD_XYZ".repeat(4096);
        let srv = spawn_range_server(payload.clone(), false, 0).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/live/stream.ts", srv.base_url),
                origin_server_url: Some("http://other-origin.example.com:8096".into()),
                resolved_headers_stripped: true,
                emby_headers: vec![],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 4,
                external_subtitles: vec![],
            })
            .await
            .expect("register passthrough session");

        assert_eq!(reg.origin_mode, "passthrough_single");
        assert_eq!(reg.effective_concurrency, 1);

        let bytes = Client::new()
            .get(&reg.stream_url)
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), payload.as_slice());
        mgr.stop_session().await;
    }

    #[tokio::test]
    async fn mid_chunk_clean_eof_does_not_cache_truncated_chunk_or_succeed() {
        let total_size = 2 * 1024 * 1024u64;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let method = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().next())
                        .unwrap_or("GET");
                    if method == "HEAD" {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {total_size}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Range: bytes 0-1048575/{total_size}\r\nContent-Length: 1048576\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        let _ = sock.write_all(&vec![0xABu8; 65536]).await;
                        let _ = sock.shutdown().await;
                    }
                });
            }
        });

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("http://127.0.0.1:{port}/cdn/trunc.mkv"),
                origin_server_url: Some("http://origin.example.com:8096".into()),
                resolved_headers_stripped: true,
                emby_headers: vec![],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 2,
                external_subtitles: vec![],
            })
            .await
            .expect("register truncated session");

        let resp = Client::new()
            .get(&reg.stream_url)
            .header(RANGE, "bytes=0-1048575")
            .send()
            .await;
        if let Ok(r) = resp {
            if let Ok(b) = r.bytes().await {
                assert!(
                    b.is_empty(),
                    "truncated chunk must not be served as complete body, got {} bytes",
                    b.len()
                );
            }
        }

        let stats = mgr.get_stats();
        assert_eq!(
            stats.buffered_bytes, 0,
            "truncated chunk must NEVER be inserted into ring buffer"
        );
        mgr.stop_session().await;
        handle.abort();
    }

    #[tokio::test]
    async fn rapid_seek_epoch_race_preserves_concurrency_cap_and_active_workers() {
        let total = 12 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| ((i * 17 + 3) % 251) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 45).await;

        let mgr = StreamProxyManager::default();

        let origin_reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/emby/Videos/1/stream.mkv", srv.base_url),
                origin_server_url: Some(srv.base_url.clone()),
                resolved_headers_stripped: false,
                emby_headers: vec![("X-Emby-Token".into(), "tok1".into())],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 4,
                external_subtitles: vec![],
            })
            .await
            .unwrap();
        assert_eq!(origin_reg.effective_concurrency, 1);

        let client = Client::new();
        for (start, end) in [
            (0usize, 1024usize * 1024 - 1),
            (10 * 1024 * 1024, 11 * 1024 * 1024 - 1),
            (0, 1024 * 1024 - 1),
            (10 * 1024 * 1024, total - 1),
        ] {
            let bytes = client
                .get(&origin_reg.stream_url)
                .header(RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), &payload[start..=end]);
            let st = mgr.get_stats();
            assert!(
                st.active_workers <= 1,
                "origin active_workers={} exceeded cap 1",
                st.active_workers
            );
        }
        assert!(mgr.get_stats().aborted_seeks >= 3);
        mgr.stop_session().await;

        let cdn_reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/cdn/stream.mkv", srv.base_url),
                origin_server_url: Some("http://other-origin.example.com:8096".into()),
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
        assert_eq!(cdn_reg.effective_concurrency, 3);

        for (start, end) in [
            (0usize, 1024usize * 1024 - 1),
            (10 * 1024 * 1024, 11 * 1024 * 1024 - 1),
            (0, 1024 * 1024 - 1),
            (10 * 1024 * 1024, total - 1),
        ] {
            let bytes = client
                .get(&cdn_reg.stream_url)
                .header(RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), &payload[start..=end]);
            let st = mgr.get_stats();
            assert!(
                st.active_workers <= 3,
                "cdn active_workers={} exceeded cap 3",
                st.active_workers
            );
        }
        assert!(mgr.get_stats().aborted_seeks >= 3);
        mgr.stop_session().await;
    }

    #[tokio::test]
    async fn notify_wakeup_completes_without_timeout_stall_when_worker_finishes_fast() {
        let total = 2 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| (i % 239) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 0).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/cdn/fast.mkv", srv.base_url),
                origin_server_url: Some("http://other.example.com:8096".into()),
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

        let started = std::time::Instant::now();
        for round in 0..5 {
            let range = if round % 2 == 0 {
                "bytes=0-1048575"
            } else {
                "bytes=1048576-2097151"
            };
            let bytes = Client::new()
                .get(&reg.stream_url)
                .header(RANGE, range)
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap();
            assert_eq!(bytes.len(), 1_048_576);
        }
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "missed Notify wakeup caused stall: {:?}",
            started.elapsed()
        );
        mgr.stop_session().await;
    }

    #[tokio::test]
    async fn origin_concurrent_in_window_ranges_do_not_deadlock() {
        let total = 4 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| ((i * 13 + 5) % 251) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 40).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/emby/Videos/1/stream.mkv", srv.base_url),
                origin_server_url: Some(srv.base_url.clone()),
                resolved_headers_stripped: false,
                emby_headers: vec![("X-Emby-Token".into(), "tok_inwin".into())],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 4,
                external_subtitles: vec![],
            })
            .await
            .unwrap();
        assert_eq!(reg.effective_concurrency, 1);

        let client = Client::new();
        let url_a = reg.stream_url.clone();
        let url_b = reg.stream_url.clone();

        let fut_a = tokio::spawn({
            let c = client.clone();
            async move {
                c.get(&url_a)
                    .header(RANGE, "bytes=0-1048575")
                    .send()
                    .await
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap()
            }
        });
        let fut_b = tokio::spawn({
            let c = client.clone();
            async move {
                // Slight stagger so Reader A enters chunk 0 first, then Reader B enters chunk 2
                tokio::time::sleep(Duration::from_millis(5)).await;
                c.get(&url_b)
                    .header(RANGE, "bytes=2097152-3145727")
                    .send()
                    .await
                    .unwrap()
                    .bytes()
                    .await
                    .unwrap()
            }
        });

        let (res_a, res_b) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(fut_a, fut_b)
        })
        .await
        .expect("concurrent in-window ranges must not deadlock");

        assert_eq!(res_a.unwrap().as_ref(), &payload[0..1_048_576]);
        assert_eq!(res_b.unwrap().as_ref(), &payload[2_097_152..3_145_728]);
        assert_eq!(srv.max_in_flight.load(Ordering::SeqCst), 1);
        mgr.stop_session().await;
    }

    #[tokio::test]
    async fn origin_rapid_seek_never_exceeds_single_upstream_connection() {
        let total = 12 * 1024 * 1024usize;
        let payload: Vec<u8> = (0..total).map(|i| ((i * 29 + 1) % 251) as u8).collect();
        let srv = spawn_range_server(payload.clone(), true, 70).await;

        let mgr = StreamProxyManager::default();
        let reg = mgr
            .register_session(ProxyRegisterRequest {
                target_url: format!("{}/emby/Videos/1/stream.mkv", srv.base_url),
                origin_server_url: Some(srv.base_url.clone()),
                resolved_headers_stripped: false,
                emby_headers: vec![("X-Emby-Token".into(), "tok_rapid".into())],
                user_agent: "SenPlayer/5.5.0".into(),
                proxy_url: String::new(),
                allow_invalid_certs: false,
                requested_concurrency: 4,
                external_subtitles: vec![],
            })
            .await
            .unwrap();
        assert_eq!(reg.effective_concurrency, 1);

        let client = Client::new();
        for (start, end) in [
            (0usize, 1024usize * 1024 - 1),
            (8 * 1024 * 1024, 9 * 1024 * 1024 - 1),
            (1 * 1024 * 1024, 2 * 1024 * 1024 - 1),
            (10 * 1024 * 1024, 11 * 1024 * 1024 - 1),
        ] {
            let bytes = client
                .get(&reg.stream_url)
                .header(RANGE, format!("bytes={start}-{end}"))
                .send()
                .await
                .unwrap()
                .bytes()
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), &payload[start..=end]);
        }

        assert_eq!(
            srv.max_in_flight.load(Ordering::SeqCst),
            1,
            "origin_single_fallback must strictly enforce <= 1 upstream connection even across rapid seeks"
        );
        mgr.stop_session().await;
    }
}
