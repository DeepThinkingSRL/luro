//! Deck building, format legality validation, energy curve analytics, and shareable `DeckCode`.

use crate::catalog::CardCatalog;
use crate::types::{CardDefId, CardType, Rarity, RuleError, RulesetConfig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Competitive / casual deck legality formats (Eternum GDD Chapter 10.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameFormat {
    Standard { allowed_expansions: Vec<String> },
    Eternal,
    CommonOnly,
    Singleton,
}

/// High-level heuristic deck archetype classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DeckArchetype {
    Aggro,
    Midrange,
    Control,
    SpellCombo,
}

/// A player-constructed deck ready for validation, analytics, sharing, or matchmaking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckList {
    pub name: String,
    pub sovereign_id: String,
    pub faction: String,
    pub format: GameFormat,
    pub cards: Vec<CardDefId>,
}

/// Analytics summary computed for the Deck Builder UI & Balance tools (Chapter 8.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckAnalytics {
    pub total_cards: usize,
    pub average_cost: f32,
    /// Buckets `0, 1, 2, ..., 9, 10+`.
    pub energy_curve: [u32; 11],
    pub creature_count: usize,
    pub spell_count: usize,
    pub reaction_count: usize,
    pub other_count: usize,
    pub draw_tools_count: usize,
    pub legendary_count: usize,
    pub estimated_archetype: DeckArchetype,
}

impl DeckList {
    /// Validates legality against `CardCatalog`, `RulesetConfig`, and `self.format`.
    /// Returns rich `DeckAnalytics` on success or all concrete violations on failure.
    pub fn validate(
        &self,
        catalog: &CardCatalog,
        ruleset: &RulesetConfig,
    ) -> Result<DeckAnalytics, Vec<String>> {
        let mut errors = Vec::new();

        if let Some(sov) = catalog.get_sovereign(&self.sovereign_id) {
            if !sov.faction.eq_ignore_ascii_case(&self.faction) {
                errors.push(format!(
                    "Sovereign '{}' belongs to faction '{}', not '{}'",
                    self.sovereign_id, sov.faction, self.faction
                ));
            }
        } else {
            errors.push(format!("Unknown sovereign '{}'", self.sovereign_id));
        }

        if self.cards.len() != ruleset.deck_size {
            errors.push(format!(
                "Deck has {} cards; ruleset requires exactly {}",
                self.cards.len(),
                ruleset.deck_size
            ));
        }

        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut curve = [0u32; 11];
        let mut cost_sum = 0u32;
        let mut creatures = 0usize;
        let mut spells = 0usize;
        let mut reactions = 0usize;
        let mut others = 0usize;
        let mut draw_tools = 0usize;
        let mut legendaries = 0usize;

        for card_id in &self.cards {
            *counts.entry(card_id.as_str()).or_insert(0) += 1;
            let Ok(def) = catalog.get_card(card_id) else {
                errors.push(format!("Unknown card '{card_id}'"));
                continue;
            };
            if !def.enabled {
                errors.push(format!("Card '{card_id}' is currently disabled"));
            }
            if !def.collectible {
                errors.push(format!("Card '{card_id}' is a non-collectible token"));
            }
            if !def.faction.eq_ignore_ascii_case("Neutral")
                && !def.faction.eq_ignore_ascii_case(&self.faction)
            {
                errors.push(format!(
                    "Card '{card_id}' (faction '{}') is illegal in '{}' deck",
                    def.faction, self.faction
                ));
            }

            match &self.format {
                GameFormat::Standard { allowed_expansions } => {
                    if !allowed_expansions.iter().any(|e| e == &def.expansion) {
                        errors.push(format!(
                            "Card '{card_id}' (expansion '{}') is not legal in Standard",
                            def.expansion
                        ));
                    }
                }
                GameFormat::CommonOnly => {
                    if !matches!(def.rarity, Rarity::Common | Rarity::Uncommon) {
                        errors.push(format!(
                            "Card '{card_id}' ({:?}) is illegal in CommonOnly format",
                            def.rarity
                        ));
                    }
                }
                GameFormat::Eternal | GameFormat::Singleton => {}
            }

            let bucket = (def.cost as usize).min(10);
            curve[bucket] += 1;
            cost_sum += def.cost;
            if def.rarity == Rarity::Legendary {
                legendaries += 1;
            }
            match def.card_type {
                CardType::Creature => creatures += 1,
                CardType::Spell => spells += 1,
                CardType::Reaction => reactions += 1,
                _ => others += 1,
            }
            if def
                .effects
                .iter()
                .any(|e| matches!(e.op, crate::catalog::RuleOp::DrawCard { .. }))
            {
                draw_tools += 1;
            }
        }

        for (card_id, count) in counts {
            if let Ok(def) = catalog.get_card(card_id) {
                let max_copies = match self.format {
                    GameFormat::Singleton => 1,
                    _ => match def.rarity {
                        Rarity::Legendary => ruleset.max_copies_legendary,
                        _ => ruleset.max_copies_ordinary,
                    },
                };
                if count > max_copies {
                    errors.push(format!(
                        "Card '{card_id}' has {count} copies (max {max_copies} allowed)"
                    ));
                }
            }
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        let avg = if self.cards.is_empty() {
            0.0
        } else {
            cost_sum as f32 / self.cards.len() as f32
        };
        let archetype = if spells + reactions >= (self.cards.len() * 45) / 100 {
            DeckArchetype::SpellCombo
        } else if avg <= 2.65 {
            DeckArchetype::Aggro
        } else if avg >= 4.2 {
            DeckArchetype::Control
        } else {
            DeckArchetype::Midrange
        };

        Ok(DeckAnalytics {
            total_cards: self.cards.len(),
            average_cost: avg,
            energy_curve: curve,
            creature_count: creatures,
            spell_count: spells,
            reaction_count: reactions,
            other_count: others,
            draw_tools_count: draw_tools,
            legendary_count: legendaries,
            estimated_archetype: archetype,
        })
    }

    /// Encodes a deck into a compact, checksummed, shareable `LURO1-...` DeckCode string.
    pub fn encode_deck_code(&self) -> Result<String, RuleError> {
        let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
        for id in &self.cards {
            *counts.entry(id.as_str()).or_insert(0) += 1;
        }
        let compact = CompactDeckPayload {
            v: 1,
            name: self.name.clone(),
            sov: self.sovereign_id.clone(),
            fac: self.faction.clone(),
            fmt: self.format.clone(),
            entries: counts
                .into_iter()
                .map(|(id, qty)| (id.to_string(), qty))
                .collect(),
        };
        let raw = serde_json::to_vec(&compact)
            .map_err(|e| RuleError::IllegalAction(format!("deck encode failed: {e}")))?;
        let chk = checksum4(&raw);
        let mut framed = Vec::with_capacity(raw.len() + 4);
        framed.extend_from_slice(&chk);
        framed.extend_from_slice(&raw);
        Ok(format!("LURO1-{}", base64url_encode(&framed)))
    }

    /// Decodes and integrity-checks a `LURO1-...` DeckCode string.
    pub fn decode_deck_code(code: &str) -> Result<Self, RuleError> {
        let trimmed = code.trim();
        let body = trimmed
            .strip_prefix("LURO1-")
            .ok_or_else(|| RuleError::IllegalAction("invalid deck code prefix".into()))?;
        let framed = base64url_decode(body)
            .ok_or_else(|| RuleError::IllegalAction("malformed base64url deck code".into()))?;
        if framed.len() < 5 {
            return Err(RuleError::IllegalAction("truncated deck code".into()));
        }
        let (chk, raw) = framed.split_at(4);
        if chk != checksum4(raw) {
            return Err(RuleError::IllegalAction(
                "deck code checksum mismatch (corrupted or tampered)".into(),
            ));
        }
        let compact: CompactDeckPayload = serde_json::from_slice(raw)
            .map_err(|e| RuleError::IllegalAction(format!("invalid deck payload: {e}")))?;
        if compact.v != 1 {
            return Err(RuleError::IllegalAction(format!(
                "unsupported deck code version {}",
                compact.v
            )));
        }
        let mut cards = Vec::new();
        for (id, qty) in compact.entries {
            for _ in 0..qty {
                cards.push(id.clone());
            }
        }
        Ok(Self {
            name: compact.name,
            sovereign_id: compact.sov,
            faction: compact.fac,
            format: compact.fmt,
            cards,
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct CompactDeckPayload {
    v: u8,
    name: String,
    sov: String,
    fac: String,
    fmt: GameFormat,
    entries: Vec<(String, u32)>,
}

fn checksum4(bytes: &[u8]) -> [u8; 4] {
    let mut h = Sha256::new();
    h.update(bytes);
    let out = h.finalize();
    [out[0], out[1], out[2], out[3]]
}

const B64_URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity((input.len() * 4).div_ceil(3));
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_URL[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_URL[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(B64_URL[((triple >> 6) & 0x3F) as usize] as char);
        }
        if i + 2 < input.len() {
            out.push(B64_URL[(triple & 0x3F) as usize] as char);
        }
        i += 3;
    }
    out
}

fn b64_val(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a' + 26) as u32),
        b'0'..=b'9' => Some((c - b'0' + 52) as u32),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    }
}

fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut i = 0;
    while i < bytes.len() {
        let rem = bytes.len() - i;
        let v0 = b64_val(bytes[i])?;
        let v1 = b64_val(bytes[i + 1])?;
        if rem >= 4 {
            let v2 = b64_val(bytes[i + 2])?;
            let v3 = b64_val(bytes[i + 3])?;
            let t = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
            out.push(((t >> 16) & 0xFF) as u8);
            out.push(((t >> 8) & 0xFF) as u8);
            out.push((t & 0xFF) as u8);
            i += 4;
        } else if rem == 3 {
            let v2 = b64_val(bytes[i + 2])?;
            let t = (v0 << 18) | (v1 << 12) | (v2 << 6);
            out.push(((t >> 16) & 0xFF) as u8);
            out.push(((t >> 8) & 0xFF) as u8);
            i += 3;
        } else {
            let t = (v0 << 18) | (v1 << 12);
            out.push(((t >> 16) & 0xFF) as u8);
            i += 2;
        }
    }
    Some(out)
}
