use chrono::{TimeZone, Utc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UiLang {
    #[default]
    Zh,
    En,
}

impl UiLang {
    pub fn from_pref_str(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("en") {
            Self::En
        } else {
            Self::Zh
        }
    }

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Zh => Self::En,
            Self::En => Self::Zh,
        }
    }

    pub fn is_en(self) -> bool {
        matches!(self, Self::En)
    }
}

#[inline]
pub fn tr(lang: UiLang, zh: &'static str, en: &'static str) -> &'static str {
    match lang {
        UiLang::Zh => zh,
        UiLang::En => en,
    }
}

#[inline]
pub fn tr_owned(lang: UiLang, zh: &str, en: &str) -> String {
    match lang {
        UiLang::Zh => zh.to_string(),
        UiLang::En => en.to_string(),
    }
}

/// Format relative last-watched timestamp strictly in `zh` or `en` (never mixed).
/// Accepts either Unix seconds or Unix milliseconds.
pub fn format_relative_watched(raw_ts: u64, lang: UiLang) -> String {
    if raw_ts == 0 {
        return tr(lang, "尚未观看", "Never watched").to_string();
    }
    let ts_ms = if raw_ts < 10_000_000_000 {
        raw_ts.saturating_mul(1000)
    } else {
        raw_ts
    };
    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
    let diff_sec = now_ms.saturating_sub(ts_ms) / 1000;

    if diff_sec < 60 {
        return tr(lang, "刚刚观看", "Watched just now").to_string();
    }
    let diff_min = diff_sec / 60;
    if diff_min < 60 {
        return match lang {
            UiLang::Zh => format!("{diff_min} 分钟前观看"),
            UiLang::En => format!("Watched {diff_min}m ago"),
        };
    }
    let diff_hour = diff_min / 60;
    if diff_hour < 24 {
        return match lang {
            UiLang::Zh => format!("{diff_hour} 小时前观看"),
            UiLang::En => format!("Watched {diff_hour}h ago"),
        };
    }
    let diff_day = diff_hour / 24;
    if diff_day < 30 {
        return match lang {
            UiLang::Zh => format!("{diff_day} 天前观看"),
            UiLang::En => format!("Watched {diff_day}d ago"),
        };
    }
    if let Some(dt) = Utc.timestamp_millis_opt(ts_ms as i64).single() {
        let date_str = dt.format("%Y-%m-%d").to_string();
        return match lang {
            UiLang::Zh => format!("{date_str} 观看"),
            UiLang::En => format!("Watched {date_str}"),
        };
    }
    tr(lang, "较早观看", "Watched earlier").to_string()
}

/// Compact form without the leading/trailing "Watched" verb for tight badges.
pub fn format_relative_watched_compact(raw_ts: u64, lang: UiLang) -> String {
    let full = format_relative_watched(raw_ts, lang);
    strip_watched_prefix(&full, lang).to_string()
}

pub fn strip_watched_prefix(text: &str, lang: UiLang) -> &str {
    let trimmed = text.trim();
    if trimmed == "尚未观看" || trimmed == "Never watched" {
        return trimmed;
    }
    match lang {
        UiLang::Zh => trimmed.strip_suffix("观看").unwrap_or(trimmed).trim(),
        UiLang::En => trimmed.strip_prefix("Watched ").unwrap_or(trimmed).trim(),
    }
}

pub mod common {
    use super::{tr, UiLang};

    pub fn home(lang: UiLang) -> &'static str {
        tr(lang, "首页", "Home")
    }
    pub fn favorites(lang: UiLang) -> &'static str {
        tr(lang, "我的收藏", "Favorites")
    }
    pub fn federated(lang: UiLang) -> &'static str {
        tr(lang, "跨服聚合", "Federated")
    }
    pub fn servers(lang: UiLang) -> &'static str {
        tr(lang, "服务器", "Servers")
    }
    pub fn libraries(lang: UiLang) -> &'static str {
        tr(lang, "媒体库", "Libraries")
    }
    pub fn local_media(lang: UiLang) -> &'static str {
        tr(lang, "本地 / 原盘", "Local / Disc")
    }
    pub fn add_server(lang: UiLang) -> &'static str {
        tr(lang, "添加服务器", "Add Server")
    }
    pub fn settings(lang: UiLang) -> &'static str {
        tr(lang, "全局设置", "Settings")
    }
    pub fn search_hint(lang: UiLang) -> &'static str {
        tr(
            lang,
            "搜电影、番剧、演员、跨服资源…",
            "Search movies, anime, cast, servers…",
        )
    }
    pub fn back(lang: UiLang) -> &'static str {
        tr(lang, "返回", "Back")
    }
    pub fn refresh(lang: UiLang) -> &'static str {
        tr(lang, "刷新", "Refresh")
    }
    pub fn all(lang: UiLang) -> &'static str {
        tr(lang, "全部", "All")
    }
    pub fn unplayed(lang: UiLang) -> &'static str {
        tr(lang, "未观看", "Unplayed")
    }
    pub fn collections(lang: UiLang) -> &'static str {
        tr(lang, "合集", "Collections")
    }
    pub fn play(lang: UiLang) -> &'static str {
        tr(lang, "播放", "Play")
    }
    pub fn resume(lang: UiLang) -> &'static str {
        tr(lang, "继续播放", "Resume")
    }
    pub fn details(lang: UiLang) -> &'static str {
        tr(lang, "详情", "Details")
    }
    pub fn close(lang: UiLang) -> &'static str {
        tr(lang, "关闭", "Close")
    }
    pub fn cancel(lang: UiLang) -> &'static str {
        tr(lang, "取消", "Cancel")
    }
    pub fn save(lang: UiLang) -> &'static str {
        tr(lang, "保存", "Save")
    }
    pub fn nav_home(lang: UiLang) -> &'static str {
        tr(lang, "首页", "Home")
    }
    pub fn nav_libraries(lang: UiLang) -> &'static str {
        tr(lang, "媒体库", "Libraries")
    }
    pub fn nav_federated(lang: UiLang) -> &'static str {
        tr(lang, "跨服", "Federated")
    }
    pub fn nav_favorites(lang: UiLang) -> &'static str {
        tr(lang, "收藏", "Favorites")
    }
    pub fn nav_unplayed(lang: UiLang) -> &'static str {
        tr(lang, "未看", "Unplayed")
    }
    pub fn all_libraries(lang: UiLang) -> &'static str {
        tr(lang, "全部媒体库", "All Libraries")
    }
    pub fn play_movie(lang: UiLang) -> &'static str {
        tr(lang, "播放正片", "Play")
    }
    pub fn resume_movie(lang: UiLang) -> &'static str {
        tr(lang, "继续播放", "Resume")
    }
    pub fn source_and_subs(lang: UiLang) -> &'static str {
        tr(lang, "片源与字幕", "Source & Subs")
    }
    pub fn other_sources(lang: UiLang) -> &'static str {
        tr(lang, "其他服务器片源", "Other Sources")
    }
}

/// Format Detail page episode play CTA (`播放 S1 E1` / `Play S1 E1`, or `继续 S1 E1` / `Resume S1 E1`).
pub fn format_play_episode_label(lang: UiLang, season: u64, episode: u64, resume: bool) -> String {
    match (lang, resume) {
        (UiLang::Zh, false) => format!("播放 S{season} E{episode}"),
        (UiLang::Zh, true) => format!("继续 S{season} E{episode}"),
        (UiLang::En, false) => format!("Play S{season} E{episode}"),
        (UiLang::En, true) => format!("Resume S{season} E{episode}"),
    }
}

/// Format Detail page movie play CTA (`播放正片` / `Play`, or `继续播放` / `Resume`).
#[inline]
pub fn format_play_movie_label(lang: UiLang, resume: bool) -> &'static str {
    if resume {
        common::resume_movie(lang)
    } else {
        common::play_movie(lang)
    }
}

fn parse_default_season_digits(trimmed: &str) -> Option<u64> {
    if let Some(rest) = trimmed.strip_prefix('第').and_then(|s| s.strip_suffix('季')) {
        let digits = rest.trim();
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return digits.parse::<u64>().ok();
        }
    }
    if let Some(after) = trimmed
        .get(..6)
        .filter(|p| p.eq_ignore_ascii_case("season"))
        .and_then(|_| trimmed.get(6..))
    {
        if !after.is_empty()
            && (after.starts_with(char::is_whitespace) || after.bytes().all(|b| b.is_ascii_digit()))
        {
            let digits = after.trim();
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return digits.parse::<u64>().ok();
            }
        }
    }
    None
}

/// Pure `中`/`EN` season tab label normalization:
/// - Empty or default patterns (`^第\s*\d+\s*季$` / `(?i)^Season\s*\d+$`) convert using
///   `index_number` (falling back to parsed digits or `1`) into `第 {n} 季` / `Season {n}`.
/// - Non-default custom arc names (e.g. `无限列车篇`, `Specials`) are preserved verbatim.
pub fn normalize_season_label(
    lang: UiLang,
    raw_name: &str,
    index_number: Option<u64>,
) -> String {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        let n = index_number.unwrap_or(1);
        return match lang {
            UiLang::Zh => format!("第 {n} 季"),
            UiLang::En => format!("Season {n}"),
        };
    }
    if let Some(parsed) = parse_default_season_digits(trimmed) {
        let n = index_number.unwrap_or(parsed);
        return match lang {
            UiLang::Zh => format!("第 {n} 季"),
            UiLang::En => format!("Season {n}"),
        };
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tr_is_strictly_monolingual() {
        assert_eq!(tr(UiLang::Zh, "首页", "Home"), "首页");
        assert_eq!(tr(UiLang::En, "首页", "Home"), "Home");
        assert_eq!(UiLang::from_pref_str("EN"), UiLang::En);
        assert_eq!(UiLang::from_pref_str("zh"), UiLang::Zh);
    }

    #[test]
    fn relative_watched_formatting_handles_zero_and_recent() {
        assert_eq!(format_relative_watched(0, UiLang::Zh), "尚未观看");
        assert_eq!(format_relative_watched(0, UiLang::En), "Never watched");
        assert_eq!(format_relative_watched_compact(0, UiLang::Zh), "尚未观看");
        assert_eq!(format_relative_watched_compact(0, UiLang::En), "Never watched");
        let now_sec = Utc::now().timestamp().max(0) as u64;
        assert_eq!(format_relative_watched(now_sec, UiLang::Zh), "刚刚观看");
        assert_eq!(format_relative_watched(now_sec, UiLang::En), "Watched just now");
        assert_eq!(format_relative_watched_compact(now_sec, UiLang::Zh), "刚刚");
        assert_eq!(format_relative_watched_compact(now_sec, UiLang::En), "just now");
    }

    #[test]
    fn nav_detail_and_season_normalization_are_pure_bilingual() {
        assert_eq!(common::nav_home(UiLang::Zh), "首页");
        assert_eq!(common::nav_home(UiLang::En), "Home");
        assert_eq!(common::nav_libraries(UiLang::Zh), "媒体库");
        assert_eq!(common::nav_libraries(UiLang::En), "Libraries");
        assert_eq!(common::nav_federated(UiLang::Zh), "跨服");
        assert_eq!(common::nav_federated(UiLang::En), "Federated");
        assert_eq!(common::nav_favorites(UiLang::Zh), "收藏");
        assert_eq!(common::nav_favorites(UiLang::En), "Favorites");
        assert_eq!(common::nav_unplayed(UiLang::Zh), "未看");
        assert_eq!(common::nav_unplayed(UiLang::En), "Unplayed");
        assert_eq!(common::all_libraries(UiLang::Zh), "全部媒体库");
        assert_eq!(common::all_libraries(UiLang::En), "All Libraries");
        assert_eq!(common::source_and_subs(UiLang::Zh), "片源与字幕");
        assert_eq!(common::source_and_subs(UiLang::En), "Source & Subs");
        assert_eq!(common::other_sources(UiLang::Zh), "其他服务器片源");
        assert_eq!(common::other_sources(UiLang::En), "Other Sources");

        assert_eq!(format_play_episode_label(UiLang::Zh, 1, 1, false), "播放 S1 E1");
        assert_eq!(format_play_episode_label(UiLang::En, 1, 1, false), "Play S1 E1");
        assert_eq!(format_play_episode_label(UiLang::Zh, 2, 5, true), "继续 S2 E5");
        assert_eq!(format_play_episode_label(UiLang::En, 2, 5, true), "Resume S2 E5");
        assert_eq!(format_play_movie_label(UiLang::Zh, false), "播放正片");
        assert_eq!(format_play_movie_label(UiLang::En, false), "Play");
        assert_eq!(format_play_movie_label(UiLang::Zh, true), "继续播放");
        assert_eq!(format_play_movie_label(UiLang::En, true), "Resume");

        assert_eq!(normalize_season_label(UiLang::Zh, "Season 1", Some(1)), "第 1 季");
        assert_eq!(normalize_season_label(UiLang::En, "第 2 季", Some(2)), "Season 2");
        assert_eq!(normalize_season_label(UiLang::Zh, "第3季", None), "第 3 季");
        assert_eq!(normalize_season_label(UiLang::En, "season 4", None), "Season 4");
        assert_eq!(normalize_season_label(UiLang::Zh, "", Some(3)), "第 3 季");
        assert_eq!(normalize_season_label(UiLang::En, "  ", Some(3)), "Season 3");
        // Custom arc names preserved (including mixed ASCII + CJK where byte 6 falls inside a multi-byte char)
        assert_eq!(normalize_season_label(UiLang::En, "无限列车篇", Some(2)), "无限列车篇");
        assert_eq!(normalize_season_label(UiLang::Zh, "VFX 幕后花絮", Some(2)), "VFX 幕后花絮");
        assert_eq!(normalize_season_label(UiLang::Zh, "OVA 剧场版", Some(0)), "OVA 剧场版");
        assert_eq!(normalize_season_label(UiLang::Zh, "Specials", Some(0)), "Specials");
        assert_eq!(normalize_season_label(UiLang::Zh, "Season Finale", Some(9)), "Season Finale");
    }
}
