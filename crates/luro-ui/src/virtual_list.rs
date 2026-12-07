//! Virtual Scroll Grid for 1,000+ card catalogs at 60 FPS, catalog filter queries,
//! Energy Curve chart data, and Turn/Reaction clock state.

use serde::{Deserialize, Serialize};

/// Lightweight catalog entry for fast filtering & virtualized grid rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardCatalogRow {
    pub id: String,
    pub display_name: String,
    pub description_plain: String,
    pub faction: String,
    pub card_type: String,
    pub rarity: String,
    pub expansion: String,
    pub cost: u32,
    pub attack: i32,
    pub health: i32,
    pub owned_copies: u32,
    pub max_copies: u32,
}

/// Real-time Collection & Deck Builder filter specification (Eternum GDD Chapter 8.3).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogFilter {
    pub search_text: String,
    pub faction: Option<String>,
    pub rarity: Option<String>,
    pub card_type: Option<String>,
    pub expansion: Option<String>,
    /// Exact cost filter (`Some(7)` with `cost_or_more = true` matches `>= 7`).
    pub cost_filter: Option<u32>,
    pub cost_or_more: bool,
    pub owned_only: bool,
}

impl CatalogFilter {
    pub fn matches(&self, row: &CardCatalogRow) -> bool {
        if self.owned_only && row.owned_copies == 0 {
            return false;
        }
        if let Some(fac) = &self.faction {
            if !row.faction.eq_ignore_ascii_case(fac) {
                return false;
            }
        }
        if let Some(rar) = &self.rarity {
            if !row.rarity.eq_ignore_ascii_case(rar) {
                return false;
            }
        }
        if let Some(ct) = &self.card_type {
            if !row.card_type.eq_ignore_ascii_case(ct) {
                return false;
            }
        }
        if let Some(exp) = &self.expansion {
            if !row.expansion.eq_ignore_ascii_case(exp) {
                return false;
            }
        }
        if let Some(c) = self.cost_filter {
            if self.cost_or_more {
                if row.cost < c {
                    return false;
                }
            } else if row.cost != c {
                return false;
            }
        }
        let q = self.search_text.trim().to_lowercase();
        if !q.is_empty() {
            let hit = row.display_name.to_lowercase().contains(&q)
                || row.description_plain.to_lowercase().contains(&q)
                || row.id.to_lowercase().contains(&q);
            if !hit {
                return false;
            }
        }
        true
    }

    pub fn apply<'a>(&self, rows: &'a [CardCatalogRow]) -> Vec<&'a CardCatalogRow> {
        rows.iter().filter(|r| self.matches(r)).collect()
    }
}

/// O(1) virtualized grid window calculator so 1,000+ card catalogs render only visible rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualGridWindow {
    pub total_items: usize,
    pub columns: usize,
    pub total_rows: usize,
    pub first_visible_row: usize,
    pub last_visible_row_exclusive: usize,
    pub start_index: usize,
    pub end_index: usize,
    pub top_spacer_px: f32,
    pub bottom_spacer_px: f32,
    pub total_height_px: f32,
}

impl VirtualGridWindow {
    /// Computes exact visible item slice `[start_index..end_index)` plus overscan buffer rows.
    pub fn compute(
        total_items: usize,
        columns: usize,
        row_height_px: f32,
        scroll_offset_y: f32,
        viewport_height_px: f32,
        overscan_rows: usize,
    ) -> Self {
        let cols = columns.max(1);
        let rh = row_height_px.max(1.0);
        let total_rows = total_items.div_ceil(cols);
        let total_height_px = total_rows as f32 * rh;

        if total_items == 0 {
            return Self {
                total_items: 0,
                columns: cols,
                total_rows: 0,
                first_visible_row: 0,
                last_visible_row_exclusive: 0,
                start_index: 0,
                end_index: 0,
                top_spacer_px: 0.0,
                bottom_spacer_px: 0.0,
                total_height_px: 0.0,
            };
        }

        let raw_first = (scroll_offset_y.max(0.0) / rh).floor() as usize;
        let visible_rows = (viewport_height_px.max(rh) / rh).ceil() as usize + 1;
        let first_row = raw_first.saturating_sub(overscan_rows).min(total_rows);
        let last_row = (raw_first + visible_rows + overscan_rows).min(total_rows);

        let start_index = (first_row * cols).min(total_items);
        let end_index = (last_row * cols).min(total_items);
        let top_spacer_px = first_row as f32 * rh;
        let bottom_spacer_px = (total_rows.saturating_sub(last_row)) as f32 * rh;

        Self {
            total_items,
            columns: cols,
            total_rows,
            first_visible_row: first_row,
            last_visible_row_exclusive: last_row,
            start_index,
            end_index,
            top_spacer_px,
            bottom_spacer_px,
            total_height_px,
        }
    }
}

/// Visual state for a turn timer or tactical 8-second reaction clock.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TurnClockState {
    pub remaining_seconds: f32,
    pub total_seconds: f32,
    pub is_reaction_window: bool,
    pub is_own_turn: bool,
}

impl TurnClockState {
    pub fn ratio(&self) -> f32 {
        (self.remaining_seconds / self.total_seconds.max(0.001)).clamp(0.0, 1.0)
    }

    pub fn is_urgent(&self) -> bool {
        self.remaining_seconds <= if self.is_reaction_window { 3.0 } else { 12.0 }
    }
}
