use crate::core::db::{CatalogDb, CatalogSyncStatus, SyncCheckpoint};
use crate::core::event_bus::{CoreEvent, CoreEventBus};
use crate::core::http_pool::{HttpPool, ImageInFlightTicket, RedirectMode};
use crate::core::store::{ConfigStore, ServerProfile};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE, LOCATION, RANGE,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use url::Url;

pub trait ServerProfileExt {
    fn effective_user_agent(&self) -> String;
}

impl ServerProfileExt for ServerProfile {
    fn effective_user_agent(&self) -> String {
        if self.user_agent.trim().is_empty() {
            format!("{}/{}", self.client_name, self.client_version)
        } else {
            self.user_agent.trim().to_string()
        }
    }
}

/// Mask sensitive credentials (api_key, X-Emby-Token, Token, Pw, password, accessToken,
/// Authorization Bearer/Basic, Api-Key, X-Api-Key, trakt-api-key, clientSecret, refreshToken,
/// webdavPassword, openSubtitlesApiKey) so they never appear in logs, error strings, or UI diagnostics.
pub fn redact_sensitive(input: &str) -> String {
    let mut s = input.to_string();

    s = mask_authorization_scheme(&s);

    for key in [
        "accessToken",
        "access_token",
        "refreshToken",
        "refresh_token",
        "clientSecret",
        "client_secret",
        "webdavPassword",
        "webdav_password",
        "openSubtitlesApiKey",
        "open_subtitles_api_key",
        "apiKey",
        "api_key",
        "Api-Key",
        "X-Api-Key",
        "trakt-api-key",
        "trakt_api_key",
        "X-Emby-Token",
        "X-Emby-Authorization",
        "password",
        "Pw",
        "pw",
    ] {
        s = mask_json_string_field(&s, key);
    }

    for key in [
        "X-Emby-Authorization",
        "X-Emby-Token",
        "api_key",
        "apiKey",
        "Api-Key",
        "X-Api-Key",
        "trakt-api-key",
        "trakt_api_key",
        "accessToken",
        "access_token",
        "refreshToken",
        "refresh_token",
        "clientSecret",
        "client_secret",
        "webdavPassword",
        "webdav_password",
        "openSubtitlesApiKey",
        "open_subtitles_api_key",
        "password",
        "Pw",
        "Token",
    ] {
        s = mask_quoted_param(&s, key);
    }

    for key in [
        "api_key",
        "apiKey",
        "Api-Key",
        "X-Api-Key",
        "trakt-api-key",
        "trakt_api_key",
        "X-Emby-Token",
        "x-emby-token",
        "X-Emby-Authorization",
        "x-emby-authorization",
        "accessToken",
        "access_token",
        "refreshToken",
        "refresh_token",
        "clientSecret",
        "client_secret",
        "webdavPassword",
        "webdav_password",
        "openSubtitlesApiKey",
        "open_subtitles_api_key",
        "password",
        "Pw",
        "Token",
        "token",
    ] {
        s = mask_kv_param(&s, key);
    }

    s
}

fn mask_authorization_scheme(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = "authorization";
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while let Some(rel) = lower[idx..].find(needle) {
        let match_start = idx + rel;
        let after_key = match_start + needle.len();
        if match_start > 0 {
            let prev = input[..match_start].chars().next_back().unwrap_or(' ');
            if prev.is_ascii_alphanumeric() || prev == '_' || prev == '-' {
                out.push_str(&input[idx..after_key]);
                idx = after_key;
                continue;
            }
        }

        let rest = &input[after_key..];
        let mut cursor = 0usize;
        let is_json_key =
            match_start > 0 && input.as_bytes()[match_start - 1] == b'"' && rest.starts_with('"');
        if is_json_key {
            cursor += 1;
        }
        while cursor < rest.len() && matches!(rest.as_bytes()[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        if cursor >= rest.len() || !matches!(rest.as_bytes()[cursor], b':' | b'=') {
            out.push_str(&input[idx..after_key]);
            idx = after_key;
            continue;
        }
        cursor += 1;
        while cursor < rest.len() && matches!(rest.as_bytes()[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        let open_quote = if cursor < rest.len() && matches!(rest.as_bytes()[cursor], b'"' | b'\'') {
            let q = rest.as_bytes()[cursor];
            cursor += 1;
            Some(q)
        } else {
            None
        };

        let after_sep = &rest[cursor..];
        let after_sep_lower = after_sep.to_ascii_lowercase();
        let scheme_len = if after_sep_lower.starts_with("bearer") {
            Some(6)
        } else if after_sep_lower.starts_with("basic") {
            Some(5)
        } else {
            None
        };

        if let Some(slen) = scheme_len {
            let after_scheme = &after_sep[slen..];
            let ws_count = after_scheme
                .bytes()
                .take_while(|b| matches!(b, b' ' | b'\t'))
                .count();
            if ws_count > 0 {
                let tok_slice = &after_scheme[ws_count..];
                let tok_end = if let Some(q) = open_quote {
                    tok_slice
                        .find(|c: char| c as u32 == q as u32)
                        .unwrap_or(tok_slice.len())
                } else {
                    tok_slice
                        .find(|c: char| {
                            c.is_whitespace()
                                || matches!(c, '&' | '"' | '\'' | ',' | ';' | ')' | ']' | '}')
                        })
                        .unwrap_or(tok_slice.len())
                };
                if tok_end > 0 {
                    let keep_end = after_key + cursor + slen + ws_count;
                    out.push_str(&input[idx..keep_end]);
                    out.push_str("***");
                    idx = keep_end + tok_end;
                    continue;
                }
            }
        }

        out.push_str(&input[idx..after_key]);
        idx = after_key;
    }

    out.push_str(&input[idx..]);
    out
}

fn mask_json_string_field(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let needle = format!("\"{}\"", key.to_ascii_lowercase());
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while let Some(rel) = lower[idx..].find(&needle) {
        let match_start = idx + rel;
        let after_key = match_start + needle.len();
        out.push_str(&input[idx..after_key]);

        let rest = &input[after_key..];
        let trimmed_ws = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        let ws_len = rest.len() - trimmed_ws.len();
        if let Some(after_colon) = trimmed_ws.strip_prefix(':') {
            let val_trimmed = after_colon.trim_start_matches([' ', '\t', '\r', '\n']);
            let colon_ws_len = after_colon.len() - val_trimmed.len();
            if let Some(after_quote) = val_trimmed.strip_prefix('"') {
                let mut escaped = false;
                let mut end_quote = None;
                for (i, ch) in after_quote.char_indices() {
                    if escaped {
                        escaped = false;
                        continue;
                    }
                    if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        end_quote = Some(i);
                        break;
                    }
                }
                if let Some(q_idx) = end_quote {
                    out.push_str(&rest[..ws_len + 1 + colon_ws_len]);
                    out.push_str("\"***\"");
                    idx = after_key + ws_len + 1 + colon_ws_len + 1 + q_idx + 1;
                    continue;
                }
            }
        }
        idx = after_key;
    }
    out.push_str(&input[idx..]);
    out
}

fn mask_quoted_param(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let key_lower = key.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while let Some(rel) = lower[idx..].find(&key_lower) {
        let match_start = idx + rel;
        let after_key = match_start + key_lower.len();
        if match_start > 0 {
            let prev = input[..match_start].chars().next_back().unwrap_or(' ');
            if prev.is_ascii_alphanumeric() || prev == '_' || prev == '-' {
                out.push_str(&input[idx..after_key]);
                idx = after_key;
                continue;
            }
        }

        let rest = &input[after_key..];
        let mut cursor = 0usize;
        while cursor < rest.len() && matches!(rest.as_bytes()[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        if cursor >= rest.len() || !matches!(rest.as_bytes()[cursor], b'=' | b':') {
            out.push_str(&input[idx..after_key]);
            idx = after_key;
            continue;
        }
        cursor += 1;
        while cursor < rest.len() && matches!(rest.as_bytes()[cursor], b' ' | b'\t') {
            cursor += 1;
        }
        if cursor >= rest.len() || !matches!(rest.as_bytes()[cursor], b'"' | b'\'') {
            out.push_str(&input[idx..after_key]);
            idx = after_key;
            continue;
        }
        let quote = rest.as_bytes()[cursor] as char;
        let val_start = after_key + cursor + 1;
        out.push_str(&input[idx..val_start]);
        if let Some(end_q) = input[val_start..].find(quote) {
            out.push_str("***");
            out.push(quote);
            idx = val_start + end_q + 1;
        } else {
            out.push_str("***");
            idx = input.len();
            break;
        }
    }
    out.push_str(&input[idx..]);
    out
}

fn mask_kv_param(input: &str, key: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let key_lower = key.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0;

    while let Some(rel) = lower[idx..].find(&key_lower) {
        let match_start = idx + rel;
        let after_key = match_start + key_lower.len();

        if match_start > 0 {
            let prev = input[..match_start].chars().next_back().unwrap_or(' ');
            if prev.is_ascii_alphanumeric() || prev == '_' || prev == '-' {
                out.push_str(&input[idx..after_key]);
                idx = after_key;
                continue;
            }
        }

        let rest = &input[after_key..];
        let sep_len = if rest.starts_with('=') {
            1
        } else if rest.starts_with(": ") {
            2
        } else if rest.starts_with(':') && !rest.starts_with("://") {
            1
        } else {
            0
        };

        if sep_len == 0 {
            out.push_str(&input[idx..after_key]);
            idx = after_key;
            continue;
        }

        let val_start = after_key + sep_len;
        let val_slice = &input[val_start..];
        if val_slice.starts_with('"') {
            out.push_str(&input[idx..val_start]);
            idx = val_start;
            continue;
        }

        out.push_str(&input[idx..val_start]);
        let end_rel = val_slice
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '&' | '"' | '\'' | ',' | ')' | ']' | '}')
            })
            .unwrap_or(val_slice.len());
        if end_rel > 0 {
            out.push_str("***");
            idx = val_start + end_rel;
        } else {
            idx = val_start;
        }
    }
    out.push_str(&input[idx..]);
    out
}

pub fn extract_known_hosts(profile: &ServerProfile) -> Vec<String> {
    let mut hosts = Vec::new();
    let mut push_url = |raw: &str| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(u) = Url::parse(trimmed) {
            if let Some(h) = u.host_str() {
                let host = h.trim().to_string();
                if !host.is_empty() {
                    if let Some(p) = u.port() {
                        hosts.push(format!("{host}:{p}"));
                    }
                    hosts.push(host);
                }
            }
        }
    };
    push_url(&profile.url);
    for b in &profile.backup_urls {
        push_url(b);
    }
    push_url(&profile.proxy_url);
    hosts.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    hosts.dedup();
    hosts
}

fn mask_url_authorities(input: &str) -> String {
    let schemes = [
        "https://",
        "http://",
        "socks5h://",
        "socks5://",
        "socks4a://",
        "socks4://",
    ];
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;

    while idx < input.len() {
        let mut best: Option<(usize, usize)> = None;
        for sch in schemes {
            if let Some(rel) = lower[idx..].find(sch) {
                let pos = idx + rel;
                let replace_candidate = match best {
                    None => true,
                    Some((best_pos, best_len)) => {
                        pos < best_pos || (pos == best_pos && sch.len() > best_len)
                    }
                };
                if replace_candidate {
                    best = Some((pos, sch.len()));
                }
            }
        }
        let Some((match_start, sch_len)) = best else {
            out.push_str(&input[idx..]);
            break;
        };

        let auth_start = match_start + sch_len;
        out.push_str(&input[idx..auth_start]);

        let rest = &input[auth_start..];
        let mut in_brackets = false;
        let mut auth_len = rest.len();
        for (off, ch) in rest.char_indices() {
            if !in_brackets && ch == '[' {
                in_brackets = true;
                continue;
            }
            if in_brackets {
                if ch == ']' {
                    in_brackets = false;
                }
                continue;
            }
            if ch.is_whitespace()
                || matches!(
                    ch,
                    '/' | '?' | '#' | ')' | ']' | '}' | '"' | '\'' | ',' | ';' | '>' | '<'
                )
            {
                auth_len = off;
                break;
            }
        }

        if auth_len > 0 {
            out.push_str("<redacted-host>");
            idx = auth_start + auth_len;
        } else {
            idx = auth_start;
        }
    }
    out
}

fn replace_host_case_insensitive(input: &str, host: &str) -> String {
    let needle = host.trim().to_ascii_lowercase();
    if needle.len() < 3 || needle == "<redacted-host>" {
        return input.to_string();
    }
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while let Some(rel) = lower[idx..].find(&needle) {
        let start = idx + rel;
        let end = start + needle.len();
        let before_ok = start == 0 || {
            let prev = input[..start].chars().next_back().unwrap_or(' ');
            !prev.is_ascii_alphanumeric() && prev != '.' && prev != '-'
        };
        let after_ok = end == input.len() || {
            let next = input[end..].chars().next().unwrap_or(' ');
            !next.is_ascii_alphanumeric() && next != '.' && next != '-'
        };
        out.push_str(&input[idx..start]);
        if before_ok && after_ok {
            out.push_str("<redacted-host>");
        } else {
            out.push_str(&input[start..end]);
        }
        idx = end;
    }
    out.push_str(&input[idx..]);
    out
}

/// Mask credentials AND all http(s)/socks URL hostnames/ports + known server hosts.
pub fn redact_urls_and_sensitive(input: &str, known_hosts: &[&str]) -> String {
    let mut s = redact_sensitive(input);
    s = mask_url_authorities(&s);
    let mut hosts: Vec<&str> = known_hosts
        .iter()
        .map(|h| h.trim())
        .filter(|h| h.len() >= 3)
        .collect();
    hosts.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    hosts.dedup();
    for h in hosts {
        s = replace_host_case_insensitive(&s, h);
    }
    s
}

fn strip_http_url_to_filename(raw: &str) -> Option<String> {
    let lower = raw.trim().to_ascii_lowercase();
    if !(lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("socks5://")
        || lower.starts_with("socks4://"))
    {
        return None;
    }
    if let Ok(u) = Url::parse(raw.trim()) {
        let seg = u
            .path_segments()
            .and_then(|mut s| s.rfind(|part| !part.is_empty()))
            .unwrap_or("")
            .to_string();
        return Some(seg);
    }
    Some(String::new())
}

fn string_needs_redaction(s: &str, known_hosts: &[&str]) -> bool {
    let lower = s.to_ascii_lowercase();
    if lower.contains("http://")
        || lower.contains("https://")
        || lower.contains("socks5://")
        || lower.contains("socks4://")
        || lower.contains("api_key=")
        || lower.contains("x-emby-token")
        || lower.contains("accesstoken")
        || lower.contains("bearer ")
    {
        return true;
    }
    known_hosts
        .iter()
        .any(|h| !h.trim().is_empty() && lower.contains(&h.trim().to_ascii_lowercase()))
}

pub fn sanitize_catalog_json(val: &mut Value, known_hosts: &[&str]) {
    match val {
        Value::Object(map) => {
            for secret_key in [
                "DirectStreamUrl",
                "ExternalUrls",
                "DeliveryUrl",
                "StreamUrl",
                "AccessToken",
                "accessToken",
                "Password",
                "password",
            ] {
                map.remove(secret_key);
            }
            if let Some(path_val) = map.get_mut("Path") {
                if let Some(raw_path) = path_val.as_str() {
                    if let Some(stem) = strip_http_url_to_filename(raw_path) {
                        *path_val = Value::String(stem);
                    }
                }
            }
            for (_, child) in map.iter_mut() {
                sanitize_catalog_json(child, known_hosts);
            }
        }
        Value::Array(arr) => {
            for child in arr.iter_mut() {
                sanitize_catalog_json(child, known_hosts);
            }
        }
        Value::String(s) => {
            if string_needs_redaction(s, known_hosts) {
                *s = redact_urls_and_sensitive(s, known_hosts);
            }
        }
        _ => {}
    }
}

/// Bounded in-memory LRU cache for proxied Emby posters/backdrops
pub struct ImageCache {
    max_entries: usize,
    order: VecDeque<String>,
    map: HashMap<String, (String, Vec<u8>)>,
}

impl Default for ImageCache {
    fn default() -> Self {
        Self::new(512)
    }
}

impl ImageCache {
    pub fn new(max_entries: usize) -> Self {
        let cap = max_entries.max(1);
        Self {
            max_entries: cap,
            order: VecDeque::with_capacity(cap),
            map: HashMap::with_capacity(cap),
        }
    }

    pub fn new_tier1() -> Self {
        Self::new(512)
    }

    pub fn get(&self, key: &str) -> Option<(String, Vec<u8>)> {
        self.map.get(key).cloned()
    }

    pub fn get_touch(&mut self, key: &str) -> Option<(String, Vec<u8>)> {
        let val = self.map.get(key)?.clone();
        self.order.retain(|k| k != key);
        self.order.push_back(key.to_string());
        Some(val)
    }

    pub fn insert(&mut self, key: String, content_type: String, bytes: Vec<u8>) {
        if bytes.len() > 8 * 1024 * 1024 {
            return;
        }
        if self.map.contains_key(&key) {
            self.order.retain(|k| k != &key);
        } else if self.order.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, (content_type, bytes));
    }

    pub fn clear_server(&mut self, server_id: &str) {
        let prefix = format!("{server_id}:");
        self.map.retain(|k, _| !k.starts_with(&prefix));
        self.order.retain(|k| !k.starts_with(&prefix));
    }

    pub fn clear(&mut self) {
        self.order.clear();
        self.map.clear();
    }
}

pub type SharedImageCache = Arc<Mutex<ImageCache>>;

pub fn normalize_base_url(raw: &str) -> String {
    raw.trim().trim_end_matches('/').to_string()
}

pub fn api_base_url(server_url: &str) -> String {
    let base = normalize_base_url(server_url);
    if base.to_ascii_lowercase().ends_with("/emby") {
        base
    } else {
        format!("{base}/emby")
    }
}

pub fn candidate_urls(profile: &ServerProfile) -> Vec<String> {
    let mut out = Vec::new();
    let primary = normalize_base_url(&profile.url);
    if !primary.is_empty() {
        out.push(primary);
    }
    for b in &profile.backup_urls {
        let norm = normalize_base_url(b);
        if !norm.is_empty() && !out.contains(&norm) {
            out.push(norm);
        }
    }
    out
}

pub fn build_emby_auth_value(profile: &ServerProfile) -> String {
    let mut parts = vec![
        format!("Client=\"{}\"", profile.client_name.replace('"', "")),
        format!("Device=\"{}\"", profile.device_name.replace('"', "")),
        format!("DeviceId=\"{}\"", profile.device_id.replace('"', "")),
        format!("Version=\"{}\"", profile.client_version.replace('"', "")),
    ];
    if !profile.access_token.is_empty() {
        parts.push(format!("Token=\"{}\"", profile.access_token.replace('"', "")));
    }
    format!("MediaBrowser {}", parts.join(", "))
}

pub fn build_emby_headers(profile: &ServerProfile) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    let auth_val = build_emby_auth_value(profile);
    let hv = HeaderValue::from_str(&auth_val)
        .map_err(|e| redact_sensitive(&format!("构造 Emby 鉴权头失败: {e}")))?;
    headers.insert(AUTHORIZATION, hv.clone());
    headers.insert(HeaderName::from_static("x-emby-authorization"), hv);
    if !profile.access_token.is_empty() {
        let tok = HeaderValue::from_str(&profile.access_token)
            .map_err(|e| redact_sensitive(&format!("Token 字符非法: {e}")))?;
        headers.insert(HeaderName::from_static("x-emby-token"), tok);
    }
    Ok(headers)
}

/// Returns a globally pooled reqwest::Client for this server profile (reusing TCP/TLS/H2 connections).
pub fn build_http_client(profile: &ServerProfile, _timeout_secs: u64) -> Result<Client, String> {
    HttpPool::global().client_for_server(profile, RedirectMode::Default)
}

pub async fn send_single_emby_request_with_timeout(
    client: &Client,
    headers: &HeaderMap,
    base_url: &str,
    method: reqwest::Method,
    clean_path: &str,
    body: &Option<Value>,
    timeout_secs: u64,
) -> Result<reqwest::Response, String> {
    let primary_url = format!("{}{}", api_base_url(base_url), clean_path);
    let mut req = client
        .request(method.clone(), &primary_url)
        .timeout(Duration::from_secs(timeout_secs))
        .headers(headers.clone());
    if let Some(ref b) = body {
        req = req.header(CONTENT_TYPE, "application/json").json(b);
    }

    let resp = req
        .send()
        .await
        .map_err(|e| redact_urls_and_sensitive(&format!("连接 Emby 服务器失败: {e}"), &[]))?;

    if resp.status() == reqwest::StatusCode::NOT_FOUND
        && !normalize_base_url(base_url).to_ascii_lowercase().ends_with("/emby")
    {
        let fallback_url = format!("{}{}", normalize_base_url(base_url), clean_path);
        let mut req2 = client
            .request(method, &fallback_url)
            .timeout(Duration::from_secs(timeout_secs))
            .headers(headers.clone());
        if let Some(ref b) = body {
            req2 = req2.header(CONTENT_TYPE, "application/json").json(b);
        }
        req2.send()
            .await
            .map_err(|e| redact_urls_and_sensitive(&format!("连接 Emby 服务器失败: {e}"), &[]))
    } else {
        Ok(resp)
    }
}

pub async fn send_single_emby_request(
    client: &Client,
    headers: &HeaderMap,
    base_url: &str,
    method: reqwest::Method,
    clean_path: &str,
    body: &Option<Value>,
) -> Result<reqwest::Response, String> {
    send_single_emby_request_with_timeout(client, headers, base_url, method, clean_path, body, 22)
        .await
}

pub async fn emby_request_json_with_base(
    profile: &ServerProfile,
    method: reqwest::Method,
    path_and_query: &str,
    body: Option<Value>,
) -> Result<(Value, String), String> {
    let client = HttpPool::global().client_for_server(profile, RedirectMode::Default)?;
    let headers = build_emby_headers(profile)?;
    let clean_path = if path_and_query.starts_with('/') {
        path_and_query.to_string()
    } else {
        format!("/{path_and_query}")
    };

    let candidates = candidate_urls(profile);
    if candidates.is_empty() {
        return Err("服务器地址不能为空".to_string());
    }

    let mut last_err = String::from("连接 Emby 服务器失败");
    for (idx, base_url) in candidates.iter().enumerate() {
        let has_next = idx + 1 < candidates.len();
        let resp = match send_single_emby_request_with_timeout(
            &client,
            &headers,
            base_url,
            method.clone(),
            &clean_path,
            &body,
            22,
        )
        .await
        {
            Ok(r) => r,
            Err(err) => {
                last_err = err;
                if has_next {
                    continue;
                }
                return Err(last_err);
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::NO_CONTENT {
            return Ok((json!({ "ok": true }), base_url.clone()));
        }

        // Failover ONLY on 5xx server errors; NEVER on 401/403/404 or other 4xx
        if status.is_server_error() {
            let text = resp.text().await.unwrap_or_default();
            let preview: String = text.chars().take(180).collect();
            last_err = redact_urls_and_sensitive(
                &format!(
                    "Emby 接口返回 HTTP {}：{}",
                    status.as_u16(),
                    if preview.is_empty() {
                        status.canonical_reason().unwrap_or("服务器错误")
                    } else {
                        &preview
                    }
                ),
                &[],
            );
            if has_next {
                continue;
            }
            return Err(last_err);
        }

        let text = resp
            .text()
            .await
            .map_err(|e| redact_urls_and_sensitive(&format!("读取 Emby 响应失败: {e}"), &[]))?;

        if !status.is_success() {
            let preview: String = text.chars().take(180).collect();
            return Err(redact_urls_and_sensitive(
                &format!(
                    "Emby 接口返回 HTTP {}：{}",
                    status.as_u16(),
                    if preview.is_empty() {
                        status.canonical_reason().unwrap_or("请求失败")
                    } else {
                        &preview
                    }
                ),
                &[],
            ));
        }

        if text.trim().is_empty() {
            return Ok((json!({ "ok": true }), base_url.clone()));
        }
        let parsed = serde_json::from_str::<Value>(&text)
            .map_err(|e| redact_urls_and_sensitive(&format!("解析 Emby JSON 失败: {e}"), &[]))?;
        return Ok((parsed, base_url.clone()));
    }

    Err(last_err)
}

pub async fn emby_request_json(
    profile: &ServerProfile,
    method: reqwest::Method,
    path_and_query: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    let (val, _) = emby_request_json_with_base(profile, method, path_and_query, body).await?;
    Ok(val)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineLatencyResult {
    pub url: String,
    pub ok: bool,
    pub latency_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub async fn test_server_lines(profile: &ServerProfile) -> Result<Vec<LineLatencyResult>, String> {
    let candidates = candidate_urls(profile);
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let client = HttpPool::global().client_for_server(profile, RedirectMode::Default)?;
    let headers = build_emby_headers(profile)?;

    let mut set = JoinSet::new();
    for (idx, url) in candidates.into_iter().enumerate() {
        let client_c = client.clone();
        let headers_c = headers.clone();
        set.spawn(async move {
            let started = Instant::now();
            let res = send_single_emby_request_with_timeout(
                &client_c,
                &headers_c,
                &url,
                reqwest::Method::GET,
                "/System/Info/Public",
                &None,
                8,
            )
            .await;
            let latency_ms = started.elapsed().as_millis() as u64;
            let item = match res {
                Ok(resp) if resp.status().is_success() => LineLatencyResult {
                    url,
                    ok: true,
                    latency_ms,
                    error: None,
                },
                Ok(resp) => LineLatencyResult {
                    url,
                    ok: false,
                    latency_ms,
                    error: Some(format!("HTTP {}", resp.status().as_u16())),
                },
                Err(e) => LineLatencyResult {
                    url,
                    ok: false,
                    latency_ms,
                    error: Some(redact_sensitive(&e)),
                },
            };
            (idx, item)
        });
    }

    let mut results = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(pair) = joined {
            results.push(pair);
        }
    }
    results.sort_by_key(|(idx, _)| *idx);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicServerInfo {
    pub server_name: String,
    pub version: String,
    pub id: String,
}

pub async fn probe_server_info(profile: &ServerProfile) -> Result<PublicServerInfo, String> {
    let val = emby_request_json(profile, reqwest::Method::GET, "/System/Info/Public", None).await?;
    Ok(PublicServerInfo {
        server_name: val
            .get("ServerName")
            .and_then(|v| v.as_str())
            .unwrap_or("Emby Server")
            .to_string(),
        version: val
            .get("Version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        id: val
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthResult {
    pub user_id: String,
    pub username: String,
    pub access_token: String,
    pub server_name: String,
    pub server_version: String,
}

pub async fn authenticate_by_name(
    profile: &ServerProfile,
    username: &str,
    password: &str,
) -> Result<AuthResult, String> {
    let payload = json!({
        "Username": username,
        "Pw": password,
    });
    let val = emby_request_json(
        profile,
        reqwest::Method::POST,
        "/Users/AuthenticateByName",
        Some(payload),
    )
    .await?;

    let access_token = val
        .get("AccessToken")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "登录响应缺少 AccessToken，请检查账号密码或客户端伪装设置".to_string())?
        .to_string();
    let user_id = val
        .pointer("/User/Id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "登录响应缺少 User.Id".to_string())?
        .to_string();
    let uname = val
        .pointer("/User/Name")
        .and_then(|v| v.as_str())
        .unwrap_or(username)
        .to_string();

    let info = probe_server_info(profile).await.ok();
    Ok(AuthResult {
        user_id,
        username: uname,
        access_token,
        server_name: info
            .as_ref()
            .map(|i| i.server_name.clone())
            .unwrap_or_else(|| profile.name.clone()),
        server_version: info.map(|i| i.version).unwrap_or_default(),
    })
}

pub async fn authenticate_with_token(profile: &ServerProfile) -> Result<AuthResult, String> {
    let user_val = match emby_request_json(profile, reqwest::Method::GET, "/Users/Me", None).await {
        Ok(v) => v,
        Err(_) => {
            let arr = emby_request_json(profile, reqwest::Method::GET, "/Users", None).await?;
            arr.as_array()
                .and_then(|a| a.first().cloned())
                .ok_or_else(|| "Token 验证失败，未能读取用户信息".to_string())?
        }
    };
    let user_id = user_val
        .get("Id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Token 无法解析用户 ID".to_string())?
        .to_string();
    let uname = user_val
        .get("Name")
        .and_then(|v| v.as_str())
        .unwrap_or("User")
        .to_string();
    let info = probe_server_info(profile).await.ok();
    Ok(AuthResult {
        user_id,
        username: uname,
        access_token: profile.access_token.clone(),
        server_name: info
            .as_ref()
            .map(|i| i.server_name.clone())
            .unwrap_or_else(|| profile.name.clone()),
        server_version: info.map(|i| i.version).unwrap_or_default(),
    })
}

pub async fn get_views(profile: &ServerProfile) -> Result<Value, String> {
    let path = format!("/Users/{}/Views", profile.user_id);
    emby_request_json(profile, reqwest::Method::GET, &path, None).await
}

pub async fn get_home_bundle(profile: &ServerProfile) -> Result<Value, String> {
    let uid = &profile.user_id;
    let views_path = format!("/Users/{uid}/Views");
    let resume_path = format!(
        "/Users/{uid}/Items/Resume?Limit=18&Recursive=true&Fields=PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,CommunityRating,MediaSources,MediaStreams,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo&MediaTypes=Video"
    );
    let next_up_path = format!(
        "/Shows/NextUp?UserId={uid}&Limit=18&Fields=PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,CommunityRating,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
    );
    let latest_all_path = format!(
        "/Users/{uid}/Items/Latest?Limit=20&Fields=PrimaryImageAspectRatio,Overview,ProductionYear,CommunityRating,OfficialRating,Genres,MediaSources,MediaStreams,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo&IncludeItemTypes=Movie,Series"
    );

    let (views_res, resume_res, next_up_res, latest_all_res) = tokio::join!(
        emby_request_json(profile, reqwest::Method::GET, &views_path, None),
        emby_request_json(profile, reqwest::Method::GET, &resume_path, None),
        emby_request_json(profile, reqwest::Method::GET, &next_up_path, None),
        emby_request_json(profile, reqwest::Method::GET, &latest_all_path, None),
    );

    let views_val = views_res?;
    let views_arr = views_val
        .get("Items")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut lib_handles = Vec::new();
    for v in views_arr.iter().take(24) {
        let ctype = v
            .get("CollectionType")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        if matches!(
            ctype.as_str(),
            "music" | "audiobooks" | "books" | "playlists" | "boxsets"
        ) {
            continue;
        }
        let lib_id = v.get("Id").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let lib_name = v
            .get("Name")
            .and_then(|x| x.as_str())
            .unwrap_or("媒体库")
            .to_string();
        if lib_id.is_empty() {
            continue;
        }
        let p_clone = profile.clone();
        let uid_clone = uid.clone();
        lib_handles.push(tokio::spawn(async move {
            let p = format!(
                "/Users/{uid_clone}/Items/Latest?ParentId={lib_id}&Limit=16&Fields=PrimaryImageAspectRatio,Overview,ProductionYear,CommunityRating,MediaSources,MediaStreams,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
            );
            let items = emby_request_json(&p_clone, reqwest::Method::GET, &p, None)
                .await
                .unwrap_or_else(|_| json!([]));
            json!({
                "libraryId": lib_id,
                "libraryName": lib_name,
                "collectionType": ctype,
                "items": items
            })
        }));
    }

    let mut latest_by_library = Vec::new();
    for h in lib_handles {
        if let Ok(entry) = h.await {
            if entry
                .get("items")
                .and_then(|v| v.as_array())
                .map(|a| !a.is_empty())
                .unwrap_or(false)
            {
                latest_by_library.push(entry);
            }
        }
    }

    Ok(json!({
        "views": views_arr,
        "resume": resume_res.ok().and_then(|v| v.get("Items").cloned()).unwrap_or_else(|| json!([])),
        "nextUp": next_up_res.ok().and_then(|v| v.get("Items").cloned()).unwrap_or_else(|| json!([])),
        "featured": latest_all_res.unwrap_or_else(|_| json!([])),
        "latestByLibrary": latest_by_library,
    }))
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQuery {
    pub parent_id: Option<String>,
    pub search_term: Option<String>,
    pub include_item_types: Option<String>,
    pub sort_by: Option<String>,
    pub sort_order: Option<String>,
    pub genres: Option<String>,
    pub filters: Option<String>,
    pub years: Option<String>,
    pub person_ids: Option<String>,
    pub recursive: Option<bool>,
    pub start_index: Option<u32>,
    pub limit: Option<u32>,
}

pub async fn get_items(profile: &ServerProfile, q: &LibraryQuery) -> Result<Value, String> {
    let recursive = q.recursive.unwrap_or(true);
    let mut params = vec![
        (
            "Recursive".to_string(),
            if recursive { "true" } else { "false" }.to_string(),
        ),
        (
            "Fields".to_string(),
            "PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,PremiereDate,ProviderIds,CommunityRating,OfficialRating,Genres,MediaSources,MediaStreams,UserData,OriginalTitle,Path,ParentLogoItemId,ParentLogoImageTag".to_string(),
        ),
        ("ImageTypeLimit".to_string(), "1".to_string()),
        (
            "EnableImageTypes".to_string(),
            "Primary,Backdrop,Thumb,Logo".to_string(),
        ),
        (
            "StartIndex".to_string(),
            q.start_index.unwrap_or(0).to_string(),
        ),
        (
            "Limit".to_string(),
            q.limit.unwrap_or(36).min(100).to_string(),
        ),
    ];
    if let Some(ref pid) = q.parent_id {
        if !pid.trim().is_empty() {
            params.push(("ParentId".to_string(), pid.trim().to_string()));
        }
    }
    if let Some(ref term) = q.search_term {
        if !term.trim().is_empty() {
            params.push(("SearchTerm".to_string(), term.trim().to_string()));
        }
    }
    if let Some(ref types) = q.include_item_types {
        if !types.trim().is_empty() {
            params.push(("IncludeItemTypes".to_string(), types.trim().to_string()));
        }
    } else if recursive {
        if q.search_term.as_deref().unwrap_or("").trim().is_empty() {
            params.push((
                "IncludeItemTypes".to_string(),
                "Movie,Series,Video".to_string(),
            ));
        } else {
            params.push((
                "IncludeItemTypes".to_string(),
                "Movie,Series,Episode".to_string(),
            ));
        }
    }
    if let Some(ref sb) = q.sort_by {
        if !sb.trim().is_empty() {
            params.push(("SortBy".to_string(), sb.trim().to_string()));
        }
    } else {
        params.push(("SortBy".to_string(), "DateCreated,SortName".to_string()));
    }
    if let Some(ref so) = q.sort_order {
        if !so.trim().is_empty() {
            params.push(("SortOrder".to_string(), so.trim().to_string()));
        }
    } else {
        params.push(("SortOrder".to_string(), "Descending".to_string()));
    }
    if let Some(ref g) = q.genres {
        if !g.trim().is_empty() {
            params.push(("Genres".to_string(), g.trim().to_string()));
        }
    }
    if let Some(ref f) = q.filters {
        if !f.trim().is_empty() {
            params.push(("Filters".to_string(), f.trim().to_string()));
        }
    }
    if let Some(ref y) = q.years {
        if !y.trim().is_empty() {
            params.push(("Years".to_string(), y.trim().to_string()));
        }
    }
    if let Some(ref pids) = q.person_ids {
        if !pids.trim().is_empty() {
            params.push(("PersonIds".to_string(), pids.trim().to_string()));
        }
    }

    let qs = params
        .iter()
        .map(|(k, v)| format!("{}={}", k, urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let path = format!("/Users/{}/Items?{qs}", profile.user_id);
    emby_request_json(profile, reqwest::Method::GET, &path, None).await
}

pub async fn get_genres(
    profile: &ServerProfile,
    parent_id: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut path = format!(
        "/Genres?UserId={}&Recursive=true",
        urlencoding::encode(&profile.user_id)
    );
    if let Some(pid) = parent_id {
        if !pid.trim().is_empty() {
            path.push_str(&format!("&ParentId={}", urlencoding::encode(pid.trim())));
        }
    }
    let val = emby_request_json(profile, reqwest::Method::GET, &path, None).await?;
    let mut genres: Vec<String> = val
        .get("Items")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    item.get("Name")
                        .and_then(|n| n.as_str())
                        .map(|s| s.trim().to_string())
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    genres.sort();
    genres.dedup();
    Ok(genres)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbyPersonDetailBundle {
    pub person: Value,
    pub items: Vec<Value>,
}

pub async fn get_person(
    profile: &ServerProfile,
    person_id: &str,
) -> Result<EmbyPersonDetailBundle, String> {
    let uid = &profile.user_id;
    let encoded_pid = urlencoding::encode(person_id);
    let person_path = format!(
        "/Users/{uid}/Items/{encoded_pid}?Fields=Overview,PrimaryImageAspectRatio"
    );
    let items_path = format!(
        "/Users/{uid}/Items?PersonIds={encoded_pid}&Recursive=true&IncludeItemTypes=Movie,Series&Fields=PrimaryImageAspectRatio,ProductionYear,CommunityRating,UserData,MediaSources,MediaStreams"
    );
    let (person_res, items_res) = tokio::join!(
        emby_request_json(profile, reqwest::Method::GET, &person_path, None),
        emby_request_json(profile, reqwest::Method::GET, &items_path, None),
    );
    let person = person_res?;
    let items = items_res
        .ok()
        .and_then(|v| v.get("Items").and_then(|a| a.as_array()).cloned())
        .unwrap_or_default();
    Ok(EmbyPersonDetailBundle { person, items })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSegment {
    pub id: String,
    pub segment_type: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
}

fn ticks_to_seconds_opt(v: Option<&Value>) -> Option<f64> {
    let n = v.and_then(|x| x.as_f64())?;
    if n.is_finite() && n >= 0.0 {
        Some(n / 10_000_000.0)
    } else {
        None
    }
}

fn seconds_opt(v: Option<&Value>) -> Option<f64> {
    let n = v.and_then(|x| x.as_f64())?;
    if n.is_finite() && n >= 0.0 {
        Some(n)
    } else {
        None
    }
}

fn parse_segment_items(val: &Value) -> Vec<MediaSegment> {
    let arr = val
        .get("Items")
        .and_then(|v| v.as_array())
        .or_else(|| val.as_array());
    let Some(items) = arr else {
        return vec![];
    };
    let mut out = Vec::new();
    for (idx, seg) in items.iter().enumerate() {
        let seg_type = seg
            .get("Type")
            .or_else(|| seg.get("SegmentType"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if seg_type.is_empty() {
            continue;
        }
        let start = ticks_to_seconds_opt(seg.get("StartTicks"))
            .or_else(|| seconds_opt(seg.get("StartSeconds")))
            .or_else(|| seconds_opt(seg.get("Start")));
        let end = ticks_to_seconds_opt(seg.get("EndTicks"))
            .or_else(|| seconds_opt(seg.get("EndSeconds")))
            .or_else(|| seconds_opt(seg.get("End")));
        if let (Some(s), Some(e)) = (start, end) {
            if e > s {
                let id = seg
                    .get("Id")
                    .and_then(|v| v.as_str())
                    .map(|x| x.to_string())
                    .unwrap_or_else(|| format!("seg-{idx}"));
                out.push(MediaSegment {
                    id,
                    segment_type: seg_type,
                    start_seconds: s,
                    end_seconds: e,
                });
            }
        }
    }
    out
}

pub async fn get_media_segments(
    profile: &ServerProfile,
    item_id: &str,
) -> Result<Vec<MediaSegment>, String> {
    let uid = urlencoding::encode(&profile.user_id);
    let iid = urlencoding::encode(item_id);

    let p1 = format!("/Items/{iid}/MediaSegments?UserId={uid}");
    if let Ok(v1) = emby_request_json(profile, reqwest::Method::GET, &p1, None).await {
        let segs = parse_segment_items(&v1);
        if !segs.is_empty() {
            return Ok(segs);
        }
    }

    let p2 = format!("/MediaSegmentsApi/{iid}");
    if let Ok(v2) = emby_request_json(profile, reqwest::Method::GET, &p2, None).await {
        let segs = parse_segment_items(&v2);
        if !segs.is_empty() {
            return Ok(segs);
        }
    }

    let p3 = format!("/Episode/{iid}/IntroTimestamps");
    if let Ok(v3) = emby_request_json(profile, reqwest::Method::GET, &p3, None).await {
        let mut segs = Vec::new();
        if let (Some(s), Some(e)) = (
            seconds_opt(v3.get("IntroStart")),
            seconds_opt(v3.get("IntroEnd")),
        ) {
            if e > s {
                segs.push(MediaSegment {
                    id: "intro".to_string(),
                    segment_type: "Intro".to_string(),
                    start_seconds: s,
                    end_seconds: e,
                });
            }
        }
        if let (Some(s), Some(e)) = (
            seconds_opt(v3.get("CreditsStart")),
            seconds_opt(v3.get("CreditsEnd")),
        ) {
            if e > s {
                segs.push(MediaSegment {
                    id: "outro".to_string(),
                    segment_type: "Outro".to_string(),
                    start_seconds: s,
                    end_seconds: e,
                });
            }
        }
        if !segs.is_empty() {
            return Ok(segs);
        }
    }

    Ok(vec![])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FederatedItem {
    pub server_id: String,
    pub server_name: String,
    pub item: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FederatedServerError {
    pub server_id: String,
    pub server_name: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FederatedHomeBundle {
    pub resume: Vec<FederatedItem>,
    pub next_up: Vec<FederatedItem>,
    pub latest: Vec<FederatedItem>,
    pub errors: Vec<FederatedServerError>,
}

fn is_authenticated(s: &ServerProfile) -> bool {
    !s.access_token.trim().is_empty() && !s.user_id.trim().is_empty()
}

pub async fn federated_home(servers: &[ServerProfile]) -> FederatedHomeBundle {
    let mut set = JoinSet::new();
    for (idx, srv) in servers
        .iter()
        .filter(|s| is_authenticated(s))
        .cloned()
        .enumerate()
    {
        set.spawn(async move {
            let uid = &srv.user_id;
            let resume_path = format!(
                "/Users/{uid}/Items/Resume?Limit=12&Recursive=true&Fields=PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,CommunityRating,MediaSources,MediaStreams,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo&MediaTypes=Video"
            );
            let next_up_path = format!(
                "/Shows/NextUp?UserId={uid}&Limit=12&Fields=PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,CommunityRating,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo"
            );
            let latest_path = format!(
                "/Users/{uid}/Items/Latest?Limit=12&Fields=PrimaryImageAspectRatio,Overview,ProductionYear,CommunityRating,OfficialRating,Genres,MediaSources,MediaStreams,UserData,ParentLogoItemId,ParentLogoImageTag&ImageTypeLimit=1&EnableImageTypes=Primary,Backdrop,Thumb,Logo&IncludeItemTypes=Movie,Series"
            );
            let (r_res, n_res, l_res) = tokio::join!(
                emby_request_json(&srv, reqwest::Method::GET, &resume_path, None),
                emby_request_json(&srv, reqwest::Method::GET, &next_up_path, None),
                emby_request_json(&srv, reqwest::Method::GET, &latest_path, None),
            );
            (idx, srv, r_res, n_res, l_res)
        });
    }

    let mut collected = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Ok(entry) = res {
            collected.push(entry);
        }
    }
    collected.sort_by_key(|(idx, _, _, _, _)| *idx);

    let mut bundle = FederatedHomeBundle {
        resume: Vec::new(),
        next_up: Vec::new(),
        latest: Vec::new(),
        errors: Vec::new(),
    };

    for (_, srv, r_res, n_res, l_res) in collected {
        let mut srv_errors = Vec::new();
        match r_res {
            Ok(v) => {
                if let Some(arr) = v.get("Items").and_then(|x| x.as_array()) {
                    for it in arr {
                        bundle.resume.push(FederatedItem {
                            server_id: srv.id.clone(),
                            server_name: srv.name.clone(),
                            item: it.clone(),
                        });
                    }
                }
            }
            Err(e) => srv_errors.push(e),
        }
        match n_res {
            Ok(v) => {
                if let Some(arr) = v.get("Items").and_then(|x| x.as_array()) {
                    for it in arr {
                        bundle.next_up.push(FederatedItem {
                            server_id: srv.id.clone(),
                            server_name: srv.name.clone(),
                            item: it.clone(),
                        });
                    }
                }
            }
            Err(e) => srv_errors.push(e),
        }
        match l_res {
            Ok(v) => {
                let arr_opt = v
                    .as_array()
                    .or_else(|| v.get("Items").and_then(|x| x.as_array()));
                if let Some(arr) = arr_opt {
                    for it in arr {
                        bundle.latest.push(FederatedItem {
                            server_id: srv.id.clone(),
                            server_name: srv.name.clone(),
                            item: it.clone(),
                        });
                    }
                }
            }
            Err(e) => srv_errors.push(e),
        }

        if !srv_errors.is_empty() {
            bundle.errors.push(FederatedServerError {
                server_id: srv.id,
                server_name: srv.name,
                message: redact_sensitive(&srv_errors.into_iter().next().unwrap_or_default()),
            });
        }
    }

    bundle
}

pub async fn federated_search(
    servers: &[ServerProfile],
    query: &str,
    limit_per_server: u32,
) -> Vec<FederatedItem> {
    let q_trimmed = query.trim().to_string();
    if q_trimmed.is_empty() {
        return vec![];
    }
    let limit = limit_per_server.clamp(1, 50);
    let mut set = JoinSet::new();
    for (idx, srv) in servers
        .iter()
        .filter(|s| is_authenticated(s))
        .cloned()
        .enumerate()
    {
        let q_clone = q_trimmed.clone();
        set.spawn(async move {
            let lq = LibraryQuery {
                search_term: Some(q_clone),
                recursive: Some(true),
                limit: Some(limit),
                ..Default::default()
            };
            let res = get_items(&srv, &lq).await;
            (idx, srv, res)
        });
    }

    let mut per_server = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(entry) = joined {
            per_server.push(entry);
        }
    }
    per_server.sort_by_key(|(idx, _, _)| *idx);

    let mut out = Vec::new();
    for (_, srv, res) in per_server {
        if let Ok(val) = res {
            if let Some(arr) = val.get("Items").and_then(|x| x.as_array()) {
                for it in arr {
                    out.push(FederatedItem {
                        server_id: srv.id.clone(),
                        server_name: srv.name.clone(),
                        item: it.clone(),
                    });
                }
            }
        }
    }
    out
}

pub async fn federated_favorites(
    servers: &[ServerProfile],
    limit_per_server: u32,
) -> Vec<FederatedItem> {
    let limit = limit_per_server.clamp(1, 100);
    let mut set = JoinSet::new();
    for (idx, srv) in servers
        .iter()
        .filter(|s| is_authenticated(s))
        .cloned()
        .enumerate()
    {
        set.spawn(async move {
            let lq = LibraryQuery {
                filters: Some("IsFavorite".to_string()),
                include_item_types: Some("Movie,Series,Episode,BoxSet".to_string()),
                recursive: Some(true),
                limit: Some(limit),
                ..Default::default()
            };
            let res = get_items(&srv, &lq).await;
            (idx, srv, res)
        });
    }

    let mut per_server = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(entry) = joined {
            per_server.push(entry);
        }
    }
    per_server.sort_by_key(|(idx, _, _)| *idx);

    let mut out = Vec::new();
    for (_, srv, res) in per_server {
        if let Ok(val) = res {
            if let Some(arr) = val.get("Items").and_then(|x| x.as_array()) {
                for it in arr {
                    out.push(FederatedItem {
                        server_id: srv.id.clone(),
                        server_name: srv.name.clone(),
                        item: it.clone(),
                    });
                }
            }
        }
    }
    out
}

pub async fn get_item_detail(profile: &ServerProfile, item_id: &str) -> Result<Value, String> {
    let uid = &profile.user_id;
    let detail_path = format!(
        "/Users/{uid}/Items/{item_id}?Fields=Overview,Genres,Studios,People,MediaSources,MediaStreams,Chapters,Taglines,CommunityRating,CriticRating,OfficialRating,ProductionYear,PremiereDate,ProviderIds,RunTimeTicks,UserData,ExternalUrls,OriginalTitle,Path,ParentLogoItemId,ParentLogoImageTag"
    );
    let similar_path = format!(
        "/Items/{item_id}/Similar?UserId={uid}&Limit=12&Fields=PrimaryImageAspectRatio,ProductionYear,CommunityRating,UserData"
    );
    let (detail_res, similar_res) = tokio::join!(
        emby_request_json(profile, reqwest::Method::GET, &detail_path, None),
        emby_request_json(profile, reqwest::Method::GET, &similar_path, None),
    );
    let item = detail_res?;
    let item_type = item.get("Type").and_then(|v| v.as_str()).unwrap_or("");

    let mut seasons = json!([]);
    let seasons_series_id = if item_type == "Series" {
        Some(item_id.to_string())
    } else if item_type == "Episode" {
        item.get("SeriesId")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    };
    if let Some(sid) = seasons_series_id {
        let s_path = format!(
            "/Shows/{}/Seasons?UserId={uid}&Fields=PrimaryImageAspectRatio,UserData,Overview",
            urlencoding::encode(&sid)
        );
        if let Ok(sv) = emby_request_json(profile, reqwest::Method::GET, &s_path, None).await {
            seasons = sv.get("Items").cloned().unwrap_or_else(|| json!([]));
        }
    }

    Ok(json!({
        "item": item,
        "seasons": seasons,
        "similar": similar_res.ok().and_then(|v| v.get("Items").cloned()).unwrap_or_else(|| json!([])),
    }))
}

pub async fn get_episodes(
    profile: &ServerProfile,
    series_id: &str,
    season_id: Option<&str>,
) -> Result<Value, String> {
    let uid = &profile.user_id;
    let mut path = format!(
        "/Shows/{series_id}/Episodes?UserId={uid}&Fields=Overview,MediaSources,MediaStreams,Chapters,RunTimeTicks,UserData,PrimaryImageAspectRatio,PremiereDate,ProviderIds,Path,ParentLogoItemId,ParentLogoImageTag"
    );
    if let Some(sid) = season_id {
        if !sid.trim().is_empty() {
            path.push_str(&format!("&SeasonId={}", urlencoding::encode(sid.trim())));
        }
    }
    emby_request_json(profile, reqwest::Method::GET, &path, None).await
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OtherSourcesQuery {
    pub exclude_server_id: Option<String>,
    pub item_id: Option<String>,
    pub title: String,
    pub original_title: Option<String>,
    pub year: Option<u32>,
    pub item_type: Option<String>,
    pub series_name: Option<String>,
    pub parent_index_number: Option<u32>,
    pub index_number: Option<u32>,
    pub provider_ids: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtherSourceMatch {
    pub server_id: String,
    pub server_name: String,
    pub item: Value,
    pub match_reason: String, // "provider_id" | "exact_title" | "fuzzy_title"
    pub sources: Vec<Value>,
}

fn normalize_match_title(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '·' | ':' | '-' | '_' | '：' | '—' | ',' | '.' | '!' | '?' | '！' | '？'
                )
        })
        .collect()
}

fn provider_ids_match(query_pids: Option<&HashMap<String, String>>, item_val: &Value) -> bool {
    let Some(q_map) = query_pids else {
        return false;
    };
    let Some(item_pids) = item_val.get("ProviderIds").and_then(|v| v.as_object()) else {
        return false;
    };
    for key in ["Tmdb", "Imdb", "Tvdb", "tmdb", "imdb", "tvdb"] {
        let q_val = q_map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.trim())
            .filter(|v| !v.is_empty());
        let i_val = item_pids
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .and_then(|(_, v)| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty());
        if let (Some(qv), Some(iv)) = (q_val, i_val) {
            if qv.eq_ignore_ascii_case(iv) {
                return true;
            }
        }
    }
    false
}

fn score_item_match(
    query_titles: &[String],
    query_year: Option<u32>,
    query_pids: Option<&HashMap<String, String>>,
    item_val: &Value,
) -> Option<(u8, &'static str)> {
    if provider_ids_match(query_pids, item_val) {
        return Some((3, "provider_id"));
    }

    let item_name = item_val
        .get("Name")
        .and_then(|v| v.as_str())
        .map(normalize_match_title)
        .unwrap_or_default();
    let item_orig = item_val
        .get("OriginalTitle")
        .and_then(|v| v.as_str())
        .map(normalize_match_title)
        .unwrap_or_default();
    if item_name.is_empty() && item_orig.is_empty() {
        return None;
    }

    let item_year = item_val
        .get("ProductionYear")
        .and_then(|v| v.as_u64())
        .map(|y| y as u32);
    let year_ok = match (query_year, item_year) {
        (Some(qy), Some(iy)) => qy.abs_diff(iy) <= 1,
        _ => true,
    };

    for qt in query_titles {
        if qt.is_empty() {
            continue;
        }
        if (qt == &item_name || (!item_orig.is_empty() && qt == &item_orig)) && year_ok {
            return Some((2, "exact_title"));
        }
    }
    for qt in query_titles {
        if qt.is_empty() {
            continue;
        }
        if ((!item_name.is_empty() && (item_name.contains(qt) || qt.contains(&item_name)))
            || (!item_orig.is_empty() && (item_orig.contains(qt) || qt.contains(&item_orig))))
            && year_ok
        {
            return Some((1, "fuzzy_title"));
        }
    }
    None
}

async fn ensure_item_sources(profile: &ServerProfile, item: &Value) -> Vec<Value> {
    if let Some(arr) = item.get("MediaSources").and_then(|v| v.as_array()) {
        if !arr.is_empty() {
            return arr.clone();
        }
    }
    let Some(item_id) = item.get("Id").and_then(|v| v.as_str()) else {
        return vec![];
    };
    let uid = &profile.user_id;
    let detail_path = format!(
        "/Users/{uid}/Items/{}?Fields=MediaSources,MediaStreams,Path",
        urlencoding::encode(item_id)
    );
    if let Ok(detail) = emby_request_json(profile, reqwest::Method::GET, &detail_path, None).await {
        if let Some(arr) = detail.get("MediaSources").and_then(|v| v.as_array()) {
            if !arr.is_empty() {
                return arr.clone();
            }
        }
    }
    vec![]
}

async fn search_server_other_sources(
    srv: ServerProfile,
    query: OtherSourcesQuery,
) -> Vec<OtherSourceMatch> {
    let mut out = Vec::new();
    let is_episode = query.item_type.as_deref() == Some("Episode");

    if is_episode {
        let series_q = query
            .series_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&query.title)
            .to_string();
        let norm_series = normalize_match_title(&series_q);
        let lq = LibraryQuery {
            search_term: Some(series_q.clone()),
            include_item_types: Some("Series".to_string()),
            recursive: Some(true),
            limit: Some(8),
            ..Default::default()
        };
        if let Ok(val) = get_items(&srv, &lq).await {
            let candidates = val
                .get("Items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut scored_series: Vec<(u8, &'static str, Value)> = Vec::new();
            let series_titles = vec![norm_series];
            for c in candidates {
                if let Some((score, reason)) =
                    score_item_match(&series_titles, None, query.provider_ids.as_ref(), &c)
                {
                    scored_series.push((score, reason, c));
                }
            }
            scored_series.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, series_reason, ser_item) in scored_series.into_iter().take(2) {
                let Some(sid) = ser_item.get("Id").and_then(|v| v.as_str()) else {
                    continue;
                };
                if let Ok(eps_val) = get_episodes(&srv, sid, None).await {
                    let eps = eps_val
                        .get("Items")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    for ep in eps {
                        let ep_s = ep
                            .get("ParentIndexNumber")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                        let ep_e = ep
                            .get("IndexNumber")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u32);
                        let se_match = match (
                            query.parent_index_number,
                            query.index_number,
                            ep_s,
                            ep_e,
                        ) {
                            (Some(qs), Some(qe), Some(es), Some(ee)) => qs == es && qe == ee,
                            _ => false,
                        };
                        let pid_match = provider_ids_match(query.provider_ids.as_ref(), &ep);
                        let ep_titles = vec![
                            normalize_match_title(&query.title),
                            query
                                .original_title
                                .as_deref()
                                .map(normalize_match_title)
                                .unwrap_or_default(),
                        ];
                        let title_match =
                            score_item_match(&ep_titles, None, None, &ep).map(|x| x.1);
                        if pid_match || se_match || title_match.is_some() {
                            let reason = if pid_match {
                                "provider_id"
                            } else if se_match {
                                if series_reason == "fuzzy_title" {
                                    "fuzzy_title"
                                } else {
                                    "exact_title"
                                }
                            } else {
                                title_match.unwrap_or("fuzzy_title")
                            };
                            let sources = ensure_item_sources(&srv, &ep).await;
                            out.push(OtherSourceMatch {
                                server_id: srv.id.clone(),
                                server_name: srv.name.clone(),
                                item: ep,
                                match_reason: reason.to_string(),
                                sources,
                            });
                            return out;
                        }
                    }
                }
            }
        }
    }

    let mut search_terms = vec![query.title.trim().to_string()];
    if let Some(ref ot) = query.original_title {
        let t = ot.trim().to_string();
        if !t.is_empty() && !search_terms.contains(&t) {
            search_terms.push(t);
        }
    }
    let query_titles: Vec<String> = search_terms
        .iter()
        .map(|s| normalize_match_title(s))
        .collect();
    let include_types = match query.item_type.as_deref() {
        Some("Movie") => Some("Movie".to_string()),
        Some("Series") => Some("Series".to_string()),
        _ => Some("Movie,Series,Episode".to_string()),
    };

    let mut best_candidates: Vec<(u8, &'static str, Value)> = Vec::new();
    for term in search_terms {
        if term.is_empty() {
            continue;
        }
        let lq = LibraryQuery {
            search_term: Some(term),
            include_item_types: include_types.clone(),
            recursive: Some(true),
            limit: Some(10),
            ..Default::default()
        };
        if let Ok(val) = get_items(&srv, &lq).await {
            if let Some(arr) = val.get("Items").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some((score, reason)) = score_item_match(
                        &query_titles,
                        query.year,
                        query.provider_ids.as_ref(),
                        item,
                    ) {
                        best_candidates.push((score, reason, item.clone()));
                    }
                }
            }
        }
        if best_candidates.iter().any(|(s, _, _)| *s >= 2) {
            break;
        }
    }

    best_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let mut seen_ids = std::collections::HashSet::new();
    for (_, reason, item) in best_candidates {
        let item_id = item
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if item_id.is_empty() || !seen_ids.insert(item_id) {
            continue;
        }
        let sources = ensure_item_sources(&srv, &item).await;
        out.push(OtherSourceMatch {
            server_id: srv.id.clone(),
            server_name: srv.name.clone(),
            item,
            match_reason: reason.to_string(),
            sources,
        });
        if out.len() >= 3 {
            break;
        }
    }
    out
}

pub async fn search_other_sources(
    servers: &[ServerProfile],
    query: OtherSourcesQuery,
) -> Vec<OtherSourceMatch> {
    let mut set = JoinSet::new();
    for (idx, srv) in servers
        .iter()
        .filter(|s| {
            is_authenticated(s) && query.exclude_server_id.as_deref() != Some(s.id.as_str())
        })
        .cloned()
        .enumerate()
    {
        let q = query.clone();
        set.spawn(async move { (idx, search_server_other_sources(srv, q).await) });
    }

    let mut per_server = Vec::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(entry) = joined {
            per_server.push(entry);
        }
    }
    per_server.sort_by_key(|(idx, _)| *idx);

    let mut flat: Vec<(usize, OtherSourceMatch)> = Vec::new();
    for (idx, matches) in per_server {
        for m in matches {
            flat.push((idx, m));
        }
    }
    flat.sort_by(|(idx_a, a), (idx_b, b)| {
        let rank = |r: &str| match r {
            "provider_id" => 3,
            "exact_title" => 2,
            _ => 1,
        };
        rank(&b.match_reason)
            .cmp(&rank(&a.match_reason))
            .then_with(|| idx_a.cmp(idx_b))
    });
    flat.into_iter().map(|(_, m)| m).collect()
}

#[derive(Debug, Clone)]
pub struct PreloadedEpisode {
    pub plan: Option<PlaybackPlan>,
    pub segments: Option<Vec<MediaSegment>>,
    pub cached_at: Instant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreloadEpisodeResult {
    pub cached: bool,
    pub media_source_count: usize,
}

pub struct NextEpisodePreloadCache {
    ttl: Duration,
    max_entries: usize,
    entries: Mutex<HashMap<String, PreloadedEpisode>>,
    order: Mutex<VecDeque<String>>,
}

impl Default for NextEpisodePreloadCache {
    fn default() -> Self {
        Self {
            ttl: Duration::from_secs(10 * 60),
            max_entries: 6,
            entries: Mutex::new(HashMap::new()),
            order: Mutex::new(VecDeque::new()),
        }
    }
}

impl NextEpisodePreloadCache {
    pub fn make_key(server_id: &str, active_url: &str, item_id: &str) -> String {
        format!("{server_id}::{}::{item_id}", normalize_base_url(active_url))
    }

    fn prune_expired_locked(
        ttl: Duration,
        entries: &mut HashMap<String, PreloadedEpisode>,
        order: &mut VecDeque<String>,
    ) {
        let now = Instant::now();
        entries.retain(|_, v| now.duration_since(v.cached_at) < ttl);
        order.retain(|k| entries.contains_key(k));
    }

    fn touch_insert_locked(
        max_entries: usize,
        entries: &mut HashMap<String, PreloadedEpisode>,
        order: &mut VecDeque<String>,
        key: String,
        val: PreloadedEpisode,
    ) {
        order.retain(|k| k != &key);
        while entries.len() >= max_entries {
            if let Some(oldest) = order.pop_front() {
                entries.remove(&oldest);
            } else {
                break;
            }
        }
        order.push_back(key.clone());
        entries.insert(key, val);
    }

    pub fn get_plan(
        &self,
        server_id: &str,
        active_url: &str,
        item_id: &str,
        media_source_id: Option<&str>,
    ) -> Option<PlaybackPlan> {
        let key = Self::make_key(server_id, active_url, item_id);
        let mut entries = self.entries.lock().ok()?;
        let mut order = self.order.lock().ok()?;
        Self::prune_expired_locked(self.ttl, &mut entries, &mut order);
        let entry = entries.get(&key)?;
        let plan = entry.plan.as_ref()?;
        if let Some(msid) = media_source_id {
            if !msid.trim().is_empty()
                && !plan.sources.iter().any(|s| s.media_source_id == msid.trim())
            {
                return None;
            }
        }
        Some(plan.clone())
    }

    pub fn insert_plan(
        &self,
        server_id: &str,
        active_url: &str,
        item_id: &str,
        plan: PlaybackPlan,
    ) {
        let key = Self::make_key(server_id, active_url, item_id);
        if let (Ok(mut entries), Ok(mut order)) = (self.entries.lock(), self.order.lock()) {
            Self::prune_expired_locked(self.ttl, &mut entries, &mut order);
            let existing_segs = entries.get(&key).and_then(|e| e.segments.clone());
            Self::touch_insert_locked(
                self.max_entries,
                &mut entries,
                &mut order,
                key,
                PreloadedEpisode {
                    plan: Some(plan),
                    segments: existing_segs,
                    cached_at: Instant::now(),
                },
            );
        }
    }

    pub fn get_segments(
        &self,
        server_id: &str,
        active_url: &str,
        item_id: &str,
    ) -> Option<Vec<MediaSegment>> {
        let key = Self::make_key(server_id, active_url, item_id);
        let mut entries = self.entries.lock().ok()?;
        let mut order = self.order.lock().ok()?;
        Self::prune_expired_locked(self.ttl, &mut entries, &mut order);
        entries.get(&key)?.segments.clone()
    }

    pub fn insert_segments(
        &self,
        server_id: &str,
        active_url: &str,
        item_id: &str,
        segments: Vec<MediaSegment>,
    ) {
        let key = Self::make_key(server_id, active_url, item_id);
        if let (Ok(mut entries), Ok(mut order)) = (self.entries.lock(), self.order.lock()) {
            Self::prune_expired_locked(self.ttl, &mut entries, &mut order);
            let existing_plan = entries.get(&key).and_then(|e| e.plan.clone());
            Self::touch_insert_locked(
                self.max_entries,
                &mut entries,
                &mut order,
                key,
                PreloadedEpisode {
                    plan: existing_plan,
                    segments: Some(segments),
                    cached_at: Instant::now(),
                },
            );
        }
    }

    pub fn invalidate_server(&self, server_id: &str) {
        let prefix = format!("{server_id}::");
        if let (Ok(mut entries), Ok(mut order)) = (self.entries.lock(), self.order.lock()) {
            entries.retain(|k, _| !k.starts_with(&prefix));
            order.retain(|k| !k.starts_with(&prefix));
        }
    }

    pub fn evict_item(&self, server_id: &str, item_id: &str) {
        let prefix = format!("{server_id}::");
        let suffix = format!("::{item_id}");
        if let (Ok(mut entries), Ok(mut order)) = (self.entries.lock(), self.order.lock()) {
            entries.retain(|k, _| !(k.starts_with(&prefix) && k.ends_with(&suffix)));
            order.retain(|k| !(k.starts_with(&prefix) && k.ends_with(&suffix)));
        }
    }
}

pub async fn preload_next_episode(
    cache: &NextEpisodePreloadCache,
    profile: &ServerProfile,
    item_id: &str,
) -> Result<PreloadEpisodeResult, String> {
    let (plan_res, segs_res) = tokio::join!(
        get_playback_plan(profile, item_id, None, 0),
        get_media_segments(profile, item_id),
    );
    let plan = plan_res?;
    let count = plan.sources.len();
    cache.insert_plan(&profile.id, &profile.url, item_id, plan);
    if let Ok(segs) = segs_res {
        cache.insert_segments(&profile.id, &profile.url, item_id, segs);
    }
    Ok(PreloadEpisodeResult {
        cached: true,
        media_source_count: count,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitleSpec {
    pub index: i64,
    pub language: String,
    pub display_title: String,
    pub codec: String,
    pub url: String,
    pub is_default: bool,
    pub is_forced: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPlaybackSource {
    pub media_source_id: String,
    pub name: String,
    pub container: String,
    pub size_bytes: u64,
    pub bitrate: u64,
    pub stream_url: String,
    pub resolved_headers_stripped: bool,
    pub play_session_id: String,
    pub external_subtitles: Vec<ExternalSubtitleSpec>,
    pub raw_streams: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackPlan {
    pub item_id: String,
    pub play_session_id: String,
    pub sources: Vec<ResolvedPlaybackSource>,
}

fn resolve_emby_media_url(server_url: &str, candidate: &str, token: &str) -> String {
    let base = normalize_base_url(server_url);
    if candidate.starts_with("http://") || candidate.starts_with("https://") {
        if !base.is_empty() && is_distinct_origin(candidate, &base) {
            return candidate.to_string();
        }
    }
    let mut full = if candidate.starts_with("http://") || candidate.starts_with("https://") {
        candidate.to_string()
    } else if candidate.starts_with('/') {
        if candidate.to_ascii_lowercase().starts_with("/emby/")
            || base.to_ascii_lowercase().ends_with("/emby")
        {
            format!("{base}{candidate}")
        } else {
            format!("{base}/emby{candidate}")
        }
    } else {
        format!("{}/{candidate}", api_base_url(server_url))
    };

    if !token.is_empty() && !full.contains("api_key=") && !full.contains("X-Emby-Token=") {
        let sep = if full.contains('?') { '&' } else { '?' };
        full.push_str(&format!("{sep}api_key={}", urlencoding::encode(token)));
    }
    full
}

fn build_static_stream_url(
    base_url: &str,
    access_token: &str,
    item_id: &str,
    msid: &str,
    container: &str,
    play_session_id: &str,
) -> String {
    let ext = container.split(',').next().unwrap_or("mkv").trim();
    let mut url = format!(
        "{}/Videos/{item_id}/stream.{ext}?Static=true&MediaSourceId={}&api_key={}",
        api_base_url(base_url),
        urlencoding::encode(msid),
        urlencoding::encode(access_token)
    );
    if !play_session_id.is_empty() {
        url.push_str(&format!(
            "&PlaySessionId={}",
            urlencoding::encode(play_session_id)
        ));
    }
    url
}

/// Pre-resolve HTTP 302 redirects on media stream URLs (max 5 hops).
/// Never forwards X-Emby-Authorization / X-Emby-Token beyond hop 0.
/// Returns (final_url, resolved_headers_stripped).
pub async fn resolve_playback_redirects(
    profile: &ServerProfile,
    initial_url: &str,
    active_server_base: &str,
) -> (String, bool) {
    let origin_ref = if active_server_base.trim().is_empty() {
        initial_url
    } else {
        active_server_base
    };
    let initial_distinct = is_distinct_origin(initial_url, origin_ref);
    let Ok(client) = HttpPool::global().client_for_server(profile, RedirectMode::None) else {
        return (initial_url.to_string(), initial_distinct);
    };
    let emby_headers = build_emby_headers(profile).ok();

    let mut current_url = initial_url.to_string();
    let mut redirected = false;

    for hop in 0..5 {
        let attach_auth = hop == 0 && !is_distinct_origin(&current_url, origin_ref);
        let mut req = client.head(&current_url).timeout(Duration::from_secs(8));
        if attach_auth {
            if let Some(ref hdrs) = emby_headers {
                req = req.headers(hdrs.clone());
            }
        }
        let mut resp = match req.send().await {
            Ok(r) => r,
            Err(_) => {
                return if redirected || initial_distinct {
                    let stripped = is_distinct_origin(&current_url, origin_ref);
                    (current_url, stripped)
                } else {
                    (initial_url.to_string(), false)
                };
            }
        };

        if resp.status() == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            drop(resp);
            let mut get_req = client
                .get(&current_url)
                .timeout(Duration::from_secs(8))
                .header(RANGE, "bytes=0-0");
            if attach_auth {
                if let Some(ref hdrs) = emby_headers {
                    get_req = get_req.headers(hdrs.clone());
                }
            }
            resp = match get_req.send().await {
                Ok(r) => r,
                Err(_) => {
                    return if redirected || initial_distinct {
                        let stripped = is_distinct_origin(&current_url, origin_ref);
                        (current_url, stripped)
                    } else {
                        (initial_url.to_string(), false)
                    };
                }
            };
        }

        let status = resp.status();
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string());
        drop(resp);

        if status.is_redirection() {
            if let Some(loc) = location {
                if let Ok(base_parsed) = Url::parse(&current_url) {
                    if let Ok(next_url) = base_parsed.join(&loc) {
                        current_url = next_url.to_string();
                        redirected = true;
                        continue;
                    }
                }
            }
        }
        break;
    }

    if redirected || initial_distinct {
        let stripped = is_distinct_origin(&current_url, origin_ref);
        (current_url, stripped)
    } else {
        (initial_url.to_string(), false)
    }
}

fn normalized_origin(raw: &str) -> Option<(String, String, Option<u16>)> {
    let u = Url::parse(raw).ok()?;
    let scheme = u.scheme().to_ascii_lowercase();
    let host = u.host_str()?.to_ascii_lowercase();
    let port = u.port_or_known_default();
    Some((scheme, host, port))
}

pub fn is_distinct_origin(candidate_url: &str, origin_url: &str) -> bool {
    match (
        normalized_origin(candidate_url),
        normalized_origin(origin_url),
    ) {
        (Some(c), Some(o)) => c != o,
        (Some(_), None) => true,
        _ => false,
    }
}

pub async fn get_playback_plan(
    profile: &ServerProfile,
    item_id: &str,
    media_source_id: Option<&str>,
    start_time_ticks: i64,
) -> Result<PlaybackPlan, String> {
    let uid = &profile.user_id;
    let mut path = format!(
        "/Items/{item_id}/PlaybackInfo?UserId={uid}&StartTimeTicks={start_time_ticks}&IsPlayback=true&AutoOpenLiveStream=true"
    );
    if let Some(msid) = media_source_id {
        if !msid.trim().is_empty() {
            path.push_str(&format!(
                "&MediaSourceId={}",
                urlencoding::encode(msid.trim())
            ));
        }
    }

    let body = json!({
        "UserId": uid,
        "MaxStreamingBitrate": 200000000,
        "StartTimeTicks": start_time_ticks,
        "EnableDirectPlay": true,
        "EnableDirectStream": true,
        "EnableTranscoding": !profile.disable_transcoding,
        "AllowVideoStreamCopy": true,
        "AllowAudioStreamCopy": true,
        "DeviceProfile": {
            "Name": profile.client_name,
            "MaxStreamingBitrate": 200000000,
            "MaxStaticBitrate": 200000000,
            "DirectPlayProfiles": [
                { "Type": "Video" },
                { "Type": "Audio" }
            ],
            "SubtitleProfiles": [
                { "Format": "ass", "Method": "Embed" },
                { "Format": "ssa", "Method": "Embed" },
                { "Format": "srt", "Method": "Embed" },
                { "Format": "subrip", "Method": "Embed" },
                { "Format": "pgssub", "Method": "Embed" },
                { "Format": "dvdsub", "Method": "Embed" },
                { "Format": "vtt", "Method": "Embed" },
                { "Format": "ass", "Method": "External" },
                { "Format": "ssa", "Method": "External" },
                { "Format": "srt", "Method": "External" },
                { "Format": "vtt", "Method": "External" }
            ]
        }
    });

    let (val, active_base) =
        emby_request_json_with_base(profile, reqwest::Method::POST, &path, Some(body)).await?;
    let play_session_id = val
        .get("PlaySessionId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let ms_arr = val
        .get("MediaSources")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if ms_arr.is_empty() {
        return Err("Emby 未返回可用的 MediaSources 播放源".to_string());
    }

    let mut sources = Vec::new();
    for ms in ms_arr {
        let msid = ms
            .get("Id")
            .and_then(|v| v.as_str())
            .unwrap_or(item_id)
            .to_string();
        let name = ms
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("默认片源")
            .to_string();
        let container = ms
            .get("Container")
            .and_then(|v| v.as_str())
            .unwrap_or("mkv")
            .to_string();
        let size_bytes = ms.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);
        let bitrate = ms.get("Bitrate").and_then(|v| v.as_u64()).unwrap_or(0);

        let raw_stream_url = if let Some(dsu) = ms.get("DirectStreamUrl").and_then(|v| v.as_str())
        {
            if !dsu.trim().is_empty() {
                resolve_emby_media_url(&active_base, dsu.trim(), &profile.access_token)
            } else {
                build_static_stream_url(
                    &active_base,
                    &profile.access_token,
                    item_id,
                    &msid,
                    &container,
                    &play_session_id,
                )
            }
        } else {
            build_static_stream_url(
                &active_base,
                &profile.access_token,
                item_id,
                &msid,
                &container,
                &play_session_id,
            )
        };

        let (stream_url, resolved_headers_stripped) =
            resolve_playback_redirects(profile, &raw_stream_url, &active_base).await;

        let mut ext_subs = Vec::new();
        if let Some(streams) = ms.get("MediaStreams").and_then(|v| v.as_array()) {
            for st in streams {
                if st.get("Type").and_then(|v| v.as_str()) != Some("Subtitle") {
                    continue;
                }
                let is_ext = st
                    .get("IsExternal")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
                    || st.get("DeliveryMethod").and_then(|v| v.as_str()) == Some("External");
                if !is_ext {
                    continue;
                }
                let idx = st.get("Index").and_then(|v| v.as_i64()).unwrap_or(-1);
                if idx < 0 {
                    continue;
                }
                let codec = st
                    .get("Codec")
                    .and_then(|v| v.as_str())
                    .unwrap_or("srt")
                    .to_ascii_lowercase();
                let sub_url = if let Some(du) = st.get("DeliveryUrl").and_then(|v| v.as_str()) {
                    if !du.trim().is_empty() {
                        resolve_emby_media_url(&active_base, du.trim(), &profile.access_token)
                    } else {
                        format!(
                            "{}/Videos/{item_id}/{msid}/Subtitles/{idx}/Stream.{codec}?api_key={}",
                            api_base_url(&active_base),
                            urlencoding::encode(&profile.access_token)
                        )
                    }
                } else {
                    format!(
                        "{}/Videos/{item_id}/{msid}/Subtitles/{idx}/Stream.{codec}?api_key={}",
                        api_base_url(&active_base),
                        urlencoding::encode(&profile.access_token)
                    )
                };
                ext_subs.push(ExternalSubtitleSpec {
                    index: idx,
                    language: st
                        .get("Language")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    display_title: st
                        .get("DisplayTitle")
                        .or_else(|| st.get("Title"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("外挂字幕")
                        .to_string(),
                    codec,
                    url: sub_url,
                    is_default: st
                        .get("IsDefault")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    is_forced: st
                        .get("IsForced")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                });
            }
        }

        sources.push(ResolvedPlaybackSource {
            media_source_id: msid,
            name,
            container,
            size_bytes,
            bitrate,
            stream_url,
            resolved_headers_stripped,
            play_session_id: play_session_id.clone(),
            external_subtitles: ext_subs,
            raw_streams: ms.get("MediaStreams").cloned().unwrap_or_else(|| json!([])),
        });
    }

    Ok(PlaybackPlan {
        item_id: item_id.to_string(),
        play_session_id,
        sources,
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackProgressPayload {
    pub event: String, // "start" | "progress" | "stopped"
    pub item_id: String,
    pub media_source_id: String,
    pub play_session_id: String,
    pub position_ticks: i64,
    pub is_paused: bool,
    pub volume_level: i32,
}

pub async fn report_playback(
    profile: &ServerProfile,
    p: &PlaybackProgressPayload,
) -> Result<(), String> {
    let endpoint = match p.event.as_str() {
        "start" => "/Sessions/Playing",
        "stopped" => "/Sessions/Playing/Stopped",
        _ => "/Sessions/Playing/Progress",
    };
    let body = json!({
        "ItemId": p.item_id,
        "MediaSourceId": p.media_source_id,
        "PlaySessionId": p.play_session_id,
        "PositionTicks": p.position_ticks.max(0),
        "IsPaused": p.is_paused,
        "IsMuted": p.volume_level <= 0,
        "VolumeLevel": p.volume_level.clamp(0, 100),
        "PlayMethod": "DirectPlay",
        "CanSeek": true,
        "RepeatMode": "RepeatNone",
    });
    let _ = emby_request_json(profile, reqwest::Method::POST, endpoint, Some(body)).await?;
    Ok(())
}

pub async fn toggle_favorite(
    profile: &ServerProfile,
    item_id: &str,
    favorite: bool,
) -> Result<Value, String> {
    let path = format!("/Users/{}/FavoriteItems/{item_id}", profile.user_id);
    let method = if favorite {
        reqwest::Method::POST
    } else {
        reqwest::Method::DELETE
    };
    emby_request_json(profile, method, &path, None).await
}

pub async fn toggle_played(
    profile: &ServerProfile,
    item_id: &str,
    played: bool,
) -> Result<Value, String> {
    let path = format!("/Users/{}/PlayedItems/{item_id}", profile.user_id);
    let method = if played {
        reqwest::Method::POST
    } else {
        reqwest::Method::DELETE
    };
    emby_request_json(profile, method, &path, None).await
}

pub async fn get_home_bundle_and_persist(
    profile: &ServerProfile,
    db: &CatalogDb,
) -> Result<Value, String> {
    let bundle = get_home_bundle(profile).await?;
    let known_hosts_owned = extract_known_hosts(profile);
    let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();

    let mut sanitized = bundle.clone();
    sanitize_catalog_json(&mut sanitized, &host_refs);

    if let Some(views) = sanitized.get("views") {
        let _ = db.upsert_views(&profile.id, views);
    }
    let _ = db.upsert_home_snapshot(&profile.id, &sanitized);

    let mut top_items = Vec::new();
    for key in ["resume", "nextUp", "featured"] {
        if let Some(arr) = sanitized.get(key).and_then(|v| v.as_array()) {
            top_items.extend(arr.iter().cloned());
        }
    }
    if !top_items.is_empty() {
        let _ = db.upsert_media_items(&profile.id, "", &top_items);
    }

    if let Some(libs) = sanitized
        .get("latestByLibrary")
        .and_then(|v| v.as_array())
    {
        for lib in libs {
            let lib_id = lib
                .get("libraryId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if let Some(items) = lib.get("items").and_then(|v| v.as_array()) {
                if !items.is_empty() {
                    let _ = db.upsert_media_items(&profile.id, lib_id, items);
                }
            }
        }
    }

    Ok(bundle)
}

pub async fn get_items_and_persist(
    profile: &ServerProfile,
    q: &LibraryQuery,
    db: &CatalogDb,
) -> Result<Value, String> {
    let val = get_items(profile, q).await?;
    if q.search_term.as_deref().unwrap_or("").trim().is_empty() {
        if let Some(arr) = val.get("Items").and_then(|v| v.as_array()) {
            let known_hosts_owned = extract_known_hosts(profile);
            let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();
            let mut sanitized_items: Vec<Value> = arr.clone();
            for item in &mut sanitized_items {
                sanitize_catalog_json(item, &host_refs);
            }
            let lib_id = q.parent_id.as_deref().unwrap_or("").trim();
            let _ = db.upsert_media_items(&profile.id, lib_id, &sanitized_items);

            let is_unfiltered = q.genres.as_deref().unwrap_or("").trim().is_empty()
                && q.years.as_deref().unwrap_or("").trim().is_empty()
                && q.filters.as_deref().unwrap_or("").trim().is_empty()
                && q.include_item_types.as_deref().unwrap_or("").trim().is_empty()
                && q.person_ids.as_deref().unwrap_or("").trim().is_empty();
            if is_unfiltered {
                if let Some(total) = val.get("TotalRecordCount").and_then(|v| v.as_i64()) {
                    let scope = if lib_id.is_empty() { "__all__" } else { lib_id };
                    let _ = db.update_checkpoint_total(&profile.id, scope, total);
                }
            }
        }
    }
    Ok(val)
}

pub async fn get_item_detail_with_fallback(
    profile: &ServerProfile,
    item_id: &str,
    db: &CatalogDb,
) -> Result<Value, String> {
    let known_hosts_owned = extract_known_hosts(profile);
    let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();

    match get_item_detail(profile, item_id).await {
        Ok(val) => {
            let mut sanitized = val.clone();
            sanitize_catalog_json(&mut sanitized, &host_refs);
            let _ = db.upsert_item_detail(&profile.id, item_id, &sanitized);
            if let Some(item_val) = sanitized.get("item") {
                let _ = db.upsert_media_items(&profile.id, "", std::slice::from_ref(item_val));
            }
            Ok(val)
        }
        Err(err) => {
            if let Ok(Some(mut cached)) = db.get_item_detail(&profile.id, item_id) {
                if let Some(obj) = cached.as_object_mut() {
                    obj.insert("fromCache".to_string(), json!(true));
                }
                return Ok(cached);
            }
            Err(redact_urls_and_sensitive(&err, &host_refs))
        }
    }
}

pub async fn toggle_favorite_and_persist(
    profile: &ServerProfile,
    item_id: &str,
    favorite: bool,
    db: &CatalogDb,
) -> Result<Value, String> {
    let val = toggle_favorite(profile, item_id, favorite).await?;
    let _ = db.update_item_user_data(&profile.id, item_id, Some(favorite), None);
    Ok(val)
}

pub async fn toggle_played_and_persist(
    profile: &ServerProfile,
    item_id: &str,
    played: bool,
    db: &CatalogDb,
) -> Result<Value, String> {
    let val = toggle_played(profile, item_id, played).await?;
    let _ = db.update_item_user_data(&profile.id, item_id, None, Some(played));
    Ok(val)
}

const SYNC_PAGE_LIMIT: u32 = 100;
const SYNC_MAX_PAGES_PER_PASS: u32 = 15;
const SYNC_COOLDOWN_SECS: u64 = 30;

enum SyncPageFetch {
    Ok(Value),
    RateLimited(String),
    Error(String),
}

async fn fetch_sync_page(profile: &ServerProfile, q: &LibraryQuery) -> SyncPageFetch {
    let known_hosts_owned = extract_known_hosts(profile);
    let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();
    let client = match HttpPool::global().client_for_server(profile, RedirectMode::Default) {
        Ok(c) => c,
        Err(e) => return SyncPageFetch::Error(redact_urls_and_sensitive(&e, &host_refs)),
    };
    let headers = match build_emby_headers(profile) {
        Ok(h) => h,
        Err(e) => return SyncPageFetch::Error(redact_urls_and_sensitive(&e, &host_refs)),
    };

    let mut params = vec![
        ("Recursive".to_string(), "true".to_string()),
        (
            "Fields".to_string(),
            "PrimaryImageAspectRatio,BasicSyncInfo,Overview,ProductionYear,PremiereDate,ProviderIds,CommunityRating,OfficialRating,Genres,MediaSources,MediaStreams,UserData,OriginalTitle,Path,ParentLogoItemId,ParentLogoImageTag".to_string(),
        ),
        ("ImageTypeLimit".to_string(), "1".to_string()),
        (
            "EnableImageTypes".to_string(),
            "Primary,Backdrop,Thumb,Logo".to_string(),
        ),
        (
            "IncludeItemTypes".to_string(),
            "Movie,Series,Video".to_string(),
        ),
        ("SortBy".to_string(), "DateCreated,SortName".to_string()),
        ("SortOrder".to_string(), "Descending".to_string()),
        (
            "StartIndex".to_string(),
            q.start_index.unwrap_or(0).to_string(),
        ),
        ("Limit".to_string(), SYNC_PAGE_LIMIT.to_string()),
    ];
    if let Some(ref pid) = q.parent_id {
        if !pid.trim().is_empty() {
            params.push(("ParentId".to_string(), pid.trim().to_string()));
        }
    }
    let qs = params
        .iter()
        .map(|(k, v)| format!("{}={}", k, urlencoding::encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let clean_path = format!("/Users/{}/Items?{qs}", profile.user_id);

    let primary_base = normalize_base_url(&profile.url);
    if primary_base.is_empty() {
        return SyncPageFetch::Error("服务器地址不能为空".to_string());
    }

    let resp = match send_single_emby_request_with_timeout(
        &client,
        &headers,
        &primary_base,
        reqwest::Method::GET,
        &clean_path,
        &None,
        22,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => return SyncPageFetch::Error(redact_urls_and_sensitive(&e, &host_refs)),
    };

    let status = resp.status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status == reqwest::StatusCode::SERVICE_UNAVAILABLE
    {
        return SyncPageFetch::RateLimited(format!(
            "Emby 限流/繁忙 (HTTP {})，已中止本次增量同步并进入冷却",
            status.as_u16()
        ));
    }

    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let preview: String = text.chars().take(160).collect();
        let raw_err = format!(
            "Emby 同步返回 HTTP {}：{}",
            status.as_u16(),
            if preview.is_empty() {
                status.canonical_reason().unwrap_or("请求失败")
            } else {
                &preview
            }
        );
        return SyncPageFetch::Error(redact_urls_and_sensitive(&raw_err, &host_refs));
    }

    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => {
            return SyncPageFetch::Error(redact_urls_and_sensitive(
                &format!("读取同步响应失败: {e}"),
                &host_refs,
            ))
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(v) => SyncPageFetch::Ok(v),
        Err(e) => SyncPageFetch::Error(redact_urls_and_sensitive(
            &format!("解析同步 JSON 失败: {e}"),
            &host_refs,
        )),
    }
}

pub struct SyncManager {
    active_tokens: Mutex<HashMap<String, (u64, CancellationToken)>>,
    statuses: Mutex<HashMap<String, CatalogSyncStatus>>,
    cooldowns: Mutex<HashMap<String, Instant>>,
    seq: AtomicU64,
}

impl Default for SyncManager {
    fn default() -> Self {
        Self {
            active_tokens: Mutex::new(HashMap::new()),
            statuses: Mutex::new(HashMap::new()),
            cooldowns: Mutex::new(HashMap::new()),
            seq: AtomicU64::new(1),
        }
    }
}

impl SyncManager {
    pub fn cancel_server_sync(&self, server_id: &str) {
        if let Ok(mut map) = self.active_tokens.lock() {
            if let Some((_, tok)) = map.remove(server_id) {
                tok.cancel();
            }
        }
        if let Ok(mut st) = self.statuses.lock() {
            if let Some(s) = st.get_mut(server_id) {
                s.running = false;
            }
        }
    }

    pub fn cancel_all_syncs(&self) {
        if let Ok(mut map) = self.active_tokens.lock() {
            for (_, (_, tok)) in map.drain() {
                tok.cancel();
            }
        }
        if let Ok(mut st) = self.statuses.lock() {
            for (_, s) in st.iter_mut() {
                s.running = false;
            }
        }
    }

    pub fn get_sync_status(&self, db: Option<&CatalogDb>, server_id: &str) -> CatalogSyncStatus {
        let in_cooldown = self
            .cooldowns
            .lock()
            .ok()
            .and_then(|c| c.get(server_id).copied())
            .map(|until| until > Instant::now())
            .unwrap_or(false);

        if let Ok(map) = self.statuses.lock() {
            if let Some(s) = map.get(server_id) {
                let mut out = s.clone();
                if !in_cooldown && !out.running {
                    out.rate_limited = false;
                }
                return out;
            }
        }

        if let Some(catalog_db) = db {
            let cp = catalog_db
                .get_sync_checkpoint(server_id, "__all__")
                .ok()
                .flatten();
            let cached_total = catalog_db.count_media_items(server_id, None).unwrap_or(0);
            if let Some(c) = cp {
                return CatalogSyncStatus {
                    server_id: server_id.to_string(),
                    scope_key: c.scope_key,
                    running: false,
                    synced_count: cached_total.max(c.synced_count),
                    total_count: c.total_record_count,
                    throttled_ms: 650,
                    rate_limited: in_cooldown,
                    last_sync_ms: c.last_sync_ms,
                    error: c.last_error,
                };
            }
            return CatalogSyncStatus {
                server_id: server_id.to_string(),
                scope_key: "__all__".to_string(),
                running: false,
                synced_count: cached_total,
                total_count: cached_total,
                throttled_ms: 650,
                rate_limited: in_cooldown,
                last_sync_ms: 0,
                error: None,
            };
        }

        CatalogSyncStatus {
            server_id: server_id.to_string(),
            scope_key: "__all__".to_string(),
            running: false,
            synced_count: 0,
            total_count: 0,
            throttled_ms: 650,
            rate_limited: in_cooldown,
            last_sync_ms: 0,
            error: None,
        }
    }

    pub async fn sync_library_incremental_with_bus(
        &self,
        profile: &ServerProfile,
        db: &CatalogDb,
        library_id: Option<&str>,
        force_reset: bool,
        throttle_ms: u64,
        bus: &CoreEventBus,
    ) -> Result<CatalogSyncStatus, String> {
        self.sync_library_incremental(profile, db, library_id, force_reset, throttle_ms, |st| {
            bus.emit(CoreEvent::CatalogSyncProgress(st.clone()));
        })
        .await
    }

    pub async fn sync_library_incremental<F>(
        &self,
        profile: &ServerProfile,
        db: &CatalogDb,
        library_id: Option<&str>,
        force_reset: bool,
        throttle_ms: u64,
        mut on_progress: F,
    ) -> Result<CatalogSyncStatus, String>
    where
        F: FnMut(&CatalogSyncStatus) + Send,
    {
        let lib_trimmed = library_id.map(|s| s.trim()).filter(|s| !s.is_empty());
        let scope_key = lib_trimmed.unwrap_or("__all__").to_string();
        let effective_throttle = throttle_ms.clamp(400, 5000);

        let cooldown_active = self
            .cooldowns
            .lock()
            .ok()
            .and_then(|c| c.get(&profile.id).copied())
            .map(|until| until > Instant::now())
            .unwrap_or(false);
        if cooldown_active {
            let mut status = self.get_sync_status(Some(db), &profile.id);
            status.scope_key = scope_key;
            status.running = false;
            status.throttled_ms = effective_throttle;
            status.rate_limited = true;
            if status.error.is_none() {
                status.error = Some("Emby 限流冷却中，请稍后再试".to_string());
            }
            on_progress(&status);
            return Ok(status);
        }

        let run_id = self.seq.fetch_add(1, Ordering::Relaxed);
        let token = CancellationToken::new();
        {
            let mut map = self
                .active_tokens
                .lock()
                .map_err(|_| "同步锁异常".to_string())?;
            for (_, (_, old_tok)) in map.drain() {
                old_tok.cancel();
            }
            map.insert(profile.id.clone(), (run_id, token.clone()));
        }

        let prev_cp = db
            .get_sync_checkpoint(&profile.id, &scope_key)
            .ok()
            .flatten();
        let (mut start_index, is_delta_from_top) = if force_reset {
            (0u32, false)
        } else if let Some(ref cp) = prev_cp {
            if cp.next_start_index > 0
                && (cp.total_record_count == 0
                    || (cp.next_start_index as i64) < cp.total_record_count)
            {
                (cp.next_start_index, false)
            } else {
                (0u32, true)
            }
        } else {
            (0u32, true)
        };

        let mut status = CatalogSyncStatus {
            server_id: profile.id.clone(),
            scope_key: scope_key.clone(),
            running: true,
            synced_count: db.count_media_items(&profile.id, lib_trimmed).unwrap_or(0),
            total_count: prev_cp.as_ref().map(|c| c.total_record_count).unwrap_or(0),
            throttled_ms: effective_throttle,
            rate_limited: false,
            last_sync_ms: prev_cp.as_ref().map(|c| c.last_sync_ms).unwrap_or(0),
            error: None,
        };
        if let Ok(mut st) = self.statuses.lock() {
            st.insert(profile.id.clone(), status.clone());
        }
        on_progress(&status);

        let known_hosts_owned = extract_known_hosts(profile);
        let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();
        let upsert_lib_id = lib_trimmed.unwrap_or("");

        for page_idx in 0..SYNC_MAX_PAGES_PER_PASS {
            if token.is_cancelled() {
                status.running = false;
                break;
            }
            if page_idx > 0 {
                let cancelled = tokio::select! {
                    _ = token.cancelled() => true,
                    _ = tokio::time::sleep(Duration::from_millis(effective_throttle)) => false,
                };
                if cancelled {
                    status.running = false;
                    break;
                }
            }

            let lq = LibraryQuery {
                parent_id: lib_trimmed.map(str::to_string),
                start_index: Some(start_index),
                limit: Some(SYNC_PAGE_LIMIT),
                ..Default::default()
            };

            let fetch_res = tokio::select! {
                _ = token.cancelled() => {
                    status.running = false;
                    break;
                }
                res = fetch_sync_page(profile, &lq) => res,
            };

            if token.is_cancelled() {
                status.running = false;
                break;
            }

            let val = match fetch_res {
                SyncPageFetch::Ok(v) => v,
                SyncPageFetch::RateLimited(msg) => {
                    if let Ok(mut cd) = self.cooldowns.lock() {
                        cd.insert(
                            profile.id.clone(),
                            Instant::now() + Duration::from_secs(SYNC_COOLDOWN_SECS),
                        );
                    }
                    let ts = chrono::Utc::now().timestamp_millis();
                    let synced_now = db.count_media_items(&profile.id, lib_trimmed).unwrap_or(0);
                    let cp = SyncCheckpoint {
                        server_id: profile.id.clone(),
                        scope_key: scope_key.clone(),
                        total_record_count: status.total_count,
                        synced_count: synced_now,
                        next_start_index: start_index,
                        last_sync_ms: ts,
                        last_error: Some(msg.clone()),
                    };
                    let _ = db.upsert_sync_checkpoint(&cp);
                    status.running = false;
                    status.rate_limited = true;
                    status.synced_count = synced_now;
                    status.last_sync_ms = ts;
                    status.error = Some(msg);
                    if !token.is_cancelled() {
                        if let Ok(mut st) = self.statuses.lock() {
                            st.insert(profile.id.clone(), status.clone());
                        }
                        on_progress(&status);
                    }
                    break;
                }
                SyncPageFetch::Error(msg) => {
                    let ts = chrono::Utc::now().timestamp_millis();
                    let synced_now = db.count_media_items(&profile.id, lib_trimmed).unwrap_or(0);
                    let cp = SyncCheckpoint {
                        server_id: profile.id.clone(),
                        scope_key: scope_key.clone(),
                        total_record_count: status.total_count,
                        synced_count: synced_now,
                        next_start_index: start_index,
                        last_sync_ms: ts,
                        last_error: Some(msg.clone()),
                    };
                    let _ = db.upsert_sync_checkpoint(&cp);
                    status.running = false;
                    status.synced_count = synced_now;
                    status.last_sync_ms = ts;
                    status.error = Some(msg);
                    if !token.is_cancelled() {
                        if let Ok(mut st) = self.statuses.lock() {
                            st.insert(profile.id.clone(), status.clone());
                        }
                        on_progress(&status);
                    }
                    break;
                }
            };

            if token.is_cancelled() {
                status.running = false;
                break;
            }

            let total_count = val
                .get("TotalRecordCount")
                .and_then(|v| v.as_i64())
                .unwrap_or(status.total_count);
            let mut items = val
                .get("Items")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            if items.is_empty() {
                let ts = chrono::Utc::now().timestamp_millis();
                let synced_now = db.count_media_items(&profile.id, lib_trimmed).unwrap_or(0);
                let cp = SyncCheckpoint {
                    server_id: profile.id.clone(),
                    scope_key: scope_key.clone(),
                    total_record_count: total_count,
                    synced_count: synced_now,
                    next_start_index: 0,
                    last_sync_ms: ts,
                    last_error: None,
                };
                let _ = db.upsert_sync_checkpoint(&cp);
                status.running = false;
                status.synced_count = synced_now;
                status.total_count = total_count;
                status.last_sync_ms = ts;
                break;
            }

            let item_ids: Vec<String> = items
                .iter()
                .filter_map(|it| {
                    it.get("Id")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                })
                .filter(|s| !s.is_empty())
                .collect();
            let known_versions = db
                .get_known_item_versions(&profile.id, &item_ids)
                .unwrap_or_default();

            let all_unchanged = is_delta_from_top
                && items.len() == (SYNC_PAGE_LIMIT as usize)
                && items.iter().all(|it| {
                    let Some(id) = it.get("Id").and_then(|v| v.as_str()).map(|s| s.trim()) else {
                        return false;
                    };
                    let Some(known) = known_versions.get(id) else {
                        return false;
                    };
                    let dc = it
                        .get("DateCreated")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let fav = it
                        .pointer("/UserData/IsFavorite")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let played = it
                        .pointer("/UserData/Played")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    known.date_created == dc
                        && known.is_favorite == fav
                        && known.is_played == played
                });

            if !all_unchanged {
                for item in &mut items {
                    sanitize_catalog_json(item, &host_refs);
                }
                let _ = db.upsert_media_items(&profile.id, upsert_lib_id, &items);
            }

            start_index = start_index.saturating_add(items.len() as u32);
            let reached_end = items.len() < (SYNC_PAGE_LIMIT as usize)
                || (total_count > 0 && (start_index as i64) >= total_count)
                || all_unchanged;
            let next_idx_to_save = if reached_end { 0 } else { start_index };

            let ts = chrono::Utc::now().timestamp_millis();
            let synced_now = db.count_media_items(&profile.id, lib_trimmed).unwrap_or(0);
            let cp = SyncCheckpoint {
                server_id: profile.id.clone(),
                scope_key: scope_key.clone(),
                total_record_count: total_count,
                synced_count: synced_now,
                next_start_index: next_idx_to_save,
                last_sync_ms: ts,
                last_error: None,
            };
            let _ = db.upsert_sync_checkpoint(&cp);

            status.synced_count = synced_now;
            status.total_count = total_count;
            status.last_sync_ms = ts;
            status.error = None;
            if reached_end || page_idx + 1 >= SYNC_MAX_PAGES_PER_PASS {
                status.running = false;
            }
            if let Ok(mut st) = self.statuses.lock() {
                st.insert(profile.id.clone(), status.clone());
            }
            on_progress(&status);

            if reached_end {
                break;
            }
        }

        status.running = false;
        if let Ok(mut map) = self.active_tokens.lock() {
            if map.get(&profile.id).map(|(id, _)| *id) == Some(run_id) {
                map.remove(&profile.id);
            }
        }
        if !token.is_cancelled() {
            if let Ok(mut st) = self.statuses.lock() {
                st.insert(profile.id.clone(), status.clone());
            }
            on_progress(&status);
        }
        Ok(status)
    }
}

fn check_image_local_caches(
    cache: &SharedImageCache,
    db: Option<&CatalogDb>,
    cache_key: &str,
) -> Option<(String, Vec<u8>)> {
    if let Ok(mut guard) = cache.lock() {
        if let Some(hit) = guard.get_touch(cache_key) {
            return Some(hit);
        }
    }
    if let Some(catalog_db) = db {
        if let Ok(Some((ctype, bytes))) = catalog_db.get_poster_disk(cache_key) {
            if let Ok(mut guard) = cache.lock() {
                guard.insert(cache_key.to_string(), ctype.clone(), bytes.clone());
            }
            return Some((ctype, bytes));
        }
    }
    None
}

/// Fetch an Emby image via globally pooled HTTP client + per-server Semaphore(10)
/// + in-flight request coalescing + 2-Tier RAM/Disk LRU cache.
pub async fn fetch_cached_image_with_db(
    store: &ConfigStore,
    cache: &SharedImageCache,
    db: Option<&CatalogDb>,
    server_id: &str,
    item_id: &str,
    image_type: &str,
    query: &str,
) -> Result<(String, Vec<u8>), String> {
    let qs = if query.trim().is_empty() {
        "quality=88".to_string()
    } else {
        query.trim().to_string()
    };
    let cache_key = format!("{server_id}:{item_id}:{image_type}:{qs}");

    if let Some(hit) = check_image_local_caches(cache, db, &cache_key) {
        return Ok(hit);
    }

    let mut leader_guard = None;
    for _attempt in 0..2 {
        match HttpPool::global().try_acquire_inflight_image(&cache_key) {
            ImageInFlightTicket::Leader(g) => {
                leader_guard = Some(g);
                break;
            }
            ImageInFlightTicket::Waiter(mut rx) => {
                let _ = tokio::time::timeout(
                    Duration::from_secs(20),
                    rx.wait_for(|done| *done),
                )
                .await;
                if let Some(hit) = check_image_local_caches(cache, db, &cache_key) {
                    return Ok(hit);
                }
            }
        }
    }
    let _guard = leader_guard;

    // Re-check caches right after becoming leader in case previous leader completed just before
    if let Some(hit) = check_image_local_caches(cache, db, &cache_key) {
        return Ok(hit);
    }

    let profile = store.get_server(server_id)?;
    let known_hosts_owned = extract_known_hosts(&profile);
    let host_refs: Vec<&str> = known_hosts_owned.iter().map(String::as_str).collect();
    let client = HttpPool::global().client_for_server(&profile, RedirectMode::None)?;
    let headers = build_emby_headers(&profile)?;

    let sem = HttpPool::global().image_semaphore(server_id);
    let _permit = sem
        .acquire_owned()
        .await
        .map_err(|_| "图片并发信号量不可用".to_string())?;

    let clean_path = format!("/Items/{item_id}/Images/{image_type}?{qs}");

    let candidates = candidate_urls(&profile);
    if candidates.is_empty() {
        return Err("服务器地址不能为空".to_string());
    }

    let mut last_err = String::from("拉取海报失败");
    'candidates: for (idx, base_url) in candidates.iter().enumerate() {
        let has_next = idx + 1 < candidates.len();
        let mut resp = match send_single_emby_request_with_timeout(
            &client,
            &headers,
            base_url,
            reqwest::Method::GET,
            &clean_path,
            &None,
            15,
        )
        .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = redact_urls_and_sensitive(&e, &host_refs);
                if has_next {
                    continue;
                }
                return Err(last_err);
            }
        };

        let mut current_url = format!("{}{}", api_base_url(base_url), clean_path);
        for _hop in 0..5 {
            if !resp.status().is_redirection() {
                break;
            }
            let location = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_string());
            drop(resp);
            let Some(loc) = location else {
                last_err = "图片重定向响应缺少 Location".to_string();
                if has_next {
                    continue 'candidates;
                }
                return Err(last_err);
            };
            let next_url = match Url::parse(&current_url).and_then(|u| u.join(&loc)) {
                Ok(u) => u.to_string(),
                Err(e) => {
                    last_err = redact_urls_and_sensitive(&format!("解析图片重定向地址失败: {e}"), &host_refs);
                    if has_next {
                        continue 'candidates;
                    }
                    return Err(last_err);
                }
            };
            let mut req = client.get(&next_url).timeout(Duration::from_secs(15));
            if !is_distinct_origin(&next_url, base_url) {
                req = req.headers(headers.clone());
            }
            resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = redact_urls_and_sensitive(&format!("跟随图片重定向失败: {e}"), &host_refs);
                    if has_next {
                        continue 'candidates;
                    }
                    return Err(last_err);
                }
            };
            current_url = next_url;
        }

        if resp.status().is_redirection() {
            last_err = "图片重定向次数过多".to_string();
            if has_next {
                continue;
            }
            return Err(last_err);
        }

        if resp.status().is_server_error() {
            last_err = format!("图片返回 HTTP {}", resp.status().as_u16());
            if has_next {
                continue;
            }
            return Err(last_err);
        }

        if !resp.status().is_success() {
            return Err(format!("图片返回 HTTP {}", resp.status().as_u16()));
        }
        let ctype = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| {
                redact_urls_and_sensitive(&format!("读取图片字节失败: {e}"), &host_refs)
            })?
            .to_vec();

        if let Ok(mut guard) = cache.lock() {
            guard.insert(cache_key.clone(), ctype.clone(), bytes.clone());
        }
        if let Some(catalog_db) = db {
            let max_mb = store
                .inner
                .lock()
                .map(|c| c.player_settings.poster_cache_max_mb.clamp(64, 8192))
                .unwrap_or(512);
            let quota_bytes = (max_mb as u64) * 1024 * 1024;
            let _ = catalog_db.put_poster_disk(
                &cache_key,
                server_id,
                item_id,
                image_type,
                &ctype,
                &bytes,
                quota_bytes,
            );
        }
        return Ok((ctype, bytes));
    }

    Err(redact_urls_and_sensitive(&last_err, &host_refs))
}

/// Resolve `(item_id, query)` for requesting `/Items/{item_id}/Images/Logo?{query}`
/// from an Emby item and optional parent Series item.
pub fn resolve_item_logo_spec(
    item: &serde_json::Value,
    parent: Option<&serde_json::Value>,
) -> Option<(String, String)> {
    let non_empty = |v: Option<&Value>| -> Option<String> {
        v.and_then(|x| x.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let mk_query = |tag: &str| format!("tag={tag}&format=Png");

    if let (Some(id), Some(tag)) = (
        non_empty(item.get("Id")),
        non_empty(item.pointer("/ImageTags/Logo")),
    ) {
        return Some((id, mk_query(&tag)));
    }

    let parent_logo_id = non_empty(item.get("ParentLogoItemId")).or_else(|| {
        if non_empty(item.get("Type")).as_deref() == Some("Episode") {
            non_empty(item.get("SeriesId"))
        } else {
            None
        }
    });
    if let (Some(pid), Some(ptag)) = (parent_logo_id, non_empty(item.get("ParentLogoImageTag"))) {
        return Some((pid, mk_query(&ptag)));
    }

    if let Some(p) = parent {
        if let (Some(pid), Some(tag)) = (
            non_empty(p.get("Id")),
            non_empty(p.pointer("/ImageTags/Logo")),
        ) {
            return Some((pid, mk_query(&tag)));
        }
        if let (Some(pid), Some(ptag)) = (
            non_empty(p.get("ParentLogoItemId")),
            non_empty(p.get("ParentLogoImageTag")),
        ) {
            return Some((pid, mk_query(&ptag)));
        }
    }

    None
}

/// Backward-compatible 6-arg wrapper for callers without CatalogDb reference
pub async fn fetch_cached_image(
    store: &ConfigStore,
    cache: &SharedImageCache,
    server_id: &str,
    item_id: &str,
    image_type: &str,
    query: &str,
) -> Result<(String, Vec<u8>), String> {
    fetch_cached_image_with_db(store, cache, None, server_id, item_id, image_type, query).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_sensitive_masks_all_credential_patterns() {
        let raw = r#"error requesting http://127.0.0.1:8096/emby/Videos/1/stream.mkv?Static=true&api_key=super_secret_key_123&X-Emby-Token=tok_abc_999 Token="bearer_xyz" {"Username":"u","Pw":"my_pass_1","accessToken":"atk_42","password":"pw2"} X-Emby-Token: hdr_secret password=plain_pw"#;
        let masked = redact_sensitive(raw);
        assert!(!masked.contains("super_secret_key_123"), "masked={masked}");
        assert!(!masked.contains("tok_abc_999"), "masked={masked}");
        assert!(!masked.contains("bearer_xyz"), "masked={masked}");
        assert!(!masked.contains("my_pass_1"), "masked={masked}");
        assert!(!masked.contains("atk_42"), "masked={masked}");
        assert!(!masked.contains("pw2"), "masked={masked}");
        assert!(!masked.contains("hdr_secret"), "masked={masked}");
        assert!(!masked.contains("plain_pw"), "masked={masked}");
        assert!(masked.contains("api_key=***"));
        assert!(masked.contains("Token=\"***\""));
    }

    #[test]
    fn redact_sensitive_masks_quoted_kv_forms() {
        let raw = r#"api_key="sec_api_1" password="sec_pw_2" pw="sec_pw_3" accessToken="sec_at_4" access_token="sec_at_5" X-Emby-Token="sec_et_6""#;
        let masked = redact_sensitive(raw);
        for secret in ["sec_api_1", "sec_pw_2", "sec_pw_3", "sec_at_4", "sec_at_5", "sec_et_6"] {
            assert!(!masked.contains(secret), "leaked {secret} in {masked}");
        }
        assert!(masked.contains("api_key=\"***\""));
        assert!(masked.contains("password=\"***\""));
        assert!(masked.contains("pw=\"***\""));
        assert!(masked.contains("accessToken=\"***\""));
        assert!(masked.contains("access_token=\"***\""));
        assert!(masked.contains("X-Emby-Token=\"***\""));
    }

    #[test]
    fn redact_sensitive_masks_scheme_aware_auth_and_pro_secrets() {
        let raw = concat!(
            r#"Authorization: Bearer trakt_secret_bearer_999 "#,
            r#"Authorization: Basic dXNlcjp3ZWJkYXZfcGFzcw== "#,
            r#"Api-Key: opensub_secret_key_111 "#,
            r#"X-Api-Key=xapi_secret_222 "#,
            r#"trakt-api-key: trakt_cid_or_key_333 "#,
            r#"{"clientSecret":"trakt_csec_444","refreshToken":"trakt_rtok_555","webdavPassword":"wd_pw_666","openSubtitlesApiKey":"os_key_777"}"#,
            r#" client_secret=cs_888 refresh_token=rt_999"#,
        );
        let masked = redact_sensitive(raw);
        for secret in [
            "trakt_secret_bearer_999",
            "dXNlcjp3ZWJkYXZfcGFzcw==",
            "opensub_secret_key_111",
            "xapi_secret_222",
            "trakt_cid_or_key_333",
            "trakt_csec_444",
            "trakt_rtok_555",
            "wd_pw_666",
            "os_key_777",
            "cs_888",
            "rt_999",
        ] {
            assert!(!masked.contains(secret), "leaked {secret} in {masked}");
        }
        assert!(masked.contains("Authorization: Bearer ***"), "masked={masked}");
        assert!(masked.contains("Authorization: Basic ***"), "masked={masked}");
        assert!(masked.contains("Api-Key: ***"), "masked={masked}");
        assert!(masked.contains("X-Api-Key=***"), "masked={masked}");
        assert!(masked.contains("trakt-api-key: ***"), "masked={masked}");
        assert!(masked.contains("\"clientSecret\":\"***\""), "masked={masked}");
        assert!(masked.contains("\"refreshToken\":\"***\""), "masked={masked}");
        assert!(masked.contains("\"webdavPassword\":\"***\""), "masked={masked}");
        assert!(masked.contains("\"openSubtitlesApiKey\":\"***\""), "masked={masked}");

        let extra = concat!(
            r#"{"X-Emby-Token":"json_emby_tok","X-Emby-Authorization":"MediaBrowser secret_hdr"} "#,
            r#"X-Emby-Token: "colon_quoted_tok" "#,
            r#"api_key='single_quoted_api_key' "#,
            r#"password: 'single_quoted_pw'"#,
        );
        let masked_extra = redact_sensitive(extra);
        for secret in [
            "json_emby_tok",
            "MediaBrowser secret_hdr",
            "colon_quoted_tok",
            "single_quoted_api_key",
            "single_quoted_pw",
        ] {
            assert!(!masked_extra.contains(secret), "leaked {secret} in {masked_extra}");
        }
    }

    #[test]
    fn preload_cache_respects_line_key_isolation_invalidation_and_bound() {
        let cache = NextEpisodePreloadCache::default();
        let mk_plan = |id: &str| PlaybackPlan {
            item_id: id.into(),
            play_session_id: format!("ps-{id}"),
            sources: vec![],
        };
        cache.insert_plan("srv1", "http://line1.example.com/", "ep1", mk_plan("ep1"));
        assert!(cache.get_plan("srv1", "http://line1.example.com", "ep1", None).is_some());
        assert!(cache.get_plan("srv1", "http://line2.example.com", "ep1", None).is_none());

        cache.invalidate_server("srv1");
        assert!(cache.get_plan("srv1", "http://line1.example.com", "ep1", None).is_none());

        for i in 0..8 {
            let id = format!("ep-{i}");
            cache.insert_plan("srv1", "http://line1.example.com", &id, mk_plan(&id));
        }
        assert!(cache.get_plan("srv1", "http://line1.example.com", "ep-0", None).is_none());
        assert!(cache.get_plan("srv1", "http://line1.example.com", "ep-7", None).is_some());
    }

    #[test]
    fn is_distinct_origin_checks_scheme_host_and_port() {
        assert!(is_distinct_origin(
            "http://127.0.0.1:9000/cdn/video.mkv",
            "http://127.0.0.1:8096"
        ));
        assert!(!is_distinct_origin(
            "http://127.0.0.1:8096/emby/Videos/1/stream.mkv",
            "http://127.0.0.1:8096"
        ));
        assert!(is_distinct_origin(
            "https://cdn.example.com/a.mkv",
            "http://cdn.example.com"
        ));
        assert!(!is_distinct_origin(
            "http://example.com:80/a.mkv",
            "http://example.com"
        ));
    }

    #[test]
    fn parse_media_segments_handles_ticks_and_intro_timestamps() {
        let v = json!({
            "Items": [
                { "Id": "s1", "Type": "Intro", "StartTicks": 0, "EndTicks": 30000000 },
                { "Id": "s2", "Type": "Outro", "StartSeconds": 9.0, "EndSeconds": 12.0 }
            ]
        });
        let segs = parse_segment_items(&v);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].segment_type, "Intro");
        assert!((segs[0].end_seconds - 3.0).abs() < 1e-6);
        assert_eq!(segs[1].segment_type, "Outro");
        assert!((segs[1].start_seconds - 9.0).abs() < 1e-6);
    }

    #[test]
    fn redact_urls_and_sensitive_masks_hosts_ports_and_credentials() {
        let raw = concat!(
            "connect error https://alice:pw123@private.emby.example.com:8443/emby/Items?api_key=sec_99 ",
            "via socks5://proxy-user:proxy-pw@10.20.30.40:1080 ",
            "or http://[::1]:8096/test ",
            "and bare host backup.emby.internal:8096 failed"
        );
        let masked = redact_urls_and_sensitive(
            raw,
            &["private.emby.example.com:8443", "private.emby.example.com", "backup.emby.internal:8096"],
        );
        for forbidden in [
            "alice",
            "pw123",
            "private.emby.example.com",
            "8443",
            "sec_99",
            "proxy-user",
            "proxy-pw",
            "10.20.30.40",
            "1080",
            "::1",
            "backup.emby.internal",
        ] {
            assert!(!masked.contains(forbidden), "leaked {forbidden} in {masked}");
        }
        assert!(masked.contains("https://<redacted-host>/emby/Items?api_key=***"), "masked={masked}");
        assert!(masked.contains("socks5://<redacted-host>"), "masked={masked}");
        assert!(masked.contains("http://<redacted-host>/test"), "masked={masked}");
        assert!(masked.contains("bare host <redacted-host> failed"), "masked={masked}");
    }

    #[test]
    fn sanitize_catalog_json_strips_direct_urls_external_urls_and_http_paths() {
        let mut val = json!({
            "Id": "item-1",
            "Name": "Evangelion",
            "ExternalUrls": [{"Url": "https://secret.emby.local/ext"}],
            "MediaSources": [{
                "Id": "ms-1",
                "DirectStreamUrl": "https://secret.emby.local/stream.mkv?api_key=abc",
                "Path": "https://secret.emby.local:8443/media/eva_01.mkv?X-Emby-Token=xyz"
            }, {
                "Id": "ms-2",
                "Path": "\\\\NAS\\Anime\\eva_02.mkv"
            }]
        });
        sanitize_catalog_json(&mut val, &["secret.emby.local:8443", "secret.emby.local"]);
        let s = serde_json::to_string(&val).unwrap();
        assert!(!s.contains("secret.emby.local"), "leaked domain: {s}");
        assert!(!s.contains("DirectStreamUrl"), "DirectStreamUrl remained: {s}");
        assert!(!s.contains("ExternalUrls"), "ExternalUrls remained: {s}");
        assert_eq!(val["MediaSources"][0]["Path"], "eva_01.mkv");
        assert_eq!(val["MediaSources"][1]["Path"], "\\\\NAS\\Anime\\eva_02.mkv");
    }

    struct MiniHttpServer {
        base_url: String,
        shutdown: Option<tokio::sync::oneshot::Sender<()>>,
        handle: Option<tokio::task::JoinHandle<()>>,
    }

    impl Drop for MiniHttpServer {
        fn drop(&mut self) {
            if let Some(tx) = self.shutdown.take() {
                let _ = tx.send(());
            }
            if let Some(h) = self.handle.take() {
                h.abort();
            }
        }
    }

    async fn spawn_mini_http<F>(handler: F) -> MiniHttpServer
    where
        F: Fn(String) -> (u16, &'static str, Vec<u8>) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let handler = Arc::new(handler);

        let handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    res = listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        let h = handler.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            let n = sock.read(&mut buf).await.unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            let req_str = String::from_utf8_lossy(&buf[..n]);
                            let first_line = req_str.lines().next().unwrap_or("");
                            let path = first_line.split_whitespace().nth(1).unwrap_or("/").to_string();
                            let (status, ctype, body) = h(path);
                            let reason = match status {
                                200 => "OK",
                                429 => "Too Many Requests",
                                503 => "Service Unavailable",
                                _ => "Error",
                            };
                            let header = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(header.as_bytes()).await;
                            let _ = sock.write_all(&body).await;
                        });
                    }
                }
            }
        });

        MiniHttpServer {
            base_url: format!("http://127.0.0.1:{}", addr.port()),
            shutdown: Some(tx),
            handle: Some(handle),
        }
    }

    fn test_profile(id: &str, url: &str) -> ServerProfile {
        ServerProfile {
            id: id.into(),
            name: "Mini".into(),
            url: url.into(),
            backup_urls: vec![],
            username: "tester".into(),
            user_id: "u1".into(),
            access_token: "tok_secret_test".into(),
            device_id: "dev1".into(),
            client_preset: "senplayer".into(),
            client_name: "SenPlayer".into(),
            device_name: "Windows".into(),
            client_version: "5.5.0".into(),
            user_agent: "SenPlayer/5.5.0".into(),
            proxy_url: String::new(),
            allow_invalid_certs: false,
            disable_transcoding: true,
            server_version: "4.8.0".into(),
            last_connected_at: 0,
            last_watched_at: 0,
        }
    }

    #[tokio::test]
    async fn poster_two_tier_cache_serves_offline_after_ram_eviction() {
        let dir = std::env::temp_dir().join(format!("nerv_emby_poster_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = CatalogDb::open(&dir).unwrap();
        let store = ConfigStore::load_from_dir(dir.clone());
        let cache = Arc::new(Mutex::new(ImageCache::new(1)));
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_c = hits.clone();

        let srv = spawn_mini_http(move |_path| {
            hits_c.fetch_add(1, Ordering::SeqCst);
            (200, "image/jpeg", b"JPEG_POSTER_BYTES_12345".to_vec())
        })
        .await;

        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers.push(test_profile("srv1", &srv.base_url));
            store.save_locked(&cfg).unwrap();
        }

        let (ctype1, bytes1) = fetch_cached_image_with_db(
            &store,
            &cache,
            Some(&db),
            "srv1",
            "item-1",
            "Primary",
            "quality=88",
        )
        .await
        .unwrap();
        assert_eq!(ctype1, "image/jpeg");
        assert_eq!(bytes1, b"JPEG_POSTER_BYTES_12345");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        {
            let mut guard = cache.lock().unwrap();
            *guard = ImageCache::new(1);
        }
        drop(srv);

        let (ctype2, bytes2) = fetch_cached_image_with_db(
            &store,
            &cache,
            Some(&db),
            "srv1",
            "item-1",
            "Primary",
            "quality=88",
        )
        .await
        .unwrap();
        assert_eq!(ctype2, "image/jpeg");
        assert_eq!(bytes2, b"JPEG_POSTER_BYTES_12345");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn concurrent_identical_image_requests_coalesce_to_single_http_call() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("nerv_coalesce_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Arc::new(ConfigStore::load_from_dir(dir.clone()));
        let cache = Arc::new(Mutex::new(ImageCache::new(64)));
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits_c = hits.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let srv_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    res = listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        let hc = hits_c.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 2048];
                            let _ = sock.read(&mut buf).await;
                            hc.fetch_add(1, Ordering::SeqCst);
                            tokio::time::sleep(Duration::from_millis(80)).await;
                            let body = b"COALESCED_IMG_BYTES";
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(header.as_bytes()).await;
                            let _ = sock.write_all(body).await;
                        });
                    }
                }
            }
        });

        let srv_id = format!("srv-coal-{}", uuid::Uuid::new_v4().simple());
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers
                .push(test_profile(&srv_id, &format!("http://127.0.0.1:{port}")));
            store.save_locked(&cfg).unwrap();
        }

        let mut set = JoinSet::new();
        for _ in 0..12 {
            let st = store.clone();
            let ca = cache.clone();
            let sid = srv_id.clone();
            set.spawn(async move {
                fetch_cached_image_with_db(&st, &ca, None, &sid, "same-item", "Primary", "quality=88")
                    .await
            });
        }
        while let Some(res) = set.join_next().await {
            let (_, bytes) = res.unwrap().unwrap();
            assert_eq!(bytes, b"COALESCED_IMG_BYTES");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1, "expected 12 identical requests to coalesce into 1 HTTP call");

        let _ = tx.send(());
        srv_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn item_detail_falls_back_to_cached_detail_when_offline() {
        let dir = std::env::temp_dir().join(format!("nerv_emby_detail_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = CatalogDb::open(&dir).unwrap();

        let srv = spawn_mini_http(move |path| {
            if path.contains("/Users/u1/Items/mov-1") {
                (200, "application/json", serde_json::to_vec(&json!({
                    "Id": "mov-1",
                    "Name": "Cached Offline Movie",
                    "Type": "Movie",
                    "Overview": "Offline overview"
                })).unwrap())
            } else {
                (200, "application/json", serde_json::to_vec(&json!({"Items": []})).unwrap())
            }
        })
        .await;

        let profile = test_profile("srv1", &srv.base_url);
        let online = get_item_detail_with_fallback(&profile, "mov-1", &db).await.unwrap();
        assert_eq!(online["item"]["Name"], "Cached Offline Movie");

        drop(srv);
        let offline = get_item_detail_with_fallback(&profile, "mov-1", &db).await.unwrap();
        assert_eq!(offline["fromCache"], true);
        assert_eq!(offline["item"]["Name"], "Cached Offline Movie");

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sync_manager_enforces_single_flight_throttle_early_stop_and_429_abort() {
        let dir = std::env::temp_dir().join(format!("nerv_emby_sync_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = CatalogDb::open(&dir).unwrap();

        let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let max_in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let req_times: Arc<Mutex<Vec<(u32, Instant)>>> = Arc::new(Mutex::new(Vec::new()));
        let force_429 = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let in_f_c = in_flight.clone();
        let max_f_c = max_in_flight.clone();
        let times_c = req_times.clone();
        let f429_c = force_429.clone();

        let srv = spawn_mini_http(move |path| {
            let cur = in_f_c.fetch_add(1, Ordering::SeqCst) + 1;
            max_f_c.fetch_max(cur, Ordering::SeqCst);

            let start_idx = path
                .split("StartIndex=")
                .nth(1)
                .and_then(|s| s.split('&').next())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            times_c.lock().unwrap().push((start_idx, Instant::now()));

            let resp = if f429_c.load(Ordering::SeqCst) {
                (429, "application/json", br#"{"error":"rate limit"}"#.to_vec())
            } else {
                let end = (start_idx + 100).min(250);
                let items: Vec<Value> = (start_idx..end)
                    .map(|i| {
                        json!({
                            "Id": format!("sync-item-{i:04}"),
                            "Name": format!("Sync Title {i:04}"),
                            "Type": "Movie",
                            "DateCreated": "2026-01-01T00:00:00Z",
                            "UserData": { "IsFavorite": false, "Played": false }
                        })
                    })
                    .collect();
                (
                    200,
                    "application/json",
                    serde_json::to_vec(&json!({ "Items": items, "TotalRecordCount": 250 })).unwrap(),
                )
            };

            in_f_c.fetch_sub(1, Ordering::SeqCst);
            resp
        })
        .await;

        let profile = test_profile("srv1", &srv.base_url);
        let sync_mgr = SyncManager::default();
        let mut progress_events = Vec::new();

        let res = sync_mgr
            .sync_library_incremental(&profile, &db, Some("lib-1"), false, 400, |st| {
                progress_events.push(st.clone());
            })
            .await
            .unwrap();

        assert!(!res.running);
        assert!(!res.rate_limited);
        assert_eq!(res.synced_count, 250);
        assert_eq!(res.total_count, 250);
        assert_eq!(max_in_flight.load(Ordering::SeqCst), 1);

        {
            let times = req_times.lock().unwrap();
            assert_eq!(times.len(), 3);
            assert!(times[1].1.duration_since(times[0].1) >= Duration::from_millis(380));
            assert!(times[2].1.duration_since(times[1].1) >= Duration::from_millis(380));
        }

        req_times.lock().unwrap().clear();
        let res2 = sync_mgr
            .sync_library_incremental(&profile, &db, Some("lib-1"), false, 400, |_| {})
            .await
            .unwrap();
        assert_eq!(res2.synced_count, 250);
        assert_eq!(req_times.lock().unwrap().len(), 1, "expected delta early-stop after 1 page");

        req_times.lock().unwrap().clear();
        force_429.store(true, Ordering::SeqCst);
        let res3 = sync_mgr
            .sync_library_incremental(&profile, &db, Some("lib-1"), true, 400, |_| {})
            .await
            .unwrap();
        assert!(res3.rate_limited);
        assert!(!res3.running);
        assert_eq!(req_times.lock().unwrap().len(), 1);
        assert!(res3.error.as_deref().unwrap_or("").contains("429"));

        req_times.lock().unwrap().clear();
        let res4 = sync_mgr
            .sync_library_incremental(&profile, &db, Some("lib-1"), true, 400, |_| {})
            .await
            .unwrap();
        assert!(res4.rate_limited);
        assert_eq!(req_times.lock().unwrap().len(), 0);

        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redact_urls_and_sensitive_masks_ipv6_with_userinfo_and_port() {
        let raw = "failed GET https://user:pass@[2001:db8::1]:8443/emby/Items?api_key=sec_v6_1";
        let masked = redact_urls_and_sensitive(raw, &[]);
        for forbidden in ["user", "pass", "2001:db8::1", "]:8443", "8443", "sec_v6_1"] {
            assert!(!masked.contains(forbidden), "leaked {forbidden} in {masked}");
        }
        assert_eq!(
            masked,
            "failed GET https://<redacted-host>/emby/Items?api_key=***"
        );
    }

    #[test]
    fn image_cache_clear_server_and_clear_evict_ram_entries() {
        let mut cache = ImageCache::new(16);
        cache.insert("srv1:i1:Primary:q".into(), "image/jpeg".into(), vec![1, 2]);
        cache.insert("srv1:i2:Backdrop:q".into(), "image/jpeg".into(), vec![3, 4]);
        cache.insert("srv2:i1:Primary:q".into(), "image/jpeg".into(), vec![5, 6]);

        cache.clear_server("srv1");
        assert!(cache.get("srv1:i1:Primary:q").is_none());
        assert!(cache.get("srv1:i2:Backdrop:q").is_none());
        assert!(cache.get("srv2:i1:Primary:q").is_some());

        cache.clear();
        assert!(cache.get("srv2:i1:Primary:q").is_none());
    }

    #[tokio::test]
    async fn emby_request_errors_redact_server_urls() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let profile = test_profile("srv-err", &format!("http://127.0.0.1:{port}"));
        let err = emby_request_json(&profile, reqwest::Method::GET, "/System/Info/Public", None)
            .await
            .expect_err("closed port must fail");
        assert!(!err.contains(&format!("127.0.0.1:{port}")), "leaked url in {err}");
        assert!(!err.contains("127.0.0.1"), "leaked host in {err}");
    }

    #[tokio::test]
    async fn sync_manager_cancels_inflight_http_and_does_not_overwrite_new_sync() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("nerv_emby_cancel_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Arc::new(CatalogDb::open(&dir).unwrap());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
        let server_task = tokio::spawn(async move {
            let mut req_no = 0usize;
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    res = listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        req_no += 1;
                        tokio::spawn(async move {
                            let mut buf = [0u8; 2048];
                            let _ = sock.read(&mut buf).await;
                            if req_no == 1 {
                                tokio::time::sleep(Duration::from_millis(800)).await;
                            }
                            let body = serde_json::to_vec(&json!({
                                "Items": [{
                                    "Id": "fast-item-1",
                                    "Name": "Fast Title",
                                    "Type": "Movie",
                                    "DateCreated": "2026-01-01T00:00:00Z",
                                    "UserData": { "IsFavorite": false, "Played": false }
                                }],
                                "TotalRecordCount": 1
                            })).unwrap();
                            let header = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(header.as_bytes()).await;
                            let _ = sock.write_all(&body).await;
                        });
                    }
                }
            }
        });

        let base_url = format!("http://127.0.0.1:{port}");
        let p1 = test_profile("srv1", &base_url);
        let p2 = test_profile("srv2", &base_url);
        let mgr = Arc::new(SyncManager::default());

        let old_events = Arc::new(Mutex::new(Vec::<CatalogSyncStatus>::new()));
        let old_events_c = old_events.clone();
        let mgr1 = mgr.clone();
        let db1 = db.clone();
        let h1 = tokio::spawn(async move {
            mgr1.sync_library_incremental(&p1, &db1, None, true, 400, move |st| {
                old_events_c.lock().unwrap().push(st.clone());
            })
            .await
        });

        tokio::time::sleep(Duration::from_millis(60)).await;
        let started = Instant::now();
        let h2 = mgr.sync_library_incremental(&p2, &db, None, true, 400, |_| {}).await.unwrap();
        let old_res = h1.await.unwrap().unwrap();
        assert!(started.elapsed() < Duration::from_millis(450), "in-flight sync cancellation took too long");
        assert!(!old_res.running);
        assert!(h2.synced_count == 1);

        let evs = old_events.lock().unwrap();
        assert_eq!(evs.len(), 1, "cancelled sync emitted unexpected trailing progress: {evs:?}");
        assert!(evs[0].running);

        let _ = tx.send(());
        server_task.abort();
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redact_sensitive_masks_unquoted_token_query_param() {
        let raw = "GET https://emby.example/Items/1/Images/Primary?Token=tok_q_123&token=tok_q_456&X-Emby-Token=tok_q_789";
        let masked = redact_sensitive(raw);
        for secret in ["tok_q_123", "tok_q_456", "tok_q_789"] {
            assert!(!masked.contains(secret), "leaked {secret} in {masked}");
        }
        assert!(masked.contains("Token=***"));
        assert!(masked.contains("token=***"));
        assert!(masked.contains("X-Emby-Token=***"));
    }

    #[tokio::test]
    async fn image_redirect_to_distinct_origin_strips_emby_auth_headers() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = std::env::temp_dir().join(format!("nerv_img_redir_{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = ConfigStore::load_from_dir(dir.clone());
        let cache = Arc::new(Mutex::new(ImageCache::new(16)));

        let cdn_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cdn_port = cdn_listener.local_addr().unwrap().port();
        let cdn_headers_log = Arc::new(Mutex::new(String::new()));
        let cdn_log_c = cdn_headers_log.clone();
        let (cdn_tx, mut cdn_rx) = tokio::sync::oneshot::channel::<()>();
        let cdn_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut cdn_rx => break,
                    res = cdn_listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        let log_c = cdn_log_c.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            let n = sock.read(&mut buf).await.unwrap_or(0);
                            *log_c.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
                            let body = b"CDN_IMG_OK";
                            let hdr = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                body.len()
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                            let _ = sock.write_all(body).await;
                        });
                    }
                }
            }
        });

        let emby_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let emby_port = emby_listener.local_addr().unwrap().port();
        let (emby_tx, mut emby_rx) = tokio::sync::oneshot::channel::<()>();
        let emby_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut emby_rx => break,
                    res = emby_listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            let _ = sock.read(&mut buf).await;
                            let hdr = format!(
                                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{cdn_port}/cdn/poster.jpg\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                            let _ = sock.write_all(hdr.as_bytes()).await;
                        });
                    }
                }
            }
        });

        let srv_id = format!("srv-redir-{}", uuid::Uuid::new_v4().simple());
        {
            let mut cfg = store.inner.lock().unwrap();
            cfg.servers.push(test_profile(&srv_id, &format!("http://127.0.0.1:{emby_port}")));
            store.save_locked(&cfg).unwrap();
        }

        let (ctype, bytes) = fetch_cached_image_with_db(
            &store,
            &cache,
            None,
            &srv_id,
            "item-redir",
            "Primary",
            "quality=88",
        )
        .await
        .unwrap();
        assert_eq!(ctype, "image/jpeg");
        assert_eq!(bytes, b"CDN_IMG_OK");

        let cdn_req = cdn_headers_log.lock().unwrap().to_ascii_lowercase();
        assert!(!cdn_req.contains("x-emby-token"), "leaked x-emby-token to CDN: {cdn_req}");
        assert!(!cdn_req.contains("x-emby-authorization"), "leaked x-emby-authorization to CDN: {cdn_req}");
        assert!(!cdn_req.contains("authorization:"), "leaked authorization to CDN: {cdn_req}");

        let _ = cdn_tx.send(());
        let _ = emby_tx.send(());
        cdn_task.abort();
        emby_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn external_direct_stream_url_skips_api_key_and_emby_headers_at_hop_zero() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let cdn_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cdn_port = cdn_listener.local_addr().unwrap().port();
        let cdn_req_log = Arc::new(Mutex::new(String::new()));
        let cdn_log_c = cdn_req_log.clone();
        let (cdn_tx, mut cdn_rx) = tokio::sync::oneshot::channel::<()>();
        let cdn_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut cdn_rx => break,
                    res = cdn_listener.accept() => {
                        let Ok((mut sock, _)) = res else { break; };
                        let log_c = cdn_log_c.clone();
                        tokio::spawn(async move {
                            let mut buf = [0u8; 4096];
                            let n = sock.read(&mut buf).await.unwrap_or(0);
                            *log_c.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).to_string();
                            let hdr = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                            let _ = sock.write_all(hdr.as_bytes()).await;
                        });
                    }
                }
            }
        });

        let origin = "http://127.0.0.1:18096";
        let ext_url = format!("http://127.0.0.1:{cdn_port}/cdn/movie.mkv?sig=cdn_only");
        let resolved_url = resolve_emby_media_url(origin, &ext_url, "tok_secret_test");
        assert!(!resolved_url.contains("api_key="), "must not append api_key to external CDN: {resolved_url}");

        let profile = test_profile("srv-ext-dsu", origin);
        let (final_url, stripped) = resolve_playback_redirects(&profile, &resolved_url, origin).await;
        assert_eq!(final_url, ext_url);
        assert!(stripped, "external DirectStreamUrl must set resolved_headers_stripped=true");

        let cdn_req = cdn_req_log.lock().unwrap().to_ascii_lowercase();
        assert!(!cdn_req.contains("x-emby-token"), "leaked x-emby-token at hop 0: {cdn_req}");
        assert!(!cdn_req.contains("x-emby-authorization"), "leaked x-emby-authorization at hop 0: {cdn_req}");
        assert!(!cdn_req.contains("authorization:"), "leaked authorization at hop 0: {cdn_req}");

        let _ = cdn_tx.send(());
        cdn_task.abort();
    }

    #[test]
    fn resolve_item_logo_spec_handles_direct_parent_logo_series_fallback_and_none() {
        let direct = json!({
            "Id": "mov-1",
            "Type": "Movie",
            "ImageTags": { "Primary": "pri-1", "Logo": "logo-mov-1" }
        });
        assert_eq!(
            resolve_item_logo_spec(&direct, None),
            Some(("mov-1".to_string(), "tag=logo-mov-1&format=Png".to_string()))
        );

        let ep_with_parent_logo = json!({
            "Id": "ep-1",
            "Type": "Episode",
            "SeriesId": "ser-1",
            "ParentLogoItemId": "ser-1",
            "ParentLogoImageTag": "logo-ser-1",
            "ImageTags": { "Primary": "pri-ep-1" }
        });
        assert_eq!(
            resolve_item_logo_spec(&ep_with_parent_logo, None),
            Some(("ser-1".to_string(), "tag=logo-ser-1&format=Png".to_string()))
        );

        let ep_without_parent_logo_fields = json!({
            "Id": "ep-2",
            "Type": "Episode",
            "SeriesId": "ser-1",
            "ImageTags": { "Primary": "pri-ep-2" }
        });
        let parent_series = json!({
            "Id": "ser-1",
            "Type": "Series",
            "ImageTags": { "Primary": "pri-ser-1", "Logo": "logo-series-fallback" }
        });
        assert_eq!(
            resolve_item_logo_spec(&ep_without_parent_logo_fields, Some(&parent_series)),
            Some(("ser-1".to_string(), "tag=logo-series-fallback&format=Png".to_string()))
        );

        let no_logo = json!({
            "Id": "mov-no-logo",
            "Type": "Movie",
            "ImageTags": { "Primary": "pri-2" }
        });
        assert_eq!(resolve_item_logo_spec(&no_logo, None), None);
    }
}
