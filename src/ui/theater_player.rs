use crate::core::emby::{MediaSegment, PlaybackPlan};
use crate::core::event_bus::CoreEventBus;
use crate::core::mpv_engine::MpvStateSnapshot;
use crate::core::store::{PlayerSettings, PublicServerProfile};
use crate::core::stream_proxy::StreamProxyStats;
use crate::core::thumbnails::ThumbnailManager;
use crate::ui::danmaku_layer::{
    render_danmaku_canvas, render_danmaku_drawer_in_rect, DanmakuAction, DanmakuLayerState,
};
use crate::ui::glass_blur::paint_cover_ambient_glow;
use crate::ui::i18n::{tr, UiLang};
use crate::ui::route_switch_popover::{
    render_route_switch_popover, RouteSwitchAction, RouteSwitchState,
};
use crate::ui::seek_preview_popover::{render_seek_preview_popover, SeekPreviewState};
use crate::ui::texture_cache::{cover_uv_rect, TextureCache, TexturePriority};
use crate::ui::theme::{radii, typography, ThemeMode, ThemeTokens};
use crate::ui::video_controls_popover::{
    render_video_controls_popover_in_rect, VideoControlsAction, VideoControlsState,
};
use crate::ui::widgets::{
    badge_pill, cinepulse_switch, ease_out_cubic, frosted_glass_frame, hairline_separator,
    icon_circle_button, paint_icon, pill_button, primary_cta_button, primary_pill_button,
};
use egui::epaint::{CornerRadius, Mesh, Shape, Stroke, StrokeKind};
use egui::{
    Align, Align2, Area, Color32, CursorIcon, FontFamily, FontId, Frame, Id, Image, Key, Layout,
    Margin, Order, PointerButton, Popup, Pos2, ProgressBar, Rect, RichText, ScrollArea, Sense,
    Slider, Spinner, Ui, ViewportCommand, pos2, vec2,
};
use egui_phosphor::regular;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

const EPISODE_DRAWER_WIDTH: f32 = 320.0;
const EPISODE_DRAWER_POPOVER_GAP: f32 = 332.0;

const CINEMA_INK: Color32 = Color32::from_rgb(245, 245, 247); // #F5F5F7
const CINEMA_MUTED: Color32 = Color32::from_rgb(161, 161, 170); // #A1A1AA

#[inline]
fn cinema_glass_tint() -> Color32 {
    Color32::from_rgba_unmultiplied(18, 18, 22, 218)
}
#[inline]
fn cinema_pill_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(18, 18, 22, 218)
}
#[inline]
fn cinema_dock_btn_fill() -> Color32 {
    Color32::from_rgba_unmultiplied(36, 36, 42, 212)
}
#[inline]
fn cinema_dock_btn_hover() -> Color32 {
    Color32::from_rgba_unmultiplied(54, 54, 62, 236)
}
#[inline]
fn cinema_border() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 34)
}
#[inline]
fn cinema_border_strong() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 84)
}
#[inline]
fn cinema_specular_rim() -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, 36)
}
#[inline]
fn cinema_obs_tint() -> Color32 {
    Color32::from_rgba_unmultiplied(10, 10, 12, 218)
}

fn cinema_osd_tokens() -> ThemeTokens {
    let mut t = ThemeTokens::for_mode(ThemeMode::Dark);
    t.border = cinema_border();
    t.border_strong = cinema_border_strong();
    t.specular_rim = cinema_specular_rim();
    t.glass_strong_tint = cinema_glass_tint();
    t.text = CINEMA_INK;
    t.muted = CINEMA_MUTED;
    t
}

fn cinema_popover_tokens(on_opaque_canvas: bool) -> ThemeTokens {
    let mut t = cinema_osd_tokens();
    t.glass_strong_tint = Color32::from_rgba_unmultiplied(
        16,
        16,
        20,
        if on_opaque_canvas { 224 } else { 244 },
    );
    t.text = Color32::from_rgb(0xF5, 0xF5, 0xF7);
    t.muted = Color32::from_rgb(0xB4, 0xB4, 0xBC);
    t.tertiary = Color32::from_rgb(0x94, 0x94, 0x9E);
    t.surface_high = Color32::from_rgb(0x26, 0x26, 0x2B);
    t.border = Color32::from_rgb(0x36, 0x36, 0x3E);
    t
}

#[derive(Debug, Clone, Copy)]
struct AmbientColorAnim {
    current: [f32; 3],
    last_time: f64,
}

fn resolve_smooth_ambient_color(
    ctx: &egui::Context,
    state: &TheaterPlayerState,
    textures: &TextureCache,
) -> Option<Color32> {
    let target = textures.get_dominant_color_for_item(
        &state.server_id,
        &state.item_id,
        (!state.series_id.is_empty()).then_some(state.series_id.as_str()),
    )?;
    let target_rgb = [target.r() as f32, target.g() as f32, target.b() as f32];
    let now = ctx.input(|i| i.time);
    let anim_id = Id::unique("theater_ambient_rgb_anim");
    let prev = ctx.data(|d| d.get_temp::<AmbientColorAnim>(anim_id));
    let next = match prev {
        Some(mut a) => {
            let dt = (now - a.last_time).clamp(0.0, 0.1) as f32;
            let alpha = if dt > 0.0 {
                (1.0 - (-dt / 0.15).exp()).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let mut max_diff = 0.0_f32;
            for i in 0..3 {
                a.current[i] += (target_rgb[i] - a.current[i]) * alpha;
                max_diff = max_diff.max((target_rgb[i] - a.current[i]).abs());
            }
            if max_diff < 0.75 {
                a.current = target_rgb;
            } else {
                ctx.request_repaint();
            }
            a.last_time = now;
            a
        }
        None => AmbientColorAnim {
            current: target_rgb,
            last_time: now,
        },
    };
    ctx.data_mut(|d| d.insert_temp(anim_id, next));
    Some(Color32::from_rgb(
        next.current[0].round().clamp(0.0, 255.0) as u8,
        next.current[1].round().clamp(0.0, 255.0) as u8,
        next.current[2].round().clamp(0.0, 255.0) as u8,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TheaterPopover {
    #[default]
    None,
    VideoControls,
    DualSub,
    Chapters,
    AbLoop,
    Episodes,
    RouteSwitch,
    Speed,
    Audio,
}

#[derive(Debug, Clone)]
pub struct TheaterPlayerState {
    pub active: bool,
    pub server_id: String,
    pub item_id: String,
    pub title: String,
    pub subtitle: String,
    pub series_id: String,
    pub playback_plan: Option<PlaybackPlan>,
    pub mpv_state: MpvStateSnapshot,
    pub media_segments: Vec<MediaSegment>,
    pub skipped_segment_keys: HashSet<String>,
    pub episodes: Vec<Value>,
    pub episodes_drawer_open: bool,
    pub seasons: Vec<Value>,
    pub selected_season_id: Option<String>,
    pub pending_season_select: Option<String>,
    pub active_popover: TheaterPopover,
    pub show_stats: bool,
    pub always_on_top: bool,
    pub is_fullscreen: bool,
    pub is_pip: bool,
    pub last_mouse_move_instant: Instant,
    pub ab_a: Option<f64>,
    pub ab_b: Option<f64>,
    pub route_switch: RouteSwitchState,
    pub danmaku: DanmakuLayerState,
    pub seek_preview: SeekPreviewState,
    pub video_controls: VideoControlsState,
    pub server_ping_ms: Option<u64>,
    pub proxy_stats: Option<StreamProxyStats>,
    pub primary_sub_delay: f64,
    pub secondary_sub_delay: f64,
    pub intro_toast_text: Option<String>,
}

impl Default for TheaterPlayerState {
    fn default() -> Self {
        Self {
            active: false,
            server_id: String::new(),
            item_id: String::new(),
            title: String::new(),
            subtitle: String::new(),
            series_id: String::new(),
            playback_plan: None,
            mpv_state: MpvStateSnapshot::default(),
            media_segments: Vec::new(),
            skipped_segment_keys: HashSet::new(),
            episodes: Vec::new(),
            episodes_drawer_open: false,
            seasons: Vec::new(),
            selected_season_id: None,
            pending_season_select: None,
            active_popover: TheaterPopover::None,
            show_stats: false,
            always_on_top: false,
            is_fullscreen: false,
            is_pip: false,
            last_mouse_move_instant: Instant::now(),
            ab_a: None,
            ab_b: None,
            route_switch: RouteSwitchState::default(),
            danmaku: DanmakuLayerState::default(),
            seek_preview: SeekPreviewState::default(),
            video_controls: VideoControlsState::default(),
            server_ping_ms: None,
            proxy_stats: None,
            primary_sub_delay: 0.0,
            secondary_sub_delay: 0.0,
            intro_toast_text: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum TheaterAction {
    None,
    ExitPlayer,
    PlayPause,
    SeekTo(f64),
    SeekRelative(f64),
    SetVolume(f64),
    ToggleMute,
    SetSpeed(f64),
    SelectAudio(i64),
    SelectPrimarySub(i64),
    SelectSecondarySub(Option<i64>),
    SwapSubtitles,
    ToggleSecondarySub(bool),
    UpdateSubStyle,
    OpenSubtitleSearch,
    OpenOtherSources,
    OpenLocalMedia,
    SwitchEpisode(String),
    SkipIntroNow,
    RememberSeriesIntro(u32),
    ToggleFullscreen,
    TogglePip,
    ToggleAlwaysOnTop,
    TogglePopout,
    Screenshot,
    SetAbLoop(Option<f64>, Option<f64>),
    LaunchExternal(String),
    TestRoutes,
    SwitchRoute {
        server_id: String,
        url: String,
    },
    UpdatePlayerSettings(PlayerSettings),
    ApplyAnime4k(String),
    ApplyToneMapping(String),
    ApplyDeband(bool),
    ApplyHdrPassthrough(bool),
    ApplyEq {
        brightness: i32,
        contrast: i32,
        saturation: i32,
        gamma: i32,
    },
    ApplyGeometry {
        aspect: String,
        zoom: f64,
        rotate: i32,
    },
    ApplyPrimarySubStyle,
    Danmaku(DanmakuAction),
    MinimizeWindow,
    ToggleMaximizeWindow,
    CloseWindow,
}

#[derive(Debug, Clone)]
struct ParsedTrack {
    id: i64,
    #[allow(dead_code)]
    kind: String,
    title: String,
    lang: String,
    codec: String,
    selected: bool,
    external: bool,
    main_selection: Option<i64>,
}

#[derive(Debug, Clone)]
struct ParsedChapter {
    title: String,
    time: f64,
}

fn paint_osd_gradient(ui: &Ui, rect: Rect, top_color: Color32, bottom_color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top_color);
    mesh.colored_vertex(rect.right_top(), top_color);
    mesh.colored_vertex(rect.right_bottom(), bottom_color);
    mesh.colored_vertex(rect.left_bottom(), bottom_color);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(Shape::mesh(mesh));
}

fn short_video_codec(raw: &str) -> String {
    let head = raw
        .split(['/', '('])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_ascii_uppercase();
    if head.contains("H.264") || head.contains("H264") || head.contains("AVC") {
        "H.264".to_string()
    } else if head.contains("HEVC") || head.contains("H.265") || head.contains("H265") {
        "HEVC".to_string()
    } else if head.contains("AV1") {
        "AV1".to_string()
    } else if head.contains("VP9") {
        "VP9".to_string()
    } else {
        head.chars().take(12).collect()
    }
}

fn format_duration_compact(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "0:00".to_string();
    }
    let total = seconds.floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn format_network_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return "0 B/s".to_string();
    }
    if bytes_per_sec < 1024.0 {
        return format!("{} B/s", bytes_per_sec.round() as u64);
    }
    let kb = bytes_per_sec / 1024.0;
    if kb < 1024.0 {
        return if kb >= 100.0 {
            format!("{kb:.0} KB/s")
        } else {
            format!("{kb:.1} KB/s")
        };
    }
    let mb = kb / 1024.0;
    if mb >= 100.0 {
        format!("{mb:.0} MB/s")
    } else {
        format!("{mb:.1} MB/s")
    }
}

fn format_bytes_label(bytes: u64) -> String {
    if bytes == 0 {
        return String::new();
    }
    let gb = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    if gb >= 1.0 {
        format!("{gb:.2} GB")
    } else {
        let mb = bytes as f64 / (1024.0 * 1024.0);
        if mb >= 1.0 {
            format!("{mb:.0} MB")
        } else {
            format!("{:.0} KB", bytes as f64 / 1024.0)
        }
    }
}

fn parse_tracks(raw: &[Value]) -> (Vec<ParsedTrack>, Vec<ParsedTrack>) {
    let mut audio = Vec::new();
    let mut subs = Vec::new();
    for t in raw {
        let kind = t
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if kind != "audio" && kind != "sub" {
            continue;
        }
        let Some(id) = t.get("id").and_then(|v| v.as_i64()) else {
            continue;
        };
        let track = ParsedTrack {
            id,
            kind: kind.clone(),
            title: t
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            lang: t
                .get("lang")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            codec: t
                .get("codec")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            selected: t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false),
            external: t.get("external").and_then(|v| v.as_bool()).unwrap_or(false),
            main_selection: t.get("main-selection").and_then(|v| v.as_i64()),
        };
        if kind == "audio" {
            audio.push(track);
        } else {
            subs.push(track);
        }
    }
    (audio, subs)
}

fn parse_chapters(raw: &[Value], duration: f64) -> Vec<ParsedChapter> {
    let mut out = Vec::new();
    for ch in raw {
        let time = ch.get("time").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        if time.is_finite() && time >= 0.0 && time <= duration + 1.0 {
            let title = ch
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            out.push(ParsedChapter { title, time });
        }
    }
    out.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn is_intro_chapter_title(title: &str) -> bool {
    let low = title.to_ascii_lowercase();
    title.contains("片头")
        || low.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            matches!(w, "op" | "opening" | "intro")
        })
}

fn is_outro_chapter_title(title: &str) -> bool {
    let low = title.to_ascii_lowercase();
    title.contains("片尾")
        || low.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| {
            matches!(w, "ed" | "ending" | "outro" | "credits")
        })
}

fn detect_intro_range(
    media_segments: &[MediaSegment],
    chapters: &[ParsedChapter],
    duration: f64,
) -> Option<(f64, f64)> {
    if let Some(seg) = media_segments
        .iter()
        .find(|s| s.segment_type == "Intro" || s.segment_type == "Recap")
    {
        if seg.end_seconds > seg.start_seconds + 1.0 {
            return Some((seg.start_seconds.max(0.0), seg.end_seconds.min(duration)));
        }
    }
    for (i, ch) in chapters.iter().enumerate() {
        if is_intro_chapter_title(&ch.title) {
            let next_t = chapters.get(i + 1).map(|c| c.time).unwrap_or(duration);
            let end_s = if next_t > ch.time + 5.0 {
                next_t
            } else {
                ch.time + 90.0
            }
            .min(duration);
            if end_s > ch.time + 1.0 {
                return Some((ch.time.max(0.0), end_s));
            }
        }
    }
    None
}

fn detect_active_segments(
    media_segments: &[MediaSegment],
    chapters: &[ParsedChapter],
    time_pos: f64,
    duration: f64,
) -> (Option<MediaSegment>, Option<MediaSegment>) {
    let mut segs: Vec<MediaSegment> = media_segments.to_vec();
    let has_intro = segs
        .iter()
        .any(|s| s.segment_type == "Intro" || s.segment_type == "Recap");
    let has_outro = segs.iter().any(|s| s.segment_type == "Outro");

    if !has_intro || !has_outro {
        for (i, ch) in chapters.iter().enumerate() {
            let next_t = chapters.get(i + 1).map(|c| c.time).unwrap_or(duration);
            if !has_intro && is_intro_chapter_title(&ch.title) {
                let end_s = if next_t > ch.time + 5.0 {
                    next_t
                } else {
                    ch.time + 90.0
                }
                .min(duration);
                segs.push(MediaSegment {
                    id: format!("ch-intro-{i}"),
                    segment_type: "Intro".to_string(),
                    start_seconds: ch.time,
                    end_seconds: end_s,
                });
            } else if !has_outro && is_outro_chapter_title(&ch.title) {
                let end_s = if next_t > ch.time + 5.0 {
                    next_t
                } else {
                    duration
                }
                .min(duration);
                segs.push(MediaSegment {
                    id: format!("ch-outro-{i}"),
                    segment_type: "Outro".to_string(),
                    start_seconds: ch.time,
                    end_seconds: end_s,
                });
            }
        }
    }

    let intro = segs.iter().find(|s| {
        (s.segment_type == "Intro" || s.segment_type == "Recap")
            && time_pos >= (s.start_seconds - 0.5).max(0.0)
            && time_pos < s.end_seconds - 0.8
    });
    let outro = segs.iter().find(|s| {
        s.segment_type == "Outro"
            && time_pos >= (s.start_seconds - 0.5).max(0.0)
            && time_pos < s.end_seconds - 0.5
    });
    (intro.cloned(), outro.cloned())
}

fn current_episode_index(episodes: &[Value], item_id: &str) -> Option<usize> {
    if item_id.is_empty() {
        return None;
    }
    episodes
        .iter()
        .position(|ep| ep.get("Id").and_then(|v| v.as_str()) == Some(item_id))
}

fn build_stream_status_label(
    state: &TheaterPlayerState,
    settings: &PlayerSettings,
    lang: UiLang,
) -> String {
    let m = &state.mpv_state;
    let mut parts: Vec<String> = Vec::new();

    let res_tag = if m.video_width >= 3500 {
        Some("4K".to_string())
    } else if m.video_width >= 1800 {
        Some("1080P".to_string())
    } else if m.video_height > 0 {
        Some(format!("{}P", m.video_height))
    } else {
        None
    };

    let gamma_low = m.video_gamma.to_ascii_lowercase();
    let prim_low = m.video_primaries.to_ascii_lowercase();
    let hdr_tag = if gamma_low.contains("dolby") || gamma_low == "dovi" {
        Some("DV")
    } else if matches!(gamma_low.as_str(), "pq" | "hlg") || prim_low.contains("2020") {
        Some("HDR")
    } else {
        None
    };

    match (res_tag, hdr_tag) {
        (Some(r), Some(h)) => parts.push(format!("{r} {h}")),
        (Some(r), None) => parts.push(r),
        (None, Some(h)) => parts.push(h.to_string()),
        (None, None) => {
            if !m.video_codec.is_empty() {
                parts.push(short_video_codec(&m.video_codec));
            }
        }
    }

    if !m.hwdec_current.is_empty() {
        parts.push(format!(
            "{} ({})",
            tr(lang, "直接播放", "Direct Play"),
            m.hwdec_current.to_ascii_uppercase()
        ));
    } else {
        parts.push(tr(lang, "直接播放", "Direct Play").to_string());
    }

    if settings.anime4k_preset != "off" {
        parts.push("Anime4K".to_string());
    }

    if m.video_bitrate > 0.0 {
        parts.push(format!("{:.1} Mbps", m.video_bitrate / 1_000_000.0));
    } else if m.cache_speed > 0.0 {
        parts.push(format_network_speed(m.cache_speed));
    }

    parts.join(" · ")
}

fn title_has_codec_token(title: &str, codec_upper: &str) -> bool {
    if codec_upper.is_empty() {
        return true;
    }
    let upper = title.to_ascii_uppercase();
    let has_word = |needle: &str| {
        upper
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|w| w == needle)
    };
    if has_word(codec_upper) {
        return true;
    }
    if codec_upper == "SUBRIP" && has_word("SRT") {
        return true;
    }
    if matches!(codec_upper, "ASS" | "SSA") && (has_word("ASS") || has_word("SSA")) {
        return true;
    }
    if codec_upper == "HDMV_PGS_SUBTITLE" && has_word("PGS") {
        return true;
    }
    false
}

fn format_track_short(track: &ParsedTrack, fallback: &str) -> String {
    let base = if !track.title.trim().is_empty() {
        track.title.trim()
    } else if !track.lang.trim().is_empty() {
        track.lang.trim()
    } else {
        fallback
    };
    let codec_upper = track.codec.trim().to_ascii_uppercase();
    if title_has_codec_token(base, &codec_upper) {
        base.to_string()
    } else {
        format!("{base} {codec_upper}")
    }
}

fn build_meta_line(
    state: &TheaterPlayerState,
    server: Option<&PublicServerProfile>,
    audio_tracks: &[ParsedTrack],
    sub_tracks: &[ParsedTrack],
    active_primary_sid: Option<i64>,
    lang: UiLang,
) -> String {
    let mut segs: Vec<String> = Vec::new();
    if let Some(srv) = server {
        if !srv.name.trim().is_empty() {
            segs.push(srv.name.trim().to_string());
        }
    } else if !state.subtitle.trim().is_empty() {
        segs.push(state.subtitle.trim().to_string());
    }

    let selected_audio = audio_tracks
        .iter()
        .find(|t| t.selected)
        .or_else(|| audio_tracks.first());
    if let Some(aud) = selected_audio {
        segs.push(format!(
            "{}{}",
            tr(lang, "音轨：", "Audio: "),
            format_track_short(aud, tr(lang, "默认", "Default"))
        ));
    } else if !state.mpv_state.audio_codec.is_empty() {
        let ch = if state.mpv_state.audio_channels.is_empty() {
            String::new()
        } else {
            format!(" {}", state.mpv_state.audio_channels)
        };
        segs.push(format!(
            "{}{}{ch}",
            tr(lang, "音轨：", "Audio: "),
            state.mpv_state.audio_codec.to_ascii_uppercase()
        ));
    }

    let pri_sub = active_primary_sid.and_then(|id| sub_tracks.iter().find(|t| t.id == id));
    let sec_sub = state
        .mpv_state
        .secondary_sid
        .and_then(|id| sub_tracks.iter().find(|t| t.id == id));
    match (pri_sub, sec_sub) {
        (Some(p), Some(_)) => {
            segs.push(format!(
                "{}{} ({})",
                tr(lang, "字幕：", "Sub: "),
                format_track_short(p, tr(lang, "主字幕", "Primary")),
                tr(lang, "双语", "Dual")
            ));
        }
        (Some(p), None) => {
            segs.push(format!(
                "{}{}",
                tr(lang, "字幕：", "Sub: "),
                format_track_short(p, tr(lang, "字幕", "Subtitle"))
            ));
        }
        (None, Some(s)) => {
            segs.push(format!(
                "{}{}",
                tr(lang, "字幕：", "Sub: "),
                format_track_short(s, tr(lang, "次字幕", "Secondary"))
            ));
        }
        (None, None) => {
            if !sub_tracks.is_empty() {
                segs.push(tr(lang, "字幕：关闭", "Sub: Off").to_string());
            }
        }
    }

    if segs.is_empty() && !state.subtitle.trim().is_empty() {
        return state.subtitle.trim().to_string();
    }
    segs.join(" · ")
}

/// Compute `available_rect` for bottom-right / right-anchored popovers so they NEVER overlap the
/// `320px` right episode drawer when `episodes_drawer_open == true`.
pub fn compute_popover_available_rect(screen_rect: Rect, episodes_drawer_open: bool) -> Rect {
    if !episodes_drawer_open {
        return screen_rect;
    }
    let max_x = (screen_rect.max.x - EPISODE_DRAWER_POPOVER_GAP)
        .max(screen_rect.min.x + 280.0)
        .min(screen_rect.max.x);
    Rect::from_min_max(screen_rect.min, pos2(max_x, screen_rect.max.y))
}

fn compute_telemetry_hud_y(stage_rect: Rect, osd_visible: bool) -> f32 {
    if osd_visible {
        stage_rect.min.y + 72.0
    } else {
        stage_rect.min.y + 14.0
    }
}

fn compute_stats_panel_y(stage_rect: Rect, osd_visible: bool, embedded: bool) -> f32 {
    if embedded {
        if osd_visible {
            stage_rect.min.y + 114.0
        } else {
            stage_rect.min.y + 52.0
        }
    } else {
        stage_rect.min.y + 82.0
    }
}

fn compute_danmaku_canvas_rect(
    stage_rect: Rect,
    osd_visible: bool,
    embedded: bool,
    show_stats: bool,
    stats_panel_bottom: Option<f32>,
) -> Rect {
    let bot_reserve = if osd_visible { 116.0 } else { 36.0 };
    let max_y = (stage_rect.max.y - bot_reserve).max(stage_rect.min.y + 180.0);

    // `render_danmaku_canvas` places lane 0 at `rect.min.y + 62.0`.
    let min_y = if show_stats {
        let est_stats_bottom = stats_panel_bottom
            .unwrap_or_else(|| compute_stats_panel_y(stage_rect, osd_visible, embedded) + 182.0);
        (est_stats_bottom + 8.0).min((max_y - 140.0).max(stage_rect.min.y))
    } else if osd_visible {
        // Telemetry HUD ends ~100px and top-right toast ends ~104px -> lane 0 starts at ~112px.
        (stage_rect.min.y + 50.0).min((max_y - 140.0).max(stage_rect.min.y))
    } else {
        stage_rect.min.y
    };

    Rect::from_min_max(pos2(stage_rect.min.x, min_y), pos2(stage_rect.max.x, max_y))
}

pub fn handle_theater_hotkeys(
    ctx: &egui::Context,
    state: &mut TheaterPlayerState,
) -> Option<TheaterAction> {
    if !state.active {
        return None;
    }

    let esc_pressed = ctx.input(|i| i.key_pressed(Key::Escape));
    if esc_pressed {
        state.last_mouse_move_instant = Instant::now();
        if state.danmaku.drawer_open {
            state.danmaku.drawer_open = false;
            return Some(TheaterAction::Danmaku(DanmakuAction::CloseDrawer));
        }
        if state.active_popover != TheaterPopover::None
            || state.route_switch.open
            || state.video_controls.open
        {
            state.active_popover = TheaterPopover::None;
            state.route_switch.open = false;
            state.video_controls.open = false;
            return None;
        }
        if state.episodes_drawer_open {
            state.episodes_drawer_open = false;
            return None;
        }
        if state.is_fullscreen {
            return Some(TheaterAction::ToggleFullscreen);
        }
        if state.is_pip {
            return Some(TheaterAction::TogglePip);
        }
        ctx.data_mut(|d| d.remove::<f64>(Id::unique("theater_test_hover_fraction")));
        return Some(TheaterAction::ExitPlayer);
    }

    // Do not steal typing keys when an input box (e.g. Danmaku search) is focused
    if ctx.egui_wants_keyboard_input() {
        return None;
    }

    let cur_danmaku_enabled = ctx
        .data(|d| d.get_temp::<bool>(Id::unique("theater_danmaku_enabled_mirror")))
        .unwrap_or(true);

    let action = ctx.input(|i| {
        if i.key_pressed(Key::Space) {
            return Some(TheaterAction::PlayPause);
        }
        if i.key_pressed(Key::ArrowRight) {
            let step = if i.modifiers.shift { 30.0 } else { 5.0 };
            return Some(TheaterAction::SeekRelative(step));
        }
        if i.key_pressed(Key::ArrowLeft) {
            let step = if i.modifiers.shift { -30.0 } else { -5.0 };
            return Some(TheaterAction::SeekRelative(step));
        }
        if i.key_pressed(Key::ArrowUp) {
            let vol = (state.mpv_state.volume + 5.0).clamp(0.0, 130.0);
            state.mpv_state.volume = vol;
            return Some(TheaterAction::SetVolume(vol));
        }
        if i.key_pressed(Key::ArrowDown) {
            let vol = (state.mpv_state.volume - 5.0).clamp(0.0, 130.0);
            state.mpv_state.volume = vol;
            return Some(TheaterAction::SetVolume(vol));
        }
        if i.key_pressed(Key::F) {
            return Some(TheaterAction::ToggleFullscreen);
        }
        if i.key_pressed(Key::M) {
            return Some(TheaterAction::ToggleMute);
        }
        if i.key_pressed(Key::O) {
            return Some(TheaterAction::SkipIntroNow);
        }
        if i.key_pressed(Key::D) {
            return Some(TheaterAction::Danmaku(DanmakuAction::ToggleEnabled(
                !cur_danmaku_enabled,
            )));
        }
        if i.modifiers.command && i.key_pressed(Key::S) {
            return Some(TheaterAction::Screenshot);
        }
        None
    });

    if ctx.input(|i| i.key_pressed(Key::Tab)) {
        state.show_stats = !state.show_stats;
        state.last_mouse_move_instant = Instant::now();
    }

    if action.is_some() {
        state.last_mouse_move_instant = Instant::now();
    }

    action
}

fn osd_icon_button(
    ui: &mut Ui,
    cinema: &ThemeTokens,
    size: f32,
    glyph: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("osd_icon_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        let bg = if active {
            cinema_dock_btn_hover()
        } else {
            cinema_dock_btn_fill().lerp_to_gamma(cinema_dock_btn_hover(), hover_t)
        };
        let border = if active {
            cinema.primary
        } else {
            cinema_border().lerp_to_gamma(cinema_border_strong(), hover_t)
        };
        let fg = CINEMA_INK;
        ui.painter()
            .circle(rect.center(), size * 0.5, bg, Stroke::new(1.0, border));
        paint_icon(ui, rect.center(), glyph, size * 0.46, fg);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn osd_seek_step_button(
    ui: &mut Ui,
    _cinema: &ThemeTokens,
    size: f32,
    label: &str,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("osd_step_hover"),
        hovered,
        0.12,
    ));
    if ui.is_rect_visible(rect) {
        let bg = cinema_dock_btn_fill().lerp_to_gamma(cinema_dock_btn_hover(), hover_t);
        let border = cinema_border().lerp_to_gamma(cinema_border_strong(), hover_t);
        ui.painter()
            .circle(rect.center(), size * 0.5, bg, Stroke::new(1.0, border));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::new(10.5, FontFamily::Monospace),
            CINEMA_INK,
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn osd_pill_button(
    ui: &mut Ui,
    cinema: &ThemeTokens,
    glyph: Option<&str>,
    label: &str,
    active: bool,
    accent_icon: bool,
) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let icon_col = if accent_icon || active {
        cinema.primary
    } else {
        CINEMA_INK
    };
    if let Some(g) = glyph {
        job.append(
            g,
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(13.5),
                color: icon_col,
                ..Default::default()
            },
        );
        if !label.is_empty() {
            job.append(
                &format!("  {label}"),
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(12.5),
                    color: CINEMA_INK,
                    ..Default::default()
                },
            );
        }
    } else {
        job.append(
            label,
            0.0,
            egui::TextFormat {
                font_id: FontId::proportional(12.5),
                color: CINEMA_INK,
                ..Default::default()
            },
        );
    }

    let galley = ui.painter().layout_job(job);
    let pad_x = 12.0;
    let w = (galley.size().x + pad_x * 2.0).max(32.0);
    let h = (galley.size().y + 10.0).max(32.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let hovered = resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("osd_pill_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if active {
            cinema_dock_btn_hover()
        } else {
            cinema_pill_fill().lerp_to_gamma(cinema_dock_btn_hover(), hover_t)
        };
        let border = if active {
            cinema.primary
        } else {
            cinema_border().lerp_to_gamma(cinema_border_strong(), hover_t)
        };
        p.rect(
            rect,
            CornerRadius::same(16),
            bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let inset = 6.0_f32.min(rect.width() * 0.25);
        p.line_segment(
            [
                pos2(rect.min.x + inset, rect.min.y + 0.5),
                pos2(rect.max.x - inset, rect.min.y + 0.5),
            ],
            Stroke::new(1.0, cinema_specular_rim()),
        );
        let text_pos = pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        );
        p.galley(text_pos, galley, CINEMA_INK);
    }

    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn apply_osd_slider_visuals(ui: &mut Ui, tokens: &ThemeTokens) {
    let v = ui.visuals_mut();
    v.widgets.inactive.bg_fill = tokens.surface_highest;
    v.widgets.inactive.weak_bg_fill = tokens.surface_highest;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.5, tokens.primary);
    v.widgets.hovered.bg_fill = tokens.surface_highest;
    v.widgets.hovered.weak_bg_fill = tokens.surface_highest;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(2.0, tokens.primary);
    v.widgets.active.bg_fill = tokens.primary;
    v.widgets.active.weak_bg_fill = tokens.primary;
    v.widgets.active.bg_stroke = Stroke::new(1.0, tokens.primary);
    v.widgets.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);
    v.selection.bg_fill = tokens.primary;
    v.selection.stroke = Stroke::new(1.0, tokens.primary);
}

#[allow(clippy::too_many_arguments)]
pub fn render_theater_overlay(
    ui: &mut egui::Ui,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    server: Option<&PublicServerProfile>,
    state: &mut TheaterPlayerState,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    thumbnails: &Arc<ThumbnailManager>,
) -> TheaterAction {
    let mut action = TheaterAction::None;
    let ctx = ui.ctx().clone();
    let viewport = ui.max_rect();
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT;
    let cinema = cinema_osd_tokens();
    let ambient_color = resolve_smooth_ambient_color(&ctx, state, textures);

    // Compatibility bridge if any caller still toggles TheaterPopover::Episodes
    if state.active_popover == TheaterPopover::Episodes {
        state.episodes_drawer_open = true;
        state.active_popover = TheaterPopover::None;
    }

    // Sync danmaku enabled mirror for D hotkey
    ctx.data_mut(|d| {
        d.insert_temp(
            Id::unique("theater_danmaku_enabled_mirror"),
            settings.danmaku_enabled,
        );
    });

    // Wake OSD on pointer movement or click
    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
    let pointer_pressed = ctx.input(|i| i.pointer.any_pressed());
    let prev_pos = ctx.data(|d| d.get_temp::<Pos2>(Id::unique("theater_last_pointer_pos")));
    let moved = match (hover_pos, prev_pos) {
        (Some(cur), Some(prev)) => cur.distance(prev) > 1.5,
        (Some(_), None) => true,
        _ => false,
    };
    if let Some(cur) = hover_pos {
        ctx.data_mut(|d| d.insert_temp(Id::unique("theater_last_pointer_pos"), cur));
    }
    if moved || pointer_pressed {
        state.last_mouse_move_instant = Instant::now();
    }

    // Keep sub-popover flags synced with active_popover
    state.route_switch.open = state.active_popover == TheaterPopover::RouteSwitch;
    state.video_controls.open = state.active_popover == TheaterPopover::VideoControls;

    let scrub_id = Id::unique("theater_timeline_scrub_sec");
    let test_hover_id = Id::unique("theater_test_hover_fraction");
    let ext_menu_id = Id::unique("theater_ext_menu_open");
    let scrub_active = ctx.data(|d| d.get_temp::<f64>(scrub_id)).is_some();
    let test_hover_frac = ctx.data(|d| d.get_temp::<f64>(test_hover_id));
    let mut ext_menu_open = false;
    let ext_menu_was_open = ctx.data(|d| d.get_temp::<bool>(ext_menu_id)).unwrap_or(false);

    let osd_visible = state.mpv_state.pause
        || state.active_popover != TheaterPopover::None
        || state.danmaku.drawer_open
        || state.episodes_drawer_open
        || state.seek_preview.hover_time_sec.is_some()
        || test_hover_frac.is_some()
        || scrub_active
        || ext_menu_was_open
        || !state.mpv_state.embedded
        || state.last_mouse_move_instant.elapsed() < Duration::from_millis(3200);

    let osd_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_osd_vis"),
        osd_visible,
        0.16,
    ));
    let drawer_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_ep_drawer_t"),
        state.episodes_drawer_open,
        0.18,
    ));
    let ch_pop_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_pop_chapters_t"),
        state.active_popover == TheaterPopover::Chapters,
        0.14,
    ));
    let ab_pop_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_pop_ab_t"),
        state.active_popover == TheaterPopover::AbLoop,
        0.14,
    ));
    let sp_pop_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_pop_speed_t"),
        state.active_popover == TheaterPopover::Speed,
        0.14,
    ));
    let aud_pop_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_pop_audio_t"),
        state.active_popover == TheaterPopover::Audio,
        0.14,
    ));
    let dual_pop_t = ease_out_cubic(ctx.animate_bool_with_time(
        Id::unique("theater_pop_dualsub_t"),
        state.active_popover == TheaterPopover::DualSub,
        0.14,
    ));

    if !osd_visible && state.mpv_state.embedded {
        ctx.set_cursor_icon(CursorIcon::None);
    }

    // Continuous 60/120fps repaint while danmaku is scrolling/active, plus idle-hide timer wake
    if settings.danmaku_enabled && !state.mpv_state.pause && !state.danmaku.items.is_empty() {
        ctx.request_repaint();
    } else if osd_visible
        && state.mpv_state.embedded
        && !state.mpv_state.pause
        && state.active_popover == TheaterPopover::None
        && !state.danmaku.drawer_open
        && !state.episodes_drawer_open
    {
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    let drawer_w = EPISODE_DRAWER_WIDTH.min((viewport.width() * 0.45).max(240.0));
    let stage_rect = if state.episodes_drawer_open {
        Rect::from_min_max(
            viewport.min,
            pos2(
                (viewport.max.x - drawer_w).max(viewport.min.x + 300.0),
                viewport.max.y,
            ),
        )
    } else {
        viewport
    };
    let popover_available_rect = compute_popover_available_rect(viewport, state.episodes_drawer_open);

    let last_stats_rect_id = Id::unique("theater_last_stats_panel_rect");
    let prev_stats_bottom = if state.show_stats {
        ctx.data(|d| d.get_temp::<Rect>(last_stats_rect_id))
            .map(|r| r.max.y)
    } else {
        None
    };

    // 1. 60/120fps Danmaku Canvas across the embedded video stage (kept below OSD, HUD, toast & stats)
    if state.mpv_state.embedded {
        let danmaku_rect = compute_danmaku_canvas_rect(
            stage_rect,
            osd_visible,
            state.mpv_state.embedded,
            state.show_stats,
            prev_stats_bottom,
        );
        render_danmaku_canvas(
            ui.painter(),
            danmaku_rect,
            state.mpv_state.time_pos,
            settings,
            &state.danmaku,
        );
    }

    // 2. Background click-to-pause / double-click-to-fullscreen (covers middle region between OSDs)
    let top_bar_h = 68.0;
    let bot_bar_h = 110.0;
    let center_rect = Rect::from_min_max(
        pos2(stage_rect.min.x, stage_rect.min.y + top_bar_h),
        pos2(
            stage_rect.max.x,
            (stage_rect.max.y - bot_bar_h).max(stage_rect.min.y + top_bar_h + 20.0),
        ),
    );
    let bg_resp = ui.interact(
        center_rect,
        Id::unique("theater_center_surface_interact"),
        Sense::click(),
    );
    if bg_resp.double_clicked() {
        action = TheaterAction::ToggleFullscreen;
    } else if bg_resp.clicked() {
        if state.active_popover != TheaterPopover::None {
            state.active_popover = TheaterPopover::None;
        } else {
            action = TheaterAction::PlayPause;
        }
    }

    // Derived playback metrics
    let duration = state.mpv_state.duration.max(1.0);
    let (audio_tracks, sub_tracks) = parse_tracks(&state.mpv_state.track_list);
    let chapters = parse_chapters(&state.mpv_state.chapter_list, duration);
    let active_primary_sid = state.mpv_state.primary_sid.or_else(|| {
        sub_tracks
            .iter()
            .find(|t| {
                t.selected
                    && t.main_selection != Some(1)
                    && Some(t.id) != state.mpv_state.secondary_sid
            })
            .map(|t| t.id)
    });
    let effective_ab_a = state.ab_a.or(state.mpv_state.ab_loop_a);
    let effective_ab_b = state.ab_b.or(state.mpv_state.ab_loop_b);
    let ab_active = effective_ab_a.is_some() || effective_ab_b.is_some();
    let total_drops =
        state.mpv_state.frame_drop_count + state.mpv_state.decoder_frame_drop_count;
    let net_speed_label = format_network_speed(state.mpv_state.cache_speed);
    let cache_bytes_label = format_bytes_label(state.mpv_state.demuxer_cache_bytes);

    let ep_idx = current_episode_index(&state.episodes, &state.item_id);
    let has_prev_ep = ep_idx.map(|i| i > 0).unwrap_or(false);
    let has_next_ep = ep_idx
        .map(|i| i + 1 < state.episodes.len())
        .unwrap_or(false);

    // 3. Permanent Top-Left Telemetry HUD Pill (ALWAYS visible during embedded playback, dark cinema glass)
    if state.mpv_state.embedded {
        let hud_y = compute_telemetry_hud_y(stage_rect, osd_visible);
        Area::new(Id::unique("theater_permanent_telemetry_hud"))
            .order(Order::Middle)
            .interactable(false)
            .fixed_pos(pos2(stage_rect.min.x + 16.0, hud_y))
            .show(&ctx, |ui| {
                Frame::new()
                    .fill(cinema_obs_tint())
                    .stroke(Stroke::new(1.0, cinema_border()))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        let fps_str = if state.mpv_state.video_fps > 0.0 {
                            format!("{:.1}", state.mpv_state.video_fps)
                        } else {
                            "—".to_string()
                        };
                        let buf_str = if cache_bytes_label.is_empty() {
                            format!("{:.1}s", state.mpv_state.cache_duration)
                        } else {
                            format!("{:.1}s ({})", state.mpv_state.cache_duration, cache_bytes_label)
                        };
                        let ping_str = state
                            .server_ping_ms
                            .map(|ms| format!("{ms} ms"))
                            .unwrap_or_else(|| "—".to_string());
                        let hud_line = format!(
                            "FPS {fps_str}  |  {}: {net_speed_label}  |  {}: {buf_str}  |  {}: {total_drops}  |  {}: {ping_str}",
                            tr(lang, "网速", "Speed"),
                            tr(lang, "缓冲", "Buffer"),
                            tr(lang, "丢帧", "Drops"),
                            tr(lang, "延迟", "Ping"),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(hud_line)
                                    .size(11.0)
                                    .monospace()
                                    .color(CINEMA_INK),
                            )
                            .extend(),
                        );
                    });
            });
    }

    // 4. Buffering pill (center of stage) when embedded & buffering (dark cinema glass)
    if state.mpv_state.embedded && state.mpv_state.buffering {
        Area::new(Id::unique("theater_buffering_pill"))
            .order(Order::Middle)
            .interactable(false)
            .fixed_pos(pos2(
                stage_rect.center().x - 120.0,
                stage_rect.center().y - 20.0,
            ))
            .show(&ctx, |ui| {
                Frame::new()
                    .fill(cinema_obs_tint())
                    .stroke(Stroke::new(1.0, cinema_border()))
                    .corner_radius(CornerRadius::same(18))
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(Spinner::new().size(15.0).color(cinema.primary));
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {:.1}s",
                                    tr(lang, "正在缓冲 302 原画流", "Buffering Stream"),
                                    net_speed_label,
                                    state.mpv_state.cache_duration
                                ))
                                .size(12.0)
                                .color(CINEMA_INK),
                            );
                        });
                    });
            });
    }

    // 5. Popout Standalone MPV Mode Cover Ambient Glow + Center Card + Dual-Subtitle Readout
    if !state.mpv_state.embedded {
        paint_cover_ambient_glow(ui, viewport, ambient_color, tokens);
        let card_w = 420.0_f32.min((stage_rect.width() - 32.0).max(260.0));
        Area::new(Id::unique("theater_popout_remote_card"))
            .order(Order::Middle)
            .fixed_pos(pos2(
                stage_rect.center().x - card_w * 0.5,
                (stage_rect.center().y - 130.0).max(stage_rect.min.y + 88.0),
            ))
            .show(&ctx, |ui| {
                frosted_glass_frame(
                    ui,
                    tokens,
                    20.0,
                    Some(tokens.glass_strong_tint),
                    on_opaque_canvas,
                    |ui| {
                        Frame::new().inner_margin(Margin::same(22)).show(ui, |ui| {
                            ui.set_width((card_w - 44.0).max(200.0));
                            ui.vertical_centered(|ui| {
                                ui.spacing_mut().item_spacing.y = 10.0;
                                badge_pill(
                                    ui,
                                    tokens.active_bg,
                                    tokens.primary,
                                    tr(
                                        lang,
                                        "独立 MPV 原生窗口播放中",
                                        "Playing in Standalone MPV Window",
                                    ),
                                );
                                ui.label(
                                    RichText::new(&state.title)
                                        .size(15.0)
                                        .strong()
                                        .color(tokens.text),
                                );
                                if !state.subtitle.is_empty() {
                                    ui.label(
                                        RichText::new(&state.subtitle)
                                            .size(12.0)
                                            .color(tokens.muted),
                                    );
                                }
                                let stats_line = format!(
                                    "FPS {:.1} · {} · {:.1}s · {} {} · {}",
                                    state.mpv_state.video_fps,
                                    net_speed_label,
                                    state.mpv_state.cache_duration,
                                    tr(lang, "丢帧", "Drops"),
                                    total_drops,
                                    state
                                        .server_ping_ms
                                        .map(|m| format!("{m}ms"))
                                        .unwrap_or_else(|| "—".to_string())
                                );
                                ui.label(
                                    RichText::new(stats_line)
                                        .size(11.0)
                                        .monospace()
                                        .color(tokens.muted),
                                );

                                let frac =
                                    (state.mpv_state.time_pos / duration).clamp(0.0, 1.0) as f32;
                                ui.add(
                                    ProgressBar::new(frac)
                                        .desired_width((card_w - 60.0).max(180.0)),
                                );

                                if !state.mpv_state.secondary_sub_text.trim().is_empty()
                                    || !state.mpv_state.sub_text.trim().is_empty()
                                {
                                    Frame::new()
                                        .fill(tokens.well)
                                        .stroke(Stroke::new(1.0, tokens.border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            if !state
                                                .mpv_state
                                                .secondary_sub_text
                                                .trim()
                                                .is_empty()
                                            {
                                                ui.label(
                                                    RichText::new(
                                                        state.mpv_state.secondary_sub_text.trim(),
                                                    )
                                                    .size(11.5)
                                                    .color(tokens.primary),
                                                );
                                            }
                                            if !state.mpv_state.sub_text.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(state.mpv_state.sub_text.trim())
                                                        .size(13.0)
                                                        .strong()
                                                        .color(tokens.text),
                                                );
                                            }
                                        });
                                }

                                if primary_cta_button(
                                    ui,
                                    tokens,
                                    Some(regular::ARROW_SQUARE_IN),
                                    tr(lang, "切回窗口内嵌模式", "Switch Back to Embedded Player"),
                                )
                                .clicked()
                                {
                                    action = TheaterAction::TogglePopout;
                                }
                            });
                        });
                    },
                );
            });
    }

    // 6. Optional Nerd Stats Panel (Tab, dark cinema glass)
    if state.show_stats {
        let stats_y = compute_stats_panel_y(stage_rect, osd_visible, state.mpv_state.embedded);
        let stats_area = Area::new(Id::unique("theater_nerd_stats_panel"))
            .order(Order::Middle)
            .fixed_pos(pos2(stage_rect.min.x + 16.0, stats_y))
            .show(&ctx, |ui| {
                Frame::new()
                    .fill(cinema_obs_tint())
                    .stroke(Stroke::new(1.0, cinema_border()))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(326.0);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr(
                                    lang,
                                    "MPV 实时硬解遥测 (Tab)",
                                    "MPV Live Telemetry (Tab)",
                                ))
                                .size(12.0)
                                .strong()
                                .color(CINEMA_INK),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                badge_pill(
                                    ui,
                                    cinema.active_bg,
                                    CINEMA_INK,
                                    if settings.hdr_passthrough {
                                        tr(lang, "HDR 直通", "HDR Passthrough")
                                    } else {
                                        "HDR -> SDR"
                                    },
                                );
                            });
                        });

                        let m = &state.mpv_state;
                        let lines = [
                            format!(
                                "{}: {}x{} · {} @ {:.2} fps",
                                tr(lang, "视频", "Video"),
                                m.video_width,
                                m.video_height,
                                if m.video_codec.is_empty() { "-" } else { &m.video_codec },
                                m.video_fps
                            ),
                            format!(
                                "{}: {} · {}: {} / {}",
                                tr(lang, "硬解", "HWDec"),
                                if m.hwdec_current.is_empty() { "soft" } else { &m.hwdec_current },
                                tr(lang, "色彩", "Color"),
                                if m.video_primaries.is_empty() { "-" } else { &m.video_primaries },
                                if m.video_gamma.is_empty() { "-" } else { &m.video_gamma }
                            ),
                            format!(
                                "{}: {} ({}) · {} kbps",
                                tr(lang, "音频", "Audio"),
                                if m.audio_codec.is_empty() { "-" } else { &m.audio_codec },
                                if m.audio_channels.is_empty() { "-" } else { &m.audio_channels },
                                (m.audio_bitrate / 1000.0).round() as u64
                            ),
                            format!(
                                "{}: {} · {}: {:.1}s{} · {}: {} / {}",
                                tr(lang, "网速", "Speed"),
                                net_speed_label,
                                tr(lang, "缓冲", "Buffer"),
                                m.cache_duration,
                                if cache_bytes_label.is_empty() {
                                    String::new()
                                } else {
                                    format!(" ({cache_bytes_label})")
                                },
                                tr(lang, "丢帧", "Drops"),
                                m.frame_drop_count,
                                m.decoder_frame_drop_count
                            ),
                            format!(
                                "{}: Pri {:?} · Sec {:?} ({})",
                                tr(lang, "双字幕", "Dual Sub"),
                                active_primary_sid,
                                m.secondary_sid,
                                settings.secondary_sub_ass_override
                            ),
                            format!(
                                "{}: Pri {:.1}s · Sec {:.1}s · Audio {:.1}s",
                                tr(lang, "同步", "Sync"),
                                m.sub_delay,
                                m.secondary_sub_delay,
                                m.audio_delay
                            ),
                            format!(
                                "{}: {} · {} · Zoom {:.2}",
                                tr(lang, "画质", "Video"),
                                settings.anime4k_preset,
                                settings.tone_mapping,
                                settings.video_zoom
                            ),
                        ];
                        for l in lines {
                            ui.label(
                                RichText::new(l)
                                    .size(10.5)
                                    .monospace()
                                    .color(CINEMA_INK.gamma_multiply(0.88)),
                            );
                        }
                        if let Some(ref ps) = state.proxy_stats {
                            ui.label(
                                RichText::new(format!(
                                    "Proxy: {} · {}x workers ({}) · {}",
                                    ps.origin_mode,
                                    ps.effective_concurrency,
                                    ps.active_workers,
                                    format_bytes_label(ps.buffered_bytes)
                                ))
                                .size(10.5)
                                .monospace()
                                .color(cinema.primary),
                            );
                        }
                    });
            });
        ctx.data_mut(|d| {
            d.insert_temp(last_stats_rect_id, stats_area.response.rect);
        });
    } else {
        ctx.data_mut(|d| d.remove::<Rect>(last_stats_rect_id));
    }

    // 7. Skip Intro / Skip Outro Floating Pill (dark cinema frosted glass + monochrome primary CTA)
    let (intro_seg, outro_seg) = detect_active_segments(
        &state.media_segments,
        &chapters,
        state.mpv_state.time_pos,
        duration,
    );
    if intro_seg.is_some() || outro_seg.is_some() || state.intro_toast_text.is_some() {
        let pill_bottom_y = if osd_visible {
            stage_rect.max.y - bot_bar_h - 14.0
        } else {
            stage_rect.max.y - 24.0
        };
        Area::new(Id::unique("theater_skip_segment_pill"))
            .order(Order::Middle)
            .fixed_pos(pos2(
                stage_rect.min.x + 24.0,
                (pill_bottom_y - 44.0).max(stage_rect.min.y + 80.0),
            ))
            .show(&ctx, |ui| {
                frosted_glass_frame(
                    ui,
                    &cinema,
                    22.0,
                    Some(cinema_glass_tint()),
                    on_opaque_canvas,
                    |ui| {
                        Frame::NONE
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if let Some(ref toast_msg) = state.intro_toast_text {
                                        ui.label(
                                            RichText::new(toast_msg)
                                                .size(12.0)
                                                .color(CINEMA_INK),
                                        );
                                    }
                                    if let Some(ref intro) = intro_seg {
                                        if primary_pill_button(
                                            ui,
                                            &cinema,
                                            Some(regular::FAST_FORWARD),
                                            &format!(
                                                "{} · {}",
                                                tr(lang, "跳过片头", "Skip Intro"),
                                                format_duration_compact(intro.end_seconds)
                                            ),
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::SkipIntroNow;
                                        }
                                        if osd_pill_button(
                                            ui,
                                            &cinema,
                                            Some(regular::BOOKMARK),
                                            tr(lang, "记住本剧片头", "Remember Intro"),
                                            false,
                                            true,
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::RememberSeriesIntro(
                                                intro.end_seconds.round().max(15.0) as u32,
                                            );
                                        }
                                    } else if let Some(ref outro) = outro_seg {
                                        let next_id = ep_idx
                                            .and_then(|i| state.episodes.get(i + 1))
                                            .and_then(|ep| ep.get("Id"))
                                            .and_then(|v| v.as_str())
                                            .map(str::to_string);
                                        let lbl = if next_id.is_some()
                                            && outro.end_seconds >= duration - 8.0
                                        {
                                            tr(
                                                lang,
                                                "跳过片尾 · 下一集",
                                                "Skip Outro · Next Episode",
                                            )
                                            .to_string()
                                        } else {
                                            format!(
                                                "{} · {}",
                                                tr(lang, "跳过片尾", "Skip Outro"),
                                                format_duration_compact(outro.end_seconds)
                                            )
                                        };
                                        if primary_pill_button(
                                            ui,
                                            &cinema,
                                            Some(regular::SKIP_FORWARD),
                                            &lbl,
                                        )
                                        .clicked()
                                        {
                                            if let Some(nid) = next_id {
                                                if outro.end_seconds >= duration - 8.0 {
                                                    action = TheaterAction::SwitchEpisode(nid);
                                                } else {
                                                    action = TheaterAction::SeekTo(outro.end_seconds);
                                                }
                                            } else {
                                                action = TheaterAction::SeekTo(outro.end_seconds);
                                            }
                                        }
                                    }
                                });
                            });
                    },
                );
            });
    }

    // 8. Top & Bottom Dark Cinema Frosted OSD Bars (inside stage_rect, smoothed by osd_t)
    if osd_t > 0.01 {
        let edge_tint = if state.mpv_state.embedded {
            ambient_color.map(|c| {
                Color32::from_rgba_unmultiplied(
                    c.r(),
                    c.g(),
                    c.b(),
                    (14.0 * osd_t).round().clamp(0.0, 14.0) as u8, // <= 0.055 alpha
                )
            })
        } else {
            None
        };

        // --- TOP OSD ---
        Area::new(Id::unique("theater_top_osd"))
            .order(Order::Middle)
            .interactable(osd_visible)
            .fixed_pos(stage_rect.min)
            .show(&ctx, |ui| {
                ui.set_opacity(osd_t);
                let bar_w = stage_rect.width();
                let bar_rect = Rect::from_min_size(stage_rect.min, vec2(bar_w, top_bar_h));
                let grad_rect = Rect::from_min_size(stage_rect.min, vec2(bar_w, top_bar_h + 36.0));
                paint_osd_gradient(
                    ui,
                    grad_rect,
                    Color32::from_rgba_unmultiplied(10, 10, 12, 236),
                    Color32::TRANSPARENT,
                );
                if let Some(et) = edge_tint {
                    paint_osd_gradient(ui, grad_rect, et, Color32::TRANSPARENT);
                }
                if !state.is_fullscreen && osd_visible {
                    let drag_resp = ui.interact(
                        bar_rect,
                        Id::unique("theater_top_osd_drag"),
                        Sense::click_and_drag(),
                    );
                    if drag_resp.drag_started_by(PointerButton::Primary) {
                        ctx.send_viewport_cmd_to(
                            egui::ViewportId::ROOT,
                            ViewportCommand::StartDrag,
                        );
                    }
                    if drag_resp.double_clicked() {
                        action = TheaterAction::ToggleMaximizeWindow;
                    }
                }

                let compact_top = bar_w < 1360.0;
                let medium_compact_top = bar_w < 1040.0;
                let ultra_compact_top = bar_w < 840.0;
                let bar_inner_rect = Rect::from_min_max(
                    pos2(stage_rect.min.x + 16.0, stage_rect.min.y + 10.0),
                    pos2(
                        (stage_rect.max.x - 16.0).max(stage_rect.min.x + 260.0),
                        stage_rect.min.y + top_bar_h - 4.0,
                    ),
                );
                let _ = ui.allocate_rect(
                    Rect::from_min_size(stage_rect.min, vec2(bar_w, top_bar_h)),
                    Sense::hover(),
                );

                // Step 1: Render `< 返回` pill on far left
                let mut back_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(bar_inner_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                let back_resp = osd_pill_button(
                    &mut back_ui,
                    &cinema,
                    Some(regular::ARROW_LEFT),
                    tr(lang, "返回", "Back"),
                    false,
                    false,
                );
                if back_resp.clicked() {
                    action = TheaterAction::ExitPlayer;
                }
                let back_right_x = back_resp.rect.max.x;

                // Step 2: Render right-aligned controls first and measure their exact leftmost X
                let right_avail_rect = Rect::from_min_max(
                    pos2((back_right_x + 10.0).min(bar_inner_rect.max.x - 40.0), bar_inner_rect.min.y),
                    bar_inner_rect.max,
                );
                let mut right_min_x = bar_inner_rect.max.x;
                let mut track_right = |resp: &egui::Response| {
                    right_min_x = right_min_x.min(resp.rect.min.x);
                };

                {
                    let mut right_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(right_avail_rect)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    right_ui.set_clip_rect(right_avail_rect);
                    right_ui.spacing_mut().item_spacing.x = 6.0;

                    // Frameless window controls (— □ ×) when non-fullscreen
                    if !state.is_fullscreen {
                        let r_close = osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            28.0,
                            regular::X,
                            false,
                            tr(lang, "关闭窗口", "Close Window"),
                        );
                        track_right(&r_close);
                        if r_close.clicked() {
                            action = TheaterAction::CloseWindow;
                        }
                        let r_max = osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            28.0,
                            regular::SQUARE,
                            false,
                            tr(lang, "最大化 / 还原", "Maximize / Restore"),
                        );
                        track_right(&r_max);
                        if r_max.clicked() {
                            action = TheaterAction::ToggleMaximizeWindow;
                        }
                        let r_min = osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            28.0,
                            regular::MINUS,
                            false,
                            tr(lang, "最小化", "Minimize"),
                        );
                        track_right(&r_min);
                        if r_min.clicked() {
                            action = TheaterAction::MinimizeWindow;
                        }
                    }

                    // 剧集列表 Drawer Toggle
                    let ep_drawer_btn = if ultra_compact_top {
                        osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            30.0,
                            regular::FILM_SLATE,
                            state.episodes_drawer_open,
                            tr(lang, "剧集列表", "Episode Drawer"),
                        )
                    } else {
                        osd_pill_button(
                            &mut right_ui,
                            &cinema,
                            Some(regular::FILM_SLATE),
                            tr(lang, "剧集列表", "Episodes"),
                            state.episodes_drawer_open,
                            state.episodes_drawer_open,
                        )
                    };
                    track_right(&ep_drawer_btn);
                    if ep_drawer_btn.clicked() {
                        state.episodes_drawer_open = !state.episodes_drawer_open;
                    }

                    // Pop Out / Embed
                    let popout_tip = if state.mpv_state.embedded {
                        tr(lang, "独立窗口播放", "Pop Out MPV Window")
                    } else {
                        tr(lang, "切回窗口内嵌", "Switch Back to Embedded")
                    };
                    let popout_glyph = if state.mpv_state.embedded {
                        regular::ARROW_SQUARE_OUT
                    } else {
                        regular::ARROW_SQUARE_IN
                    };
                    let popout_resp = if compact_top {
                        osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            30.0,
                            popout_glyph,
                            !state.mpv_state.embedded,
                            popout_tip,
                        )
                    } else {
                        let lbl = if state.mpv_state.embedded {
                            tr(lang, "独立窗口", "Pop Out")
                        } else {
                            tr(lang, "切回内嵌", "Embed")
                        };
                        osd_pill_button(
                            &mut right_ui,
                            &cinema,
                            Some(popout_glyph),
                            lbl,
                            false,
                            false,
                        )
                    };
                    track_right(&popout_resp);
                    if popout_resp.clicked() {
                        action = TheaterAction::TogglePopout;
                    }

                    // External Player Menu
                    let ext_btn = if compact_top {
                        osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            30.0,
                            regular::MONITOR_PLAY,
                            false,
                            tr(lang, "外部播放器", "External Player"),
                        )
                    } else {
                        osd_pill_button(
                            &mut right_ui,
                            &cinema,
                            Some(regular::MONITOR_PLAY),
                            tr(lang, "外部", "External"),
                            false,
                            false,
                        )
                    };
                    track_right(&ext_btn);
                    let ext_popup = Popup::menu(&ext_btn).show(|ui| {
                        ui.set_min_width(176.0);
                        if ui
                            .button(tr(
                                lang,
                                "PotPlayer（带进度续播）",
                                "PotPlayer (Resume)",
                            ))
                            .clicked()
                        {
                            action = TheaterAction::LaunchExternal("potplayer".into());
                            ui.close();
                        }
                        if ui
                            .button(tr(lang, "系统 MPV", "External MPV"))
                            .clicked()
                        {
                            action = TheaterAction::LaunchExternal("mpv".into());
                            ui.close();
                        }
                        if ui
                            .button(tr(lang, "VLC 播放器", "VLC Media Player"))
                            .clicked()
                        {
                            action = TheaterAction::LaunchExternal("vlc".into());
                            ui.close();
                        }
                    });
                    if ext_popup.is_some() {
                        ext_menu_open = true;
                    }

                    // PiP (440x248)
                    let pip_resp = osd_icon_button(
                        &mut right_ui,
                        &cinema,
                        30.0,
                        regular::PICTURE_IN_PICTURE,
                        state.is_pip,
                        tr(lang, "迷你画中画 (440x248)", "Mini PiP (440x248)"),
                    );
                    track_right(&pip_resp);
                    if pip_resp.clicked() {
                        action = TheaterAction::TogglePip;
                    }

                    // Always on top / Pin
                    let pin_glyph = if state.always_on_top {
                        regular::PUSH_PIN
                    } else {
                        regular::PUSH_PIN_SLASH
                    };
                    let pin_resp = osd_icon_button(
                        &mut right_ui,
                        &cinema,
                        30.0,
                        pin_glyph,
                        state.always_on_top,
                        tr(lang, "窗口置顶", "Always on Top"),
                    );
                    track_right(&pin_resp);
                    if pin_resp.clicked() {
                        action = TheaterAction::ToggleAlwaysOnTop;
                    }

                    // Nerd Stats (Tab)
                    let stats_resp = osd_icon_button(
                        &mut right_ui,
                        &cinema,
                        30.0,
                        regular::ACTIVITY,
                        state.show_stats,
                        tr(lang, "实时硬解遥测 (Tab)", "Live Telemetry (Tab)"),
                    );
                    track_right(&stats_resp);
                    if stats_resp.clicked() {
                        state.show_stats = !state.show_stats;
                    }

                    // Danmaku toggle / drawer
                    let dm_active = settings.danmaku_enabled || state.danmaku.drawer_open;
                    let dm_tip = if state.danmaku.items.is_empty() {
                        tr(lang, "弹幕设置与搜索", "Danmaku & Filters").to_string()
                    } else {
                        format!(
                            "{} ({})",
                            tr(lang, "弹幕设置与搜索", "Danmaku & Filters"),
                            state.danmaku.items.len()
                        )
                    };
                    let dm_btn = if medium_compact_top {
                        osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            30.0,
                            regular::CHAT_TEARDROP_TEXT,
                            dm_active,
                            &dm_tip,
                        )
                    } else {
                        let dm_lbl = if state.danmaku.items.is_empty() {
                            tr(lang, "弹幕", "Danmaku").to_string()
                        } else {
                            format!(
                                "{} ({})",
                                tr(lang, "弹幕", "Danmaku"),
                                state.danmaku.items.len()
                            )
                        };
                        osd_pill_button(
                            &mut right_ui,
                            &cinema,
                            Some(regular::CHAT_TEARDROP_TEXT),
                            &dm_lbl,
                            dm_active,
                            dm_active,
                        )
                    };
                    track_right(&dm_btn);
                    if dm_btn.clicked() {
                        state.danmaku.drawer_open = !state.danmaku.drawer_open;
                    }

                    // Other Sources
                    let src_resp = if compact_top {
                        osd_icon_button(
                            &mut right_ui,
                            &cinema,
                            30.0,
                            regular::GLOBE,
                            false,
                            tr(lang, "其他服务器片源", "Other Sources"),
                        )
                    } else {
                        osd_pill_button(
                            &mut right_ui,
                            &cinema,
                            Some(regular::GLOBE),
                            tr(lang, "换源", "Sources"),
                            false,
                            false,
                        )
                    };
                    track_right(&src_resp);
                    if src_resp.clicked() {
                        action = TheaterAction::OpenOtherSources;
                    }

                    // Local media shortcut
                    let local_resp = osd_icon_button(
                        &mut right_ui,
                        &cinema,
                        30.0,
                        regular::FILM_STRIP,
                        false,
                        tr(lang, "打开本地 / 原盘", "Open Local / Disc"),
                    );
                    track_right(&local_resp);
                    if local_resp.clicked() {
                        action = TheaterAction::OpenLocalMedia;
                    }

                    // Route Switch trigger (if server present)
                    if let Some(srv) = server {
                        let route_btn = if ultra_compact_top {
                            osd_icon_button(
                                &mut right_ui,
                                &cinema,
                                30.0,
                                regular::WIFI_HIGH,
                                state.active_popover == TheaterPopover::RouteSwitch,
                                &srv.name,
                            )
                        } else {
                            let short_srv: String = srv.name.chars().take(10).collect();
                            let ping_txt = state
                                .server_ping_ms
                                .map(|m| {
                                    if compact_top {
                                        format!("{m}ms")
                                    } else {
                                        format!("{short_srv} · {m}ms")
                                    }
                                })
                                .unwrap_or(short_srv);
                            osd_pill_button(
                                &mut right_ui,
                                &cinema,
                                Some(regular::WIFI_HIGH),
                                &ping_txt,
                                state.active_popover == TheaterPopover::RouteSwitch,
                                false,
                            )
                            .on_hover_text(&srv.name)
                        };
                        track_right(&route_btn);
                        ctx.data_mut(|d| {
                            d.insert_temp(
                                Id::unique("theater_anchor_route"),
                                pos2(
                                    route_btn.rect.max.x - 336.0,
                                    route_btn.rect.max.y + 6.0,
                                ),
                            );
                        });
                        if route_btn.clicked() {
                            state.active_popover =
                                if state.active_popover == TheaterPopover::RouteSwitch {
                                    TheaterPopover::None
                                } else {
                                    TheaterPopover::RouteSwitch
                                };
                        }
                    }
                }

                // Step 3: Strictly bound left Title + Stream Pill + Meta Line within [back_right_x + 12, right_min_x - 16]
                let left_max_x = (right_min_x - 16.0).max(back_right_x + 48.0);
                let left_info_rect = Rect::from_min_max(
                    pos2(back_right_x + 12.0, bar_inner_rect.min.y),
                    pos2(left_max_x, bar_inner_rect.max.y),
                );
                if left_info_rect.width() >= 48.0 {
                    let mut left_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(left_info_rect)
                            .layout(Layout::top_down(Align::Min)),
                    );
                    left_ui.set_clip_rect(left_info_rect);
                    left_ui.spacing_mut().item_spacing.y = 3.0;
                    let left_w = left_info_rect.width();

                    // Row 1: Title + Stream Status Pill (flex/truncated, zero overlap)
                    let row1_rect = Rect::from_min_size(
                        left_info_rect.min,
                        vec2(left_w, 24.0),
                    );
                    let mut row1_ui = left_ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(row1_rect)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    row1_ui.set_clip_rect(row1_rect);
                    row1_ui.spacing_mut().item_spacing.x = 8.0;

                    let show_stream_pill = !ultra_compact_top && left_w >= 180.0;
                    let title_cap_w = if show_stream_pill {
                        (left_w * 0.48).clamp(84.0, 290.0)
                    } else {
                        left_w
                    };

                    let title_rect_box = Rect::from_min_size(row1_rect.min, vec2(title_cap_w, 22.0));
                    let mut title_ui = row1_ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(title_rect_box)
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    title_ui.set_clip_rect(title_rect_box);
                    let title_resp = title_ui.add(
                        egui::Label::new(
                            RichText::new(&state.title)
                                .size(15.5)
                                .strong()
                                .color(CINEMA_INK),
                        )
                        .truncate()
                        .selectable(false),
                    );
                    let used_title_w = title_resp.rect.width().min(title_cap_w);
                    let _ = row1_ui.allocate_exact_size(vec2(used_title_w, 22.0), Sense::hover());

                    if show_stream_pill {
                        let rem_for_pill = (row1_rect.max.x - row1_ui.cursor().min.x).max(0.0);
                        if rem_for_pill >= 72.0 {
                            let stream_label = build_stream_status_label(state, settings, lang);
                            let pill_max_w = rem_for_pill.min(280.0);
                            let pill_box = Rect::from_min_size(
                                row1_ui.cursor().min,
                                vec2(pill_max_w, 22.0),
                            );
                            let mut pill_ui = row1_ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(pill_box)
                                    .layout(Layout::left_to_right(Align::Center)),
                            );
                            pill_ui.set_clip_rect(pill_box);
                            Frame::new()
                                .fill(cinema_pill_fill())
                                .stroke(Stroke::new(1.0, cinema_border()))
                                .corner_radius(CornerRadius::same(radii::SM as u8))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(&mut pill_ui, |ui| {
                                    ui.set_max_width((pill_max_w - 18.0).max(40.0));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let (dot_r, _) = ui.allocate_exact_size(
                                            vec2(6.0, 6.0),
                                            Sense::hover(),
                                        );
                                        ui.painter().circle_filled(
                                            dot_r.center(),
                                            3.0,
                                            cinema.secondary,
                                        );
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(stream_label)
                                                    .font(FontId::new(
                                                        11.5,
                                                        FontFamily::Monospace,
                                                    ))
                                                    .strong()
                                                    .color(cinema.secondary),
                                            )
                                            .truncate()
                                            .selectable(false),
                                        );
                                    });
                                });
                            let _ = row1_ui.allocate_exact_size(vec2(pill_max_w, 22.0), Sense::hover());
                        }
                    }

                    if ab_active {
                        let rem_ab = (row1_rect.max.x - row1_ui.cursor().min.x).max(0.0);
                        if rem_ab >= 68.0 {
                            let a_s = effective_ab_a
                                .map(format_duration_compact)
                                .unwrap_or_else(|| "?".to_string());
                            let b_s = effective_ab_b
                                .map(format_duration_compact)
                                .unwrap_or_else(|| "?".to_string());
                            badge_pill(
                                &mut row1_ui,
                                cinema.active_bg,
                                CINEMA_INK,
                                &format!("A-B {a_s}->{b_s}"),
                            );
                        }
                    }

                    // Advance vertical cursor past Row 1
                    let _ = left_ui.allocate_exact_size(vec2(left_w, 24.0), Sense::hover());

                    // Row 2: Audio/Subtitle meta line cleanly truncated inside left_w
                    let meta_line = build_meta_line(
                        state,
                        server,
                        &audio_tracks,
                        &sub_tracks,
                        active_primary_sid,
                        lang,
                    );
                    if !meta_line.is_empty() {
                        let row2_rect = Rect::from_min_size(
                            pos2(left_info_rect.min.x, left_info_rect.min.y + 27.0),
                            vec2(left_w, 18.0),
                        );
                        let mut row2_ui = left_ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(row2_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        row2_ui.set_clip_rect(row2_rect);
                        row2_ui.add(
                            egui::Label::new(
                                RichText::new(meta_line)
                                    .size(12.0)
                                    .color(CINEMA_MUTED),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    }
                }
            });

        // --- BOTTOM FLOATING FROSTED DOCK (16px horizontal inset, 12px bottom inset, 18px radius) ---
        let dock_h_id = Id::unique("theater_bottom_dock_h");
        let dock_h = ctx.data(|d| d.get_temp::<f32>(dock_h_id)).unwrap_or(92.0);
        let dock_x = stage_rect.min.x + 16.0;
        let dock_w = (stage_rect.width() - 32.0).max(240.0);
        let dock_y = (stage_rect.max.y - 12.0 - dock_h).max(stage_rect.min.y);
        let dock_pos = pos2(dock_x, dock_y);

        let bot_grad_rect = Rect::from_min_max(
            pos2(stage_rect.min.x, (dock_y - 42.0).max(stage_rect.min.y)),
            pos2(stage_rect.max.x, stage_rect.max.y),
        );
        paint_osd_gradient(
            ui,
            bot_grad_rect,
            Color32::TRANSPARENT,
            Color32::from_rgba_unmultiplied(10, 10, 12, (148.0 * osd_t).round() as u8),
        );
        if let Some(et) = edge_tint {
            paint_osd_gradient(ui, bot_grad_rect, Color32::TRANSPARENT, et);
        }

        let dock_area = Area::new(Id::unique("theater_bottom_osd"))
            .order(Order::Middle)
            .interactable(osd_visible)
            .fixed_pos(dock_pos)
            .show(&ctx, |ui| {
                ui.set_opacity(osd_t);
                let bar_w = dock_w;
                frosted_glass_frame(
                    ui,
                    &cinema,
                    18.0,
                    Some(cinema_glass_tint()),
                    on_opaque_canvas && osd_t >= 0.99,
                    |ui| {
                        Frame::NONE
                            .inner_margin(Margin::symmetric(16, 10))
                            .show(ui, |ui| {
                                ui.set_width((bar_w - 32.0).max(208.0));
                                ui.spacing_mut().item_spacing.y = 8.0;
                                apply_osd_slider_visuals(ui, &cinema);

                                // 1. Timeline Scrubber + Buffer + Intro Marker + A-B + Chapters + SeekPreviewPopover
                                let (timeline_rect, tl_resp) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), 20.0),
                                    Sense::click_and_drag(),
                                );
                                let tl_resp = tl_resp.on_hover_cursor(CursorIcon::PointingHand);

                                let pointer_x = ctx.input(|i| i.pointer.hover_pos().map(|p| p.x));
                                if (tl_resp.hovered() || tl_resp.dragged()) && duration > 0.0 {
                                    if let Some(px) = pointer_x {
                                        let ratio = ((px - timeline_rect.min.x)
                                            / timeline_rect.width().max(1.0))
                                        .clamp(0.0, 1.0) as f64;
                                        let hover_sec = ratio * duration;
                                        state.seek_preview.hover_time_sec = Some(hover_sec);
                                        state.seek_preview.hover_screen_x = px;
                                        if tl_resp.dragged() {
                                            ctx.data_mut(|d| {
                                                d.insert_temp(scrub_id, hover_sec);
                                                d.remove::<f64>(test_hover_id);
                                            });
                                        }
                                    }
                                } else if let Some(frac) = test_hover_frac.filter(|_| duration > 0.0) {
                                    let clamped = frac.clamp(0.0, 1.0);
                                    state.seek_preview.hover_time_sec = Some(clamped * duration);
                                    state.seek_preview.hover_screen_x =
                                        timeline_rect.min.x + timeline_rect.width() * clamped as f32;
                                } else if !tl_resp.dragged() {
                                    state.seek_preview.hover_time_sec = None;
                                }

                                if tl_resp.drag_stopped() {
                                    ctx.data_mut(|d| d.remove::<f64>(test_hover_id));
                                    if let Some(target) = ctx.data_mut(|d| d.get_temp::<f64>(scrub_id)) {
                                        ctx.data_mut(|d| d.remove::<f64>(scrub_id));
                                        action = TheaterAction::SeekTo(target);
                                    }
                                } else if tl_resp.clicked() {
                                    ctx.data_mut(|d| d.remove::<f64>(test_hover_id));
                                    if let Some(pos) = tl_resp.interact_pointer_pos() {
                                        let ratio = ((pos.x - timeline_rect.min.x)
                                            / timeline_rect.width().max(1.0))
                                        .clamp(0.0, 1.0) as f64;
                                        action = TheaterAction::SeekTo(ratio * duration);
                                    }
                                }

                                let effective_pos = ctx
                                    .data(|d| d.get_temp::<f64>(scrub_id))
                                    .unwrap_or(state.mpv_state.time_pos)
                                    .clamp(0.0, duration);

                                // Paint monochrome scrubber track, buffer, intro marker,
                                // A-B range, played fill, chapter ticks, and thumb
                                {
                                    let p = ui.painter();
                                    let track_h = if tl_resp.hovered() || tl_resp.dragged() {
                                        7.0
                                    } else {
                                        5.0
                                    };
                                    let cy = timeline_rect.center().y;
                                    let track_rect = Rect::from_min_max(
                                        pos2(timeline_rect.min.x, cy - track_h * 0.5),
                                        pos2(timeline_rect.max.x, cy + track_h * 0.5),
                                    );
                                    let track_cr = CornerRadius::same(4);

                                    p.rect_filled(track_rect, track_cr, cinema.surface_highest);

                                    let buf_frac = ((state.mpv_state.time_pos
                                        + state.mpv_state.cache_duration)
                                        / duration)
                                        .clamp(0.0, 1.0) as f32;
                                    if buf_frac > 0.001 {
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                track_rect.min,
                                                pos2(
                                                    track_rect.min.x + track_rect.width() * buf_frac,
                                                    track_rect.max.y,
                                                ),
                                            ),
                                            track_cr,
                                            cinema.tertiary.gamma_multiply(0.65),
                                        );
                                    }

                                    if let Some((intro_start, intro_end)) =
                                        detect_intro_range(&state.media_segments, &chapters, duration)
                                    {
                                        let fs = (intro_start / duration).clamp(0.0, 1.0) as f32;
                                        let fe = (intro_end / duration).clamp(0.0, 1.0) as f32;
                                        let ix0 = track_rect.min.x + track_rect.width() * fs;
                                        let ix1 = track_rect.min.x + track_rect.width() * fe;
                                        if ix1 > ix0 + 2.0 {
                                            p.rect_filled(
                                                Rect::from_min_max(
                                                    pos2(ix0, track_rect.min.y),
                                                    pos2(ix1, track_rect.max.y),
                                                ),
                                                track_cr,
                                                cinema.secondary.gamma_multiply(0.65),
                                            );
                                        }
                                    }

                                    if let (Some(a), Some(b)) = (effective_ab_a, effective_ab_b) {
                                        let fa = (a / duration).clamp(0.0, 1.0) as f32;
                                        let fb = (b / duration).clamp(0.0, 1.0) as f32;
                                        let x0 = track_rect.min.x + track_rect.width() * fa.min(fb);
                                        let x1 = track_rect.min.x + track_rect.width() * fa.max(fb);
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                pos2(x0, track_rect.min.y),
                                                pos2(x1, track_rect.max.y),
                                            ),
                                            track_cr,
                                            cinema.muted.gamma_multiply(0.75),
                                        );
                                    }

                                    // Monochrome played progress
                                    let play_frac = (effective_pos / duration).clamp(0.0, 1.0) as f32;
                                    let handle_x = track_rect.min.x + track_rect.width() * play_frac;
                                    if handle_x > track_rect.min.x {
                                        p.rect_filled(
                                            Rect::from_min_max(
                                                track_rect.min,
                                                pos2(handle_x, track_rect.max.y),
                                            ),
                                            track_cr,
                                            cinema.primary,
                                        );
                                    }

                                    // Chapter ticks
                                    for ch in &chapters {
                                        let frac = (ch.time / duration).clamp(0.0, 1.0) as f32;
                                        if frac <= 0.005 || frac >= 0.995 {
                                            continue;
                                        }
                                        let cx = track_rect.min.x + track_rect.width() * frac;
                                        p.rect_filled(
                                            Rect::from_center_size(pos2(cx, cy), vec2(2.5, 10.0)),
                                            CornerRadius::same(1),
                                            CINEMA_INK.gamma_multiply(0.85),
                                        );
                                    }

                                    // Monochrome scrub thumb
                                    let thumb_r = if tl_resp.hovered() || tl_resp.dragged() {
                                        7.5
                                    } else {
                                        6.0
                                    };
                                    p.circle(
                                        pos2(handle_x, cy),
                                        thumb_r,
                                        CINEMA_INK,
                                        Stroke::new(2.0, cinema.primary),
                                    );
                                }

                                // Render floating SeekPreviewPopover above floating dock timeline
                                render_seek_preview_popover(
                                    &ctx,
                                    &cinema,
                                    timeline_rect,
                                    &mut state.seek_preview,
                                    textures,
                                    rt,
                                    bus,
                                    thumbnails,
                                    settings.seek_preview_debounce_ms,
                                );

                                // 2. Main Transport & Feature Controls Row
                                let compact_bot = bar_w < 1080.0;
                                let tight_bot = bar_w < 960.0;
                                let ultra_tight_bot = bar_w < 680.0;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = if ultra_tight_bot {
                                        4.0
                                    } else if tight_bot {
                                        5.0
                                    } else {
                                        8.0
                                    };

                                    // 44px monochrome circular Play/Pause
                                    let play_glyph = if state.mpv_state.pause {
                                        regular::PLAY
                                    } else {
                                        regular::PAUSE
                                    };
                                    let (pp_rect, pp_resp) =
                                        ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                                    let pp_hover = ease_out_cubic(ui.ctx().animate_bool_with_time(
                                        pp_resp.id.with("pp_hover"),
                                        pp_resp.hovered(),
                                        0.12,
                                    ));
                                    if ui.is_rect_visible(pp_rect) {
                                        let bg = cinema
                                            .primary
                                            .lerp_to_gamma(cinema.primary_hover, pp_hover);
                                        ui.painter().circle_filled(pp_rect.center(), 22.0, bg);
                                        paint_icon(
                                            ui,
                                            pp_rect.center()
                                                + if state.mpv_state.pause {
                                                    vec2(1.5, 0.0)
                                                } else {
                                                    vec2(0.0, 0.0)
                                                },
                                            play_glyph,
                                            20.0,
                                            cinema.on_primary,
                                        );
                                    }
                                    if pp_resp
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .on_hover_text(tr(
                                            lang,
                                            "播放 / 暂停 (Space)",
                                            "Play / Pause (Space)",
                                        ))
                                        .clicked()
                                    {
                                        action = TheaterAction::PlayPause;
                                    }

                                    // -10s / +30s
                                    if !ultra_tight_bot {
                                        if osd_seek_step_button(
                                            ui,
                                            &cinema,
                                            34.0,
                                            "-10",
                                            tr(lang, "快退 10 秒", "Rewind 10s"),
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::SeekRelative(-10.0);
                                        }
                                        if osd_seek_step_button(
                                            ui,
                                            &cinema,
                                            34.0,
                                            "+30",
                                            tr(lang, "快进 30 秒", "Forward 30s"),
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::SeekRelative(30.0);
                                        }
                                    }

                                    // Prev / Next Episode
                                    if has_prev_ep
                                        && osd_icon_button(
                                            ui,
                                            &cinema,
                                            32.0,
                                            regular::SKIP_BACK,
                                            false,
                                            tr(lang, "上一集", "Previous Episode"),
                                        )
                                        .clicked()
                                    {
                                        if let Some(id) = ep_idx
                                            .and_then(|i| state.episodes.get(i - 1))
                                            .and_then(|e| e.get("Id"))
                                            .and_then(|v| v.as_str())
                                        {
                                            action = TheaterAction::SwitchEpisode(id.to_string());
                                        }
                                    }
                                    if has_next_ep
                                        && osd_icon_button(
                                            ui,
                                            &cinema,
                                            32.0,
                                            regular::SKIP_FORWARD,
                                            false,
                                            tr(lang, "下一集", "Next Episode"),
                                        )
                                        .clicked()
                                    {
                                        if let Some(id) = ep_idx
                                            .and_then(|i| state.episodes.get(i + 1))
                                            .and_then(|e| e.get("Id"))
                                            .and_then(|v| v.as_str())
                                        {
                                            action = TheaterAction::SwitchEpisode(id.to_string());
                                        }
                                    }

                                    // Volume mute + slider
                                    let vol_glyph =
                                        if state.mpv_state.mute || state.mpv_state.volume <= 0.0 {
                                            regular::SPEAKER_X
                                        } else {
                                            regular::SPEAKER_HIGH
                                        };
                                    if osd_icon_button(
                                        ui,
                                        &cinema,
                                        32.0,
                                        vol_glyph,
                                        state.mpv_state.mute,
                                        tr(lang, "静音 (M)", "Mute (M)"),
                                    )
                                    .clicked()
                                    {
                                        action = TheaterAction::ToggleMute;
                                    }
                                    if !tight_bot {
                                        let mut vol = if state.mpv_state.mute {
                                            0.0
                                        } else {
                                            state.mpv_state.volume
                                        };
                                        if ui
                                            .add_sized(
                                                vec2(68.0, 20.0),
                                                Slider::new(&mut vol, 0.0..=130.0)
                                                    .step_by(2.0)
                                                    .show_value(false),
                                            )
                                            .changed()
                                        {
                                            state.mpv_state.volume = vol;
                                            state.mpv_state.mute = false;
                                            action = TheaterAction::SetVolume(vol);
                                        }
                                    }

                                    // 19:24 / 42:18 Source Code Pro time
                                    ui.label(
                                        RichText::new(format!(
                                            "{} / {}",
                                            format_duration_compact(effective_pos),
                                            format_duration_compact(duration)
                                        ))
                                        .font(FontId::new(13.0, FontFamily::Monospace))
                                        .strong()
                                        .color(CINEMA_INK),
                                    );

                                    // Right-aligned Bottom Controls
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x =
                                            if tight_bot { 4.0 } else { 6.0 };

                                        // Fullscreen
                                        let fs_glyph = if state.is_fullscreen {
                                            regular::ARROWS_IN
                                        } else {
                                            regular::ARROWS_OUT
                                        };
                                        if osd_icon_button(
                                            ui,
                                            &cinema,
                                            34.0,
                                            fs_glyph,
                                            state.is_fullscreen,
                                            tr(lang, "无边框全屏 (F)", "Fullscreen (F)"),
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::ToggleFullscreen;
                                        }

                                        // 选集 (toggles persistent episodes_drawer_open)
                                        let ep_btn = if tight_bot {
                                            osd_icon_button(
                                                ui,
                                                &cinema,
                                                34.0,
                                                regular::LIST_BULLETS,
                                                state.episodes_drawer_open,
                                                tr(lang, "选集", "Episodes"),
                                            )
                                        } else {
                                            osd_pill_button(
                                                ui,
                                                &cinema,
                                                Some(regular::LIST_BULLETS),
                                                tr(lang, "选集", "Episodes"),
                                                state.episodes_drawer_open,
                                                state.episodes_drawer_open,
                                            )
                                        };
                                        if ep_btn.clicked() {
                                            state.episodes_drawer_open =
                                                !state.episodes_drawer_open;
                                        }

                                        // 截图
                                        if osd_icon_button(
                                            ui,
                                            &cinema,
                                            34.0,
                                            regular::CAMERA,
                                            false,
                                            tr(
                                                lang,
                                                "无损 PNG 截图 (Ctrl+S)",
                                                "PNG Screenshot (Ctrl+S)",
                                            ),
                                        )
                                        .clicked()
                                        {
                                            action = TheaterAction::Screenshot;
                                        }

                                        // 章节
                                        if !chapters.is_empty() {
                                            let ch_btn = if compact_bot {
                                                osd_icon_button(
                                                    ui,
                                                    &cinema,
                                                    34.0,
                                                    regular::LIST_NUMBERS,
                                                    state.active_popover
                                                        == TheaterPopover::Chapters,
                                                    tr(lang, "章节", "Chapters"),
                                                )
                                            } else {
                                                osd_pill_button(
                                                    ui,
                                                    &cinema,
                                                    Some(regular::LIST_NUMBERS),
                                                    &format!(
                                                        "{} ({})",
                                                        tr(lang, "章节", "Chapters"),
                                                        chapters.len()
                                                    ),
                                                    state.active_popover
                                                        == TheaterPopover::Chapters,
                                                    false,
                                                )
                                            };
                                            ctx.data_mut(|d| {
                                                d.insert_temp(
                                                    Id::unique("theater_anchor_chapters"),
                                                    ch_btn.rect.left_top(),
                                                );
                                            });
                                            if ch_btn.clicked() {
                                                state.active_popover = if state.active_popover
                                                    == TheaterPopover::Chapters
                                                {
                                                    TheaterPopover::None
                                                } else {
                                                    TheaterPopover::Chapters
                                                };
                                            }
                                        }

                                        // A-B Loop
                                        if !ultra_tight_bot {
                                            let ab_btn = osd_pill_button(
                                                ui,
                                                &cinema,
                                                if tight_bot { None } else { Some(regular::REPEAT) },
                                                "A-B",
                                                ab_active
                                                    || state.active_popover
                                                        == TheaterPopover::AbLoop,
                                                ab_active,
                                            );
                                            ctx.data_mut(|d| {
                                                d.insert_temp(
                                                    Id::unique("theater_anchor_ab"),
                                                    ab_btn.rect.left_top(),
                                                );
                                            });
                                            if ab_btn.clicked() {
                                                state.active_popover = if state.active_popover
                                                    == TheaterPopover::AbLoop
                                                {
                                                    TheaterPopover::None
                                                } else {
                                                    TheaterPopover::AbLoop
                                                };
                                            }
                                        }

                                        // 画质 (VideoControlsPopover)
                                        let vc_lbl = if settings.anime4k_preset != "off" {
                                            format!("{} · A4K", tr(lang, "画质", "Video"))
                                        } else {
                                            tr(lang, "画质", "Video").to_string()
                                        };
                                        let vc_btn = if tight_bot {
                                            osd_icon_button(
                                                ui,
                                                &cinema,
                                                34.0,
                                                regular::SLIDERS_HORIZONTAL,
                                                state.active_popover
                                                    == TheaterPopover::VideoControls
                                                    || settings.anime4k_preset != "off",
                                                &vc_lbl,
                                            )
                                        } else {
                                            osd_pill_button(
                                                ui,
                                                &cinema,
                                                Some(regular::SLIDERS_HORIZONTAL),
                                                &vc_lbl,
                                                state.active_popover
                                                    == TheaterPopover::VideoControls,
                                                settings.anime4k_preset != "off",
                                            )
                                        };
                                        ctx.data_mut(|d| {
                                            d.insert_temp(
                                                Id::unique("theater_anchor_videocontrols"),
                                                pos2(
                                                    vc_btn.rect.max.x - 396.0,
                                                    vc_btn.rect.min.y - 8.0,
                                                ),
                                            );
                                        });
                                        if vc_btn.clicked() {
                                            state.active_popover = if state.active_popover
                                                == TheaterPopover::VideoControls
                                            {
                                                TheaterPopover::None
                                            } else {
                                                TheaterPopover::VideoControls
                                            };
                                        }

                                        // Emby 音轨与字幕 (DualSub unified Audio + Primary/Secondary Subtitle popover)
                                        let sub_btn = if ultra_tight_bot {
                                            osd_icon_button(
                                                ui,
                                                &cinema,
                                                34.0,
                                                regular::SUBTITLES,
                                                state.active_popover == TheaterPopover::DualSub,
                                                tr(lang, "音轨与字幕", "Audio & Subtitles"),
                                            )
                                        } else {
                                            let sub_btn_lbl = if compact_bot {
                                                tr(lang, "音轨/字幕", "Tracks")
                                            } else {
                                                tr(lang, "音轨与字幕", "Audio & Subtitles")
                                            };
                                            osd_pill_button(
                                                ui,
                                                &cinema,
                                                Some(regular::SUBTITLES),
                                                sub_btn_lbl,
                                                state.active_popover == TheaterPopover::DualSub,
                                                true,
                                            )
                                        };
                                        ctx.data_mut(|d| {
                                            d.insert_temp(
                                                Id::unique("theater_anchor_dualsub"),
                                                pos2(
                                                    sub_btn.rect.max.x - 448.0,
                                                    sub_btn.rect.min.y,
                                                ),
                                            );
                                        });
                                        if sub_btn.clicked() {
                                            state.active_popover = if state.active_popover
                                                == TheaterPopover::DualSub
                                            {
                                                TheaterPopover::None
                                            } else {
                                                TheaterPopover::DualSub
                                            };
                                        }

                                        // Speed pill (1.0x Source Code Pro)
                                        let sp_lbl = format!("{:.1}x", state.mpv_state.speed);
                                        let sp_active =
                                            state.active_popover == TheaterPopover::Speed;
                                        let (sp_rect, sp_btn) = ui.allocate_exact_size(
                                            vec2(48.0, 32.0),
                                            Sense::click(),
                                        );
                                        let sp_hover = ease_out_cubic(
                                            ui.ctx().animate_bool_with_time(
                                                sp_btn.id.with("sp_hover"),
                                                sp_btn.hovered(),
                                                0.12,
                                            ),
                                        );
                                        if ui.is_rect_visible(sp_rect) {
                                            let bg = if sp_active {
                                                cinema_dock_btn_hover()
                                            } else {
                                                cinema_dock_btn_fill()
                                                    .lerp_to_gamma(cinema_dock_btn_hover(), sp_hover)
                                            };
                                            let border = if sp_active {
                                                cinema.primary
                                            } else {
                                                cinema_border()
                                                    .lerp_to_gamma(cinema_border_strong(), sp_hover)
                                            };
                                            ui.painter().rect(
                                                sp_rect,
                                                CornerRadius::same(radii::DEFAULT as u8),
                                                bg,
                                                Stroke::new(1.0, border),
                                                StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                sp_rect.center(),
                                                Align2::CENTER_CENTER,
                                                &sp_lbl,
                                                FontId::new(12.0, FontFamily::Monospace),
                                                CINEMA_INK,
                                            );
                                        }
                                        let sp_btn = sp_btn
                                            .on_hover_cursor(CursorIcon::PointingHand)
                                            .on_hover_text(tr(
                                                lang,
                                                "播放倍速",
                                                "Playback Speed",
                                            ));
                                        ctx.data_mut(|d| {
                                            d.insert_temp(
                                                Id::unique("theater_anchor_speed"),
                                                sp_btn.rect.left_top(),
                                            );
                                        });
                                        if sp_btn.clicked() {
                                            state.active_popover = if state.active_popover
                                                == TheaterPopover::Speed
                                            {
                                                TheaterPopover::None
                                            } else {
                                                TheaterPopover::Speed
                                            };
                                        }
                                    });
                                });
                            });
                    },
                );
            });
        let measured_dock_h = dock_area.response.rect.height();
        if measured_dock_h > 40.0 && (measured_dock_h - dock_h).abs() > 0.5 {
            ctx.data_mut(|d| d.insert_temp(dock_h_id, measured_dock_h));
            ctx.request_repaint();
        }
    }

    ctx.data_mut(|d| {
        d.insert_temp(ext_menu_id, ext_menu_open);
    });

    // 9. Active Popovers & Drawers (ALL clamped to popover_available_rect so they NEVER overlap the 320px drawer!)
    if state.active_popover == TheaterPopover::RouteSwitch {
        if let Some(srv) = server {
            state.route_switch.open = true;
            let raw_anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_route")))
                .unwrap_or(pos2(popover_available_rect.max.x - 344.0, viewport.min.y + 64.0));
            let clamped_anchor = pos2(
                raw_anchor
                    .x
                    .min((popover_available_rect.max.x - 336.0 - 8.0).max(popover_available_rect.min.x + 8.0)),
                raw_anchor.y,
            );
            match render_route_switch_popover(
                &ctx,
                tokens,
                lang,
                &mut state.route_switch,
                srv,
                clamped_anchor,
            ) {
                RouteSwitchAction::None => {}
                RouteSwitchAction::Close => {
                    state.active_popover = TheaterPopover::None;
                }
                RouteSwitchAction::TestLines(_) => {
                    action = TheaterAction::TestRoutes;
                }
                RouteSwitchAction::SwitchRoute { server_id, url } => {
                    state.active_popover = TheaterPopover::None;
                    action = TheaterAction::SwitchRoute { server_id, url };
                }
            }
        } else {
            state.active_popover = TheaterPopover::None;
        }
    }

    if state.active_popover == TheaterPopover::VideoControls {
        state.video_controls.open = true;
        let anchor = ctx
            .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_videocontrols")))
            .unwrap_or(pos2(
                popover_available_rect.max.x - 404.0,
                popover_available_rect.max.y - bot_bar_h - 8.0,
            ));
        match render_video_controls_popover_in_rect(
            &ctx,
            tokens,
            lang,
            settings,
            &mut state.video_controls,
            anchor,
            popover_available_rect,
        ) {
            VideoControlsAction::None => {}
            VideoControlsAction::Close => {
                state.active_popover = TheaterPopover::None;
            }
            VideoControlsAction::UpdateSettings(next) => {
                action = TheaterAction::UpdatePlayerSettings(next);
            }
            VideoControlsAction::ApplyAnime4k(preset) => {
                action = TheaterAction::ApplyAnime4k(preset);
            }
            VideoControlsAction::ApplyToneMapping(mode) => {
                action = TheaterAction::ApplyToneMapping(mode);
            }
            VideoControlsAction::ApplyDeband(enabled) => {
                action = TheaterAction::ApplyDeband(enabled);
            }
            VideoControlsAction::ApplyHdrPassthrough(enabled) => {
                action = TheaterAction::ApplyHdrPassthrough(enabled);
            }
            VideoControlsAction::ApplyEq {
                brightness,
                contrast,
                saturation,
                gamma,
            } => {
                action = TheaterAction::ApplyEq {
                    brightness,
                    contrast,
                    saturation,
                    gamma,
                };
            }
            VideoControlsAction::ApplyGeometry {
                aspect,
                zoom,
                rotate,
            } => {
                action = TheaterAction::ApplyGeometry {
                    aspect,
                    zoom,
                    rotate,
                };
            }
            VideoControlsAction::ApplyPrimarySubStyle => {
                action = TheaterAction::ApplyPrimarySubStyle;
            }
        }
    }

    match state.active_popover {
        TheaterPopover::Chapters => {
            let anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_chapters")))
                .unwrap_or(pos2(
                    popover_available_rect.max.x - 300.0,
                    popover_available_rect.max.y - bot_bar_h - 8.0,
                ));
            if let Some(ch_act) = render_chapters_popover(
                &ctx,
                tokens,
                lang,
                &chapters,
                state.mpv_state.time_pos,
                duration,
                anchor,
                popover_available_rect,
                ch_pop_t,
            ) {
                match ch_act {
                    Some(t) => {
                        state.active_popover = TheaterPopover::None;
                        action = TheaterAction::SeekTo(t);
                    }
                    None => {
                        state.active_popover = TheaterPopover::None;
                    }
                }
            }
        }
        TheaterPopover::AbLoop => {
            let anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_ab")))
                .unwrap_or(pos2(
                    popover_available_rect.max.x - 290.0,
                    popover_available_rect.max.y - bot_bar_h - 8.0,
                ));
            if let Some(ab_res) = render_ab_loop_popover(
                &ctx,
                tokens,
                lang,
                effective_ab_a,
                effective_ab_b,
                state.mpv_state.time_pos,
                anchor,
                popover_available_rect,
                ab_pop_t,
            ) {
                match ab_res {
                    Some((a, b)) => {
                        state.ab_a = a;
                        state.ab_b = b;
                        action = TheaterAction::SetAbLoop(a, b);
                    }
                    None => {
                        state.active_popover = TheaterPopover::None;
                    }
                }
            }
        }
        TheaterPopover::Speed => {
            let anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_speed")))
                .unwrap_or(pos2(
                    popover_available_rect.max.x - 210.0,
                    popover_available_rect.max.y - bot_bar_h - 8.0,
                ));
            if let Some(sp_res) = render_speed_popover(
                &ctx,
                tokens,
                state.mpv_state.speed,
                anchor,
                popover_available_rect,
                sp_pop_t,
            ) {
                state.active_popover = TheaterPopover::None;
                if let Some(sp) = sp_res {
                    action = TheaterAction::SetSpeed(sp);
                }
            }
        }
        TheaterPopover::Audio => {
            let anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_audio")))
                .unwrap_or(pos2(
                    popover_available_rect.max.x - 310.0,
                    popover_available_rect.max.y - bot_bar_h - 8.0,
                ));
            if let Some(aud_res) = render_audio_popover(
                &ctx,
                tokens,
                lang,
                &audio_tracks,
                anchor,
                popover_available_rect,
                aud_pop_t,
            ) {
                state.active_popover = TheaterPopover::None;
                if let Some(aid) = aud_res {
                    action = TheaterAction::SelectAudio(aid);
                }
            }
        }
        TheaterPopover::DualSub => {
            let anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_dualsub")))
                .unwrap_or(pos2(
                    popover_available_rect.max.x - 456.0,
                    popover_available_rect.max.y - bot_bar_h - 8.0,
                ));
            let sub_act = render_dual_sub_popover(
                &ctx,
                tokens,
                lang,
                settings,
                state,
                &audio_tracks,
                &sub_tracks,
                active_primary_sid,
                anchor,
                popover_available_rect,
                dual_pop_t,
            );
            if !matches!(sub_act, TheaterAction::None) {
                action = sub_act;
            }
        }
        _ => {}
    }

    // 10. Danmaku Drawer (clamped inside popover_available_rect)
    if state.danmaku.drawer_open {
        let dm_act = render_danmaku_drawer_in_rect(
            &ctx,
            tokens,
            lang,
            settings,
            &mut state.danmaku,
            popover_available_rect,
        );
        if !matches!(dm_act, DanmakuAction::None) {
            action = TheaterAction::Danmaku(dm_act);
        }
    }

    // 11. Docked Right Episode Drawer (fixed 320px frosted glass, smoothly slid by drawer_t)
    if drawer_t > 0.01 {
        let ep_act = render_episodes_drawer(
            &ctx,
            tokens,
            lang,
            settings,
            server,
            state,
            textures,
            rt,
            bus,
            drawer_t,
            ambient_color,
        );
        if !matches!(ep_act, TheaterAction::None) {
            action = ep_act;
        }
    }

    if matches!(
        action,
        TheaterAction::ExitPlayer | TheaterAction::CloseWindow
    ) {
        ctx.data_mut(|d| d.remove::<f64>(test_hover_id));
    }

    action
}

fn clamp_popover_pos_in_rect(available_rect: Rect, anchor: Pos2, w: f32, h: f32) -> Pos2 {
    let min_x = available_rect.min.x + 8.0;
    let max_x = (available_rect.max.x - w).max(min_x);
    let min_y = available_rect.min.y + 8.0;
    let max_y = (available_rect.max.y - h - 8.0).max(min_y);
    pos2(
        anchor.x.clamp(min_x, max_x),
        (anchor.y - h - 8.0).clamp(min_y, max_y),
    )
}

fn popover_just_opened(ctx: &egui::Context, key: &str, open: bool) -> bool {
    let id = Id::unique(key);
    if !open {
        ctx.data_mut(|d| d.remove::<u64>(id));
        return false;
    }
    let cur = ctx.cumulative_pass_nr();
    let opened = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || cur));
    cur <= opened.saturating_add(1)
}

/// Returns `Some(Some(time))` on jump, `Some(None)` on close, `None` when still open.
#[allow(clippy::too_many_arguments)]
fn render_chapters_popover(
    ctx: &egui::Context,
    _tokens: &ThemeTokens,
    lang: UiLang,
    chapters: &[ParsedChapter],
    time_pos: f64,
    duration: f64,
    anchor: Pos2,
    available_rect: Rect,
    fade_t: f32,
) -> Option<Option<f64>> {
    let just_opened = popover_just_opened(ctx, "theater_ch_open_frame", true);
    let bounds = available_rect.intersect(ctx.content_rect());
    let bounds = if bounds.is_positive() { bounds } else { available_rect };
    let pop_w = 290.0_f32.min((bounds.width() - 16.0).max(220.0));
    let pop_h = 268.0_f32.min((bounds.height() - 24.0).max(180.0));
    let pos = clamp_popover_pos_in_rect(bounds, anchor, pop_w, pop_h);
    let mut result = None;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;
    let pop_tokens = cinema_popover_tokens(on_opaque_canvas);
    let tokens = &pop_tokens;

    let area = Area::new(Id::unique("theater_chapters_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
                        ui.set_width((pop_w - 28.0).max(180.0));
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr(lang, "章节快速跳转", "Jump to Chapter"))
                                    .size(13.0)
                                    .strong()
                                    .color(tokens.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_circle_button(ui, tokens, 24.0, regular::X, false, None)
                                    .clicked()
                                {
                                    result = Some(None);
                                }
                            });
                        });
                        hairline_separator(ui, tokens);
                        ScrollArea::vertical()
                            .id_salt("theater_chapters_scroll")
                            .max_height((pop_h - 68.0).max(100.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                for (idx, ch) in chapters.iter().enumerate() {
                                    let next_t = chapters
                                        .get(idx + 1)
                                        .map(|c| c.time)
                                        .unwrap_or(duration + 1.0);
                                    let active = time_pos >= ch.time && time_pos < next_t;
                                    let title = if ch.title.is_empty() {
                                        match lang {
                                            UiLang::Zh => format!("章节 {}", idx + 1),
                                            UiLang::En => format!("Chapter {}", idx + 1),
                                        }
                                    } else {
                                        ch.title.clone()
                                    };
                                    let lbl = format!(
                                        "{}   {}",
                                        title,
                                        format_duration_compact(ch.time)
                                    );
                                    if pill_button(ui, tokens, None, &lbl, active).clicked() {
                                        result = Some(Some(ch.time));
                                    }
                                }
                            });
                    });
                },
            );
        });

    if result.is_none()
        && (ctx.input(|i| i.key_pressed(Key::Escape))
            || (!just_opened && area.response.clicked_elsewhere()))
    {
        result = Some(None);
    }
    if result.is_some() {
        popover_just_opened(ctx, "theater_ch_open_frame", false);
    }
    result
}

/// Returns `Some(Some((a, b)))` on update, `Some(None)` on close, `None` when still open.
#[allow(clippy::too_many_arguments)]
fn render_ab_loop_popover(
    ctx: &egui::Context,
    _tokens: &ThemeTokens,
    lang: UiLang,
    ab_a: Option<f64>,
    ab_b: Option<f64>,
    time_pos: f64,
    anchor: Pos2,
    available_rect: Rect,
    fade_t: f32,
) -> Option<Option<(Option<f64>, Option<f64>)>> {
    let just_opened = popover_just_opened(ctx, "theater_ab_open_frame", true);
    let bounds = available_rect.intersect(ctx.content_rect());
    let bounds = if bounds.is_positive() { bounds } else { available_rect };
    let pop_w = 276.0_f32.min((bounds.width() - 16.0).max(220.0));
    let pop_h = 148.0;
    let pos = clamp_popover_pos_in_rect(bounds, anchor, pop_w, pop_h);
    let mut result = None;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;
    let pop_tokens = cinema_popover_tokens(on_opaque_canvas);
    let tokens = &pop_tokens;

    let area = Area::new(Id::unique("theater_ab_loop_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
                        ui.set_width((pop_w - 28.0).max(180.0));
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr(lang, "A-B 片段循环", "A-B Segment Loop"))
                                    .size(13.0)
                                    .strong()
                                    .color(tokens.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_circle_button(ui, tokens, 24.0, regular::X, false, None)
                                    .clicked()
                                {
                                    result = Some(None);
                                }
                            });
                        });
                        ui.horizontal(|ui| {
                            let a_lbl = match ab_a {
                                Some(t) => format!(
                                    "{} ({})",
                                    tr(lang, "设 A 点", "Set A"),
                                    format_duration_compact(t)
                                ),
                                None => tr(lang, "设 A 点", "Set A").to_string(),
                            };
                            if pill_button(ui, tokens, None, &a_lbl, ab_a.is_some()).clicked() {
                                let t = (time_pos * 100.0).round() / 100.0;
                                result = Some(Some((Some(t), ab_b)));
                            }
                            let b_lbl = match ab_b {
                                Some(t) => format!(
                                    "{} ({})",
                                    tr(lang, "设 B 点", "Set B"),
                                    format_duration_compact(t)
                                ),
                                None => tr(lang, "设 B 点", "Set B").to_string(),
                            };
                            if pill_button(ui, tokens, None, &b_lbl, ab_b.is_some()).clicked() {
                                let t = (time_pos * 100.0).round() / 100.0;
                                result = Some(Some((ab_a, Some(t))));
                            }
                        });
                        if pill_button(
                            ui,
                            tokens,
                            Some(regular::ARROWS_COUNTER_CLOCKWISE),
                            tr(lang, "清除 A-B 循环", "Clear A-B Loop"),
                            false,
                        )
                        .clicked()
                        {
                            result = Some(Some((None, None)));
                        }
                    });
                },
            );
        });

    if result.is_none()
        && (ctx.input(|i| i.key_pressed(Key::Escape))
            || (!just_opened && area.response.clicked_elsewhere()))
    {
        result = Some(None);
    }
    if matches!(result, Some(None)) {
        popover_just_opened(ctx, "theater_ab_open_frame", false);
    }
    result
}

fn render_speed_popover(
    ctx: &egui::Context,
    _tokens: &ThemeTokens,
    current_speed: f64,
    anchor: Pos2,
    available_rect: Rect,
    fade_t: f32,
) -> Option<Option<f64>> {
    let just_opened = popover_just_opened(ctx, "theater_speed_open_frame", true);
    let bounds = available_rect.intersect(ctx.content_rect());
    let bounds = if bounds.is_positive() { bounds } else { available_rect };
    let pop_w = 186.0_f32.min((bounds.width() - 16.0).max(140.0));
    let pop_h = 132.0;
    let pos = clamp_popover_pos_in_rect(bounds, anchor, pop_w, pop_h);
    let mut result = None;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;
    let pop_tokens = cinema_popover_tokens(on_opaque_canvas);
    let tokens = &pop_tokens;

    let area = Area::new(Id::unique("theater_speed_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.set_width((pop_w - 24.0).max(110.0));
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for sp in [0.75_f64, 1.0, 1.25, 1.5, 2.0, 3.0] {
                                let active = (current_speed - sp).abs() < 0.05;
                                if pill_button(ui, tokens, None, &format!("{sp}x"), active)
                                    .clicked()
                                {
                                    result = Some(Some(sp));
                                }
                            }
                        });
                    });
                },
            );
        });

    if result.is_none()
        && (ctx.input(|i| i.key_pressed(Key::Escape))
            || (!just_opened && area.response.clicked_elsewhere()))
    {
        result = Some(None);
    }
    if result.is_some() {
        popover_just_opened(ctx, "theater_speed_open_frame", false);
    }
    result
}

fn render_audio_popover(
    ctx: &egui::Context,
    _tokens: &ThemeTokens,
    lang: UiLang,
    audio_tracks: &[ParsedTrack],
    anchor: Pos2,
    available_rect: Rect,
    fade_t: f32,
) -> Option<Option<i64>> {
    let just_opened = popover_just_opened(ctx, "theater_audio_open_frame", true);
    let bounds = available_rect.intersect(ctx.content_rect());
    let bounds = if bounds.is_positive() { bounds } else { available_rect };
    let pop_w = 296.0_f32.min((bounds.width() - 16.0).max(220.0));
    let pop_h = 248.0_f32.min((bounds.height() - 24.0).max(160.0));
    let pos = clamp_popover_pos_in_rect(bounds, anchor, pop_w, pop_h);
    let mut result = None;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;
    let pop_tokens = cinema_popover_tokens(on_opaque_canvas);
    let tokens = &pop_tokens;

    let area = Area::new(Id::unique("theater_audio_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(14)).show(ui, |ui| {
                        ui.set_width((pop_w - 28.0).max(180.0));
                        ui.spacing_mut().item_spacing.y = 8.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr(
                                    lang,
                                    "切换音轨（按剧记忆）",
                                    "Audio Tracks (Per-Series)",
                                ))
                                .size(13.0)
                                .strong()
                                .color(tokens.text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if icon_circle_button(ui, tokens, 24.0, regular::X, false, None)
                                    .clicked()
                                {
                                    result = Some(None);
                                }
                            });
                        });
                        hairline_separator(ui, tokens);
                        ScrollArea::vertical()
                            .id_salt("theater_audio_scroll")
                            .max_height((pop_h - 68.0).max(100.0))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                for t in audio_tracks {
                                    let name = if !t.title.is_empty() {
                                        t.title.as_str()
                                    } else if !t.lang.is_empty() {
                                        t.lang.as_str()
                                    } else {
                                        tr(lang, "音轨", "Audio")
                                    };
                                    let codec = if t.codec.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" [{}]", t.codec.to_ascii_uppercase())
                                    };
                                    let lbl = format!("#{} {}{}", t.id, name, codec);
                                    if render_track_select_row(ui, tokens, &lbl, t.selected, true) {
                                        result = Some(Some(t.id));
                                    }
                                }
                            });
                    });
                },
            );
        });

    if result.is_none()
        && (ctx.input(|i| i.key_pressed(Key::Escape))
            || (!just_opened && area.response.clicked_elsewhere()))
    {
        result = Some(None);
    }
    if result.is_some() {
        popover_just_opened(ctx, "theater_audio_open_frame", false);
    }
    result
}

fn render_track_select_row(
    ui: &mut Ui,
    tokens: &ThemeTokens,
    label: &str,
    selected: bool,
    enabled: bool,
) -> bool {
    let w = ui.available_width().max(100.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), sense);
    let hovered = enabled && resp.hovered();
    let hover_t = ease_out_cubic(ui.ctx().animate_bool_with_time(
        resp.id.with("track_row_hover"),
        hovered,
        0.12,
    ));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let bg = if selected {
            tokens.surface_high
        } else if hover_t > 0.01 {
            tokens.surface.gamma_multiply(hover_t)
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            p.rect(
                rect,
                CornerRadius::same(radii::DEFAULT as u8),
                bg,
                if selected {
                    Stroke::new(1.0, tokens.border)
                } else {
                    Stroke::NONE
                },
                StrokeKind::Inside,
            );
        }

        let fg = if !enabled {
            tokens.tertiary
        } else if selected || hovered {
            tokens.text
        } else {
            tokens.muted
        };
        let right_pad = if selected { 26.0 } else { 10.0 };
        let max_w = (rect.width() - 10.0 - right_pad).max(24.0);
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_string(),
            FontId::proportional(12.0),
            fg,
        );
        job.wrap = egui::epaint::text::TextWrapping::truncate_at_width(max_w);
        let galley = p.layout_job(job);
        p.galley(
            pos2(rect.min.x + 10.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );

        if selected {
            paint_icon(
                ui,
                pos2(rect.max.x - 14.0, rect.center().y),
                regular::CHECK,
                14.0,
                tokens.primary,
            );
        }
    }

    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn render_dual_sub_popover(
    ctx: &egui::Context,
    _tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    state: &mut TheaterPlayerState,
    audio_tracks: &[ParsedTrack],
    sub_tracks: &[ParsedTrack],
    active_primary_sid: Option<i64>,
    anchor: Pos2,
    available_rect: Rect,
    fade_t: f32,
) -> TheaterAction {
    let just_opened = popover_just_opened(ctx, "theater_dualsub_open_frame", true);
    let bounds = available_rect.intersect(ctx.content_rect());
    let bounds = if bounds.is_positive() { bounds } else { available_rect };
    let pop_w = 448.0_f32.min((bounds.width() - 16.0).max(260.0));
    let pop_h = 524.0_f32.min((bounds.height() - 132.0).max(260.0));
    let pos = clamp_popover_pos_in_rect(bounds, anchor, pop_w, pop_h);
    let mut action = TheaterAction::None;
    let mut close_now = false;
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && fade_t >= 0.99;
    let pop_tokens = cinema_popover_tokens(on_opaque_canvas);
    let tokens = &pop_tokens;

    let area = Area::new(Id::unique("theater_dual_sub_popover"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(fade_t);
            frosted_glass_frame(
                ui,
                tokens,
                radii::LG,
                Some(tokens.glass_strong_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 16,
                            right: 16,
                            top: 14,
                            bottom: 16,
                        })
                        .show(ui, |ui| {
                            ui.set_width((pop_w - 32.0).max(220.0));
                            ui.spacing_mut().item_spacing.y = 8.0;
                            apply_osd_slider_visuals(ui, tokens);

                            // Header: Emby 音轨与字幕 + 搜字幕 + 主/次互换 + X
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(regular::SLIDERS_HORIZONTAL)
                                        .size(16.0)
                                        .color(tokens.primary),
                                );
                                ui.label(typography::title_md(
                                    tr(lang, "Emby 音轨与字幕", "Audio & Subtitles"),
                                    tokens.text,
                                ));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    if icon_circle_button(ui, tokens, 26.0, regular::X, false, None)
                                        .clicked()
                                    {
                                        close_now = true;
                                    }
                                    if pill_button(
                                        ui,
                                        tokens,
                                        Some(regular::MAGNIFYING_GLASS),
                                        tr(lang, "搜字幕", "Search"),
                                        false,
                                    )
                                    .clicked()
                                    {
                                        close_now = true;
                                        action = TheaterAction::OpenSubtitleSearch;
                                    }
                                    let can_swap = active_primary_sid.is_some()
                                        && state.mpv_state.secondary_sid.is_some();
                                    if ui
                                        .add_enabled_ui(can_swap, |ui| {
                                            pill_button(
                                                ui,
                                                tokens,
                                                Some(regular::SWAP),
                                                tr(lang, "主/次互换", "Swap"),
                                                false,
                                            )
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        action = TheaterAction::SwapSubtitles;
                                    }
                                });
                            });

                            hairline_separator(ui, tokens);

                            ScrollArea::vertical()
                                .id_salt("theater_dualsub_scroll")
                                .max_height((pop_h - 102.0).max(160.0))
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 8.0;

                                // Side-by-side Audio Track & Primary Subtitle columns
                                let inner_w = ui.available_width();
                                let two_cols = inner_w >= 340.0;
                                if two_cols {
                                    let col_w = ((inner_w - 14.0) * 0.5).floor();
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = 14.0;
                                        ui.vertical(|ui| {
                                            ui.set_width(col_w);
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            ui.label(typography::label_sm(
                                                tr(lang, "音频轨道", "AUDIO TRACKS"),
                                                tokens.muted,
                                            ));
                                            if audio_tracks.is_empty() {
                                                ui.label(typography::body_sm(
                                                    tr(lang, "默认音轨", "Default Audio"),
                                                    tokens.muted,
                                                ));
                                            } else {
                                                for t in audio_tracks {
                                                    let lbl = format!(
                                                        "#{} {}",
                                                        t.id,
                                                        format_track_short(
                                                            t,
                                                            tr(lang, "音轨", "Audio")
                                                        )
                                                    );
                                                    if render_track_select_row(
                                                        ui,
                                                        tokens,
                                                        &lbl,
                                                        t.selected,
                                                        true,
                                                    ) {
                                                        action = TheaterAction::SelectAudio(t.id);
                                                    }
                                                }
                                            }
                                        });

                                        ui.vertical(|ui| {
                                            ui.set_width(col_w);
                                            ui.spacing_mut().item_spacing.y = 4.0;
                                            ui.label(typography::label_sm(
                                                tr(lang, "主字幕选择", "PRIMARY SUBTITLE"),
                                                tokens.muted,
                                            ));
                                            if render_track_select_row(
                                                ui,
                                                tokens,
                                                tr(lang, "关闭字幕", "Off"),
                                                active_primary_sid.is_none(),
                                                true,
                                            ) {
                                                action = TheaterAction::SelectPrimarySub(-1);
                                            }
                                            for t in sub_tracks {
                                                let is_sec =
                                                    state.mpv_state.secondary_sid == Some(t.id);
                                                let is_pri = active_primary_sid == Some(t.id);
                                                let ext_tag = if t.external {
                                                    tr(lang, " (外挂)", " (Ext)")
                                                } else {
                                                    ""
                                                };
                                                let sec_tag = if is_sec {
                                                    tr(lang, " · 次字幕", " · Sec")
                                                } else {
                                                    ""
                                                };
                                                let lbl = format!(
                                                    "#{} {}{}{}",
                                                    t.id,
                                                    format_track_short(
                                                        t,
                                                        tr(lang, "字幕", "Sub")
                                                    ),
                                                    ext_tag,
                                                    sec_tag
                                                );
                                                if render_track_select_row(
                                                    ui, tokens, &lbl, is_pri, !is_sec,
                                                ) {
                                                    action = TheaterAction::SelectPrimarySub(t.id);
                                                }
                                            }
                                        });
                                    });
                                } else {
                                    ui.label(typography::label_sm(
                                        tr(lang, "音频轨道", "AUDIO TRACKS"),
                                        tokens.muted,
                                    ));
                                    for t in audio_tracks {
                                        let lbl = format!(
                                            "#{} {}",
                                            t.id,
                                            format_track_short(t, tr(lang, "音轨", "Audio"))
                                        );
                                        if render_track_select_row(ui, tokens, &lbl, t.selected, true)
                                        {
                                            action = TheaterAction::SelectAudio(t.id);
                                        }
                                    }
                                    ui.label(typography::label_sm(
                                        tr(lang, "主字幕选择", "PRIMARY SUBTITLE"),
                                        tokens.muted,
                                    ));
                                    if render_track_select_row(
                                        ui,
                                        tokens,
                                        tr(lang, "关闭字幕", "Off"),
                                        active_primary_sid.is_none(),
                                        true,
                                    ) {
                                        action = TheaterAction::SelectPrimarySub(-1);
                                    }
                                    for t in sub_tracks {
                                        let is_sec = state.mpv_state.secondary_sid == Some(t.id);
                                        let is_pri = active_primary_sid == Some(t.id);
                                        let lbl = format!(
                                            "#{} {}",
                                            t.id,
                                            format_track_short(t, tr(lang, "字幕", "Sub"))
                                        );
                                        if render_track_select_row(
                                            ui, tokens, &lbl, is_pri, !is_sec,
                                        ) {
                                            action = TheaterAction::SelectPrimarySub(t.id);
                                        }
                                    }
                                }

                                hairline_separator(ui, tokens);

                                // Secondary subtitle (dual bilingual) + delay & style controls
                                let mut sec_enabled = state.mpv_state.secondary_sub_visibility
                                    || settings.secondary_sub_enabled;
                                ui.horizontal(|ui| {
                                    ui.label(typography::title_md(
                                        tr(lang, "次字幕（双语同屏）", "Secondary Subtitle (Dual)"),
                                        tokens.text,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if cinepulse_switch(
                                            ui,
                                            tokens,
                                            "theater_dualsub_sec_switch",
                                            &mut sec_enabled,
                                        ) {
                                            settings.secondary_sub_enabled = sec_enabled;
                                            action = TheaterAction::ToggleSecondarySub(sec_enabled);
                                        }
                                    });
                                });

                                if render_track_select_row(
                                    ui,
                                    tokens,
                                    tr(lang, "关闭次字幕", "Secondary Off"),
                                    state.mpv_state.secondary_sid.is_none(),
                                    true,
                                ) {
                                    action = TheaterAction::SelectSecondarySub(None);
                                }
                                for t in sub_tracks {
                                    let is_pri = active_primary_sid == Some(t.id);
                                    let is_sec = state.mpv_state.secondary_sid == Some(t.id);
                                    let pri_tag = if is_pri {
                                        tr(lang, " · 主字幕", " · Pri")
                                    } else {
                                        ""
                                    };
                                    let lbl = format!(
                                        "#{} {}{}",
                                        t.id,
                                        format_track_short(t, tr(lang, "字幕", "Sub")),
                                        pri_tag
                                    );
                                    if render_track_select_row(ui, tokens, &lbl, is_sec, !is_pri) {
                                        action = TheaterAction::SelectSecondarySub(Some(t.id));
                                    }
                                }

                                hairline_separator(ui, tokens);

                                // Primary & Secondary Subtitle Delays
                                ui.horizontal(|ui| {
                                    ui.label(typography::body_sm(
                                        tr(lang, "主字幕延迟", "Primary Delay"),
                                        tokens.text,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if pill_button(ui, tokens, None, "+0.2s", false).clicked() {
                                            state.primary_sub_delay += 0.2;
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                        ui.label(
                                            RichText::new(format!("{:.1}s", state.primary_sub_delay))
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(tokens.primary),
                                        );
                                        if pill_button(ui, tokens, None, "-0.2s", false).clicked() {
                                            state.primary_sub_delay -= 0.2;
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                    });
                                });

                                ui.horizontal(|ui| {
                                    ui.label(typography::body_sm(
                                        tr(lang, "次字幕延迟", "Secondary Delay"),
                                        tokens.text,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if pill_button(ui, tokens, None, "+0.5s", false).clicked() {
                                            state.secondary_sub_delay += 0.5;
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                        if pill_button(
                                            ui,
                                            tokens,
                                            None,
                                            &format!("{:.1}s", state.secondary_sub_delay),
                                            state.secondary_sub_delay.abs() > 0.05,
                                        )
                                        .clicked()
                                        {
                                            state.secondary_sub_delay = 0.0;
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                        if pill_button(ui, tokens, None, "-0.5s", false).clicked() {
                                            state.secondary_sub_delay -= 0.5;
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                    });
                                });

                                // Secondary Position & Font Size
                                ui.horizontal(|ui| {
                                    ui.label(typography::body_sm(
                                        tr(lang, "次字幕位置", "Secondary Position"),
                                        tokens.text,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("{}%", settings.secondary_sub_pos))
                                                .font(FontId::new(11.5, FontFamily::Monospace))
                                                .color(tokens.primary),
                                        );
                                    });
                                });
                                if ui
                                    .add(
                                        Slider::new(&mut settings.secondary_sub_pos, 0..=100)
                                            .step_by(1.0)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    action = TheaterAction::UpdateSubStyle;
                                }

                                ui.horizontal(|ui| {
                                    ui.label(typography::body_sm(
                                        tr(lang, "次字幕字号", "Secondary Size"),
                                        tokens.text,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} ({:.2}x)",
                                                settings.secondary_sub_font_size,
                                                settings.secondary_sub_font_size as f64
                                                    / settings.sub_font_size.max(1) as f64
                                            ))
                                            .font(FontId::new(11.5, FontFamily::Monospace))
                                            .color(tokens.primary),
                                        );
                                    });
                                });
                                if ui
                                    .add(
                                        Slider::new(&mut settings.secondary_sub_font_size, 20..=96)
                                            .step_by(2.0)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    action = TheaterAction::UpdateSubStyle;
                                }

                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    ui.label(typography::body_sm(
                                        tr(lang, "次字幕 ASS", "Secondary ASS"),
                                        tokens.text,
                                    ));
                                    for (mode, lbl) in [
                                        ("strip", tr(lang, "剥离定位", "Strip")),
                                        ("scale", tr(lang, "缩放", "Scale")),
                                        ("no", tr(lang, "原样", "Preserve")),
                                    ] {
                                        if pill_button(
                                            ui,
                                            tokens,
                                            None,
                                            lbl,
                                            settings.secondary_sub_ass_override == mode,
                                        )
                                        .clicked()
                                        {
                                            settings.secondary_sub_ass_override = mode.to_string();
                                            action = TheaterAction::UpdateSubStyle;
                                        }
                                    }
                                });
                            });
                    });
                },
            );
        });

    if !close_now
        && matches!(action, TheaterAction::None)
        && (ctx.input(|i| i.key_pressed(Key::Escape))
            || (!just_opened && area.response.clicked_elsewhere()))
    {
        close_now = true;
    }

    if close_now {
        state.active_popover = TheaterPopover::None;
        popover_just_opened(ctx, "theater_dualsub_open_frame", false);
    }

    action
}

fn resolve_episode_thumb(
    ep: &Value,
    server_id: &str,
    server: Option<&PublicServerProfile>,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
) -> Option<(egui::TextureId, [u32; 2])> {
    let ep_id = ep.get("Id").and_then(|v| v.as_str()).unwrap_or("");
    if ep_id.is_empty() {
        return None;
    }
    let pri_tag = ep
        .get("ImageTags")
        .and_then(|v| v.get("Primary"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let bd_tag = ep
        .get("BackdropImageTags")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // Check warm cache hits from DetailView / HomeView first
    for max_w in [480u32, 360u32, 320u32] {
        if !bd_tag.is_empty() {
            let k = TextureCache::emby_image_key(
                server_id,
                ep_id,
                "Backdrop",
                &format!("tag={bd_tag}&maxWidth={max_w}&quality=88"),
            );
            if let Some(hit) = textures.get_with_size(&k) {
                return Some(hit);
            }
        }
        let qs = if pri_tag.is_empty() {
            format!("maxWidth={max_w}&quality=88")
        } else {
            format!("tag={pri_tag}&maxWidth={max_w}&quality=88")
        };
        let k = TextureCache::emby_image_key(server_id, ep_id, "Primary", &qs);
        if let Some(hit) = textures.get_with_size(&k) {
            return Some(hit);
        }
    }

    // Best-effort public URL fetch when server URL is available (never embeds tokens)
    if let Some(srv) = server {
        let base = srv.url.trim().trim_end_matches('/');
        if !base.is_empty() && !pri_tag.is_empty() {
            let img_url = format!(
                "{base}/emby/Items/{ep_id}/Images/Primary?tag={pri_tag}&maxWidth=320&quality=88"
            );
            return textures.request_url_image(
                rt,
                bus,
                &img_url,
                Some(srv.proxy_url.as_str()),
                srv.allow_invalid_certs,
                Some(srv.user_agent.as_str()),
                TexturePriority::Visible,
            );
        }
    }

    None
}

fn episode_progress_fraction(ep: &Value, is_active: bool, time_pos: f64, duration: f64) -> f32 {
    if is_active && duration > 1.0 && time_pos > 0.0 {
        return (time_pos / duration).clamp(0.0, 1.0) as f32;
    }
    let ud = match ep.get("UserData") {
        Some(u) => u,
        None => return 0.0,
    };
    if ud.get("Played").and_then(|v| v.as_bool()).unwrap_or(false) {
        return 1.0;
    }
    if let Some(pct) = ud.get("PlayedPercentage").and_then(|v| v.as_f64()) {
        return (pct as f32 / 100.0).clamp(0.0, 1.0);
    }
    let pos = ud
        .get("PlaybackPositionTicks")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let runtime = ep
        .get("RunTimeTicks")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if runtime > 0.0 && pos > 0.0 {
        (pos / runtime).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

fn episode_meta_caption(
    ep: &Value,
    is_active: bool,
    time_pos: f64,
    duration: f64,
    lang: UiLang,
) -> String {
    let runtime_ticks = ep
        .get("RunTimeTicks")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    let total_mins = if is_active && duration > 1.0 {
        (duration / 60.0).round().max(1.0) as u64
    } else if runtime_ticks > 0.0 {
        (runtime_ticks / 10_000_000.0 / 60.0).round().max(1.0) as u64
    } else {
        0
    };

    if is_active {
        let rem_sec = (duration - time_pos).max(0.0);
        let rem_mins = (rem_sec / 60.0).round().max(1.0) as u64;
        return match lang {
            UiLang::Zh => format!("正在播放 · 剩余 {rem_mins} 分钟"),
            UiLang::En => format!("Playing · {rem_mins}m left"),
        };
    }

    let ud = ep.get("UserData");
    let played = ud
        .and_then(|u| u.get("Played"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if played {
        return match lang {
            UiLang::Zh => {
                if total_mins > 0 {
                    format!("{total_mins} 分钟 · 已看完")
                } else {
                    "已看完".to_string()
                }
            }
            UiLang::En => {
                if total_mins > 0 {
                    format!("{total_mins}m · Watched")
                } else {
                    "Watched".to_string()
                }
            }
        };
    }

    let pos_ticks = ud
        .and_then(|u| u.get("PlaybackPositionTicks"))
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0);
    if pos_ticks > 0.0 && runtime_ticks > pos_ticks {
        let rem_mins = ((runtime_ticks - pos_ticks) / 10_000_000.0 / 60.0)
            .round()
            .max(1.0) as u64;
        return match lang {
            UiLang::Zh => format!("{total_mins} 分钟 · 剩余 {rem_mins} 分钟"),
            UiLang::En => format!("{total_mins}m · {rem_mins}m left"),
        };
    }

    if total_mins > 0 {
        match lang {
            UiLang::Zh => format!("{total_mins} 分钟"),
            UiLang::En => format!("{total_mins} min"),
        }
    } else {
        tr(lang, "待播放", "Ready").to_string()
    }
}

fn season_display_label(season: &Value, ep_count_fallback: Option<usize>, active: bool, lang: UiLang) -> String {
    let base = season
        .get("Name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if let Some(num) = season.get("IndexNumber").and_then(|v| v.as_u64()) {
                match lang {
                    UiLang::Zh => format!("第 {num} 季"),
                    UiLang::En => format!("Season {num}"),
                }
            } else {
                tr(lang, "本季", "Season").to_string()
            }
        });

    let cnt = season
        .get("ChildCount")
        .and_then(|v| v.as_u64())
        .or_else(|| ep_count_fallback.filter(|_| active).map(|c| c as u64));

    if active {
        if let Some(c) = cnt {
            return match lang {
                UiLang::Zh => format!("{base} · {c} 集"),
                UiLang::En => format!("{base} · {c} Eps"),
            };
        }
    }
    base
}

#[allow(clippy::too_many_arguments)]
fn render_episodes_drawer(
    ctx: &egui::Context,
    tokens: &ThemeTokens,
    lang: UiLang,
    settings: &mut PlayerSettings,
    server: Option<&PublicServerProfile>,
    state: &mut TheaterPlayerState,
    textures: &mut TextureCache,
    rt: &tokio::runtime::Handle,
    bus: &CoreEventBus,
    drawer_t: f32,
    ambient_color: Option<Color32>,
) -> TheaterAction {
    let screen = ctx.content_rect();
    let drawer_w = EPISODE_DRAWER_WIDTH.min((screen.width() * 0.45).max(240.0));
    let drawer_h = screen.height().max(280.0);
    let pos = pos2(screen.max.x - drawer_w * drawer_t, screen.min.y);
    let on_opaque_canvas = ctx.viewport_id() == egui::ViewportId::ROOT && drawer_t >= 0.99;
    let mut action = TheaterAction::None;

    let series_name = state
        .episodes
        .first()
        .and_then(|e| e.get("SeriesName"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| state.title.split(" · ").next().unwrap_or(&state.title));

    let active_season_id = state.selected_season_id.clone().or_else(|| {
        state
            .seasons
            .first()
            .and_then(|s| s.get("Id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    });

    let active_season_name = state
        .seasons
        .iter()
        .find(|s| s.get("Id").and_then(|v| v.as_str()) == active_season_id.as_deref())
        .and_then(|s| s.get("Name").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            if let Some(snum) = state
                .episodes
                .first()
                .and_then(|e| e.get("ParentIndexNumber"))
                .and_then(|v| v.as_u64())
            {
                match lang {
                    UiLang::Zh => format!("第 {snum} 季"),
                    UiLang::En => format!("Season {snum}"),
                }
            } else {
                tr(lang, "全部剧集", "All Episodes").to_string()
            }
        });

    let subtitle_line = match lang {
        UiLang::Zh => format!(
            "{series_name} · {active_season_name} (共 {} 集)",
            state.episodes.len()
        ),
        UiLang::En => format!(
            "{series_name} · {active_season_name} ({} Episodes)",
            state.episodes.len()
        ),
    };

    Area::new(Id::unique("theater_episodes_drawer"))
        .order(Order::Middle)
        .interactable(state.episodes_drawer_open)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_opacity(drawer_t);
            frosted_glass_frame(
                ui,
                tokens,
                0.0,
                Some(tokens.sidebar_frosted_tint),
                on_opaque_canvas,
                |ui| {
                    Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                        ui.set_width((drawer_w - 32.0).max(200.0));
                        ui.set_height((drawer_h - 32.0).max(240.0));
                        let panel_rect = Rect::from_min_size(pos, vec2(drawer_w, drawer_h));
                        if state.mpv_state.embedded {
                            if let Some(c) = ambient_color {
                                let edge_tint = Color32::from_rgba_unmultiplied(
                                    c.r(),
                                    c.g(),
                                    c.b(),
                                    (14.0 * drawer_t).round().clamp(0.0, 14.0) as u8,
                                );
                                let header_grad = Rect::from_min_size(
                                    panel_rect.min,
                                    vec2(drawer_w, 96.0_f32.min(drawer_h)),
                                );
                                paint_osd_gradient(ui, header_grad, edge_tint, Color32::TRANSPARENT);
                            }
                        }
                        ui.painter().line_segment(
                            [panel_rect.left_top(), panel_rect.left_bottom()],
                            Stroke::new(1.0, tokens.border),
                        );

                    ui.spacing_mut().item_spacing.y = 12.0;

                    // Top Drawer Header + X Close
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.set_max_width((drawer_w - 72.0).max(140.0));
                            ui.label(typography::headline_md(
                                tr(lang, "剧集列表", "Episodes"),
                                tokens.text,
                            ));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&subtitle_line)
                                        .size(12.0)
                                        .color(tokens.muted),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                            if icon_circle_button(
                                ui,
                                tokens,
                                28.0,
                                regular::X,
                                false,
                                Some(tr(lang, "收起剧集抽屉", "Close Episode Drawer")),
                            )
                            .clicked()
                            {
                                state.episodes_drawer_open = false;
                            }
                        });
                    });

                    // Season Switcher Tabs (>1 season) or Single Current-Season Header (<=1 season)
                    if state.seasons.len() > 1 {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                            for season in &state.seasons {
                                let sid = season.get("Id").and_then(|v| v.as_str()).unwrap_or("");
                                if sid.is_empty() {
                                    continue;
                                }
                                let active = active_season_id.as_deref() == Some(sid);
                                let lbl = season_display_label(
                                    season,
                                    Some(state.episodes.len()),
                                    active,
                                    lang,
                                );
                                let fill = if active {
                                    tokens.surface_highest
                                } else {
                                    tokens.surface
                                };
                                let border = if active {
                                    tokens.border_strong
                                } else {
                                    tokens.border
                                };
                                let fg = if active { tokens.text } else { tokens.muted };
                                let btn = egui::Button::new(
                                    RichText::new(lbl)
                                        .font(FontId::new(12.0, FontFamily::Monospace))
                                        .strong()
                                        .color(fg),
                                )
                                .fill(fill)
                                .stroke(Stroke::new(1.0, border))
                                .corner_radius(CornerRadius::same(16))
                                .min_size(vec2(0.0, 28.0));
                                if ui
                                    .add(btn)
                                    .on_hover_cursor(CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    state.selected_season_id = Some(sid.to_string());
                                    state.pending_season_select = Some(sid.to_string());
                                    // Persistence invariant: keep episodes_drawer_open == true
                                    state.episodes_drawer_open = true;
                                }
                            }
                        });
                    } else if let Some(single) = state.seasons.first() {
                        let lbl = season_display_label(
                            single,
                            Some(state.episodes.len()),
                            true,
                            lang,
                        );
                        Frame::new()
                            .fill(tokens.surface)
                            .stroke(Stroke::new(1.0, tokens.border))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(lbl)
                                        .font(FontId::new(11.5, FontFamily::Monospace))
                                        .strong()
                                        .color(tokens.text),
                                );
                            });
                    }

                    // Bottom Auto-Play Footer height reservation
                    let footer_h = 56.0;
                    let scroll_h = (ui.available_height() - footer_h - 12.0).max(120.0);

                    ScrollArea::vertical()
                        .id_salt("theater_episodes_drawer_scroll")
                        .max_height(scroll_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 8.0;
                            if state.episodes.is_empty() {
                                Frame::new()
                                    .fill(tokens.surface)
                                    .stroke(Stroke::new(1.0, tokens.border))
                                    .corner_radius(CornerRadius::same(radii::MD as u8))
                                    .inner_margin(Margin::same(16))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.vertical_centered(|ui| {
                                            ui.label(typography::body_sm(
                                                tr(lang, "暂无更多剧集", "No episodes available"),
                                                tokens.muted,
                                            ));
                                        });
                                    });
                            } else {
                                for (idx, ep) in state.episodes.iter().enumerate() {
                                    let ep_id =
                                        ep.get("Id").and_then(|v| v.as_str()).unwrap_or("");
                                    let ep_name = ep
                                        .get("Name")
                                        .and_then(|v| v.as_str())
                                        .unwrap_or("Episode");
                                    let ep_num = ep
                                        .get("IndexNumber")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or((idx + 1) as u64);
                                    let active = !ep_id.is_empty() && ep_id == state.item_id;
                                    let tex = resolve_episode_thumb(
                                        ep,
                                        &state.server_id,
                                        server,
                                        textures,
                                        rt,
                                        bus,
                                    );
                                    let frac = episode_progress_fraction(
                                        ep,
                                        active,
                                        state.mpv_state.time_pos,
                                        state.mpv_state.duration,
                                    );
                                    let meta = episode_meta_caption(
                                        ep,
                                        active,
                                        state.mpv_state.time_pos,
                                        state.mpv_state.duration,
                                        lang,
                                    );
                                    let title = format!("{ep_num}. {ep_name}");

                                    let card_w = ui.available_width();
                                    let card_h = 79.0;
                                    let (card_rect, card_resp) = ui.allocate_exact_size(
                                        vec2(card_w, card_h),
                                        Sense::click(),
                                    );
                                    let hovered = card_resp.hovered();
                                    let ep_hover = ease_out_cubic(ui.ctx().animate_bool_with_time(
                                        card_resp.id.with("ep_card_hover"),
                                        hovered,
                                        0.12,
                                    ));

                                    if ui.is_rect_visible(card_rect) {
                                        let p = ui.painter();
                                        let card_cr = CornerRadius::same(radii::MD as u8);
                                        let idle_bg = tokens.surface.gamma_multiply(0.65);
                                        let bg = if active {
                                            tokens.surface_high
                                        } else {
                                            idle_bg.lerp_to_gamma(tokens.surface, ep_hover)
                                        };
                                        let border = if active {
                                            Stroke::new(1.5, tokens.primary)
                                        } else {
                                            Stroke::new(
                                                1.0,
                                                Color32::TRANSPARENT
                                                    .lerp_to_gamma(tokens.border_strong, ep_hover),
                                            )
                                        };
                                        p.rect(card_rect, card_cr, bg, border, StrokeKind::Inside);

                                        // 112x63 16:9 thumbnail
                                        let thumb_rect = Rect::from_min_size(
                                            pos2(card_rect.min.x + 8.0, card_rect.min.y + 8.0),
                                            vec2(112.0, 63.0),
                                        );
                                        let thumb_cr = CornerRadius::same(radii::SM as u8);
                                        if let Some((tid, tsz)) = tex {
                                            Image::from_texture((tid, vec2(112.0, 63.0)))
                                                .uv(cover_uv_rect(tsz, vec2(112.0, 63.0)))
                                                .corner_radius(thumb_cr)
                                                .paint_at(ui, thumb_rect);
                                        } else {
                                            p.rect_filled(
                                                thumb_rect,
                                                thumb_cr,
                                                tokens.surface_highest,
                                            );
                                            paint_icon(
                                                ui,
                                                thumb_rect.center(),
                                                regular::FILM_STRIP,
                                                20.0,
                                                tokens.muted.gamma_multiply(0.65),
                                            );
                                        }

                                        // Active monochrome indicator dot
                                        if active {
                                            p.circle_filled(
                                                pos2(thumb_rect.max.x - 8.0, thumb_rect.min.y + 8.0),
                                                4.5,
                                                tokens.primary,
                                            );
                                        }

                                        // Bottom 4px progress bar inside thumbnail
                                        if frac > 0.01 {
                                            let bar_rect = Rect::from_min_max(
                                                pos2(thumb_rect.min.x, thumb_rect.max.y - 4.0),
                                                thumb_rect.max,
                                            );
                                            p.rect_filled(
                                                bar_rect,
                                                CornerRadius::ZERO,
                                                tokens.surface_highest,
                                            );
                                            p.rect_filled(
                                                Rect::from_min_max(
                                                    bar_rect.min,
                                                    pos2(
                                                        bar_rect.min.x
                                                            + bar_rect.width() * frac,
                                                        bar_rect.max.y,
                                                    ),
                                                ),
                                                CornerRadius::ZERO,
                                                tokens.primary,
                                            );
                                        }

                                        // Title + metadata column
                                        let text_x = thumb_rect.max.x + 10.0;
                                        let text_w = (card_rect.max.x - text_x - 8.0).max(40.0);
                                        let title_col =
                                            if active { tokens.primary } else { tokens.text };
                                        let mut title_job =
                                            egui::text::LayoutJob::simple_singleline(
                                                title,
                                                FontId::proportional(14.0),
                                                title_col,
                                            );
                                        title_job.wrap =
                                            egui::epaint::text::TextWrapping::truncate_at_width(
                                                text_w,
                                            );
                                        let title_galley = p.layout_job(title_job);
                                        p.galley(
                                            pos2(text_x, card_rect.min.y + 18.0),
                                            title_galley,
                                            title_col,
                                        );

                                        let meta_col =
                                            if active { tokens.text } else { tokens.muted };
                                        let mut meta_job =
                                            egui::text::LayoutJob::simple_singleline(
                                                meta,
                                                FontId::proportional(12.0),
                                                meta_col,
                                            );
                                        meta_job.wrap =
                                            egui::epaint::text::TextWrapping::truncate_at_width(
                                                text_w,
                                            );
                                        let meta_galley = p.layout_job(meta_job);
                                        p.galley(
                                            pos2(text_x, card_rect.min.y + 42.0),
                                            meta_galley,
                                            meta_col,
                                        );
                                    }

                                    if card_resp
                                        .on_hover_cursor(CursorIcon::PointingHand)
                                        .clicked()
                                        && !ep_id.is_empty()
                                    {
                                        // Persistence invariant: keep episodes_drawer_open == true
                                        state.episodes_drawer_open = true;
                                        action = TheaterAction::SwitchEpisode(ep_id.to_string());
                                    }
                                }
                            }
                        });

                    // Bottom Auto-Play Next Toggle
                    hairline_separator(ui, tokens);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(typography::label_lg(
                                tr(lang, "自动连播下一集", "Auto-Play Next"),
                                tokens.text,
                            ));
                            ui.label(typography::body_sm(
                                tr(lang, "片尾倒计时 10 秒切换", "Switch after 10s outro"),
                                tokens.muted,
                            ));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if cinepulse_switch(
                                ui,
                                tokens,
                                "theater_drawer_autoplay_switch",
                                &mut settings.auto_play_next,
                            ) {
                                // Persistence invariant: keep episodes_drawer_open == true
                                state.episodes_drawer_open = true;
                                action = TheaterAction::UpdatePlayerSettings(settings.clone());
                            }
                        });
                    });
                    });
                },
            );
        });

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::fonts::install_fonts;
    use crate::ui::theme::ThemeMode;
    use serde_json::json;
    use uuid::Uuid;

    fn collect_text_shapes(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String, Color32)> {
        fn walk(shape: &Shape, out: &mut Vec<(Rect, String, Color32)>) {
            match shape {
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                Shape::Text(ts) => {
                    let col = ts
                        .override_text_color
                        .or_else(|| ts.galley.job.sections.first().map(|s| s.format.color))
                        .unwrap_or(Color32::TRANSPARENT);
                    out.push((ts.visual_bounding_rect(), ts.galley.text().to_string(), col));
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    fn collect_text_bounds(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, String)> {
        collect_text_shapes(shapes)
            .into_iter()
            .map(|(r, t, _)| (r, t))
            .collect()
    }

    fn has_callback(shape: &Shape) -> bool {
        match shape {
            Shape::Callback(_) => true,
            Shape::Vec(v) => v.iter().any(has_callback),
            _ => false,
        }
    }

    fn sample_server() -> PublicServerProfile {
        PublicServerProfile {
            id: "srv-1".into(),
            name: "Home NAS (Emby)".into(),
            url: "http://127.0.0.1:8096".into(),
            backup_urls: vec!["http://127.0.0.1:8097".into()],
            username: "viewer".into(),
            user_id: "u-1".into(),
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
        }
    }

    fn sample_theater_state() -> TheaterPlayerState {
        let mut state = TheaterPlayerState::default();
        state.active = true;
        state.server_id = "srv-1".into();
        state.item_id = "ep-5".into();
        state.series_id = "series-1".into();
        state.title = "双城之战 · S02 E05 - 荆棘与玫瑰".into();
        state.subtitle = "Home NAS (Emby)".into();
        state.seasons = vec![
            json!({ "Id": "season-1", "Name": "第 1 季", "IndexNumber": 1, "ChildCount": 9 }),
            json!({ "Id": "season-2", "Name": "第 2 季", "IndexNumber": 2, "ChildCount": 9 }),
        ];
        state.selected_season_id = Some("season-2".into());
        state.episodes = vec![
            json!({
                "Id": "ep-4",
                "Name": "把城市染成蓝色",
                "SeriesName": "双城之战",
                "IndexNumber": 4,
                "ParentIndexNumber": 2,
                "RunTimeTicks": 24_000_000_000_i64,
                "UserData": { "Played": true }
            }),
            json!({
                "Id": "ep-5",
                "Name": "荆棘与玫瑰",
                "SeriesName": "双城之战",
                "IndexNumber": 5,
                "ParentIndexNumber": 2,
                "RunTimeTicks": 25_380_000_000_i64,
                "UserData": { "Played": false, "PlaybackPositionTicks": 11_640_000_000_i64 }
            }),
        ];
        state.mpv_state = MpvStateSnapshot {
            running: true,
            embedded: true,
            pause: false,
            time_pos: 1164.0,
            duration: 2538.0,
            volume: 100.0,
            speed: 1.0,
            video_width: 3840,
            video_height: 2160,
            video_fps: 23.976,
            video_bitrate: 68_400_000.0,
            video_codec: "hevc".into(),
            video_gamma: "dolbyvision".into(),
            hwdec_current: "d3d11va".into(),
            audio_codec: "eac3".into(),
            audio_channels: "7.1".into(),
            cache_duration: 18.5,
            track_list: vec![
                json!({ "id": 1, "type": "audio", "title": "英语 Atmos", "lang": "eng", "codec": "eac3", "selected": true }),
                json!({ "id": 2, "type": "audio", "title": "国语配音", "lang": "chi", "codec": "aac", "selected": false }),
                json!({ "id": 1, "type": "sub", "title": "简繁双语", "lang": "chi", "codec": "ass", "selected": true }),
                json!({ "id": 2, "type": "sub", "title": "English", "lang": "eng", "codec": "srt", "selected": false }),
            ],
            chapter_list: vec![
                json!({ "title": "OP", "time": 0.0 }),
                json!({ "title": "Part A", "time": 88.0 }),
                json!({ "title": "ED", "time": 2400.0 }),
            ],
            primary_sid: Some(1),
            secondary_sid: Some(2),
            secondary_sub_visibility: true,
            ..Default::default()
        };
        state.media_segments = vec![MediaSegment {
            id: "intro-1".into(),
            segment_type: "Intro".into(),
            start_seconds: 0.0,
            end_seconds: 88.0,
        }];
        state.server_ping_ms = Some(28);
        state
    }

    #[test]
    fn episodes_drawer_open_persists_across_episode_click_season_switch_and_autoplay_toggle() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_persist_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();

        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        let mut state = sample_theater_state();
        state.episodes_drawer_open = true;

        let mut run_step = |time: f64,
                            events: Vec<egui::Event>,
                            st: &mut TheaterPlayerState,
                            set: &mut PlayerSettings| {
            let mut act = TheaterAction::None;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                act = render_theater_overlay(
                    ui,
                    &tokens,
                    UiLang::Zh,
                    set,
                    Some(&server),
                    st,
                    &mut textures,
                    rt.handle(),
                    &bus,
                    &thumbnails,
                );
            });
            out.textures_delta.clear();
            (act, out.shapes)
        };

        let _ = run_step(0.0, vec![], &mut state, &mut settings);
        let (_, shapes) = run_step(0.02, vec![], &mut state, &mut settings);
        let texts = collect_text_bounds(&shapes);

        // 1. Click season 1 tab
        let s1_center = texts
            .iter()
            .find(|(_, t)| t.contains("第 1 季"))
            .map(|(r, _)| r.center())
            .expect("Season 1 tab must render");
        for (dt, pressed) in [(0.05, true), (0.10, false)] {
            let _ = run_step(
                dt,
                vec![
                    egui::Event::PointerMoved(s1_center),
                    egui::Event::PointerButton {
                        pos: s1_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut state,
                &mut settings,
            );
        }
        assert!(state.episodes_drawer_open, "drawer stays open on season switch");
        assert_eq!(state.selected_season_id.as_deref(), Some("season-1"));
        assert_eq!(state.pending_season_select.as_deref(), Some("season-1"));

        // 2. Click episode 4 card
        let ep4_center = texts
            .iter()
            .find(|(_, t)| t.contains("4. 把城市染成蓝色"))
            .map(|(r, _)| r.center())
            .expect("Episode 4 card must render");
        let mut switched_ep = None;
        for (dt, pressed) in [(0.15, true), (0.20, false)] {
            let (act, _) = run_step(
                dt,
                vec![
                    egui::Event::PointerMoved(ep4_center),
                    egui::Event::PointerButton {
                        pos: ep4_center,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut state,
                &mut settings,
            );
            if let TheaterAction::SwitchEpisode(eid) = act {
                switched_ep = Some(eid);
            }
        }
        assert_eq!(switched_ep.as_deref(), Some("ep-4"));
        assert!(
            state.episodes_drawer_open,
            "drawer MUST remain open after SwitchEpisode click"
        );

        // 3. Toggle auto_play_next switch in drawer footer
        let drawer_rect = ctx
            .memory(|m| m.area_rect(Id::unique("theater_episodes_drawer")))
            .expect("drawer area rect");
        let autoplay_row_rect = texts
            .iter()
            .find(|(_, t)| t == "自动连播下一集")
            .map(|(r, _)| *r)
            .expect("auto-play label");
        let switch_pos = pos2(drawer_rect.max.x - 38.0, autoplay_row_rect.center().y + 6.0);
        let initial_auto = settings.auto_play_next;
        let mut updated_settings = false;
        for (dt, pressed) in [(0.25, true), (0.30, false)] {
            let (act, _) = run_step(
                dt,
                vec![
                    egui::Event::PointerMoved(switch_pos),
                    egui::Event::PointerButton {
                        pos: switch_pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                &mut state,
                &mut settings,
            );
            if matches!(act, TheaterAction::UpdatePlayerSettings(_)) {
                updated_settings = true;
            }
        }
        assert_ne!(settings.auto_play_next, initial_auto);
        assert!(updated_settings);
        assert!(
            state.episodes_drawer_open,
            "drawer MUST remain open after toggling auto_play_next"
        );

        // 4. Pressing Esc closes episodes_drawer_open
        let mut out_esc = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(0.35),
                events: vec![egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |_| {
                let act = handle_theater_hotkeys(&ctx, &mut state);
                assert!(act.is_none());
            },
        );
        out_esc.textures_delta.clear();
        assert!(!state.episodes_drawer_open, "Esc must close episode drawer");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bottom_right_popovers_clamp_left_of_episode_drawer_when_open() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_clamp_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0));
        let max_allowed_x = screen_rect.right() - EPISODE_DRAWER_POPOVER_GAP;

        let cases: &[(TheaterPopover, bool, &str)] = &[
            (TheaterPopover::DualSub, false, "theater_dual_sub_popover"),
            (TheaterPopover::VideoControls, false, "video_controls_popover_area"),
            (TheaterPopover::Chapters, false, "theater_chapters_popover"),
            (TheaterPopover::AbLoop, false, "theater_ab_loop_popover"),
            (TheaterPopover::Speed, false, "theater_speed_popover"),
            (TheaterPopover::Audio, false, "theater_audio_popover"),
            (TheaterPopover::RouteSwitch, false, "route_switch_popover_area"),
            (TheaterPopover::None, true, "danmaku_drawer_area"),
        ];

        for (popover, danmaku_open, area_key) in cases {
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let mut settings = PlayerSettings::default();
            let mut state = sample_theater_state();
            state.episodes_drawer_open = true;
            state.active_popover = *popover;
            state.danmaku.drawer_open = *danmaku_open;

            for frame in 0..=6 {
                let raw = egui::RawInput {
                    screen_rect: Some(screen_rect),
                    time: Some(frame as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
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
                });
                out.textures_delta.clear();
            }

            let drawer_rect = ctx
                .memory(|m| m.area_rect(Id::unique("theater_episodes_drawer")))
                .expect("episode drawer area rect");
            assert!(
                (drawer_rect.width() - EPISODE_DRAWER_WIDTH).abs() <= 1.0,
                "drawer width should be 320px, got {}",
                drawer_rect.width()
            );
            assert!(
                (drawer_rect.min.x - (screen_rect.max.x - EPISODE_DRAWER_WIDTH)).abs() <= 1.0,
                "drawer min.x should settle at screen.max.x - 320.0 ({}), got {}",
                screen_rect.max.x - EPISODE_DRAWER_WIDTH,
                drawer_rect.min.x
            );

            let pop_rect = ctx
                .memory(|m| m.area_rect(Id::unique(*area_key)))
                .unwrap_or_else(|| panic!("expected area rect for {area_key}"));
            assert!(
                pop_rect.max.x <= max_allowed_x + 0.5,
                "{area_key} right edge ({}) exceeded max_allowed_x ({max_allowed_x}) while episode drawer starts at {}",
                pop_rect.max.x,
                drawer_rect.min.x
            );
            assert!(
                pop_rect.max.x < drawer_rect.min.x,
                "{area_key} ({pop_rect:?}) overlapped episode drawer ({drawer_rect:?})"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn theater_overlay_renders_cleanly_in_dark_light_and_secondary_viewport() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_modes_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();

        let ctx = egui::Context::default();
        install_fonts(&ctx);

        for (mode, lang) in [
            (ThemeMode::Dark, UiLang::Zh),
            (ThemeMode::Light, UiLang::En),
        ] {
            let tokens = ThemeTokens::for_mode(mode);
            let mut settings = PlayerSettings::default();
            let mut state = sample_theater_state();
            state.episodes_drawer_open = true;
            state.active_popover = TheaterPopover::DualSub;

            let mut shapes = Vec::new();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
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
                });
                out.textures_delta.clear();
                shapes = out.shapes;
            }
            let texts = collect_text_shapes(&shapes);
            assert!(texts.iter().any(|(_, t, _)| t.contains("4K DV")));
            let time_col = texts
                .iter()
                .find(|(_, t, _)| t.contains("19:24 / 42:18"))
                .map(|(_, _, col)| *col)
                .expect("19:24 / 42:18 OSD time rendered");
            assert_eq!(
                time_col,
                Color32::from_rgb(245, 245, 247),
                "Theater OSD ink must remain crisp #F5F5F7 in both Dark & Light modes ({mode:?})"
            );
        }

        // Secondary viewport (NERV-Theater-Overlay) must skip GL Kawase callbacks
        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay");
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            secondary_vp,
            egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                focused: Some(true),
                ..Default::default()
            },
        );
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        let mut state = sample_theater_state();
        state.episodes_drawer_open = true;
        state.active_popover = TheaterPopover::DualSub;
        let mut sec_shapes = Vec::new();
        for step in 0..2 {
            let raw_sec = egui::RawInput {
                viewport_id: secondary_vp,
                viewports: viewports.clone(),
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(step as f64 * 0.05),
                ..Default::default()
            };
            let mut out_sec = ctx.run_ui(raw_sec, |ui| {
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
            });
            out_sec.textures_delta.clear();
            sec_shapes = out_sec.shapes;
        }
        assert!(
            !sec_shapes.iter().any(|cs| has_callback(&cs.shape)),
            "secondary theater_overlay viewport must never emit GL PaintCallbacks"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_track_short_deduplicates_codec_suffix() {
        let ass_dup = ParsedTrack {
            id: 1,
            kind: "sub".into(),
            title: "内嵌繁简特效 ASS".into(),
            lang: "chi".into(),
            codec: "ass".into(),
            selected: true,
            external: false,
            main_selection: None,
        };
        assert_eq!(format_track_short(&ass_dup, "Sub"), "内嵌繁简特效 ASS");

        let srt_subrip = ParsedTrack {
            id: 2,
            kind: "sub".into(),
            title: "外挂简中字幕 SRT".into(),
            lang: "chi".into(),
            codec: "subrip".into(),
            selected: false,
            external: true,
            main_selection: None,
        };
        assert_eq!(format_track_short(&srt_subrip, "Sub"), "外挂简中字幕 SRT");

        let aac_dup = ParsedTrack {
            id: 1,
            kind: "audio".into(),
            title: "Japanese AAC 2.0".into(),
            lang: "jpn".into(),
            codec: "aac".into(),
            selected: true,
            external: false,
            main_selection: None,
        };
        assert_eq!(format_track_short(&aac_dup, "Audio"), "Japanese AAC 2.0");

        let plain_srt = ParsedTrack {
            id: 3,
            kind: "sub".into(),
            title: "English".into(),
            lang: "eng".into(),
            codec: "srt".into(),
            selected: false,
            external: false,
            main_selection: None,
        };
        assert_eq!(format_track_short(&plain_srt, "Sub"), "English SRT");
    }

    #[test]
    fn top_osd_left_metadata_never_intersects_right_controls_at_960px_with_1411ms_latency() {
        use crate::core::danmaku::DanmakuItem;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_toposd_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let mut server = sample_server();
        server.name = "Anime 动漫服".into();

        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        let mut state = sample_theater_state();
        state.title = "新世纪福音战士：终极测试篇 · S01E01 - 超长标题测试检验不重叠".into();
        state.server_ping_ms = Some(1411);
        state.danmaku.items = vec![DanmakuItem {
            time: 1.0,
            mode: 1,
            color: "#FFFFFF".into(),
            text: "hi".into(),
        }];

        for width in [960.0_f32, 1280.0_f32] {
            let mut shapes = Vec::new();
            for step in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 620.0))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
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
                });
                out.textures_delta.clear();
                shapes = out.shapes;
            }

            let texts = collect_text_bounds(&shapes);
            let top_texts: Vec<&(Rect, String)> =
                texts.iter().filter(|(r, _)| r.max.y <= 70.0).collect();

            let right_min_x = top_texts
                .iter()
                .filter(|(_, t)| {
                    t.contains("1411ms") || t.contains("弹幕") || t.contains("剧集列表")
                })
                .map(|(r, _)| r.min.x)
                .fold(f32::INFINITY, f32::min);
            assert!(
                right_min_x.is_finite(),
                "expected right-side top OSD controls at width {width}"
            );

            let left_texts: Vec<&&(Rect, String)> = top_texts
                .iter()
                .filter(|(_, t)| {
                    t.contains("新世纪") || t.contains("4K DV") || t.contains("音轨：")
                })
                .collect();
            assert!(
                !left_texts.is_empty(),
                "expected left-side top OSD texts at width {width}"
            );
            for (rect, txt) in left_texts {
                assert!(
                    rect.max.x < right_min_x - 4.0,
                    "left top OSD text '{txt}' ({rect:?}) overlapped right controls (min_x={right_min_x}) at width {width}"
                );
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn danmaku_render_rect_and_lanes_start_below_stats_hud_when_show_stats_true() {
        use crate::core::danmaku::DanmakuItem;

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_dmstats_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();

        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);
        let mut settings = PlayerSettings::default();
        settings.danmaku_enabled = true;
        let mut state = sample_theater_state();
        state.show_stats = true;
        state.mpv_state.time_pos = 2.0;
        state.danmaku.items = vec![
            DanmakuItem {
                time: 1.0,
                mode: 5,
                color: "#F5F5F7".into(),
                text: "顶部测试弹幕".into(),
            },
            DanmakuItem {
                time: 1.5,
                mode: 1,
                color: "#FFFFFF".into(),
                text: "滚动测试弹幕".into(),
            },
        ];

        let mut shapes = Vec::new();
        for step in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0))),
                time: Some(step as f64 * 0.05),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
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
            });
            out.textures_delta.clear();
            shapes = out.shapes;
        }

        let stats_rect = ctx
            .memory(|m| m.area_rect(Id::unique("theater_nerd_stats_panel")))
            .expect("stats panel rect");
        let dm_rect = compute_danmaku_canvas_rect(
            Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 720.0)),
            true,
            true,
            true,
            Some(stats_rect.max.y),
        );
        assert!(
            dm_rect.min.y >= stats_rect.max.y,
            "danmaku rect ({dm_rect:?}) must start below stats panel ({stats_rect:?})"
        );

        let texts = collect_text_bounds(&shapes);
        let dm_top = texts
            .iter()
            .find(|(_, t)| t == "顶部测试弹幕")
            .map(|(r, _)| *r)
            .expect("top danmaku should render");
        let dm_scroll = texts
            .iter()
            .find(|(_, t)| t == "滚动测试弹幕")
            .map(|(r, _)| *r)
            .expect("scroll danmaku should render");
        assert!(
            dm_top.min.y >= stats_rect.max.y,
            "top danmaku ({dm_top:?}) overlapped stats panel ({stats_rect:?})"
        );
        assert!(
            dm_scroll.min.y >= stats_rect.max.y,
            "scroll danmaku ({dm_scroll:?}) overlapped stats panel ({stats_rect:?})"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bottom_dock_controls_never_overlap_timestamp_when_episode_drawer_open() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_botdock_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();
        let tokens = ThemeTokens::for_mode(ThemeMode::Dark);

        for (w, h) in [(1280.0_f32, 820.0_f32), (960.0_f32, 620.0_f32)] {
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let mut settings = PlayerSettings::default();
            let mut state = sample_theater_state();
            // Include 3 episodes and select middle one so BOTH Prev & Next episode buttons appear
            state.episodes.push(json!({
                "Id": "ep-6",
                "Name": "余烬重燃",
                "SeriesName": "双城之战",
                "IndexNumber": 6,
                "ParentIndexNumber": 2,
                "RunTimeTicks": 25_380_000_000_i64,
                "UserData": { "Played": false }
            }));
            state.mpv_state.time_pos = 4.0;
            state.mpv_state.duration = 12.0;
            state.episodes_drawer_open = true;

            let mut shapes = Vec::new();
            // Settle drawer_t and osd_t for >= 0.25s (7 steps * 0.05s = 0.30s)
            for step in 0..=6 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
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
                });
                out.textures_delta.clear();
                shapes = out.shapes;
            }

            let dock_rect = ctx
                .memory(|m| m.area_rect(Id::unique("theater_bottom_osd")))
                .expect("bottom dock area rect");
            let speed_anchor = ctx
                .data(|d| d.get_temp::<Pos2>(Id::unique("theater_anchor_speed")))
                .expect("speed button anchor");
            let speed_btn_rect = Rect::from_min_size(speed_anchor, vec2(48.0, 32.0));

            let texts = collect_text_bounds(&shapes);
            let dock_row_texts: Vec<(Rect, String)> = texts
                .into_iter()
                .filter(|(r, _)| r.min.y >= dock_rect.min.y + 30.0 && r.max.y <= dock_rect.max.y)
                .collect();

            let ts_rect = dock_row_texts
                .iter()
                .find(|(_, t)| t == "00:04 / 00:12")
                .map(|(r, _)| *r)
                .expect("00:04 / 00:12 timestamp must render in bottom dock");

            assert!(
                ts_rect.max.x + 8.0 <= speed_btn_rect.min.x,
                "at {w}x{h} with drawer open: timestamp ({ts_rect:?}) overlapped or came too close to speed btn ({speed_btn_rect:?})"
            );

            // Verify zero overlap between left-cluster and right-cluster controls:
            // every dock-row text must lie cleanly at or left of timestamp, OR at or right of speed button.
            for (rect, txt) in &dock_row_texts {
                if txt == "-10" || txt == "+30" || txt == "00:04 / 00:12" {
                    assert!(
                        rect.max.x + 8.0 <= speed_btn_rect.min.x,
                        "left-cluster text '{txt}' ({rect:?}) intruded on right cluster (speed_btn min.x={}) at {w}x{h}",
                        speed_btn_rect.min.x
                    );
                } else if txt == "1.0x" || txt == "音轨/字幕" || txt == "A-B" {
                    assert!(
                        rect.min.x >= speed_btn_rect.min.x - 0.5,
                        "right-cluster text '{txt}' ({rect:?}) overflowed left of speed btn ({}) at {w}x{h}",
                        speed_btn_rect.min.x
                    );
                } else {
                    let in_left = rect.max.x <= ts_rect.max.x + 0.5;
                    let in_right = rect.min.x >= speed_btn_rect.min.x - 0.5;
                    assert!(
                        in_left || in_right,
                        "dock icon/text '{txt}' ({rect:?}) collided with gap between timestamp ({ts_rect:?}) and speed btn ({speed_btn_rect:?}) at {w}x{h}"
                    );
                }
            }

            // Verify pairwise non-overlap across all rendered text bounds in the dock row
            for i in 0..dock_row_texts.len() {
                for j in (i + 1)..dock_row_texts.len() {
                    let (ra, ta) = &dock_row_texts[i];
                    let (rb, tb) = &dock_row_texts[j];
                    assert!(
                        !ra.intersects(*rb),
                        "dock texts '{ta}' ({ra:?}) and '{tb}' ({rb:?}) overlapped at {w}x{h}"
                    );
                }
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn popovers_pin_dark_cinema_glass_and_readable_disabled_tracks_over_bright_video() {
        fn collect_rect_fills(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Color32)> {
            fn walk(shape: &Shape, out: &mut Vec<(Rect, Color32)>) {
                match shape {
                    Shape::Vec(v) => {
                        for s in v {
                            walk(s, out);
                        }
                    }
                    Shape::Rect(rs) => {
                        out.push((rs.rect, rs.fill));
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for cs in shapes {
                walk(&cs.shape, &mut out);
            }
            out
        }

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("tp_popdark_{}", Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = CoreEventBus::noop();
        let thumbnails = Arc::new(ThumbnailManager::with_config_dir(dir.clone()));
        let mut textures = TextureCache::default();
        let server = sample_server();

        let secondary_vp = egui::ViewportId::from_hash_of("theater_overlay");
        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            secondary_vp,
            egui::ViewportInfo {
                parent: Some(egui::ViewportId::ROOT),
                focused: Some(true),
                ..Default::default()
            },
        );

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let tokens = ThemeTokens::for_mode(mode);
            let mut settings = PlayerSettings::default();
            let mut state = sample_theater_state();
            state.episodes_drawer_open = true;
            state.active_popover = TheaterPopover::DualSub;

            let mut sec_shapes = Vec::new();
            for step in 0..=6 {
                let raw_sec = egui::RawInput {
                    viewport_id: secondary_vp,
                    viewports: viewports.clone(),
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0))),
                    time: Some(step as f64 * 0.05),
                    ..Default::default()
                };
                let mut out_sec = ctx.run_ui(raw_sec, |ui| {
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
                });
                out_sec.textures_delta.clear();
                sec_shapes = out_sec.shapes;
            }

            let dual_rect = ctx
                .memory(|m| m.area_rect(Id::unique("theater_dual_sub_popover")))
                .expect("dual sub popover rect");
            let rects = collect_rect_fills(&sec_shapes);
            assert!(
                rects.iter().any(|(r, fill)| {
                    (r.width() - dual_rect.width()).abs() <= 2.0
                        && (r.height() - dual_rect.height()).abs() <= 2.0
                        && *fill == Color32::from_rgba_unmultiplied(16, 16, 20, 244)
                }),
                "DualSub popover in secondary viewport ({mode:?}) must use opaque dark cinema glass alpha=244"
            );

            let texts = collect_text_shapes(&sec_shapes);
            let header_col = texts
                .iter()
                .find(|(_, t, _)| t == "Emby 音轨与字幕")
                .map(|(_, _, c)| *c)
                .expect("DualSub header text");
            assert_eq!(
                header_col,
                Color32::from_rgb(0xF5, 0xF5, 0xF7),
                "DualSub header must be crisp #F5F5F7 in {mode:?}"
            );

            let disabled_col = texts
                .iter()
                .find(|(r, t, _)| dual_rect.contains(r.center()) && t.contains("次字幕") && t.contains("#2"))
                .map(|(_, _, c)| *c)
                .expect("disabled primary track row (#2 ... 次字幕)");
            assert_eq!(
                disabled_col,
                Color32::from_rgb(0x94, 0x94, 0x9E),
                "disabled track row must use readable #94949E in {mode:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
