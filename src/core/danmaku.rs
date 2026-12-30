use crate::core::emby::redact_sensitive;
use crate::core::http_pool::{HttpPool, RedirectMode};
use serde::{Deserialize, Serialize};
use std::fs;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuItem {
    pub time: f64,
    pub mode: u8, // 1 = scroll, 4 = bottom, 5 = top
    pub color: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DanmakuAnimeMatch {
    pub anime_id: i64,
    pub anime_title: String,
    pub episode_id: i64,
    pub episode_title: String,
}

#[derive(Debug, Deserialize)]
struct DdpSearchResp {
    animes: Option<Vec<DdpAnime>>,
}

#[derive(Debug, Deserialize)]
struct DdpBangumiResp {
    bangumi: Option<DdpAnime>,
    #[serde(rename = "animeId")]
    anime_id: Option<i64>,
    #[serde(rename = "animeTitle")]
    anime_title: Option<String>,
    episodes: Option<Vec<DdpEpisode>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DdpAnime {
    anime_id: i64,
    anime_title: String,
    episodes: Option<Vec<DdpEpisode>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DdpEpisode {
    episode_id: i64,
    episode_title: String,
}

#[derive(Debug, Deserialize)]
struct DdpCommentResp {
    comments: Option<Vec<DdpComment>>,
}

#[derive(Debug, Deserialize)]
struct DdpComment {
    p: String,
    m: String,
}

fn ddp_client(proxy_url: &str) -> Result<reqwest::Client, String> {
    HttpPool::global().client_for_custom(
        "dandanplay",
        proxy_url,
        false,
        RedirectMode::Default,
        "NervCinema/1.0",
    )
}

fn dandanplay_api_base() -> String {
    if let Ok(raw) = std::env::var("NERV_DANDANPLAY_API_BASE") {
        let trimmed = raw.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    "https://api.dandanplay.net".to_string()
}

fn decimal_color_to_hex(dec: u32) -> String {
    format!("#{:06x}", dec & 0xFFFFFF)
}

pub async fn search_dandanplay(
    anime: &str,
    episode: Option<u32>,
    proxy_url: &str,
) -> Result<Vec<DanmakuAnimeMatch>, String> {
    let q = anime.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let client = ddp_client(proxy_url)?;
    let mut url = format!(
        "{}/api/v2/search/episodes?anime={}",
        dandanplay_api_base(),
        urlencoding::encode(q)
    );
    if let Some(ep) = episode {
        if ep > 0 {
            url.push_str(&format!("&episode={ep}"));
        }
    }
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| redact_sensitive(&format!("弹弹play 搜索失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(format!("弹弹play 搜索返回 HTTP {}", resp.status().as_u16()));
    }
    let data: DdpSearchResp = resp
        .json()
        .await
        .map_err(|e| redact_sensitive(&format!("解析弹弹play 结果失败: {e}")))?;

    let mut matches = Vec::new();
    for a in data.animes.unwrap_or_default() {
        for ep in a.episodes.unwrap_or_default() {
            matches.push(DanmakuAnimeMatch {
                anime_id: a.anime_id,
                anime_title: a.anime_title.clone(),
                episode_id: ep.episode_id,
                episode_title: ep.episode_title,
            });
            if matches.len() >= 40 {
                return Ok(matches);
            }
        }
    }
    Ok(matches)
}

fn parse_bangumi_resp(data: DdpBangumiResp) -> Vec<DanmakuAnimeMatch> {
    let anime = if let Some(b) = data.bangumi {
        b
    } else if let (Some(id), Some(title)) = (data.anime_id, data.anime_title) {
        DdpAnime {
            anime_id: id,
            anime_title: title,
            episodes: data.episodes,
        }
    } else {
        return vec![];
    };

    anime
        .episodes
        .unwrap_or_default()
        .into_iter()
        .map(|ep| DanmakuAnimeMatch {
            anime_id: anime.anime_id,
            anime_title: anime.anime_title.clone(),
            episode_id: ep.episode_id,
            episode_title: ep.episode_title,
        })
        .collect()
}

pub async fn get_dandanplay_bangumi(
    anime_id: i64,
    proxy_url: &str,
) -> Result<Vec<DanmakuAnimeMatch>, String> {
    let client = ddp_client(proxy_url)?;
    let url = format!("{}/api/v2/bangumi/{anime_id}", dandanplay_api_base());
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| redact_sensitive(&format!("拉取番剧分集失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(format!("拉取番剧分集返回 HTTP {}", resp.status().as_u16()));
    }
    let data: DdpBangumiResp = resp
        .json()
        .await
        .map_err(|e| redact_sensitive(&format!("解析番剧分集失败: {e}")))?;

    Ok(parse_bangumi_resp(data))
}

pub async fn fetch_dandanplay_comments(
    episode_id: i64,
    proxy_url: &str,
) -> Result<Vec<DanmakuItem>, String> {
    let client = ddp_client(proxy_url)?;
    let url = format!(
        "{}/api/v2/comment/{episode_id}?withRelated=true",
        dandanplay_api_base()
    );
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| redact_sensitive(&format!("拉取弹幕失败: {e}")))?;

    if !resp.status().is_success() {
        return Err(format!("拉取弹幕返回 HTTP {}", resp.status().as_u16()));
    }
    let data: DdpCommentResp = resp
        .json()
        .await
        .map_err(|e| redact_sensitive(&format!("解析弹幕列表失败: {e}")))?;

    let mut out = Vec::new();
    for c in data.comments.unwrap_or_default() {
        let parts: Vec<&str> = c.p.split(',').collect();
        if parts.len() < 3 {
            continue;
        }
        let time = parts[0].parse::<f64>().unwrap_or(-1.0);
        if time < 0.0 || !time.is_finite() {
            continue;
        }
        let raw_mode = parts[1].parse::<u8>().unwrap_or(1);
        let mode = match raw_mode {
            4 => 4,
            5 => 5,
            _ => 1,
        };
        let dec_color = parts[2].parse::<u32>().unwrap_or(16777215);
        let text = c.m.trim().to_string();
        if text.is_empty() {
            continue;
        }
        out.push(DanmakuItem {
            time,
            mode,
            color: decimal_color_to_hex(dec_color),
            text,
        });
    }
    out.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    Ok(out)
}

pub fn load_xml_danmaku_file(path: &str) -> Result<Vec<DanmakuItem>, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取本地弹幕文件失败: {e}"))?;
    let xml = String::from_utf8_lossy(&bytes);
    Ok(parse_xml_danmaku(&xml))
}

/// Parse Bilibili / DanDanPlay XML danmaku content cleanly in memory
pub fn parse_xml_danmaku(xml: &str) -> Vec<DanmakuItem> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(d_start) = rest.find("<d ") {
        rest = &rest[d_start + 3..];
        let Some(tag_end) = rest.find('>') else {
            break;
        };
        let Some(p_idx) = rest[..tag_end].find("p=\"") else {
            rest = &rest[tag_end + 1..];
            continue;
        };
        let after_p = &rest[p_idx + 3..];
        let Some(p_end_rel) = after_p.find('"') else {
            rest = &rest[tag_end + 1..];
            continue;
        };
        let p_attr = &after_p[..p_end_rel];
        let content_start = &rest[tag_end + 1..];

        let close_idx = content_start.find("</d>");
        let next_d_idx = content_start.find("<d ");
        match (close_idx, next_d_idx) {
            (Some(c), Some(nd)) if nd < c => {
                // Unclosed <d ...> tag; jump to the next <d tag without swallowing it
                rest = &content_start[nd..];
                continue;
            }
            (None, Some(nd)) => {
                rest = &content_start[nd..];
                continue;
            }
            (None, None) => break,
            _ => {}
        }
        let close_idx = close_idx.unwrap();
        let raw_text = &content_start[..close_idx];
        rest = &content_start[close_idx + 4..];

        let parts: Vec<&str> = p_attr.split(',').collect();
        if parts.len() < 4 {
            continue;
        }
        let time = parts[0].parse::<f64>().unwrap_or(-1.0);
        if time < 0.0 || !time.is_finite() {
            continue;
        }
        let raw_mode = parts[1].parse::<u8>().unwrap_or(1);
        let mode = match raw_mode {
            4 => 4,
            5 => 5,
            _ => 1,
        };
        let dec_color = parts[3].parse::<u32>().unwrap_or(16777215);
        // Decode &amp; LAST so &amp;lt;script&amp;gt; stays &lt;script&gt; instead of <script>
        let text = raw_text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&#x27;", "'")
            .replace("&amp;", "&")
            .trim()
            .to_string();
        if !text.is_empty() {
            out.push(DanmakuItem {
                time,
                mode,
                color: decimal_color_to_hex(dec_color),
                text,
            });
        }
    }
    out.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xml_danmaku_and_sorts() {
        let xml = r#"<i>
            <d p="12.5,5,25,16711680,0,0,0,0">Top &amp; Red</d>
            <d p="2.0,1,25,16777215,0,0,0,0">Scroll First</d>
            <d p="5.0,4,25,255,0,0,0,0">Bottom Blue</d>
        </i>"#;
        let items = parse_xml_danmaku(xml);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].mode, 1);
        assert_eq!(items[0].text, "Scroll First");
        assert_eq!(items[1].mode, 4);
        assert_eq!(items[1].color, "#0000ff");
        assert_eq!(items[2].mode, 5);
        assert_eq!(items[2].color, "#ff0000");
        assert_eq!(items[2].text, "Top & Red");
    }

    #[test]
    fn parses_bangumi_response() {
        let json_str = r#"{"bangumi":{"animeId":101,"animeTitle":"EVA","episodes":[{"episodeId":1001,"episodeTitle":"第1话"}]}}"#;
        let parsed: DdpBangumiResp = serde_json::from_str(json_str).unwrap();
        let list = parse_bangumi_resp(parsed);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].anime_id, 101);
        assert_eq!(list[0].episode_id, 1001);
    }

    #[test]
    fn decodes_amp_last_and_handles_unclosed_d_tags() {
        let xml = r#"<i>
            <d p="1.0,1,25,16777215,0,0,0,0">unclosed text
            <d p="2.0,1,25,16777215,0,0,0,0">&amp;lt;script&amp;gt; &amp; ok</d>
        </i>"#;
        let items = parse_xml_danmaku(xml);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].time, 2.0);
        assert_eq!(items[0].text, "&lt;script&gt; & ok");
    }
}
