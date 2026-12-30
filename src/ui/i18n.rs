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
}
