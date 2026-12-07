//! `luro-ui` — Commercial in-game UI framework for Luro Engine.
//!
//! Provides a reusable, themeable UI layer for complex games (CCGs, RPGs, Strategy, Live-Ops):
//! - `ScreenRouter` + `ModalSpec` stack + declarative `UiScreenDocument` (JSON/RON)
//! - Rich Text parser with bold/italic/hex colors, inline icons & localized keyword tooltips
//! - O(1) `VirtualGridWindow` + `CatalogFilter` for 1,000+ card catalogs at 60 FPS
//! - `I18nCatalog` live localization with `{var}` interpolation
//! - `AccessibilitySettings` (4 colorblindness modes + High Contrast, text scale, reduced motion, Streamer Mode)
//! - `StorySequenceRunner` for campaign dialogues, choices, and subtitles
//! - Direct `egui` rendering bridge (`render_egui`) ready for `luro-runtime` and `luro-editor`

pub mod dialogue;
pub mod i18n;
pub mod render_egui;
pub mod richtext;
pub mod router;
pub mod theme;
pub mod virtual_list;

#[cfg(test)]
mod tests;

pub use dialogue::{DialogueChoice, DialogueNode, StorySequence, StorySequenceRunner};
pub use i18n::I18nCatalog;
pub use render_egui::{
    render_energy_curve_chart, render_modal_overlay, render_rich_text, render_screen_document,
    render_story_dialogue, render_turn_clock, UiActionEvent,
};
pub use richtext::{parse_hex_color, parse_rich_text, InlineIcon, RichSpan};
pub use router::{ModalSpec, ScreenId, ScreenNode, ScreenRouter, UiScreenDocument};
pub use theme::{
    remap_color_for_accessibility, rgba8_to_egui, AccessibilitySettings, ColorblindMode,
    GameUiTheme, Rgba8,
};
pub use virtual_list::{CardCatalogRow, CatalogFilter, TurnClockState, VirtualGridWindow};
