//! Generic Campaign / Narrative Dialogue Sequence Runner (`StorySequenceRunner`).
//!
//! Supports Sovereign portraits, localized typewriter subtitles, branching choices,
//! voice cue IDs, and `CinematicTrack` triggers (Eternum GDD Chapters 9.5 & UI-074).

use serde::{Deserialize, Serialize};

/// A player-selectable branch option inside a campaign dialogue node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueChoice {
    pub label_key: String,
    pub next_node_id: Option<String>,
    pub flag_to_set: Option<String>,
}

/// A single beat inside a campaign chapter or tutorial cutscene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogueNode {
    pub id: String,
    pub speaker_name_key: String,
    pub speaker_faction: String,
    pub portrait_asset: String,
    pub text_key: String,
    pub voice_cue_id: Option<String>,
    pub cinematic_track_id: Option<String>,
    #[serde(default)]
    pub choices: Vec<DialogueChoice>,
    pub next_node_id: Option<String>,
}

/// Serializable campaign chapter / cutscene script.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorySequence {
    pub sequence_id: String,
    pub title_key: String,
    pub nodes: Vec<DialogueNode>,
}

/// Deterministic runtime player for `StorySequence` with typewriter progression and `reduced_motion`.
#[derive(Debug, Clone)]
pub struct StorySequenceRunner {
    pub sequence: StorySequence,
    current_index: Option<usize>,
    revealed_chars: f32,
    chars_per_second: f32,
    pub flags_set: Vec<String>,
}

impl StorySequenceRunner {
    pub fn start(sequence: StorySequence) -> Self {
        let current_index = if sequence.nodes.is_empty() { None } else { Some(0) };
        Self {
            sequence,
            current_index,
            revealed_chars: 0.0,
            chars_per_second: 48.0,
            flags_set: Vec::new(),
        }
    }

    pub fn is_finished(&self) -> bool {
        self.current_index.is_none()
    }

    pub fn current_node(&self) -> Option<&DialogueNode> {
        self.current_index.and_then(|i| self.sequence.nodes.get(i))
    }

    /// Advances typewriter animation (`reduced_motion = true` reveals full text immediately).
    pub fn tick(&mut self, dt: f32, full_text_len: usize, reduced_motion: bool) {
        if reduced_motion {
            self.revealed_chars = full_text_len as f32;
        } else {
            self.revealed_chars =
                (self.revealed_chars + self.chars_per_second * dt.max(0.0)).min(full_text_len as f32);
        }
    }

    /// Returns the currently visible prefix of `localized_text` (UTF-8 safe).
    pub fn visible_text<'a>(&self, localized_text: &'a str, reduced_motion: bool) -> &'a str {
        if reduced_motion {
            return localized_text;
        }
        let target_chars = self.revealed_chars.floor() as usize;
        match localized_text.char_indices().nth(target_chars) {
            Some((byte_idx, _)) => &localized_text[..byte_idx],
            None => localized_text,
        }
    }

    pub fn is_line_fully_revealed(&self, localized_text: &str, reduced_motion: bool) -> bool {
        reduced_motion || (self.revealed_chars.floor() as usize) >= localized_text.chars().count()
    }

    /// Click/Space handler: finishes revealing current line first, else advances to next node.
    pub fn advance(&mut self, localized_text: &str, reduced_motion: bool) {
        if !self.is_line_fully_revealed(localized_text, reduced_motion) {
            self.revealed_chars = localized_text.chars().count() as f32;
            return;
        }
        let Some(cur) = self.current_node().cloned() else {
            return;
        };
        if !cur.choices.is_empty() {
            return; // Wait for explicit choose() call
        }
        self.jump_to(cur.next_node_id.as_deref());
    }

    /// Selects a branching choice on the current node.
    pub fn choose(&mut self, choice_idx: usize) -> bool {
        let Some(cur) = self.current_node().cloned() else {
            return false;
        };
        let Some(choice) = cur.choices.get(choice_idx) else {
            return false;
        };
        if let Some(flag) = &choice.flag_to_set {
            self.flags_set.push(flag.clone());
        }
        self.jump_to(choice.next_node_id.as_deref());
        true
    }

    fn jump_to(&mut self, target_id: Option<&str>) {
        self.revealed_chars = 0.0;
        match target_id {
            Some(id) => {
                self.current_index = self.sequence.nodes.iter().position(|n| n.id == id);
            }
            None => {
                self.current_index = match self.current_index {
                    Some(i) if i + 1 < self.sequence.nodes.len() => Some(i + 1),
                    _ => None,
                };
            }
        }
    }
}
