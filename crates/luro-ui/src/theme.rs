//! Game UI themes, colorblindness remapping, accessibility settings, and Streamer Mode redaction.

use serde::{Deserialize, Serialize};

/// Supported colorblindness & high-contrast visual profiles (Eternum GDD Chapter 15.3 / UI-107).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ColorblindMode {
    #[default]
    None,
    Protanopia,
    Deuteranopia,
    Tritanopia,
    HighContrast,
}

/// Player accessibility & privacy preferences respected automatically across all `luro-ui` widgets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AccessibilitySettings {
    pub colorblind_mode: ColorblindMode,
    /// Global UI font scale multiplier (`0.8..=1.6`).
    pub text_scale: f32,
    /// Disables shaking, flashes, and typewriter motion (maps to `ReducedMotion` animation mode).
    pub reduced_motion: bool,
    /// Always display subtitles for Sovereign voices & campaign cinematics.
    pub subtitles_enabled: bool,
    /// Allows click-to-select -> click-to-target instead of requiring drag-and-drop.
    pub click_to_target_alternative: bool,
    /// Always show non-color shape/letter badges alongside rarity/faction colors.
    pub show_non_color_badges: bool,
    /// Streamer Mode: redacts player names, opponent handles, and private lobby codes.
    pub streamer_mode: bool,
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            colorblind_mode: ColorblindMode::None,
            text_scale: 1.0,
            reduced_motion: false,
            subtitles_enabled: true,
            click_to_target_alternative: true,
            show_non_color_badges: true,
            streamer_mode: false,
        }
    }
}

impl AccessibilitySettings {
    pub fn clamped_text_scale(&self) -> f32 {
        self.text_scale.clamp(0.8, 1.6)
    }

    /// Redacts sensitive usernames or room codes when Streamer Mode is active.
    pub fn display_handle<'a>(&self, raw: &'a str, fallback_label: &'a str) -> &'a str {
        if self.streamer_mode {
            fallback_label
        } else {
            raw
        }
    }
}

/// RGBA color tuple `[r, g, b, a]` in `0..=255` for portable serializable themes.
pub type Rgba8 = [u8; 4];

/// Complete visual theme for an in-game UI skin (distinct from Luro Editor's developer theme).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameUiTheme {
    pub name: String,
    pub bg_primary: Rgba8,
    pub bg_panel: Rgba8,
    pub bg_card: Rgba8,
    pub accent_primary: Rgba8,
    pub accent_secondary: Rgba8,
    pub danger: Rgba8,
    pub success: Rgba8,
    pub text_primary: Rgba8,
    pub text_muted: Rgba8,
    pub border_ornament: Rgba8,
    pub corner_radius: u8,
}

impl GameUiTheme {
    /// Dark epic fantasy theme matching Eternum GDD Chapter 15.1:
    /// Obsidian `#141B29`, Antique Gold `#B99A5E`, Arcane `#633B8A`, Crimson `#8C3143`, Parchment `#E4D7BD`.
    pub fn dark_fantasy_obsidian() -> Self {
        Self {
            name: "Dark Fantasy Obsidian".into(),
            bg_primary: [0x14, 0x1B, 0x29, 0xFF],
            bg_panel: [0x1C, 0x24, 0x36, 0xF2],
            bg_card: [0x22, 0x2A, 0x3E, 0xFF],
            accent_primary: [0xB9, 0x9A, 0x5E, 0xFF],
            accent_secondary: [0x63, 0x3B, 0x8A, 0xFF],
            danger: [0x8C, 0x31, 0x43, 0xFF],
            success: [0x2E, 0x8B, 0x57, 0xFF],
            text_primary: [0xE4, 0xD7, 0xBD, 0xFF],
            text_muted: [0x9C, 0xA6, 0xBA, 0xFF],
            border_ornament: [0xB9, 0x9A, 0x5E, 0xCC],
            corner_radius: 8,
        }
    }

    /// Crisp neutral slate theme for sci-fi, modern strategy, or arcade games.
    pub fn modern_slate() -> Self {
        Self {
            name: "Modern Slate".into(),
            bg_primary: [0x0F, 0x17, 0x2A, 0xFF],
            bg_panel: [0x1E, 0x29, 0x3B, 0xF2],
            bg_card: [0x27, 0x35, 0x4D, 0xFF],
            accent_primary: [0x38, 0xBD, 0xF8, 0xFF],
            accent_secondary: [0x81, 0x8C, 0xF8, 0xFF],
            danger: [0xEF, 0x44, 0x44, 0xFF],
            success: [0x22, 0xC5, 0x5E, 0xFF],
            text_primary: [0xF1, 0xF5, 0xF9, 0xFF],
            text_muted: [0x94, 0xA3, 0xB8, 0xFF],
            border_ornament: [0x47, 0x55, 0x69, 0xFF],
            corner_radius: 6,
        }
    }
}

/// Applies deterministic colorblind-safe remapping so red/green/blue distinctions stay readable.
pub fn remap_color_for_accessibility(color: Rgba8, mode: ColorblindMode) -> Rgba8 {
    let [r, g, b, a] = color;
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let (nr, ng, nb) = match mode {
        ColorblindMode::None => return color,
        // Shift red-green hues toward high-contrast blue/gold/magenta axes (Okabe-Ito inspired)
        ColorblindMode::Protanopia => (
            (0.15 * rf + 0.85 * gf).clamp(0.0, 1.0),
            (0.20 * rf + 0.75 * gf + 0.05 * bf).clamp(0.0, 1.0),
            (0.45 * rf + 0.55 * bf).clamp(0.0, 1.0),
        ),
        ColorblindMode::Deuteranopia => (
            (0.80 * rf + 0.20 * gf).clamp(0.0, 1.0),
            (0.30 * rf + 0.55 * gf + 0.15 * bf).clamp(0.0, 1.0),
            (0.10 * gf + 0.90 * bf).clamp(0.0, 1.0),
        ),
        ColorblindMode::Tritanopia => (
            (0.95 * rf + 0.05 * gf).clamp(0.0, 1.0),
            (0.45 * gf + 0.55 * bf).clamp(0.0, 1.0),
            (0.25 * gf + 0.75 * bf).clamp(0.0, 1.0),
        ),
        ColorblindMode::HighContrast => {
            let lum = 0.299 * rf + 0.587 * gf + 0.114 * bf;
            if lum > 0.52 {
                (1.0, 0.98, 0.90)
            } else {
                (0.04, 0.05, 0.08)
            }
        }
    };
    [
        (nr * 255.0).round() as u8,
        (ng * 255.0).round() as u8,
        (nb * 255.0).round() as u8,
        a,
    ]
}

pub fn rgba8_to_egui(c: Rgba8, mode: ColorblindMode) -> egui::Color32 {
    let [r, g, b, a] = remap_color_for_accessibility(c, mode);
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}
