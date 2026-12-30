use egui::{Context, FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::Arc;

const CJK_FONT_KEY: &str = "cjk_primary";
const MONO_FONT_KEY: &str = "mono_primary";

const CANDIDATE_FONT_FILENAMES: &[&str] = &[
    "NotoSansSC-Medium.otf",
    "Noto Sans SC Medium (TrueType).otf",
    "NotoSansSC-Regular.otf",
    "Noto Sans SC (TrueType).otf",
    "NotoSansSC-Medium.ttf",
    "NotoSansSC-Regular.ttf",
    "NotoSansSC-VF.ttf",
    "SourceHanSansSC-Medium.otf",
    "SourceHanSansSC-Regular.otf",
    "msyh.ttc",
    "simhei.ttf",
];

const CANDIDATE_MONO_FONT_FILENAMES: &[&str] = &[
    "SourceCodePro-Semibold.ttf",
    "SourceCodePro-Medium.ttf",
    "SourceCodePro-Regular.ttf",
    "Source Code Pro Semibold (TrueType).ttf",
    "Source Code Pro (TrueType).ttf",
    "CascadiaMono.ttf",
    "CascadiaCode.ttf",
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

fn resolve_first_font(filenames: &[&str]) -> Option<PathBuf> {
    let dirs = candidate_font_dirs();
    for filename in filenames {
        for dir in &dirs {
            let p = dir.join(filename);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

pub fn resolve_installed_cjk_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_FONT_FILENAMES)
}

pub fn resolve_installed_mono_font_path() -> Option<PathBuf> {
    resolve_first_font(CANDIDATE_MONO_FONT_FILENAMES)
}

/// Build `FontDefinitions` with:
/// - `FontFamily::Proportional`: `Noto Sans SC` (or `msyh.ttc`) at index 0, followed by `egui_phosphor`.
/// - `FontFamily::Monospace`: `Source Code Pro` (or `CascadiaMono`/`Consolas`) at index 0,
///   with `cjk_primary` appended immediately after so technical badges render in crisp tabular
///   monospace without CJK tofu.
pub fn build_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut mono_loaded = false;

    if let Some(mono_path) = resolve_installed_mono_font_path() {
        if let Ok(bytes) = std::fs::read(&mono_path) {
            let data = Arc::new(FontData::from_owned(bytes));
            fonts.font_data.insert(MONO_FONT_KEY.to_string(), data);

            if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
                mono.insert(0, MONO_FONT_KEY.to_string());
                mono_loaded = true;
            }
        }
    }

    if let Some(font_path) = resolve_installed_cjk_font_path() {
        if let Ok(bytes) = std::fs::read(&font_path) {
            let data = Arc::new(FontData::from_owned(bytes));
            fonts.font_data.insert(CJK_FONT_KEY.to_string(), data);

            if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
                prop.insert(0, CJK_FONT_KEY.to_string());
            }
            if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
                let idx = if mono_loaded { 1 } else { mono.len().min(1) };
                mono.insert(idx, CJK_FONT_KEY.to_string());
            }
        }
    }

    // Must be called AFTER inserting CJK font so Phosphor lands at index 1 in Proportional.
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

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

        if resolve_installed_cjk_font_path().is_some() {
            assert_eq!(prop.first().map(String::as_str), Some(CJK_FONT_KEY));
        }
        if resolve_installed_mono_font_path().is_some() {
            let mono = defs.families.get(&FontFamily::Monospace).unwrap();
            assert_eq!(mono.first().map(String::as_str), Some(MONO_FONT_KEY));
            if resolve_installed_cjk_font_path().is_some() {
                assert_eq!(mono.get(1).map(String::as_str), Some(CJK_FONT_KEY));
            }
        }
    }
}
