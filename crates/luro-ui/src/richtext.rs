//! Safe Rich Text parser supporting bold, italic, hex colors, inline icons, and keyword tooltips.
//!
//! Example markup:
//! `"<b>Invocación:</b> inflige <color=#EF4444>4</color> <icon=damage> y otorga <kw=Shield>."`

use crate::theme::Rgba8;
use serde::{Deserialize, Serialize};

/// Inline icon identifiers rendered next to text inside card descriptions and tooltips.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InlineIcon {
    Energy,
    Attack,
    Health,
    Armor,
    Shield,
    Guard,
    Damage,
    Heal,
    Reaction,
    Star,
    Custom(String),
}

impl InlineIcon {
    pub fn from_tag(tag: &str) -> Self {
        match tag.to_lowercase().as_str() {
            "energy" | "mana" => Self::Energy,
            "attack" | "sword" => Self::Attack,
            "health" | "heart" => Self::Health,
            "armor" => Self::Armor,
            "shield" => Self::Shield,
            "guard" => Self::Guard,
            "damage" | "dmg" => Self::Damage,
            "heal" => Self::Heal,
            "reaction" => Self::Reaction,
            "star" | "legendary" => Self::Star,
            other => Self::Custom(other.to_string()),
        }
    }

    /// Clean ASCII/Unicode badge label (zero missing tofu glyphs across OS fonts).
    pub fn badge_text(&self) -> &str {
        match self {
            Self::Energy => "[E]",
            Self::Attack => "[ATK]",
            Self::Health => "[HP]",
            Self::Armor => "[ARM]",
            Self::Shield => "[SHD]",
            Self::Guard => "[GRD]",
            Self::Damage => "[DMG]",
            Self::Heal => "[+HP]",
            Self::Reaction => "[RX]",
            Self::Star => "[*]",
            Self::Custom(s) => s.as_str(),
        }
    }
}

/// Parsed Rich Text span ready for layout and rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RichSpan {
    Text {
        text: String,
        bold: bool,
        italic: bool,
        color: Option<Rgba8>,
    },
    Icon(InlineIcon),
    /// A game keyword badge that displays its localized name + automatic hover tooltip!
    KeywordRef {
        keyword_id: String,
        name_key: String,
        tooltip_key: String,
    },
}

/// Parses safe markup (`<b>`, `<i>`, `<color=#RRGGBB>`, `<icon=...>`, `<kw=...>`) into spans.
pub fn parse_rich_text(input: &str) -> Vec<RichSpan> {
    let mut spans = Vec::new();
    let mut bold = false;
    let mut italic = false;
    let mut color: Option<Rgba8> = None;
    let mut buf = String::new();

    let flush = |buf: &mut String,
                 spans: &mut Vec<RichSpan>,
                 bold: bool,
                 italic: bool,
                 color: Option<Rgba8>| {
        if !buf.is_empty() {
            spans.push(RichSpan::Text {
                text: std::mem::take(buf),
                bold,
                italic,
                color,
            });
        }
    };

    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = input[i + 1..].find('>') {
                let tag = &input[i + 1..i + 1 + rel_end];
                let trimmed = tag.trim();
                let mut handled = true;
                if trimmed == "b" {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    bold = true;
                } else if trimmed == "/b" {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    bold = false;
                } else if trimmed == "i" {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    italic = true;
                } else if trimmed == "/i" {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    italic = false;
                } else if let Some(hex) = trimmed.strip_prefix("color=") {
                    if let Some(parsed) = parse_hex_color(hex) {
                        flush(&mut buf, &mut spans, bold, italic, color);
                        color = Some(parsed);
                    } else {
                        handled = false;
                    }
                } else if trimmed == "/color" {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    color = None;
                } else if let Some(ic) = trimmed.strip_prefix("icon=") {
                    flush(&mut buf, &mut spans, bold, italic, color);
                    spans.push(RichSpan::Icon(InlineIcon::from_tag(ic.trim())));
                } else if let Some(kw) = trimmed.strip_prefix("kw=") {
                    let kw_id = kw.trim().to_string();
                    flush(&mut buf, &mut spans, bold, italic, color);
                    spans.push(RichSpan::KeywordRef {
                        name_key: format!("kw.{kw_id}.name"),
                        tooltip_key: format!("kw.{kw_id}.tip"),
                        keyword_id: kw_id,
                    });
                } else {
                    handled = false;
                }
                if handled {
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        // Append next UTF-8 character safely
        let ch = input[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut spans, bold, italic, color);
    spans
}

/// Parses `#RRGGBB` or `#RRGGBBAA` hex colors.
pub fn parse_hex_color(raw: &str) -> Option<Rgba8> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some([r, g, b, 255])
    } else if hex.len() == 8 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
        Some([r, g, b, a])
    } else {
        None
    }
}
