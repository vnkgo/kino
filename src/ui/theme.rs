use egui::epaint::{CornerRadius, Shadow, Stroke};
use egui::{Color32, Context, FontFamily, FontId, RichText, Style, Visuals};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn from_pref_str(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("light") {
            Self::Light
        } else {
            Self::Dark
        }
    }

    pub fn as_pref_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// CinePulse Emby shape curvature constants (logical px).
pub mod radii {
    pub const SM: f32 = 6.0;
    pub const DEFAULT: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 20.0;
    pub const FULL: f32 = 9999.0;
}

/// CinePulse Emby 4px/8px spatial grid constants (logical px).
pub mod spacing {
    pub const GUTTER_XS: f32 = 4.0;
    pub const GUTTER_SM: f32 = 8.0;
    pub const GUTTER_MD: f32 = 16.0;
    pub const GUTTER_LG: f32 = 24.0;
    pub const GUTTER_XL: f32 = 32.0;
    pub const PAGE_MARGIN: f32 = 28.0;
    pub const SECTION: f32 = 32.0;
}

/// Apple macOS HIG-calibrated desktop typography scale (`Regular` / `Medium` / `Bold` + `Monospace`).
/// Keeps cinema Hero display titles dramatic while keeping settings, lists, and forms crisp at 13pt desktop base.
pub mod typography {
    use super::*;
    use crate::ui::fonts;

    #[inline]
    pub fn display_lg_font(narrow: bool) -> FontId {
        fonts::bold_font(if narrow { 24.0 } else { 32.0 })
    }

    #[inline]
    pub fn headline_lg_font() -> FontId {
        fonts::bold_font(21.0)
    }

    #[inline]
    pub fn headline_md_font() -> FontId {
        fonts::medium_font(15.0)
    }

    #[inline]
    pub fn title_md_font() -> FontId {
        fonts::medium_font(13.0)
    }

    #[inline]
    pub fn body_md_font() -> FontId {
        FontId::proportional(12.5)
    }

    #[inline]
    pub fn body_sm_font() -> FontId {
        FontId::proportional(11.5)
    }

    #[inline]
    pub fn label_lg_font() -> FontId {
        fonts::medium_font(12.5)
    }

    #[inline]
    pub fn label_sm_font() -> FontId {
        FontId::new(11.0, FontFamily::Monospace)
    }

    #[inline]
    pub fn display_lg(text: impl Into<String>, narrow: bool, color: Color32) -> RichText {
        RichText::new(text)
            .font(display_lg_font(narrow))
            .color(color)
    }

    #[inline]
    pub fn headline_lg(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(headline_lg_font()).color(color)
    }

    #[inline]
    pub fn headline_md(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(headline_md_font()).color(color)
    }

    #[inline]
    pub fn title_md(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(title_md_font()).color(color)
    }

    #[inline]
    pub fn body_md(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(body_md_font()).color(color)
    }

    #[inline]
    pub fn body_sm(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(body_sm_font()).color(color)
    }

    #[inline]
    pub fn label_lg(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(label_lg_font()).color(color)
    }

    #[inline]
    pub fn label_sm(text: impl Into<String>, color: Color32) -> RichText {
        RichText::new(text).font(label_sm_font()).color(color)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemeTokens {
    pub mode: ThemeMode,
    pub canvas: Color32,
    pub surface_dim: Color32,
    pub surface_lowest: Color32,
    pub rail_bg: Color32,
    pub surface: Color32,
    pub surface_high: Color32,
    pub surface_highest: Color32,
    pub surface_bright: Color32,
    pub glass: Color32,
    pub glass_strong: Color32,
    pub glass_thin: Color32,
    pub sidebar_frosted_tint: Color32,
    pub topbar_frosted_tint: Color32,
    pub capsule_tint: Color32,
    pub hero_glass_card_tint: Color32,
    pub hero_glass_pill_tint: Color32,
    pub hero_field_fill: Color32,
    pub hero_field_hover: Color32,
    pub glass_strong_tint: Color32,
    pub well: Color32,
    pub hover_bg: Color32,
    pub active_bg: Color32,
    pub active_card_bg: Color32,
    pub lang_active_pill: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub specular_rim: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub tertiary: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub on_primary: Color32,
    pub secondary: Color32,
    /// Warm gold reserved strictly for 5-star ratings (`★★★★★`).
    pub star_gold: Color32,
    /// Theme-aware Hero scrim & frosted-glass circle tokens (Dark Obsidian vs Light Apple Silver-White).
    pub hero_scrim_base: Color32,
    pub hero_fg_primary: Color32,
    pub hero_fg_muted: Color32,
    pub hero_genre_fill: Color32,
    pub hero_genre_border: Color32,
    pub hero_circle_glass_fill: Color32,
    pub hero_circle_glass_hover: Color32,
    pub hero_circle_glass_border: Color32,
    pub hero_circle_glass_fg: Color32,
    /// Status colors — reserved strictly for status dots, telemetry, and destructive actions.
    pub success: Color32,
    pub warn: Color32,
    pub danger: Color32,
    pub danger_text: Color32,
    pub poster_placeholder_top: Color32,
    pub poster_placeholder_bottom: Color32,
    pub shadow_color: Color32,
    /// 16:9 library category quick-tiles (`_2`)
    pub tile_orange: Color32,
    pub tile_blue: Color32,
    pub tile_pink: Color32,
    pub tile_green: Color32,
    pub tile_purple: Color32,
}

impl ThemeTokens {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                mode,
                canvas: Color32::from_rgb(10, 10, 12),            // #0A0A0C Obsidian Canvas
                surface_dim: Color32::from_rgb(0, 0, 0),          // #000000 Hero/Player Stage
                surface_lowest: Color32::from_rgb(7, 7, 9),       // #070709 Deepest Inset
                rail_bg: Color32::from_rgb(18, 18, 21),           // #121215 Persistent Rail & Cards
                surface: Color32::from_rgb(28, 28, 32),           // #1C1C20 Inputs & Tiles
                surface_high: Color32::from_rgb(38, 38, 43),      // #26262B Active Nav & Hover Card
                surface_highest: Color32::from_rgb(52, 52, 59),   // #34343B Progress Track & Badge Bg
                surface_bright: Color32::from_rgb(46, 46, 52),    // #2E2E34 High Container Hover
                glass: Color32::from_rgba_unmultiplied(22, 22, 26, 208),
                glass_strong: Color32::from_rgba_unmultiplied(22, 22, 26, 232),
                glass_thin: Color32::from_rgba_unmultiplied(28, 28, 32, 176),
                sidebar_frosted_tint: Color32::from_rgba_unmultiplied(18, 18, 22, 204),
                topbar_frosted_tint: Color32::from_rgba_unmultiplied(14, 14, 18, 194),
                capsule_tint: Color32::from_rgba_unmultiplied(22, 22, 26, 184),
                hero_glass_card_tint: Color32::from_rgba_unmultiplied(20, 20, 24, 206),
                hero_glass_pill_tint: Color32::from_rgba_unmultiplied(16, 16, 20, 178),
                hero_field_fill: Color32::from_rgba_unmultiplied(28, 28, 32, 220),
                hero_field_hover: Color32::from_rgba_unmultiplied(38, 38, 43, 236),
                glass_strong_tint: Color32::from_rgba_unmultiplied(22, 22, 26, 218),
                well: Color32::from_rgb(16, 16, 19),              // #101013 Recessed Well
                hover_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                active_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                active_card_bg: Color32::from_rgb(38, 38, 43),    // #26262B
                lang_active_pill: Color32::from_rgb(44, 44, 50),  // #2C2C32
                border: Color32::from_rgb(42, 42, 48),            // #2A2A30 1px Structural Border
                border_strong: Color32::from_rgb(72, 72, 82),     // #484852 Emphasized Border
                specular_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                text: Color32::from_rgb(245, 245, 247),           // #F5F5F7
                muted: Color32::from_rgb(161, 161, 170),          // #A1A1AA
                tertiary: Color32::from_rgb(110, 110, 119),       // #6E6E77
                primary: Color32::from_rgb(245, 245, 247),        // #F5F5F7 Monochrome Primary CTA
                primary_hover: Color32::from_rgb(255, 255, 255),  // #FFFFFF
                on_primary: Color32::from_rgb(10, 10, 12),        // #0A0A0C
                secondary: Color32::from_rgb(212, 212, 216),      // #D4D4D8 Neutral Silver
                star_gold: Color32::from_rgb(245, 158, 11),       // #F59E0B Warm Gold (5-star ratings only)
                hero_scrim_base: Color32::from_rgb(10, 10, 12),   // #0A0A0C Dark Hero Vignette
                hero_fg_primary: Color32::from_rgb(245, 245, 247), // #F5F5F7
                hero_fg_muted: Color32::from_rgb(212, 212, 216),  // #D4D4D8
                hero_genre_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                hero_genre_border: Color32::from_rgba_unmultiplied(255, 255, 255, 56),
                hero_circle_glass_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 34),
                hero_circle_glass_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 58),
                hero_circle_glass_border: Color32::from_rgba_unmultiplied(255, 255, 255, 72),
                hero_circle_glass_fg: Color32::from_rgb(245, 245, 247),
                success: Color32::from_rgb(228, 228, 231),        // #E4E4E7 Monochrome Ready
                warn: Color32::from_rgb(161, 161, 170),           // #A1A1AA Monochrome Neutral Warn
                danger: Color32::from_rgb(217, 83, 79),           // #D9534F Restrained Destructive
                danger_text: Color32::from_rgb(242, 184, 181),    // #F2B8B5
                poster_placeholder_top: Color32::from_rgb(28, 28, 32),    // #1C1C20
                poster_placeholder_bottom: Color32::from_rgb(10, 10, 12), // #0A0A0C
                shadow_color: Color32::from_rgba_unmultiplied(0, 0, 0, 128),
                tile_orange: Color32::from_rgb(28, 28, 32),       // #1C1C20 Monochrome Tonal Step 1
                tile_blue: Color32::from_rgb(38, 38, 43),         // #26262B Monochrome Tonal Step 2
                tile_pink: Color32::from_rgb(18, 18, 21),         // #121215 Monochrome Tonal Step 3
                tile_green: Color32::from_rgb(16, 16, 19),        // #101013 Monochrome Tonal Step 4
                tile_purple: Color32::from_rgb(46, 46, 52),       // #2E2E34 Monochrome Tonal Step 5
            },
            ThemeMode::Light => Self {
                mode,
                canvas: Color32::from_rgb(245, 245, 247),         // #F5F5F7
                surface_dim: Color32::from_rgb(229, 229, 234),    // #E5E5EA
                surface_lowest: Color32::from_rgb(255, 255, 255), // #FFFFFF
                rail_bg: Color32::from_rgb(250, 250, 252),        // #FAFAFC
                surface: Color32::from_rgb(236, 236, 239),        // #ECECEF
                surface_high: Color32::from_rgb(226, 226, 231),   // #E2E2E7
                surface_highest: Color32::from_rgb(209, 209, 214),// #D1D1D6
                surface_bright: Color32::from_rgb(255, 255, 255), // #FFFFFF
                glass: Color32::from_rgba_unmultiplied(255, 255, 255, 198),
                glass_strong: Color32::from_rgba_unmultiplied(255, 255, 255, 226),
                glass_thin: Color32::from_rgba_unmultiplied(255, 255, 255, 168),
                sidebar_frosted_tint: Color32::from_rgba_unmultiplied(250, 250, 252, 196),
                topbar_frosted_tint: Color32::from_rgba_unmultiplied(245, 245, 247, 192),
                capsule_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 198),
                hero_glass_card_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 204),
                hero_glass_pill_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 186),
                hero_field_fill: Color32::from_rgba_unmultiplied(236, 236, 239, 220),
                hero_field_hover: Color32::from_rgba_unmultiplied(226, 226, 231, 236),
                glass_strong_tint: Color32::from_rgba_unmultiplied(255, 255, 255, 220),
                well: Color32::from_rgb(239, 239, 243),           // #EFEFF3
                hover_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 13),
                active_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 23),
                active_card_bg: Color32::from_rgb(229, 229, 234), // #E5E5EA
                lang_active_pill: Color32::from_rgb(255, 255, 255), // #FFFFFF
                border: Color32::from_rgb(220, 220, 225),         // #DCDCE1
                border_strong: Color32::from_rgb(184, 184, 192),  // #B8B8C0
                specular_rim: Color32::from_rgba_unmultiplied(255, 255, 255, 200),
                text: Color32::from_rgb(29, 29, 31),              // #1D1D1F
                muted: Color32::from_rgb(99, 99, 105),            // #636369
                tertiary: Color32::from_rgb(142, 142, 147),       // #8E8E93
                primary: Color32::from_rgb(29, 29, 31),           // #1D1D1F Monochrome Primary CTA
                primary_hover: Color32::from_rgb(0, 0, 0),        // #000000
                on_primary: Color32::from_rgb(255, 255, 255),     // #FFFFFF
                secondary: Color32::from_rgb(72, 72, 78),         // #48484E Neutral Charcoal
                star_gold: Color32::from_rgb(217, 119, 6),        // #D97706 Warm Gold (5-star ratings only)
                hero_scrim_base: Color32::from_rgb(245, 245, 247), // #F5F5F7 Apple Silver-White Mist
                hero_fg_primary: Color32::from_rgb(29, 29, 31),   // #1D1D1F
                hero_fg_muted: Color32::from_rgb(72, 72, 78),     // #48484E
                hero_genre_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 176),
                hero_genre_border: Color32::from_rgba_unmultiplied(29, 29, 31, 64),
                hero_circle_glass_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 204),
                hero_circle_glass_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 236),
                hero_circle_glass_border: Color32::from_rgba_unmultiplied(29, 29, 31, 36),
                hero_circle_glass_fg: Color32::from_rgb(29, 29, 31),
                success: Color32::from_rgb(39, 39, 42),           // #27272A Monochrome Ready
                warn: Color32::from_rgb(82, 82, 91),              // #52525B Monochrome Neutral Warn
                danger: Color32::from_rgb(201, 74, 74),           // #C94A4A Restrained Destructive
                danger_text: Color32::from_rgb(158, 42, 43),      // #9E2A2B
                poster_placeholder_top: Color32::from_rgb(229, 229, 234),    // #E5E5EA
                poster_placeholder_bottom: Color32::from_rgb(209, 209, 214), // #D1D1D6
                shadow_color: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                tile_orange: Color32::from_rgb(236, 236, 239),    // #ECECEF Monochrome Tonal Step 1
                tile_blue: Color32::from_rgb(226, 226, 231),      // #E2E2E7 Monochrome Tonal Step 2
                tile_pink: Color32::from_rgb(250, 250, 252),      // #FAFAFC Monochrome Tonal Step 3
                tile_green: Color32::from_rgb(239, 239, 243),     // #EFEFF3 Monochrome Tonal Step 4
                tile_purple: Color32::from_rgb(255, 255, 255),    // #FFFFFF Monochrome Tonal Step 5
            },
        }
    }

    /// Paint theme-aware left & bottom hero vignette scrims (`#0A0A0C` in Dark,
    /// Apple silver-white `#F5F5F7` in Light) while keeping right-side key art unobstructed.
    /// `left_coverage` is the horizontal fraction (`0.35..=0.85`, typically `0.52..=0.62`)
    /// where the horizontal vignette fades to transparent.
    pub fn paint_hero_vignette_scrim(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        left_coverage: f32,
    ) {
        if !rect.is_positive() {
            return;
        }
        let base = self.hero_scrim_base;
        let (left_a, mid_a, bottom_a) = if self.mode.is_dark() {
            (232u8, 120u8, 236u8)
        } else {
            (240u8, 175u8, 244u8)
        };
        let cov = left_coverage.clamp(0.35, 0.85);
        let mid_x = rect.min.x + rect.width() * (cov * 0.55);
        let end_x = rect.min.x + rect.width() * cov;

        let c_left = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), left_a);
        let c_mid = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), mid_a);
        let c_bottom = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), bottom_a);
        let c_clear = Color32::TRANSPARENT;

        // Horizontal left-to-right vignette (0 -> mid_x -> end_x)
        let mut horiz = egui::epaint::Mesh::default();
        horiz.colored_vertex(egui::pos2(rect.min.x, rect.min.y), c_left);
        horiz.colored_vertex(egui::pos2(mid_x, rect.min.y), c_mid);
        horiz.colored_vertex(egui::pos2(end_x, rect.min.y), c_clear);
        horiz.colored_vertex(egui::pos2(rect.min.x, rect.max.y), c_left);
        horiz.colored_vertex(egui::pos2(mid_x, rect.max.y), c_mid);
        horiz.colored_vertex(egui::pos2(end_x, rect.max.y), c_clear);
        horiz.add_triangle(0, 1, 4);
        horiz.add_triangle(0, 4, 3);
        horiz.add_triangle(1, 2, 5);
        horiz.add_triangle(1, 5, 4);
        painter.add(egui::epaint::Shape::mesh(horiz));

        // Bottom edge dissolve into tokens.canvas
        let bottom_h = (rect.height() * 0.44).clamp(90.0, 220.0).min(rect.height());
        let bot_top_y = (rect.max.y - bottom_h).max(rect.min.y);
        let mut bot = egui::epaint::Mesh::default();
        bot.colored_vertex(egui::pos2(rect.min.x, bot_top_y), c_clear);
        bot.colored_vertex(egui::pos2(rect.max.x, bot_top_y), c_clear);
        bot.colored_vertex(egui::pos2(rect.max.x, rect.max.y), c_bottom);
        bot.colored_vertex(egui::pos2(rect.min.x, rect.max.y), c_bottom);
        bot.add_triangle(0, 1, 2);
        bot.add_triangle(0, 2, 3);
        painter.add(egui::epaint::Shape::mesh(bot));
    }

    /// Paint a top-edge scrim (`y=0..72px`) in Apple silver-white Light mode (`#F5F5F7` alpha `215 -> 0`)
    /// so `#1D1D1F` transparent-topbar nav links & icons keep >= 4.5:1 contrast over bright backdrops.
    /// No-op in Dark mode.
    pub fn paint_light_topbar_scrim(&self, painter: &egui::Painter, hero_rect: egui::Rect) {
        if self.mode.is_dark() || !hero_rect.is_positive() {
            return;
        }
        let h = 72.0_f32.min(hero_rect.height());
        let base = self.hero_scrim_base;
        let top_c = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 215);
        let mut mesh = egui::epaint::Mesh::default();
        mesh.colored_vertex(hero_rect.left_top(), top_c);
        mesh.colored_vertex(hero_rect.right_top(), top_c);
        mesh.colored_vertex(egui::pos2(hero_rect.max.x, hero_rect.min.y + h), Color32::TRANSPARENT);
        mesh.colored_vertex(egui::pos2(hero_rect.min.x, hero_rect.min.y + h), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::epaint::Shape::mesh(mesh));
    }

    /// Paint a theme-aware top-edge scrim (`y=0..72px`) for transparent Topbar legibility in both modes.
    pub fn paint_hero_topbar_scrim(&self, painter: &egui::Painter, hero_rect: egui::Rect) {
        if !hero_rect.is_positive() {
            return;
        }
        if !self.mode.is_dark() {
            self.paint_light_topbar_scrim(painter, hero_rect);
            return;
        }
        let h = 72.0_f32.min(hero_rect.height());
        let base = self.hero_scrim_base;
        let top_c = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), 145);
        let mut mesh = egui::epaint::Mesh::default();
        mesh.colored_vertex(hero_rect.left_top(), top_c);
        mesh.colored_vertex(hero_rect.right_top(), top_c);
        mesh.colored_vertex(egui::pos2(hero_rect.max.x, hero_rect.min.y + h), Color32::TRANSPARENT);
        mesh.colored_vertex(egui::pos2(hero_rect.min.x, hero_rect.min.y + h), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(egui::epaint::Shape::mesh(mesh));
    }
}

pub fn apply_egui_style(ctx: &Context, mode: ThemeMode) {
    let tokens = ThemeTokens::for_mode(mode);
    let mut style = Style::default();

    let mut visuals = if mode.is_dark() {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.dark_mode = mode.is_dark();
    visuals.panel_fill = tokens.canvas;
    visuals.window_fill = tokens.glass_strong;
    visuals.window_stroke = Stroke::new(1.0, tokens.border);
    visuals.window_corner_radius = CornerRadius::same(radii::LG as u8);
    visuals.menu_corner_radius = CornerRadius::same(radii::MD as u8);
    visuals.faint_bg_color = tokens.well;
    visuals.extreme_bg_color = tokens.surface_lowest;
    visuals.text_edit_bg_color = Some(tokens.surface);
    visuals.override_text_color = Some(tokens.text);
    visuals.weak_text_color = Some(tokens.muted);
    visuals.hyperlink_color = tokens.primary;
    visuals.warn_fg_color = tokens.warn;
    visuals.error_fg_color = tokens.danger;

    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 24,
        spread: 0,
        color: tokens.shadow_color,
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 8],
        blur: 20,
        spread: 0,
        color: tokens.shadow_color,
    };

    visuals.selection.bg_fill = tokens.primary.gamma_multiply(0.28);
    visuals.selection.stroke = Stroke::new(1.0, tokens.primary);

    let r_default = CornerRadius::same(radii::DEFAULT as u8);

    visuals.widgets.noninteractive.bg_fill = tokens.rail_bg;
    visuals.widgets.noninteractive.weak_bg_fill = tokens.well;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, tokens.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, tokens.text);
    visuals.widgets.noninteractive.corner_radius = r_default;

    visuals.widgets.inactive.bg_fill = tokens.surface;
    visuals.widgets.inactive.weak_bg_fill = tokens.surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, tokens.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, tokens.text);
    visuals.widgets.inactive.corner_radius = r_default;
    visuals.widgets.inactive.expansion = 0.0;

    visuals.widgets.hovered.bg_fill = tokens.surface_high;
    visuals.widgets.hovered.weak_bg_fill = tokens.surface_high;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, tokens.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, tokens.text);
    visuals.widgets.hovered.corner_radius = r_default;
    visuals.widgets.hovered.expansion = 0.0;

    visuals.widgets.active.bg_fill = tokens.active_bg;
    visuals.widgets.active.weak_bg_fill = tokens.active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, tokens.primary);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4, tokens.text);
    visuals.widgets.active.corner_radius = r_default;
    visuals.widgets.active.expansion = 0.0;

    visuals.widgets.open.bg_fill = tokens.glass_strong;
    visuals.widgets.open.weak_bg_fill = tokens.glass;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, tokens.border_strong);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, tokens.text);
    visuals.widgets.open.corner_radius = r_default;

    style.visuals = visuals;
    style.text_styles.insert(
        egui::TextStyle::Small,
        FontId::proportional(11.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        FontId::proportional(12.5),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::proportional(12.5),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        FontId::new(11.5, FontFamily::Monospace),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        crate::ui::fonts::bold_font(18.0),
    );
    style.spacing.item_spacing = egui::vec2(spacing::GUTTER_SM, 6.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(16);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: true,
        bar_width: 6.0,
        handle_min_length: 24.0,
        ..egui::style::ScrollStyle::default()
    };
    style.animation_time = 0.15;

    let egui_theme = if mode.is_dark() {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.set_style_of(egui_theme, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(c: Color32) -> f32 {
        let to_lin = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * to_lin(c.r()) + 0.7152 * to_lin(c.g()) + 0.0722 * to_lin(c.b())
    }

    fn contrast_ratio(a: Color32, b: Color32) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn dark_and_light_cinepulse_tokens_match_spec() {
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        assert_eq!(dark.canvas, Color32::from_rgb(10, 10, 12));
        assert_eq!(dark.surface_dim, Color32::from_rgb(0, 0, 0));
        assert_eq!(dark.surface_lowest, Color32::from_rgb(7, 7, 9));
        assert_eq!(dark.rail_bg, Color32::from_rgb(18, 18, 21));
        assert_eq!(dark.surface, Color32::from_rgb(28, 28, 32));
        assert_eq!(dark.surface_high, Color32::from_rgb(38, 38, 43));
        assert_eq!(dark.surface_highest, Color32::from_rgb(52, 52, 59));
        assert_eq!(dark.surface_bright, Color32::from_rgb(46, 46, 52));
        assert_eq!(dark.glass, Color32::from_rgba_unmultiplied(22, 22, 26, 208));
        assert_eq!(dark.glass_strong, Color32::from_rgba_unmultiplied(22, 22, 26, 232));
        assert_eq!(dark.glass_thin, Color32::from_rgba_unmultiplied(28, 28, 32, 176));
        assert_eq!(dark.sidebar_frosted_tint, Color32::from_rgba_unmultiplied(18, 18, 22, 204));
        assert_eq!(dark.topbar_frosted_tint, Color32::from_rgba_unmultiplied(14, 14, 18, 194));
        assert_eq!(dark.capsule_tint, Color32::from_rgba_unmultiplied(22, 22, 26, 184));
        assert_eq!(dark.hero_glass_card_tint, Color32::from_rgba_unmultiplied(20, 20, 24, 206));
        assert_eq!(dark.hero_glass_pill_tint, Color32::from_rgba_unmultiplied(16, 16, 20, 178));
        assert_eq!(dark.hero_field_fill, Color32::from_rgba_unmultiplied(28, 28, 32, 220));
        assert_eq!(dark.hero_field_hover, Color32::from_rgba_unmultiplied(38, 38, 43, 236));
        assert_eq!(dark.glass_strong_tint, Color32::from_rgba_unmultiplied(22, 22, 26, 218));
        assert_eq!(dark.well, Color32::from_rgb(16, 16, 19));
        assert_eq!(dark.hover_bg, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
        assert_eq!(dark.active_bg, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
        assert_eq!(dark.active_card_bg, Color32::from_rgb(38, 38, 43));
        assert_eq!(dark.lang_active_pill, Color32::from_rgb(44, 44, 50));
        assert_eq!(dark.border, Color32::from_rgb(42, 42, 48));
        assert_eq!(dark.border_strong, Color32::from_rgb(72, 72, 82));
        assert_eq!(dark.specular_rim, Color32::from_rgba_unmultiplied(255, 255, 255, 36));
        assert_eq!(dark.text, Color32::from_rgb(245, 245, 247));
        assert_eq!(dark.muted, Color32::from_rgb(161, 161, 170));
        assert_eq!(dark.tertiary, Color32::from_rgb(110, 110, 119));
        assert_eq!(dark.primary, Color32::from_rgb(245, 245, 247));
        assert_eq!(dark.primary_hover, Color32::from_rgb(255, 255, 255));
        assert_eq!(dark.on_primary, Color32::from_rgb(10, 10, 12));
        assert_eq!(dark.secondary, Color32::from_rgb(212, 212, 216));
        assert_eq!(dark.success, Color32::from_rgb(228, 228, 231));
        assert_eq!(dark.warn, Color32::from_rgb(161, 161, 170));
        assert_eq!(dark.danger, Color32::from_rgb(217, 83, 79));
        assert_eq!(dark.danger_text, Color32::from_rgb(242, 184, 181));
        assert_eq!(dark.poster_placeholder_top, Color32::from_rgb(28, 28, 32));
        assert_eq!(dark.poster_placeholder_bottom, Color32::from_rgb(10, 10, 12));
        assert_eq!(dark.shadow_color, Color32::from_rgba_unmultiplied(0, 0, 0, 128));
        assert_eq!(dark.tile_orange, Color32::from_rgb(28, 28, 32));
        assert_eq!(dark.tile_blue, Color32::from_rgb(38, 38, 43));
        assert_eq!(dark.tile_pink, Color32::from_rgb(18, 18, 21));
        assert_eq!(dark.tile_green, Color32::from_rgb(16, 16, 19));
        assert_eq!(dark.tile_purple, Color32::from_rgb(46, 46, 52));

        let light = ThemeTokens::for_mode(ThemeMode::Light);
        assert_eq!(light.canvas, Color32::from_rgb(245, 245, 247));
        assert_eq!(light.surface_dim, Color32::from_rgb(229, 229, 234));
        assert_eq!(light.surface_lowest, Color32::from_rgb(255, 255, 255));
        assert_eq!(light.rail_bg, Color32::from_rgb(250, 250, 252));
        assert_eq!(light.surface, Color32::from_rgb(236, 236, 239));
        assert_eq!(light.surface_high, Color32::from_rgb(226, 226, 231));
        assert_eq!(light.surface_highest, Color32::from_rgb(209, 209, 214));
        assert_eq!(light.surface_bright, Color32::from_rgb(255, 255, 255));
        assert_eq!(light.sidebar_frosted_tint, Color32::from_rgba_unmultiplied(250, 250, 252, 196));
        assert_eq!(light.topbar_frosted_tint, Color32::from_rgba_unmultiplied(245, 245, 247, 192));
        assert_eq!(light.capsule_tint, Color32::from_rgba_unmultiplied(255, 255, 255, 198));
        assert_eq!(light.hero_glass_card_tint, Color32::from_rgba_unmultiplied(255, 255, 255, 204));
        assert_eq!(light.hero_glass_pill_tint, Color32::from_rgba_unmultiplied(255, 255, 255, 186));
        assert_eq!(light.glass_strong_tint, Color32::from_rgba_unmultiplied(255, 255, 255, 220));
        assert_eq!(light.well, Color32::from_rgb(239, 239, 243));
        assert_eq!(light.hover_bg, Color32::from_rgba_unmultiplied(0, 0, 0, 13));
        assert_eq!(light.active_bg, Color32::from_rgba_unmultiplied(0, 0, 0, 23));
        assert_eq!(light.active_card_bg, Color32::from_rgb(229, 229, 234));
        assert_eq!(light.border, Color32::from_rgb(220, 220, 225));
        assert_eq!(light.border_strong, Color32::from_rgb(184, 184, 192));
        assert_eq!(light.specular_rim, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
        assert_eq!(light.text, Color32::from_rgb(29, 29, 31));
        assert_eq!(light.muted, Color32::from_rgb(99, 99, 105));
        assert_eq!(light.tertiary, Color32::from_rgb(142, 142, 147));
        assert_eq!(light.primary, Color32::from_rgb(29, 29, 31));
        assert_eq!(light.primary_hover, Color32::from_rgb(0, 0, 0));
        assert_eq!(light.on_primary, Color32::from_rgb(255, 255, 255));
        assert_eq!(light.secondary, Color32::from_rgb(72, 72, 78));
        assert_eq!(light.success, Color32::from_rgb(39, 39, 42));
        assert_eq!(light.warn, Color32::from_rgb(82, 82, 91));
        assert_eq!(light.danger, Color32::from_rgb(201, 74, 74));
        assert_eq!(light.danger_text, Color32::from_rgb(158, 42, 43));
        assert_eq!(light.tile_orange, Color32::from_rgb(236, 236, 239));
        assert_eq!(light.tile_blue, Color32::from_rgb(226, 226, 231));
        assert_eq!(light.tile_pink, Color32::from_rgb(250, 250, 252));
        assert_eq!(light.tile_green, Color32::from_rgb(239, 239, 243));
        assert_eq!(light.tile_purple, Color32::from_rgb(255, 255, 255));
    }

    #[test]
    fn cinepulse_contrast_and_scale_invariants() {
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let t = ThemeTokens::for_mode(mode);
            assert!(
                contrast_ratio(t.text, t.canvas) >= 10.0,
                "{mode:?} primary text vs canvas must exceed 10:1"
            );
            assert!(
                contrast_ratio(t.text, t.rail_bg) >= 10.0,
                "{mode:?} primary text vs rail_bg must exceed 10:1"
            );
            assert!(
                contrast_ratio(t.muted, t.canvas) >= 4.5,
                "{mode:?} muted text vs canvas must meet WCAG AA 4.5:1"
            );
            assert!(
                contrast_ratio(t.on_primary, t.primary) >= 6.0,
                "{mode:?} on_primary vs primary CTA must exceed 6:1"
            );
        }

        assert_eq!(radii::SM, 6.0);
        assert_eq!(radii::DEFAULT, 8.0);
        assert_eq!(radii::MD, 12.0);
        assert_eq!(radii::LG, 16.0);
        assert_eq!(radii::XL, 20.0);
        assert_eq!(radii::FULL, 9999.0);
        assert_eq!(spacing::PAGE_MARGIN, 28.0);
        assert_eq!(spacing::SECTION, 32.0);

        assert_eq!(typography::display_lg_font(false).size, 32.0);
        assert_eq!(typography::display_lg_font(true).size, 24.0);
        assert_eq!(typography::headline_lg_font().size, 21.0);
        assert_eq!(typography::headline_md_font().size, 15.0);
        assert_eq!(typography::title_md_font().size, 13.0);
        assert_eq!(typography::body_md_font().size, 12.5);
        assert_eq!(typography::body_sm_font().size, 11.5);
        assert_eq!(typography::label_lg_font().size, 12.5);
        assert_eq!(typography::label_sm_font().size, 11.0);
        assert_eq!(typography::label_sm_font().family, FontFamily::Monospace);
    }

    #[test]
    fn star_gold_and_hero_scrim_tokens_match_slothui_spec() {
        let dark = ThemeTokens::for_mode(ThemeMode::Dark);
        assert_eq!(dark.star_gold, Color32::from_rgb(245, 158, 11));
        assert_eq!(dark.hero_scrim_base, Color32::from_rgb(10, 10, 12));
        assert_eq!(dark.hero_fg_primary, Color32::from_rgb(245, 245, 247));
        assert_eq!(dark.hero_fg_muted, Color32::from_rgb(212, 212, 216));
        assert_eq!(dark.hero_genre_border, Color32::from_rgba_unmultiplied(255, 255, 255, 56));
        assert_eq!(dark.hero_circle_glass_fill, Color32::from_rgba_unmultiplied(255, 255, 255, 34));
        assert_eq!(dark.hero_circle_glass_hover, Color32::from_rgba_unmultiplied(255, 255, 255, 58));
        assert_eq!(dark.hero_circle_glass_border, Color32::from_rgba_unmultiplied(255, 255, 255, 72));
        assert_eq!(dark.hero_circle_glass_fg, Color32::from_rgb(245, 245, 247));

        let light = ThemeTokens::for_mode(ThemeMode::Light);
        assert_eq!(light.star_gold, Color32::from_rgb(217, 119, 6));
        assert_eq!(light.hero_scrim_base, Color32::from_rgb(245, 245, 247));
        assert_eq!(light.hero_fg_primary, Color32::from_rgb(29, 29, 31));
        assert_eq!(light.hero_fg_muted, Color32::from_rgb(72, 72, 78));
        assert_eq!(light.hero_genre_fill, Color32::from_rgba_unmultiplied(255, 255, 255, 176));
        assert_eq!(light.hero_genre_border, Color32::from_rgba_unmultiplied(29, 29, 31, 64));
        assert_eq!(light.hero_circle_glass_fill, Color32::from_rgba_unmultiplied(255, 255, 255, 204));
        assert_eq!(light.hero_circle_glass_hover, Color32::from_rgba_unmultiplied(255, 255, 255, 236));
        assert_eq!(light.hero_circle_glass_border, Color32::from_rgba_unmultiplied(29, 29, 31, 36));
        assert_eq!(light.hero_circle_glass_fg, Color32::from_rgb(29, 29, 31));

        for t in [&dark, &light] {
            assert!(
                contrast_ratio(t.hero_fg_primary, t.hero_scrim_base) >= 10.0,
                "{:?} hero primary ink vs scrim base must exceed 10:1",
                t.mode
            );
            assert!(
                contrast_ratio(t.hero_fg_muted, t.hero_scrim_base) >= 4.5,
                "{:?} hero muted ink vs scrim base must meet 4.5:1",
                t.mode
            );
        }

        // Verify scrim helper meshes preserve premultiplied Color32 invariants
        let ctx = Context::default();
        for t in [&dark, &light] {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 500.0))),
                    ..Default::default()
                },
                |ui| {
                    let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 440.0));
                    t.paint_hero_vignette_scrim(ui.painter(), r, 0.62);
                    t.paint_light_topbar_scrim(ui.painter(), r);
                },
            );
            out.textures_delta.clear();
            for cs in &out.shapes {
                if let egui::epaint::Shape::Mesh(m) = &cs.shape {
                    for v in &m.vertices {
                        let c = v.color;
                        assert!(c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a());
                    }
                }
            }
        }
    }
}
