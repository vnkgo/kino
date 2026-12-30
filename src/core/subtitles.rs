use crate::core::emby::{
    api_base_url, build_emby_headers, candidate_urls, emby_request_json_with_base,
    is_distinct_origin, normalize_base_url, redact_sensitive,
};
use crate::core::http_pool::{HttpPool, RedirectMode};
use crate::core::store::{ServerProfile, SubtitleSearchConfig};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSubtitleResult {
    pub id: String,
    pub provider: String, // "emby" | "opensubtitles"
    pub name: String,
    pub language: String,
    pub format: String, // srt | ass | ssa | vtt
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hearing_impaired: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedSubtitleResult {
    pub local_path: String,
    pub file_name: String,
    pub format: String,
    pub provider: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchRequest {
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub language: String,
    #[serde(default = "default_provider_all")]
    pub provider: String, // "all" | "emby" | "opensubtitles"
    #[serde(default)]
    pub tmdb_id: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
}

fn default_provider_all() -> String {
    "all".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDownloadRequest {
    #[serde(default)]
    pub server_id: Option<String>,
    #[serde(default)]
    pub item_id: Option<String>,
    pub provider: String, // "emby" | "opensubtitles"
    pub subtitle_id: String,
    #[serde(default)]
    pub file_id: Option<i64>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub file_name_hint: Option<String>,
}

pub fn sanitize_subtitle_filename(hint: &str, format: &str) -> String {
    let ext_clean: String = format
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let ext = match ext_clean.as_str() {
        "ass" | "ssa" | "srt" | "vtt" | "sub" => ext_clean,
        _ => "srt".to_string(),
    };

    let raw_stem = hint.trim();
    let mut sanitized: String = raw_stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();

    while sanitized.starts_with('.') || sanitized.starts_with('_') || sanitized.starts_with('-') {
        sanitized.remove(0);
    }
    sanitized = sanitized.replace("..", "_");

    if sanitized.is_empty() {
        sanitized = "subtitle".to_string();
    }

    let suffix = format!(".{ext}");
    if sanitized.to_ascii_lowercase().ends_with(&suffix) {
        sanitized.truncate(sanitized.len().min(120));
        if !sanitized.to_ascii_lowercase().ends_with(&suffix) {
            sanitized.push_str(&suffix);
        }
        sanitized
    } else {
        if sanitized.len() > 100 {
            sanitized.truncate(100);
        }
        format!("{sanitized}{suffix}")
    }
}

pub fn resolve_subtitles_cache_dir(config_dir: &Path) -> Result<PathBuf, String> {
    let dir = config_dir.join("subtitles_cache");
    fs::create_dir_all(&dir).map_err(|e| format!("创建字幕缓存目录失败: {e}"))?;
    Ok(dir)
}

fn write_cached_subtitle_bytes(
    config_dir: &Path,
    file_name_hint: &str,
    format: &str,
    provider: &str,
    bytes: &[u8],
) -> Result<DownloadedSubtitleResult, String> {
    if bytes.is_empty() {
        return Err("下载的字幕内容为空".to_string());
    }
    let cache_dir = resolve_subtitles_cache_dir(config_dir)?;
    let safe_name = sanitize_subtitle_filename(file_name_hint, format);
    let target = cache_dir.join(&safe_name);
    if target.parent() != Some(cache_dir.as_path()) {
        return Err("非法的字幕缓存路径".to_string());
    }
    fs::write(&target, bytes).map_err(|e| format!("保存字幕文件失败: {e}"))?;
    let actual_fmt = Path::new(&safe_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt")
        .to_ascii_lowercase();
    Ok(DownloadedSubtitleResult {
        local_path: target.to_string_lossy().to_string(),
        file_name: safe_name,
        format: actual_fmt,
        provider: provider.to_string(),
    })
}

fn get_opensubtitles_client(proxy_url: Option<&str>) -> Result<Client, String> {
    HttpPool::global().client_for_custom(
        "opensubtitles",
        proxy_url.unwrap_or(""),
        false,
        RedirectMode::Default,
        "Kino/1.0",
    )
}

fn normalize_emby_sub_lang(raw: &str) -> String {
    let first = raw
        .split(',')
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .unwrap_or("chi");
    match first.to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh-hans" | "chs" => "chi".to_string(),
        other => other.to_string(),
    }
}

pub fn parse_emby_remote_subtitles(val: &Value) -> Vec<RemoteSubtitleResult> {
    let arr = val
        .as_array()
        .or_else(|| val.get("Items").and_then(|v| v.as_array()));
    let Some(items) = arr else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|it| {
            let id = it.get("Id").and_then(|v| v.as_str())?.trim().to_string();
            if id.is_empty() {
                return None;
            }
            let name = it
                .get("Name")
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .trim()
                .to_string();
            let language = it
                .get("ThreeLetterISOLanguageName")
                .or_else(|| it.get("Language"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let format = it
                .get("Format")
                .and_then(|v| v.as_str())
                .unwrap_or("srt")
                .trim()
                .to_ascii_lowercase();
            let download_count = it.get("DownloadCount").and_then(|v| v.as_u64());
            let rating = it.get("CommunityRating").and_then(|v| v.as_f64());
            let hearing_impaired = it.get("IsHearingImpaired").and_then(|v| v.as_bool());
            Some(RemoteSubtitleResult {
                id,
                provider: "emby".to_string(),
                name,
                language,
                format: if format.is_empty() { "srt".into() } else { format },
                download_count,
                rating,
                hearing_impaired,
                file_id: None,
                download_url: None,
            })
        })
        .collect()
}

pub fn parse_opensubtitles_search_response(val: &Value) -> Vec<RemoteSubtitleResult> {
    let Some(arr) = val.get("data").and_then(|v| v.as_array()) else {
        return vec![];
    };
    let mut out = Vec::new();
    for entry in arr {
        let id = entry
            .get("id")
            .and_then(|v| {
                v.as_str()
                    .map(|s| s.to_string())
                    .or_else(|| v.as_i64().map(|n| n.to_string()))
            })
            .unwrap_or_default();
        let attrs = entry.get("attributes").unwrap_or(entry);
        let files = attrs.get("files").and_then(|v| v.as_array());
        let first_file = files.and_then(|f| f.first());
        let file_id = first_file
            .and_then(|f| f.get("file_id"))
            .and_then(|v| v.as_i64());
        let file_name = first_file
            .and_then(|f| f.get("file_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let release = attrs
            .get("release")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(file_name);
        let name = if release.trim().is_empty() {
            format!("OpenSubtitles #{id}")
        } else {
            release.trim().to_string()
        };
        let language = attrs
            .get("language")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let format = attrs
            .get("format")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                Path::new(file_name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
            })
            .unwrap_or_else(|| "srt".to_string());
        let download_count = attrs.get("download_count").and_then(|v| v.as_u64());
        let rating = attrs.get("ratings").and_then(|v| v.as_f64());
        let hearing_impaired = attrs.get("hearing_impaired").and_then(|v| v.as_bool());
        let result_id = if !id.is_empty() {
            id
        } else if let Some(fid) = file_id {
            fid.to_string()
        } else {
            continue;
        };
        out.push(RemoteSubtitleResult {
            id: result_id,
            provider: "opensubtitles".to_string(),
            name,
            language,
            format,
            download_count,
            rating,
            hearing_impaired,
            file_id,
            download_url: None,
        });
    }
    out
}

pub async fn search_remote_subtitles(
    profile: Option<&ServerProfile>,
    sub_cfg: &SubtitleSearchConfig,
    req: &SubtitleSearchRequest,
) -> Result<Vec<RemoteSubtitleResult>, String> {
    let provider = req.provider.trim().to_ascii_lowercase();
    let want_emby = provider == "all" || provider == "emby";
    let want_os = provider == "all" || provider == "opensubtitles";

    let mut results = Vec::new();
    let mut errors = Vec::new();

    if want_emby {
        if let (Some(srv), Some(item_id)) = (profile, req.item_id.as_deref()) {
            if !item_id.trim().is_empty() {
                let lang = normalize_emby_sub_lang(if req.language.trim().is_empty() {
                    &sub_cfg.preferred_language
                } else {
                    &req.language
                });
                let path = format!(
                    "/Items/{}/RemoteSearch/Subtitles/{}",
                    urlencoding::encode(item_id.trim()),
                    urlencoding::encode(&lang)
                );
                match emby_request_json_with_base(srv, reqwest::Method::GET, &path, None).await {
                    Ok((val, _)) => {
                        results.extend(parse_emby_remote_subtitles(&val));
                    }
                    Err(e) => {
                        if provider == "emby" {
                            return Err(e);
                        }
                        errors.push(e);
                    }
                }
            }
        } else if provider == "emby" {
            return Err("搜索 Emby 远程字幕需要指定服务器和媒体条目".to_string());
        }
    }

    if want_os {
        let api_key = sub_cfg.open_subtitles_api_key.trim();
        if api_key.is_empty() {
            if provider == "opensubtitles" {
                return Err("请先在设置中配置 OpenSubtitles API Key".to_string());
            }
        } else {
            let base = normalize_base_url(if sub_cfg.open_subtitles_base_url.trim().is_empty() {
                "https://api.opensubtitles.com/api/v1"
            } else {
                &sub_cfg.open_subtitles_base_url
            });
            let proxy = profile.map(|p| p.proxy_url.as_str());
            let client = get_opensubtitles_client(proxy)?;
            let mut params: Vec<(&str, String)> = Vec::new();
            if !req.query.trim().is_empty() {
                params.push(("query", req.query.trim().to_string()));
            }
            let langs = if req.language.trim().is_empty() {
                sub_cfg.preferred_language.trim()
            } else {
                req.language.trim()
            };
            if !langs.is_empty() {
                params.push(("languages", langs.to_string()));
            }
            if let Some(ref tid) = req.tmdb_id {
                if !tid.trim().is_empty() {
                    params.push(("tmdb_id", tid.trim().to_string()));
                }
            }
            if let Some(ref iid) = req.imdb_id {
                if !iid.trim().is_empty() {
                    params.push(("imdb_id", iid.trim().to_string()));
                }
            }
            if let Some(s) = req.season {
                params.push(("season_number", s.to_string()));
            }
            if let Some(e) = req.episode {
                params.push(("episode_number", e.to_string()));
            }

            let resp = client
                .get(format!("{base}/subtitles"))
                .timeout(Duration::from_secs(20))
                .query(&params)
                .header("Api-Key", api_key)
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|e| redact_sensitive(&format!("请求 OpenSubtitles 失败: {e}")))?;
            let status = resp.status();
            let text = resp
                .text()
                .await
                .map_err(|e| redact_sensitive(&format!("读取 OpenSubtitles 响应失败: {e}")))?;
            if !status.is_success() {
                let preview: String = text.chars().take(180).collect();
                let err = redact_sensitive(&format!(
                    "OpenSubtitles 返回 HTTP {}：{}",
                    status.as_u16(),
                    preview
                ));
                if provider == "opensubtitles" || results.is_empty() {
                    return Err(err);
                }
                errors.push(err);
            } else {
                let val: Value = serde_json::from_str(&text)
                    .map_err(|e| redact_sensitive(&format!("解析 OpenSubtitles JSON 失败: {e}")))?;
                results.extend(parse_opensubtitles_search_response(&val));
            }
        }
    }

    if results.is_empty() && !errors.is_empty() {
        return Err(errors.remove(0));
    }
    Ok(results)
}

async fn download_emby_subtitle_bytes(
    profile: &ServerProfile,
    item_id: &str,
    subtitle_id: &str,
) -> Result<(Vec<u8>, Option<String>), String> {
    let client = HttpPool::global().client_for_server(profile, RedirectMode::Default)?;
    let headers = build_emby_headers(profile)?;
    let clean_path = format!(
        "/Items/{}/RemoteSearch/Subtitles/{}",
        urlencoding::encode(item_id),
        urlencoding::encode(subtitle_id)
    );
    let candidates = candidate_urls(profile);
    if candidates.is_empty() {
        return Err("服务器地址不能为空".to_string());
    }

    let mut last_err = String::from("下载 Emby 远程字幕失败");
    let mut no_content = false;

    for (idx, base_url) in candidates.iter().enumerate() {
        let has_next = idx + 1 < candidates.len();
        let primary_url = format!("{}{}", api_base_url(base_url), clean_path);
        let mut resp = match client
            .post(&primary_url)
            .timeout(Duration::from_secs(25))
            .headers(headers.clone())
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                last_err = redact_sensitive(&format!("请求 Emby 字幕下载失败: {e}"));
                if has_next {
                    continue;
                }
                return Err(last_err);
            }
        };
        if resp.status() == reqwest::StatusCode::NOT_FOUND
            && !normalize_base_url(base_url)
                .to_ascii_lowercase()
                .ends_with("/emby")
        {
            let fallback_url = format!("{}{}", normalize_base_url(base_url), clean_path);
            resp = client
                .post(&fallback_url)
                .timeout(Duration::from_secs(25))
                .headers(headers.clone())
                .send()
                .await
                .map_err(|e| redact_sensitive(&format!("请求 Emby 字幕下载失败: {e}")))?;
        }

        let status = resp.status();
        if status.is_server_error() {
            last_err = format!("Emby 字幕接口返回 HTTP {}", status.as_u16());
            if has_next {
                continue;
            }
            return Err(last_err);
        }
        if status == reqwest::StatusCode::NO_CONTENT {
            no_content = true;
            break;
        }
        if !status.is_success() {
            let txt = resp.text().await.unwrap_or_default();
            return Err(redact_sensitive(&format!(
                "Emby 字幕下载返回 HTTP {}：{}",
                status.as_u16(),
                txt.chars().take(160).collect::<String>()
            )));
        }

        let ctype = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let body_bytes = resp
            .bytes()
            .await
            .map_err(|e| redact_sensitive(&format!("读取 Emby 字幕字节失败: {e}")))?
            .to_vec();

        if ctype.contains("application/json") || body_bytes.trim_ascii_start().starts_with(b"{") {
            if let Ok(json_val) = serde_json::from_slice::<Value>(&body_bytes) {
                if let Some(content) = json_val
                    .get("content")
                    .or_else(|| json_val.get("Content"))
                    .and_then(|v| v.as_str())
                {
                    if !content.is_empty() {
                        return Ok((content.as_bytes().to_vec(), None));
                    }
                }
                if let Some(dl) = json_val
                    .get("downloadUrl")
                    .or_else(|| json_val.get("DownloadUrl"))
                    .or_else(|| json_val.get("deliveryUrl"))
                    .or_else(|| json_val.get("DeliveryUrl"))
                    .and_then(|v| v.as_str())
                {
                    let dl_trimmed = dl.trim();
                    if !dl_trimmed.is_empty() {
                        let resolved_url = if dl_trimmed.starts_with("http://")
                            || dl_trimmed.starts_with("https://")
                        {
                            dl_trimmed.to_string()
                        } else if dl_trimmed.starts_with('/') {
                            format!("{}{}", normalize_base_url(base_url), dl_trimmed)
                        } else {
                            format!("{}/{}", api_base_url(base_url), dl_trimmed)
                        };
                        let mut dl_req = client
                            .get(&resolved_url)
                            .timeout(Duration::from_secs(25));
                        if !is_distinct_origin(&resolved_url, base_url) {
                            dl_req = dl_req.headers(headers.clone());
                        }
                        let dl_resp = dl_req
                            .send()
                            .await
                            .map_err(|e| redact_sensitive(&format!("获取字幕文件失败: {e}")))?;
                        if !dl_resp.status().is_success() {
                            return Err(format!(
                                "获取字幕文件返回 HTTP {}",
                                dl_resp.status().as_u16()
                            ));
                        }
                        let dl_bytes = dl_resp
                            .bytes()
                            .await
                            .map_err(|e| redact_sensitive(&format!("读取字幕文件失败: {e}")))?
                            .to_vec();
                        return Ok((dl_bytes, None));
                    }
                }
            }
        }

        if !body_bytes.is_empty() {
            return Ok((body_bytes, None));
        }

        no_content = true;
        break;
    }

    if no_content {
        let uid = &profile.user_id;
        let pb_path = format!(
            "/Items/{}/PlaybackInfo?UserId={}&IsPlayback=false",
            urlencoding::encode(item_id),
            urlencoding::encode(uid)
        );
        let pb_body = json!({ "UserId": uid });
        let (pb_val, active_base) = emby_request_json_with_base(
            profile,
            reqwest::Method::POST,
            &pb_path,
            Some(pb_body),
        )
        .await?;

        let ms_arr = pb_val
            .get("MediaSources")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let mut chosen_url: Option<String> = None;
        let mut chosen_codec: Option<String> = None;

        for ms in &ms_arr {
            let msid = ms.get("Id").and_then(|v| v.as_str()).unwrap_or(item_id);
            if let Some(streams) = ms.get("MediaStreams").and_then(|v| v.as_array()) {
                for st in streams.iter().rev() {
                    if st.get("Type").and_then(|v| v.as_str()) != Some("Subtitle") {
                        continue;
                    }
                    let is_ext = st.get("IsExternal").and_then(|v| v.as_bool()).unwrap_or(false)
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
                        let du_trim = du.trim();
                        if du_trim.starts_with("http://") || du_trim.starts_with("https://") {
                            du_trim.to_string()
                        } else if du_trim.starts_with('/') {
                            if du_trim.to_ascii_lowercase().starts_with("/emby/")
                                || normalize_base_url(&active_base)
                                    .to_ascii_lowercase()
                                    .ends_with("/emby")
                            {
                                format!("{}{}", normalize_base_url(&active_base), du_trim)
                            } else {
                                format!("{}/emby{}", normalize_base_url(&active_base), du_trim)
                            }
                        } else {
                            format!(
                                "{}/Videos/{}/{}/Subtitles/{}/Stream.{}",
                                api_base_url(&active_base),
                                urlencoding::encode(item_id),
                                urlencoding::encode(msid),
                                idx,
                                codec
                            )
                        }
                    } else {
                        format!(
                            "{}/Videos/{}/{}/Subtitles/{}/Stream.{}",
                            api_base_url(&active_base),
                            urlencoding::encode(item_id),
                            urlencoding::encode(msid),
                            idx,
                            codec
                        )
                    };
                    chosen_url = Some(sub_url);
                    chosen_codec = Some(codec);
                    break;
                }
            }
            if chosen_url.is_some() {
                break;
            }
        }

        let sub_url = chosen_url
            .ok_or_else(|| "Emby 已保存远程字幕但未在 MediaStreams 中返回外挂字幕流".to_string())?;
        let mut dl_req = client.get(&sub_url).timeout(Duration::from_secs(25));
        if !is_distinct_origin(&sub_url, &active_base) {
            dl_req = dl_req.headers(headers);
        }
        let dl_resp = dl_req
            .send()
            .await
            .map_err(|e| redact_sensitive(&format!("拉取 Emby 外挂字幕流失败: {e}")))?;
        if !dl_resp.status().is_success() {
            return Err(format!(
                "拉取 Emby 外挂字幕流返回 HTTP {}",
                dl_resp.status().as_u16()
            ));
        }
        let bytes = dl_resp
            .bytes()
            .await
            .map_err(|e| redact_sensitive(&format!("读取 Emby 字幕流失败: {e}")))?
            .to_vec();
        return Ok((bytes, chosen_codec));
    }

    Err(last_err)
}

async fn download_opensubtitles_bytes(
    sub_cfg: &SubtitleSearchConfig,
    proxy_url: Option<&str>,
    file_id: i64,
) -> Result<(Vec<u8>, Option<String>), String> {
    let api_key = sub_cfg.open_subtitles_api_key.trim();
    if api_key.is_empty() {
        return Err("请先在设置中配置 OpenSubtitles API Key".to_string());
    }
    let base = normalize_base_url(if sub_cfg.open_subtitles_base_url.trim().is_empty() {
        "https://api.opensubtitles.com/api/v1"
    } else {
        &sub_cfg.open_subtitles_base_url
    });
    let client = get_opensubtitles_client(proxy_url)?;
    let resp = client
        .post(format!("{base}/download"))
        .timeout(Duration::from_secs(20))
        .header("Api-Key", api_key)
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, "application/json")
        .json(&json!({ "file_id": file_id }))
        .send()
        .await
        .map_err(|e| redact_sensitive(&format!("请求 OpenSubtitles 下载链接失败: {e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| redact_sensitive(&format!("读取 OpenSubtitles 下载响应失败: {e}")))?;
    if !status.is_success() {
        return Err(redact_sensitive(&format!(
            "OpenSubtitles 下载返回 HTTP {}：{}",
            status.as_u16(),
            text.chars().take(180).collect::<String>()
        )));
    }
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| redact_sensitive(&format!("解析 OpenSubtitles 下载响应失败: {e}")))?;
    let link = val
        .get("link")
        .or_else(|| val.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "OpenSubtitles 响应缺少下载 link".to_string())?;
    let file_name_ext = val
        .get("file_name")
        .and_then(|v| v.as_str())
        .and_then(|f| Path::new(f).extension().and_then(|e| e.to_str()))
        .map(|s| s.to_ascii_lowercase());

    // Fetch from external CDN link WITHOUT sending Api-Key!
    let cdn_client = get_opensubtitles_client(proxy_url)?;
    let cdn_resp = cdn_client
        .get(link)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| redact_sensitive(&format!("下载字幕 CDN 文件失败: {e}")))?;
    if !cdn_resp.status().is_success() {
        return Err(format!(
            "下载字幕 CDN 文件返回 HTTP {}",
            cdn_resp.status().as_u16()
        ));
    }
    let bytes = cdn_resp
        .bytes()
        .await
        .map_err(|e| redact_sensitive(&format!("读取字幕 CDN 内容失败: {e}")))?
        .to_vec();
    Ok((bytes, file_name_ext))
}

pub async fn download_remote_subtitle(
    config_dir: &Path,
    profile: Option<&ServerProfile>,
    sub_cfg: &SubtitleSearchConfig,
    req: &SubtitleDownloadRequest,
) -> Result<DownloadedSubtitleResult, String> {
    let provider = req.provider.trim().to_ascii_lowercase();
    let hint = req
        .file_name_hint
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&req.subtitle_id);

    match provider.as_str() {
        "emby" => {
            let srv = profile.ok_or_else(|| "下载 Emby 字幕需要指定服务器".to_string())?;
            let item_id = req
                .item_id
                .as_deref()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "下载 Emby 字幕需要指定 itemId".to_string())?;
            let (bytes, detected_fmt) =
                download_emby_subtitle_bytes(srv, item_id, req.subtitle_id.trim()).await?;
            let fmt = req
                .format
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or(detected_fmt.as_deref())
                .unwrap_or("srt");
            write_cached_subtitle_bytes(config_dir, hint, fmt, "emby", &bytes)
        }
        "opensubtitles" => {
            let file_id = req
                .file_id
                .or_else(|| req.subtitle_id.trim().parse::<i64>().ok())
                .ok_or_else(|| "OpenSubtitles 下载缺少有效的 fileId".to_string())?;
            let proxy = profile.map(|p| p.proxy_url.as_str());
            let (bytes, detected_fmt) =
                download_opensubtitles_bytes(sub_cfg, proxy, file_id).await?;
            let fmt = req
                .format
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or(detected_fmt.as_deref())
                .unwrap_or("srt");
            write_cached_subtitle_bytes(config_dir, hint, fmt, "opensubtitles", &bytes)
        }
        other => Err(format!("不支持的字幕提供方: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn sanitize_subtitle_filename_blocks_path_traversal_and_unsafe_chars() {
        let s1 = sanitize_subtitle_filename("../../etc/passwd?token=abc", "ass");
        assert!(!s1.contains('/'));
        assert!(!s1.contains('\\'));
        assert!(!s1.contains(".."));
        assert!(s1.ends_with(".ass"));

        let s2 = sanitize_subtitle_filename("Neon.Genesis.Evangelion.S01E01", "SRT");
        assert_eq!(s2, "Neon.Genesis.Evangelion.S01E01.srt");

        let s3 = sanitize_subtitle_filename("...", "vtt");
        assert_eq!(s3, "subtitle.vtt");
    }

    #[test]
    fn write_cached_subtitle_saves_strictly_inside_subtitles_cache() {
        let tmp = std::env::temp_dir().join(format!("nerv_sub_test_{}", Uuid::new_v4().simple()));
        let res = write_cached_subtitle_bytes(
            &tmp,
            "../../evil/sub name",
            "ass",
            "opensubtitles",
            b"[Script Info]\nTitle: Test\n",
        )
        .unwrap();
        let p = PathBuf::from(&res.local_path);
        assert!(p.is_file());
        assert_eq!(p.parent().unwrap(), tmp.join("subtitles_cache").as_path());
        assert!(res.file_name.ends_with(".ass"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parse_emby_and_opensubtitles_payloads() {
        let emby_val = json!([
            {
                "Id": "sub-1",
                "Name": "Evangelion.CHS.ass",
                "ThreeLetterISOLanguageName": "chi",
                "Format": "ass",
                "DownloadCount": 120,
                "CommunityRating": 9.5,
                "IsHearingImpaired": false
            }
        ]);
        let emby_res = parse_emby_remote_subtitles(&emby_val);
        assert_eq!(emby_res.len(), 1);
        assert_eq!(emby_res[0].provider, "emby");
        assert_eq!(emby_res[0].format, "ass");

        let os_val = json!({
            "data": [{
                "id": "9988",
                "attributes": {
                    "release": "Eva.1080p.BluRay",
                    "language": "zh-cn",
                    "format": "srt",
                    "download_count": 450,
                    "ratings": 8.9,
                    "hearing_impaired": false,
                    "files": [{ "file_id": 778899, "file_name": "eva_chs.srt" }]
                }
            }]
        });
        let os_res = parse_opensubtitles_search_response(&os_val);
        assert_eq!(os_res.len(), 1);
        assert_eq!(os_res[0].provider, "opensubtitles");
        assert_eq!(os_res[0].file_id, Some(778899));
        assert_eq!(os_res[0].name, "Eva.1080p.BluRay");
    }
}
