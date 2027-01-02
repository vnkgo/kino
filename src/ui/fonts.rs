use egui::epaint::text::{FontTweak, HintingTarget, SmoothHinting};
use egui::{Context, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::Arc;

pub const FONT_FAMILY_MEDIUM: &str = "medium";
pub const FONT_FAMILY_BOLD: &str = "bold";
pub const FONT_FAMILY_PHOSPHOR_FILL: &str = "phosphor_fill";

const LATIN_FONT_KEY: &str = "latin_primary";
const LATIN_MEDIUM_FONT_KEY: &str = "latin_medium";
const LATIN_BOLD_FONT_KEY: &str = "latin_bold";
const CJK_FONT_KEY: &str = "cjk_primary";
const CJK_MEDIUM_FONT_KEY: &str = "cjk_medium";
const CJK_BOLD_FONT_KEY: &str = "cjk_bold";
const MONO_FONT_KEY: &str = "mono_primary";

#[inline]
pub fn medium_family() -> FontFamily {
    FontFamily::Name(Arc::from(FONT_FAMILY_MEDIUM))
}

#[inline]
pub fn bold_family() -> FontFamily {
    FontFamily::Name(Arc::from(FONT_FAMILY_BOLD))
}

#[inline]
pub fn medium_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, medium_family())
}

#[inline]
pub fn bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, bold_family())
}

#[inline]
pub fn icon_fill_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, FontFamily::Name(Arc::from(FONT_FAMILY_PHOSPHOR_FILL)))
}

#[inline]
fn smooth_light_tweak(y_offset_factor: f32) -> FontTweak {
    FontTweak {
        y_offset_factor,
        hinting: Some(true),
        hinting_target: HintingTarget::Smooth(SmoothHinting {
            light: true,
            symmetric_rendering: true,
            preserve_linear_metrics: true,
        }),
        ..Default::default()
    }
}

/// Refined Latin sans-serif (Regular 400) placed ahead of CJK in `Proportional` so English labels,
/// badges (`1.0x`, `A-B`, `4K HDR`), and UI numerals look crisp and Apple-proportioned without
/// relying on variable font axis defaults.
const CANDIDATE_LATIN_FONT_FILENAMES: &[&str] = &[
    "SF-Pro-Text-Regular.otf",
    "SFProText-Regular.ttf",
    "SF-Pro-Display-Regular.otf",
    "Inter-Regular.ttf",
    "Inter-Regular.otf",
    "segoeui.ttf",
];

/// Refined Latin Medium/Semibold (500-600) for buttons, card titles, and section headings.
/// `Inter-Medium.ttf` (500) is prioritized ahead of `Inter-SemiBold.ttf` (600) so mixed Latin+CJK
/// strings harmonize seamlessly with `MiSans-Medium.ttf` (500).
const CANDIDATE_LATIN_MEDIUM_FILENAMES: &[&str] = &[
    "SF-Pro-Text-Semibold.otf",
    "SFProText-Semibold.ttf",
    "SF-Pro-Text-Medium.otf",
    "SFProText-Medium.ttf",
    "Inter-Medium.ttf",
    "Inter-Medium.otf",
    "Inter-SemiBold.ttf",
    "Inter-SemiBold.otf",
    "seguisb.ttf",
    "segoeuib.ttf",
];

/// Refined Latin Bold (700) for Hero display titles and primary page headers.
const CANDIDATE_LATIN_BOLD_FILENAMES: &[&str] = &[
    "SF-Pro-Display-Bold.otf",
    "SFProDisplay-Bold.ttf",
    "SF-Pro-Text-Bold.otf",
    "SFProText-Bold.ttf",
    "InterDisplay-Bold.ttf",
    "InterDisplay-Bold.otf",
    "Inter-Bold.ttf",
    "Inter-Bold.otf",
    "segoeuib.ttf",
    "seguisb.ttf",
];

/// Refined Regular-weight (400) CJK sans-serif prioritized over heavier Medium (500) faces so
/// small UI labels (12-14px) stay delicate, sharp, and well-proportioned alongside `latin_primary`.
const CANDIDATE_FONT_FILENAMES: &[&str] = &[
    "PingFangSC-Regular.otf",
    "PingFangSC-Regular.ttf",
    "PingFang-SC-Regular.ttf",
    "MiSans-Regular.ttf",
    "MiSans-Normal.ttf",
    "HarmonyOS_Sans_SC_Regular.ttf",
    "HarmonyOS_SansSC_Regular.ttf",
    "OPPOSans-R.ttf",
    "NotoSansSC-Regular.otf",
    "Noto Sans SC (TrueType).otf",
    "NotoSansSC-Regular.ttf",
    "SourceHanSansSC-Regular.otf",
    "msyh.ttc",
    "Deng.ttf",
    "NotoSansSC-Medium.otf",
    "Noto Sans SC Medium (TrueType).otf",
    "NotoSansSC-Medium.ttf",
    "SourceHanSansSC-Medium.otf",
    "NotoSansSC-VF.ttf",
    "simhei.ttf",
];

/// Refined Medium-weight (500) CJK sans-serif for primary buttons, card titles, and section headings.
const CANDIDATE_CJK_MEDIUM_FILENAMES: &[&str] = &[
    "PingFangSC-Medium.otf",
    "PingFangSC-Medium.ttf",
    "PingFang-SC-Medium.ttf",
    "MiSans-Medium.ttf",
    "HarmonyOS_Sans_SC_Medium.ttf",
    "HarmonyOS_SansSC_Medium.ttf",
    "OPPOSans-M.ttf",
    "NotoSansSC-Medium.otf",
    "Noto Sans SC Medium (TrueType).otf",
    "NotoSansSC-Medium.ttf",
    "SourceHanSansSC-Medium.otf",
    "msyhbd.ttc",
    "Dengb.ttf",
    "NotoSansSC-Bold.otf",
    "Noto Sans SC Bold (TrueType).otf",
];

/// Refined Bold/Semibold-weight (600-700) CJK sans-serif for Hero display titles and page headlines.
const CANDIDATE_CJK_BOLD_FILENAMES: &[&str] = &[
    "PingFangSC-Semibold.otf",
    "PingFangSC-Semibold.ttf",
    "PingFang-SC-Semibold.ttf",
    "MiSans-Semibold.ttf",
    "MiSans-Demibold.ttf",
    "MiSans-Bold.ttf",
    "HarmonyOS_Sans_SC_Bold.ttf",
    "HarmonyOS_SansSC_Bold.ttf",
    "OPPOSans-B.ttf",
    "NotoSansSC-Bold.otf",
    "Noto Sans SC Bold (TrueType).otf",
    "NotoSansSC-Bold.ttf",
    "SourceHanSansSC-Bold.otf",
    "msyhbd.ttc",
    "Dengb.ttf",
    "NotoSansSC-Medium.otf",
    "Noto Sans SC Medium (TrueType).otf",
];

/// Refined Regular-weight (400) tabular monospace prioritized over heavier Semibold (600) faces
/// so live timecodes (`06:43 / 58:06`) and telemetry counters look slender and modern.
const CANDIDATE_MONO_FONT_FILENAMES: &[&str] = &[
    "SFMono-Regular.otf",
    "SFMono-Regular.ttf",
    "JetBrainsMono-Regular.ttf",
    "CascadiaMono.ttf",
    "CascadiaCode.ttf",
    "SourceCodePro-Medium.ttf",
    "SourceCodePro-Regular.ttf",
    "Source Code Pro (TrueType).ttf",
    "SourceCodePro-Semibold.ttf",
    "Source Code Pro Semibold (TrueType).ttf",
    "consola.ttf",
];

fn candidate_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::with_capacity(4);
    if let Some(local_data) = dirs::data_local_dir() {
        dirs.push(local_data.join("Microsoft").join("Windows").join("Fonts"));
    }
    if let Some(windir) = std::env::var_os("WINDIR") {
        dirs.push(PathBuf::from(windir).join("Fonts"));
    } else {
        dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
    }
    dirs
}

fn resolve_first_font_in_dirs(filenames: &[&str], dirs: &[PathBuf]) -> Option<PathBuf> {
    for filename in filenames {
        for dir in dirs {
            let p = dir.join(filename);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn resolve_first_font(filenames: &[&str]) -> Option<PathBuf> {
    let dirs = candidate_font_dirs();
    resolve_first_font_in_dirs(filenames, &dirs)
}

pub fn resolve_installed_latin_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_LATIN_FONT_FILENAMES)
}

pub fn resolve_installed_latin_medium_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_LATIN_MEDIUM_FILENAMES)
}

pub fn resolve_installed_latin_bold_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_LATIN_BOLD_FILENAMES)
}

pub fn resolve_installed_cjk_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_FONT_FILENAMES)
}

pub fn resolve_installed_cjk_medium_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_CJK_MEDIUM_FILENAMES)
}

pub fn resolve_installed_cjk_bold_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_CJK_BOLD_FILENAMES)
}

pub fn resolve_installed_mono_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_MONO_FONT_FILENAMES)
}

fn read_be_u16(data: &[u8], off: usize) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_be_i16(data: &[u8], off: usize) -> Option<i16> {
    let b = data.get(off..off + 2)?;
    Some(i16::from_be_bytes([b[0], b[1]]))
}

fn read_be_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn parse_cmap_format4_pairs(data: &[u8], off: usize) -> Option<Vec<(u32, u32)>> {
    let seg_count = (read_be_u16(data, off + 6)? as usize) / 2;
    let end_off = off.checked_add(14)?;
    let start_off = end_off.checked_add(seg_count * 2 + 2)?;
    let delta_off = start_off.checked_add(seg_count * 2)?;
    let range_off = delta_off.checked_add(seg_count * 2)?;
    let mut pairs = Vec::new();
    for s in 0..seg_count {
        let end_c = read_be_u16(data, end_off + s * 2)?;
        let start_c = read_be_u16(data, start_off + s * 2)?;
        if start_c == 0xFFFF && end_c == 0xFFFF {
            continue;
        }
        if start_c > end_c {
            return None;
        }
        let delta = read_be_i16(data, delta_off + s * 2)? as i32;
        let ro = read_be_u16(data, range_off + s * 2)? as usize;
        for c in start_c..=end_c {
            let gid = if ro == 0 {
                ((c as i32 + delta) & 0xFFFF) as u32
            } else {
                let slot = range_off + s * 2;
                let g_addr = slot
                    .checked_add(ro)?
                    .checked_add((c - start_c) as usize * 2)?;
                let raw = read_be_u16(data, g_addr)?;
                if raw == 0 {
                    0
                } else {
                    ((raw as i32 + delta) & 0xFFFF) as u32
                }
            };
            if gid != 0 {
                pairs.push((c as u32, gid));
            }
        }
    }
    Some(pairs)
}

fn parse_cmap_format12_pairs(data: &[u8], off: usize) -> Option<Vec<(u32, u32)>> {
    let n_groups = read_be_u32(data, off + 12)? as usize;
    let mut pairs = Vec::new();
    for g in 0..n_groups {
        let go = off.checked_add(16 + g * 12)?;
        let sc = read_be_u32(data, go)?;
        let ec = read_be_u32(data, go + 4)?;
        let sg = read_be_u32(data, go + 8)?;
        if sc > ec || ec > 0x10FFFF {
            return None;
        }
        for (idx, cp) in (sc..=ec).enumerate() {
            let gid = sg.saturating_add(idx as u32);
            if gid != 0 {
                pairs.push((cp, gid));
            }
        }
    }
    Some(pairs)
}

/// Strip BMP Private Use Area (`U+E000..=U+F8FF`) mappings from single-face SFNT (`TTF`/`OTF`)
/// primary text fonts in memory so PUA glyphs packed inside fonts like `Inter v4.1` (`U+E000..U+F6C3`)
/// or `SF Pro` (`U+F8FF`) never shadow `egui-phosphor` icon codepoints (`U+E000..U+EE83`).
/// Fonts without BMP PUA glyphs (such as `MiSans` or `Noto Sans SC`) are returned untouched.
fn strip_bmp_pua_from_sfnt_cmap(bytes: &mut Vec<u8>) -> bool {
    let Some(magic) = bytes.get(0..4) else {
        return false;
    };
    if magic != [0x00, 0x01, 0x00, 0x00] && magic != b"OTTO" {
        return false;
    }
    let Some(num_tables) = read_be_u16(bytes, 4) else {
        return false;
    };
    let mut cmap_rec_off = None;
    let mut cmap_off = 0usize;
    for i in 0..(num_tables as usize) {
        let rec = 12 + i * 16;
        let Some(tag) = bytes.get(rec..rec + 4) else {
            return false;
        };
        if tag == b"cmap" {
            let Some(off) = read_be_u32(bytes, rec + 8) else {
                return false;
            };
            cmap_rec_off = Some(rec);
            cmap_off = off as usize;
            break;
        }
    }
    let Some(cmap_rec) = cmap_rec_off else {
        return false;
    };
    let Some(num_sub) = read_be_u16(bytes, cmap_off + 2) else {
        return false;
    };

    let mut sub12_off = None;
    let mut sub4_off = None;
    for i in 0..(num_sub as usize) {
        let r = cmap_off + 4 + i * 8;
        let (Some(pid), Some(_eid), Some(rel)) = (
            read_be_u16(bytes, r),
            read_be_u16(bytes, r + 2),
            read_be_u32(bytes, r + 4),
        ) else {
            return false;
        };
        if pid != 0 && pid != 3 {
            continue;
        }
        let abs = cmap_off.saturating_add(rel as usize);
        let Some(fmt) = read_be_u16(bytes, abs) else {
            continue;
        };
        if fmt == 12 && sub12_off.is_none() {
            sub12_off = Some(abs);
        } else if fmt == 4 && sub4_off.is_none() {
            sub4_off = Some(abs);
        }
    }

    let pairs = if let Some(off12) = sub12_off {
        parse_cmap_format12_pairs(bytes, off12)
    } else if let Some(off4) = sub4_off {
        parse_cmap_format4_pairs(bytes, off4)
    } else {
        None
    };
    let Some(mut pairs) = pairs else {
        return false;
    };

    if !pairs.iter().any(|&(cp, _)| (0xE000..=0xF8FF).contains(&cp)) {
        return false;
    }

    pairs.retain(|&(cp, gid)| gid != 0 && !(0xE000..=0xF8FF).contains(&cp));
    pairs.sort_unstable_by_key(|&(cp, _)| cp);
    pairs.dedup_by_key(|p| p.0);

    // Build Format 4 subtable for BMP codepoints (<= 0xFFFE)
    let mut runs4: Vec<(u16, u16, u16)> = Vec::new();
    for &(cp, gid) in &pairs {
        if cp > 0xFFFE || gid > 0xFFFF {
            continue;
        }
        let (c16, g16) = (cp as u16, gid as u16);
        if let Some(last) = runs4.last_mut() {
            let expected_g = last.2.wrapping_add(c16.wrapping_sub(last.0));
            if last.1.checked_add(1) == Some(c16) && expected_g == g16 {
                last.1 = c16;
                continue;
            }
        }
        runs4.push((c16, c16, g16));
    }
    let seg_count = runs4.len() + 1; // +1 for 0xFFFF sentinel
    let include_fmt4 = 16 + 8 * seg_count <= u16::MAX as usize;

    let mut fmt4 = Vec::new();
    if include_fmt4 {
        let len4 = (16 + 8 * seg_count) as u16;
        let seg_count_x2 = (seg_count * 2) as u16;
        let entry_selector = (seg_count as u32).ilog2() as u16;
        let search_range = 2u16 << entry_selector;
        let range_shift = seg_count_x2 - search_range;

        fmt4.extend_from_slice(&4u16.to_be_bytes());
        fmt4.extend_from_slice(&len4.to_be_bytes());
        fmt4.extend_from_slice(&0u16.to_be_bytes());
        fmt4.extend_from_slice(&seg_count_x2.to_be_bytes());
        fmt4.extend_from_slice(&search_range.to_be_bytes());
        fmt4.extend_from_slice(&entry_selector.to_be_bytes());
        fmt4.extend_from_slice(&range_shift.to_be_bytes());

        for &(_, end_c, _) in &runs4 {
            fmt4.extend_from_slice(&end_c.to_be_bytes());
        }
        fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());
        fmt4.extend_from_slice(&0u16.to_be_bytes()); // reservedPad

        for &(start_c, _, _) in &runs4 {
            fmt4.extend_from_slice(&start_c.to_be_bytes());
        }
        fmt4.extend_from_slice(&0xFFFFu16.to_be_bytes());

        for &(start_c, _, start_g) in &runs4 {
            let delta = ((start_g as i32 - start_c as i32) & 0xFFFF) as u16;
            fmt4.extend_from_slice(&delta.to_be_bytes());
        }
        fmt4.extend_from_slice(&1u16.to_be_bytes()); // sentinel idDelta = 1

        for _ in 0..seg_count {
            fmt4.extend_from_slice(&0u16.to_be_bytes()); // idRangeOffset = 0
        }
    }

    // Build Format 12 subtable for full Unicode codepoints
    let mut groups12: Vec<(u32, u32, u32)> = Vec::new();
    for &(cp, gid) in &pairs {
        if let Some(last) = groups12.last_mut() {
            if last.1.checked_add(1) == Some(cp) && last.2 + (cp - last.0) == gid {
                last.1 = cp;
                continue;
            }
        }
        groups12.push((cp, cp, gid));
    }
    let len12 = (16 + 12 * groups12.len()) as u32;
    let mut fmt12 = Vec::with_capacity(len12 as usize);
    fmt12.extend_from_slice(&12u16.to_be_bytes());
    fmt12.extend_from_slice(&0u16.to_be_bytes());
    fmt12.extend_from_slice(&len12.to_be_bytes());
    fmt12.extend_from_slice(&0u32.to_be_bytes());
    fmt12.extend_from_slice(&(groups12.len() as u32).to_be_bytes());
    for &(sc, ec, sg) in &groups12 {
        fmt12.extend_from_slice(&sc.to_be_bytes());
        fmt12.extend_from_slice(&ec.to_be_bytes());
        fmt12.extend_from_slice(&sg.to_be_bytes());
    }

    let mut new_cmap = Vec::new();
    if include_fmt4 {
        let header_len = 4 + 4 * 8;
        let off4 = header_len as u32;
        let off12 = (header_len + fmt4.len()) as u32;
        new_cmap.extend_from_slice(&0u16.to_be_bytes());
        new_cmap.extend_from_slice(&4u16.to_be_bytes());
        for &(pid, eid, rel) in &[(0u16, 3u16, off4), (0, 4, off12), (3, 1, off4), (3, 10, off12)] {
            new_cmap.extend_from_slice(&pid.to_be_bytes());
            new_cmap.extend_from_slice(&eid.to_be_bytes());
            new_cmap.extend_from_slice(&rel.to_be_bytes());
        }
        new_cmap.extend_from_slice(&fmt4);
        new_cmap.extend_from_slice(&fmt12);
    } else {
        let header_len = 4 + 2 * 8;
        let off12 = header_len as u32;
        new_cmap.extend_from_slice(&0u16.to_be_bytes());
        new_cmap.extend_from_slice(&2u16.to_be_bytes());
        for &(pid, eid, rel) in &[(0u16, 4u16, off12), (3, 10, off12)] {
            new_cmap.extend_from_slice(&pid.to_be_bytes());
            new_cmap.extend_from_slice(&eid.to_be_bytes());
            new_cmap.extend_from_slice(&rel.to_be_bytes());
        }
        new_cmap.extend_from_slice(&fmt12);
    }

    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    let new_cmap_off = bytes.len() as u32;
    let new_cmap_len = new_cmap.len() as u32;

    let mut csum: u32 = 0;
    for chunk in new_cmap.chunks(4) {
        let mut b = [0u8; 4];
        b[..chunk.len()].copy_from_slice(chunk);
        csum = csum.wrapping_add(u32::from_be_bytes(b));
    }

    bytes.extend_from_slice(&new_cmap);
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }

    bytes[cmap_rec + 4..cmap_rec + 8].copy_from_slice(&csum.to_be_bytes());
    bytes[cmap_rec + 8..cmap_rec + 12].copy_from_slice(&new_cmap_off.to_be_bytes());
    bytes[cmap_rec + 12..cmap_rec + 16].copy_from_slice(&new_cmap_len.to_be_bytes());
    true
}

fn load_font_if_present(fonts: &mut FontDefinitions, key: &str, path: Option<PathBuf>) -> bool {
    let Some(p) = path else {
        return false;
    };
    if let Ok(mut bytes) = std::fs::read(&p) {
        strip_bmp_pua_from_sfnt_cmap(&mut bytes);
        let data = FontData::from_owned(bytes).tweak(smooth_light_tweak(0.0));
        fonts.font_data.insert(key.to_string(), Arc::new(data));
        return true;
    }
    false
}

/// Build `FontDefinitions` with a refined Apple-style 3-weight typography stack:
/// - `FontFamily::Proportional` (Regular 400): `latin_primary` (`SF Pro`/`Inter`/`Segoe UI`) ->
///   `cjk_primary` (`PingFang`/`MiSans`/`HarmonyOS`/`Noto Sans SC Regular`/`msyh`) -> `phosphor`.
/// - `FontFamily::Name("medium")` (Medium 500-600): primary CTAs, card titles, section headings.
/// - `FontFamily::Name("bold")` (Semibold/Bold 600-700): Hero display titles & page headlines.
/// - `FontFamily::Monospace` (Regular 400): tabular timecodes & telemetry counters + CJK fallback.
pub fn build_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    let mono_loaded = load_font_if_present(&mut fonts, MONO_FONT_KEY, resolve_installed_mono_font_path());
    let latin_loaded = load_font_if_present(&mut fonts, LATIN_FONT_KEY, resolve_installed_latin_font_path());
    let cjk_loaded = load_font_if_present(&mut fonts, CJK_FONT_KEY, resolve_installed_cjk_font_path());

    let latin_med_loaded = load_font_if_present(
        &mut fonts,
        LATIN_MEDIUM_FONT_KEY,
        resolve_installed_latin_medium_font_path(),
    );
    let cjk_med_loaded = load_font_if_present(
        &mut fonts,
        CJK_MEDIUM_FONT_KEY,
        resolve_installed_cjk_medium_font_path(),
    );

    let latin_bold_loaded = load_font_if_present(
        &mut fonts,
        LATIN_BOLD_FONT_KEY,
        resolve_installed_latin_bold_font_path(),
    );
    let cjk_bold_loaded = load_font_if_present(
        &mut fonts,
        CJK_BOLD_FONT_KEY,
        resolve_installed_cjk_bold_font_path(),
    );

    if mono_loaded {
        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            mono.insert(0, MONO_FONT_KEY.to_string());
        }
    }
    if latin_loaded {
        if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
            prop.insert(0, LATIN_FONT_KEY.to_string());
        }
    }
    if cjk_loaded {
        if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
            let idx = if latin_loaded { 1 } else { 0 };
            prop.insert(idx, CJK_FONT_KEY.to_string());
        }
        if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
            let idx = if mono_loaded { 1 } else { mono.len().min(1) };
            mono.insert(idx, CJK_FONT_KEY.to_string());
        }
    }

    // Register Phosphor Regular + Fill with Light Smooth Hinting so icons stay anti-aliased
    // at small badge sizes, and guarantee strict Proportional priority:
    // [latin_primary?, cjk_primary?, phosphor, ...defaults] so Phosphor never shadows ASCII/CJK.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    if let Some(ph_data) = fonts.font_data.get_mut("phosphor") {
        let mut updated = (**ph_data).clone();
        updated.tweak = smooth_light_tweak(updated.tweak.y_offset_factor);
        *ph_data = Arc::new(updated);
    }
    egui_phosphor::add_font_bytes_as_family(
        &mut fonts,
        FONT_FAMILY_PHOSPHOR_FILL,
        egui_phosphor::Variant::Fill.font_bytes(),
    );
    if let Some(ph_fill_data) = fonts.font_data.get_mut(FONT_FAMILY_PHOSPHOR_FILL) {
        let mut updated = (**ph_fill_data).clone();
        updated.tweak = smooth_light_tweak(updated.tweak.y_offset_factor);
        *ph_fill_data = Arc::new(updated);
    }
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        if let Some(pos) = prop.iter().position(|k| k == "phosphor") {
            let ph = prop.remove(pos);
            let target_idx = (usize::from(latin_loaded) + usize::from(cjk_loaded)).min(prop.len());
            prop.insert(target_idx, ph);
        }
    }

    let prop_fallbacks: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    let build_weighted_chain = |latin_w: Option<&str>, cjk_w: Option<&str>| -> Vec<String> {
        let mut chain = Vec::with_capacity(prop_fallbacks.len() + 2);
        if let Some(k) = latin_w {
            chain.push(k.to_string());
        }
        if let Some(k) = cjk_w {
            chain.push(k.to_string());
        }
        for fb in &prop_fallbacks {
            if !chain.iter().any(|existing| existing == fb) {
                chain.push(fb.clone());
            }
        }
        chain
    };

    fonts.families.insert(
        medium_family(),
        build_weighted_chain(
            latin_med_loaded.then_some(LATIN_MEDIUM_FONT_KEY),
            cjk_med_loaded.then_some(CJK_MEDIUM_FONT_KEY),
        ),
    );
    fonts.families.insert(
        bold_family(),
        build_weighted_chain(
            latin_bold_loaded.then_some(LATIN_BOLD_FONT_KEY),
            cjk_bold_loaded.then_some(CJK_BOLD_FONT_KEY),
        ),
    );

    fonts
}

/// Install CJK + Monospace + Phosphor fonts onto the egui context (call once during app initialization).
pub fn install_fonts(ctx: &Context) {
    let fonts = build_font_definitions();
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_definitions_register_phosphor_after_primary() {
        let defs = build_font_definitions();
        assert!(defs.font_data.contains_key("phosphor"));
        let prop = defs.families.get(&FontFamily::Proportional).unwrap();
        let phosphor_idx = prop.iter().position(|k| k == "phosphor").unwrap();
        assert!(
            phosphor_idx >= 1,
            "phosphor must not be index 0 or it will shadow ASCII glyphs"
        );

        let has_latin = resolve_installed_latin_font_path().is_some();
        let has_cjk = resolve_installed_cjk_font_path().is_some();
        if has_latin {
            assert_eq!(prop.first().map(String::as_str), Some(LATIN_FONT_KEY));
            if has_cjk {
                assert_eq!(prop.get(1).map(String::as_str), Some(CJK_FONT_KEY));
                assert!(phosphor_idx > 1);
            }
        } else if has_cjk {
            assert_eq!(prop.first().map(String::as_str), Some(CJK_FONT_KEY));
        }
        if resolve_installed_mono_font_path().is_some() {
            let mono = defs.families.get(&FontFamily::Monospace).unwrap();
            assert_eq!(mono.first().map(String::as_str), Some(MONO_FONT_KEY));
            if has_cjk {
                assert_eq!(mono.get(1).map(String::as_str), Some(CJK_FONT_KEY));
            }
        }

        // Verify Medium and Bold families are always registered with phosphor fallback
        let med = defs.families.get(&medium_family()).expect("medium family registered");
        let bold = defs.families.get(&bold_family()).expect("bold family registered");
        assert!(med.iter().any(|k| k == "phosphor"));
        assert!(bold.iter().any(|k| k == "phosphor"));
        if resolve_installed_latin_medium_font_path().is_some() {
            assert_eq!(med.first().map(String::as_str), Some(LATIN_MEDIUM_FONT_KEY));
        }
        if resolve_installed_latin_bold_font_path().is_some() {
            assert_eq!(bold.first().map(String::as_str), Some(LATIN_BOLD_FONT_KEY));
        }
    }

    #[test]
    fn inter_and_misans_resolve_ahead_of_segoe_and_yahei() {
        let tmp = std::env::temp_dir().join(format!(
            "kino_inter_misans_test_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        for f in [
            "segoeui.ttf",
            "seguisb.ttf",
            "segoeuib.ttf",
            "msyh.ttc",
            "msyhbd.ttc",
            "NotoSansSC-Regular.otf",
            "NotoSansSC-Medium.otf",
            "Inter-Regular.ttf",
            "Inter-Medium.ttf",
            "Inter-SemiBold.ttf",
            "InterDisplay-Bold.ttf",
            "MiSans-Regular.ttf",
            "MiSans-Medium.ttf",
            "MiSans-Semibold.ttf",
        ] {
            std::fs::write(tmp.join(f), b"stub").unwrap();
        }
        let dirs = [tmp.clone()];
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_LATIN_FONT_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("Inter-Regular.ttf".to_string())
        );
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_LATIN_MEDIUM_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("Inter-Medium.ttf".to_string())
        );
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_LATIN_BOLD_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("InterDisplay-Bold.ttf".to_string())
        );
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_FONT_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("MiSans-Regular.ttf".to_string())
        );
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_CJK_MEDIUM_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("MiSans-Medium.ttf".to_string())
        );
        assert_eq!(
            resolve_first_font_in_dirs(CANDIDATE_CJK_BOLD_FILENAMES, &dirs)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
            Some("MiSans-Semibold.ttf".to_string())
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn strip_bmp_pua_prevents_inter_from_shadowing_phosphor_icons() {
        let defs = build_font_definitions();
        for key in [LATIN_FONT_KEY, LATIN_MEDIUM_FONT_KEY, LATIN_BOLD_FONT_KEY] {
            if let Some(fd) = defs.font_data.get(key) {
                let mut probe = (*fd.font).as_ref().to_vec();
                assert!(
                    !strip_bmp_pua_from_sfnt_cmap(&mut probe),
                    "{key} must have zero remaining BMP PUA (U+E000..U+F8FF) mappings after loading"
                );
            }
        }

        let ctx = Context::default();
        ctx.set_fonts(defs);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.label(format!(
                "Inter 4K DV 8.9 沙丘：第二部 {} {} {} {}",
                egui_phosphor::regular::HOUSE,
                egui_phosphor::regular::HEART,
                egui_phosphor::regular::GEAR,
                egui_phosphor::regular::MAGNIFYING_GLASS,
            ));
        });
        out.textures_delta.clear();
    }
}
