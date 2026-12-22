//! Authoring data and baked dialogue, shared by the editor, MCP and player.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

macro_rules! choices {
    ($name:ident, $first:ident $(,$item:ident)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
        #[serde(rename_all="snake_case")]
        pub enum $name { #[default] $first, $($item),* }
        impl $name {pub const ALL:&'static [Self]=&[Self::$first,$(Self::$item),*];}
    }
}
choices!(Language, Es, En);
choices!(Delivery, Neutral, Cinematic, Whisper, Shout, Happy, Sad, Angry);
choices!(Voice, Atlas, Luna, Sol, Shade, Iris, Sage, Brann, Volt);
choices!(Theme, Loto, Aurora, Eclipse);
choices!(Room, Outdoors, Interior, Cave);
choices!(Surface, Grass, Wood, Stone, Sand, Metal);
choices!(BedKind, Adaptive, Calm, Tension, Combat, Wind, Rain, Storm, Nature);
impl BedKind {
    pub fn music(self) -> bool {
        matches!(
            self,
            Self::Adaptive | Self::Calm | Self::Combat | Self::Tension
        )
    }
}
fn unity() -> f32 {
    1.
}
fn narrator() -> String {
    "Narrator".into()
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Speech {
    pub time: f32,
    #[serde(default = "narrator")]
    pub speaker: String,
    pub text: String,
    #[serde(default)]
    pub delivery: Delivery,
    #[serde(default = "unity")]
    pub speed: f32,
    #[serde(default = "unity")]
    pub gain: f32,
    /// Optional translation override for the second language.
    #[serde(default)]
    pub translation: String,
    #[serde(default = "unity")]
    pub gesture: f32,
    #[serde(default)]
    pub gaze: f32,
}
impl Default for Speech {
    fn default() -> Self {
        Self {
            time: 0.,
            speaker: narrator(),
            text: String::new(),
            delivery: Delivery::Neutral,
            speed: 1.,
            gain: 1.,
            translation: String::new(),
            gesture: 1.,
            gaze: 0.,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bed {
    pub kind: BedKind,
    pub time: f32,
    pub duration: f32,
    #[serde(default = "unity")]
    pub gain: f32,
    #[serde(default = "unity")]
    pub fade: f32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Score {
    pub theme: Theme,
    pub source: Language,
    pub language: Language,
    pub cast: BTreeMap<String, Voice>,
    pub lines: Vec<Speech>,
    pub beds: Vec<Bed>,
    pub room: Room,
    pub surface: Surface,
    pub footsteps: bool,
    pub music: f32,
    pub ambience: f32,
    pub dialogue: f32,
    pub narration: f32,
    pub effects: f32,
    pub duck: f32,
}
impl Default for Score {
    fn default() -> Self {
        Self {
            theme: Theme::Loto,
            source: Language::Es,
            language: Language::Es,
            cast: BTreeMap::from([
                ("Narrator".into(), Voice::Atlas),
                ("HeroPlayer".into(), Voice::Sol),
                ("Kaze".into(), Voice::Sol),
                ("Iris".into(), Voice::Iris),
                ("Yoru".into(), Voice::Shade),
                ("Sage".into(), Voice::Sage),
                ("Brann".into(), Voice::Brann),
                ("Sol".into(), Voice::Luna),
                ("Volt".into(), Voice::Volt),
            ]),
            lines: vec![],
            beds: vec![],
            room: Room::Outdoors,
            surface: Surface::Grass,
            footsteps: false,
            music: 0.65,
            ambience: 0.6,
            dialogue: 1.,
            narration: 1.,
            effects: 0.75,
            duck: 0.26,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    pub start: f32,
    pub end: f32,
    pub sound: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub text: String,
    pub duration: f32,
    pub phones: Vec<Phone>,
    /// Mono 22.05 kHz signed 16-bit PCM. Scenes and LPAKs play without Python or model files.
    pub pcm: String,
    pub key: String,
}
impl Score {
    pub fn voice(&self, line: &Speech) -> Voice {
        self.cast.get(&line.speaker).copied().unwrap_or(Voice::Sol)
    }
    pub fn key(&self, line: &Speech) -> String {
        format!(
            "v1/{:?}/{:?}/{:?}/{:?}/{}/{:?}/{:?}",
            self.source,
            self.language,
            self.voice(line),
            line.delivery,
            line.speed,
            line.text,
            line.translation
        )
    }
    pub fn validate(&self, track: &crate::CinematicTrack) -> Result<(), String> {
        let end = track.duration();
        if self.lines.len() > 256
            || self.beds.len() > 64
            || self.cast.len() > 256
            || !(0.0..=1.).contains(&self.duck)
            || [
                self.music,
                self.ambience,
                self.dialogue,
                self.narration,
                self.effects,
            ]
            .iter()
            .any(|v| !(0.0..=2.).contains(v))
        {
            return Err("Check gain (0–2), duck (0–1), lines (256) and beds (64)".into());
        }
        let mut total = 0;
        for (i, l) in self.lines.iter().enumerate() {
            total += l.text.len() + l.translation.len();
            if !(0.0..end).contains(&l.time)
                || l.text.trim().is_empty()
                || l.text.len() > 600
                || l.translation.len() > 600
                || !(0.6..=1.6).contains(&l.speed)
                || !(0.0..=2.).contains(&l.gain)
                || !(0.0..=2.).contains(&l.gesture)
                || !(-1.0..=1.).contains(&l.gaze)
                || (l.speaker != "Narrator" && !track.actors.iter().any(|a| a.target == l.speaker))
            {
                return Err(format!(
                    "Invalid speech {}. Check time, controls, text and actor '{}'",
                    i + 1,
                    l.speaker
                ));
            }
        }
        if total > 32000 {
            return Err("Script too long".into());
        }
        if self.beds.iter().any(|b| {
            !(0.0..end).contains(&b.time)
                || !(0.01..=end + 0.001).contains(&b.duration)
                || b.time + b.duration > end + 0.001
                || !(0.0..=2.).contains(&b.gain)
                || !(0.0..=30.).contains(&b.fade)
        }) {
            return Err("Invalid music or ambience timing, gain or fade".into());
        }
        Ok(())
    }
}
impl crate::CinematicTrack {
    pub fn has_audio(&self) -> bool {
        !self.effects.is_empty()
            || !self.score.lines.is_empty()
            || !self.score.beds.is_empty()
            || self.score.footsteps
    }
    pub fn check_takes(&self) -> Result<(), String> {
        self.score.validate(self)?;
        for (i, line) in self.score.lines.iter().enumerate() {
            let take = self
                .takes
                .get(i)
                .filter(|t| t.key == self.score.key(line))
                .ok_or_else(|| format!("Generate voice for line {}", i + 1))?;
            if !(0.001..=60.).contains(&take.duration)
                || line.time + take.duration > self.duration() + 0.001
            {
                return Err(format!(
                    "Line {} ends at {:.2}s, outside the film",
                    i + 1,
                    line.time + take.duration
                ));
            }
            for (j, other) in self.score.lines[..i].iter().enumerate() {
                if line.speaker == other.speaker
                    && line.time < other.time + self.takes[j].duration
                    && other.time < line.time + take.duration
                {
                    return Err(format!(
                        "Overlapping lines {} and {} for {}",
                        j + 1,
                        i + 1,
                        line.speaker
                    ));
                }
            }
        }
        Ok(())
    }
}
