//! Optional additive facial performance for directed actors.
//!
//! A [`FacialTrack`] layers overlapping weighted emotions, short microexpressions, small
//! eye darts and eased blinks on top of the acting face of the same actor, and can switch
//! that actor's imported viseme keys to speech dynamics (coarticulation, held bilabial
//! closures and a lagged jaw). Everything is sampled purely from timeline time, so seeking
//! is exact. Tracks are stored in `CinematicTrack.facial`, omitted when empty; without them
//! faces, mouths and files are unchanged.
//!
//! [`visemes_from_alignment_articulated`] is an optional Spanish import of existing
//! character timestamps that skips bracketed direction tags and only closes the mouth for
//! real pauses. Nothing is generated and no service is called.
use crate::acting::{
    letter_viseme, push_viseme, visemes_from_alignment, Alignment, Expression, FaceWeights,
    MouthShape, Viseme, VisemeKey, MAX_KEYS, MAX_VISEMES,
};
use serde::{Deserialize, Serialize};

fn one() -> f32 {
    1.
}
fn yes() -> bool {
    true
}
fn attack() -> f32 {
    0.25
}
fn release() -> f32 {
    0.4
}
fn micro_weight() -> f32 {
    0.35
}
fn micro_onset() -> f32 {
    0.05
}
fn micro_hold() -> f32 {
    0.08
}
fn micro_release() -> f32 {
    0.16
}
fn dart_hold() -> f32 {
    0.2
}
fn saccade() -> f32 {
    0.035
}
fn blink_close() -> f32 {
    0.07
}
fn blink_release() -> f32 {
    0.15
}
fn coarticulation() -> f32 {
    0.5
}
fn bilabial() -> f32 {
    0.06
}
fn jaw_lag() -> f32 {
    0.045
}
fn lip_lag() -> f32 {
    0.03
}
fn lead() -> f32 {
    0.03
}
fn pause() -> f32 {
    0.18
}

/// Largest summed emotion weight over all channels after mixing, so stacked cues stay
/// readable instead of saturating every shape at once.
pub const EMOTION_BUDGET: f32 = 1.6;

/// A sustained emotion. Cues may overlap; their weights add per channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmotionCue {
    pub expression: Expression,
    /// Timeline seconds at which the emotion starts to appear.
    pub start: f32,
    /// Timeline seconds at which it starts to fade.
    pub end: f32,
    #[serde(default = "one")]
    pub weight: f32,
    /// Eased rise in seconds (0 to 3), default 0.25.
    #[serde(default = "attack")]
    pub attack: f32,
    /// Eased fade after `end` in seconds (0 to 3), default 0.4.
    #[serde(default = "release")]
    pub release: f32,
}

/// A short involuntary expression: eased onset, brief hold and release, at most 0.67 s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicroCue {
    /// Timeline seconds at which the onset starts.
    pub time: f32,
    pub expression: Expression,
    /// Peak weight (0 to 0.6), default 0.35.
    #[serde(default = "micro_weight")]
    pub weight: f32,
    /// Seconds to the peak (0.02 to 0.12), default 0.05.
    #[serde(default = "micro_onset")]
    pub onset: f32,
    /// Seconds at the peak (0 to 0.25), default 0.08.
    #[serde(default = "micro_hold")]
    pub hold: f32,
    /// Seconds back to nothing (0.05 to 0.3), default 0.16.
    #[serde(default = "micro_release")]
    pub release: f32,
}

/// A small saccade of both eyes relative to the gaze, held and then returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EyeDart {
    pub time: f32,
    /// Degrees toward the actor's left (positive) or right, -12 to 12.
    #[serde(default)]
    pub yaw: f32,
    /// Degrees up (positive) or down, -8 to 8.
    #[serde(default)]
    pub pitch: f32,
    /// Seconds held off centre (0 to 3), default 0.2.
    #[serde(default = "dart_hold")]
    pub hold: f32,
    /// Seconds for each jump (0.015 to 0.08), default 0.035.
    #[serde(default = "saccade")]
    pub saccade: f32,
}

/// A blink fully closed (times `weight`) at `time`, with a fast close and slower release.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlinkCue {
    pub time: f32,
    #[serde(default = "one")]
    pub weight: f32,
    /// Closing seconds (0.03 to 0.2), default 0.07.
    #[serde(default = "blink_close")]
    pub close: f32,
    /// Opening seconds (0.06 to 0.5), default 0.15.
    #[serde(default = "blink_release")]
    pub release: f32,
}

/// Speech dynamics for the actor's imported viseme keys. Key times are kept; only the
/// mouth between them changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeechDynamics {
    /// How much each sound takes from its spoken neighbours (0 to 1), default 0.5.
    /// Bilabials and rests are never blended.
    #[serde(default = "coarticulation")]
    pub coarticulation: f32,
    /// Seconds a bilabial (m, b, p) stays fully closed from its onset, capped by the next
    /// key (0.02 to 0.12), default 0.06.
    #[serde(default = "bilabial")]
    pub bilabial: f32,
    /// Jaw time constant in seconds (0.01 to 0.2), default 0.045.
    #[serde(default = "jaw_lag")]
    pub jaw: f32,
    /// Lip width time constant in seconds (0.01 to 0.2), default 0.03.
    #[serde(default = "lip_lag")]
    pub lips: f32,
    /// Seconds the articulators start moving before each onset (0 to 0.1), default 0.03.
    #[serde(default = "lead")]
    pub lead: f32,
}

impl Default for SpeechDynamics {
    fn default() -> Self {
        Self {
            coarticulation: coarticulation(),
            bilabial: bilabial(),
            jaw: jaw_lag(),
            lips: lip_lag(),
            lead: lead(),
        }
    }
}

/// Optional additive facial layer for one actor that also has an acting track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FacialTrack {
    /// An actor target of the same cinematic track, with an acting track.
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub emotions: Vec<EmotionCue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub micro: Vec<MicroCue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub darts: Vec<EyeDart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blinks: Vec<BlinkCue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speech: Option<SpeechDynamics>,
}

/// Layer weights at one instant: emotions plus microexpressions, eyelid closure and eye
/// offset `[yaw, pitch]` in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FacialSample {
    pub face: FaceWeights,
    pub blink: f32,
    pub eye: [f32; 2],
}

/// Mouth from speech dynamics plus how strongly a bilabial holds the lips shut (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeechSample {
    pub mouth: MouthShape,
    pub closure: f32,
}

impl FacialTrack {
    /// Additive weights of this layer at `time`.
    pub fn sample(&self, time: f32) -> FacialSample {
        let mut face = FaceWeights::default();
        for c in &self.emotions {
            let w = c.weight * rise(time, c.start, c.attack) * (1. - rise(time, c.end, c.release));
            add(&mut face, c.expression, w);
        }
        for m in &self.micro {
            let peak_end = m.time + m.onset + m.hold;
            let w = m.weight * rise(time, m.time, m.onset) * (1. - rise(time, peak_end, m.release));
            add(&mut face, m.expression, w);
        }
        let mut out = FacialSample {
            face: mix(FaceWeights::default(), face),
            ..Default::default()
        };
        for d in &self.darts {
            let back = d.time + d.saccade + d.hold;
            let a = rise(time, d.time, d.saccade) * (1. - rise(time, back, d.saccade));
            if a > 0. {
                out.eye[0] += d.yaw * a;
                out.eye[1] += d.pitch * a;
            }
        }
        for b in &self.blinks {
            let d = time - b.time;
            let lid = if d < -b.close || d > b.release {
                0.
            } else if d <= 0. {
                smooth(1. + d / b.close)
            } else {
                1. - smooth(d / b.release)
            };
            out.blink = out.blink.max(lid * b.weight);
        }
        out
    }

    /// Mouth for `keys` (the actor's viseme keys) with speech dynamics, or `None` when the
    /// layer has no `speech` or there are no keys, so the acting mouth is used unchanged.
    pub fn speech(&self, keys: &[VisemeKey], time: f32) -> Option<SpeechSample> {
        let s = self.speech.as_ref()?;
        if keys.is_empty() {
            return None;
        }
        let rest = Viseme::Rest.shape(1.);
        let fixed = |v: Viseme| matches!(v, Viseme::Rest | Viseme::Mbp);
        // Coarticulated target of key `i`: sounds lean toward their spoken neighbours;
        // consonants more than vowels. Rests and bilabials keep their own shape.
        let target = |i: usize| -> (f32, f32) {
            let k = &keys[i];
            let own = k.viseme.shape(k.weight);
            if fixed(k.viseme) || s.coarticulation == 0. {
                return own;
            }
            let near = |j: usize| {
                keys.get(j)
                    .filter(|n| !fixed(n.viseme))
                    .map(|n| n.viseme.shape(n.weight))
            };
            let ctx = match (i.checked_sub(1).and_then(|j| near(j)), near(i + 1)) {
                (Some(a), Some(b)) => ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => return own,
            };
            let vowel = matches!(
                k.viseme,
                Viseme::A | Viseme::E | Viseme::I | Viseme::O | Viseme::U
            );
            let share = if vowel { 0.2 } else { 0.45 } * s.coarticulation;
            (lerp(own.0, ctx.0, share), lerp(own.1, ctx.1, share))
        };
        // First-order lag of the piecewise constant targets, evaluated in closed form from
        // the keys alone (no state), with onsets anticipated by `lead`.
        let onset = |k: &VisemeKey| k.time - s.lead;
        let n = keys.partition_point(|k| onset(k) <= time);
        let lag = |tau: f32, pick: &dyn Fn((f32, f32)) -> f32| -> f32 {
            if n == 0 {
                return pick(rest);
            }
            let settled = keys[..n].partition_point(|k| onset(k) <= time - 12. * tau);
            let (mut y, from) = match settled.checked_sub(1) {
                Some(m) => (pick(target(m)), settled),
                None => (pick(rest), 0),
            };
            let mut prev = y;
            for (i, k) in keys.iter().enumerate().take(n).skip(from) {
                let x = pick(target(i));
                y += (x - prev) * (1. - (-(time - onset(k)) / tau).exp());
                prev = x;
            }
            y
        };
        let width = lag(s.lips, &|p| p.0);
        let height = lag(s.jaw, &|p| p.1);
        // Bilabials close fully at their onset and hold for `bilabial`, capped by the next
        // key, then release into the following sound.
        const RAMP: f32 = 0.03;
        const OPEN: f32 = 0.025;
        let mut closure = 0f32;
        let m = keys.partition_point(|k| k.time <= time + RAMP);
        for i in m.saturating_sub(4)..m {
            let k = &keys[i];
            if k.viseme != Viseme::Mbp {
                continue;
            }
            let next = keys.get(i + 1).map_or(f32::INFINITY, |n| n.time);
            let hold = s.bilabial.min(next - k.time);
            let c = k.weight * reach(time, k.time, RAMP) * (1. - rise(time, k.time + hold, OPEN));
            closure = closure.max(c);
        }
        let shut = Viseme::Mbp.shape(1.);
        let (width, height) = (lerp(width, shut.0, closure), lerp(height, shut.1, closure));
        Some(SpeechSample {
            mouth: MouthShape {
                width,
                height,
                jaw: ((height - 0.48) / 3.07).clamp(0., 1.),
            },
            closure,
        })
    }

    pub fn validate(&self, duration: f32) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Invalid facial {what} for {}", self.target));
        let fin = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        let time = |t: f32| fin(t, 0., duration);
        let lists = [
            self.emotions.len(),
            self.micro.len(),
            self.darts.len(),
            self.blinks.len(),
        ];
        if lists.iter().any(|&n| n > MAX_KEYS) {
            return fail("cue count (up to 1024 per list)");
        }
        if self.emotions.iter().any(|c| {
            !time(c.start)
                || !time(c.end)
                || c.end <= c.start
                || !fin(c.weight, 0., 1.)
                || !fin(c.attack, 0., 3.)
                || !fin(c.release, 0., 3.)
        }) {
            return fail("emotion (start before end inside the take, weight 0 to 1, attack and release 0 to 3 s)");
        }
        if self.micro.iter().any(|m| {
            !time(m.time)
                || !fin(m.weight, 0., 0.6)
                || !fin(m.onset, 0.02, 0.12)
                || !fin(m.hold, 0., 0.25)
                || !fin(m.release, 0.05, 0.3)
        }) {
            return fail("microexpression (weight 0 to 0.6, onset 0.02 to 0.12, hold 0 to 0.25, release 0.05 to 0.3 s)");
        }
        // Darts and blinks are sequential: each one must finish before the next starts.
        let ordered = |spans: Vec<(f32, f32)>| spans.windows(2).all(|w| w[1].0 >= w[0].1);
        if self.darts.iter().any(|d| {
            !time(d.time)
                || !fin(d.yaw, -12., 12.)
                || !fin(d.pitch, -8., 8.)
                || !fin(d.hold, 0., 3.)
                || !fin(d.saccade, 0.015, 0.08)
        }) || !ordered(
            self.darts
                .iter()
                .map(|d| (d.time, d.time + 2. * d.saccade + d.hold))
                .collect(),
        ) {
            return fail("eye dart (yaw -12 to 12, pitch -8 to 8 degrees, hold 0 to 3, saccade 0.015 to 0.08 s, in order without overlap)");
        }
        if self.blinks.iter().any(|b| {
            !time(b.time)
                || !fin(b.weight, 0., 1.)
                || !fin(b.close, 0.03, 0.2)
                || !fin(b.release, 0.06, 0.5)
        }) || !ordered(
            self.blinks
                .iter()
                .map(|b| (b.time - b.close, b.time + b.release))
                .collect(),
        ) {
            return fail("blink (weight 0 to 1, close 0.03 to 0.2, release 0.06 to 0.5 s, in order without overlap)");
        }
        if self.speech.is_some_and(|s| {
            !fin(s.coarticulation, 0., 1.)
                || !fin(s.bilabial, 0.02, 0.12)
                || !fin(s.jaw, 0.01, 0.2)
                || !fin(s.lips, 0.01, 0.2)
                || !fin(s.lead, 0., 0.1)
        }) {
            return fail("speech (coarticulation 0 to 1, bilabial 0.02 to 0.12, jaw and lips 0.01 to 0.2, lead 0 to 0.1 s)");
        }
        Ok(())
    }
}

fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}
fn smooth(u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}
/// Eased 0 to 1 over `len` seconds from `start` (a step when `len` is 0).
fn rise(t: f32, start: f32, len: f32) -> f32 {
    if len <= 0. {
        f32::from(u8::from(t >= start))
    } else {
        smooth((t - start) / len)
    }
}
/// Eased 0 to 1 over the `len` seconds that end exactly at `at`.
fn reach(t: f32, at: f32, len: f32) -> f32 {
    smooth(1. - (at - t) / len)
}
fn add(face: &mut FaceWeights, e: Expression, w: f32) {
    if w > 0. {
        let x = e.weights(w);
        face.smile += x.smile;
        face.sad += x.sad;
        face.angry += x.angry;
        face.fear += x.fear;
        face.surprise += x.surprise;
    }
}

/// Adds layer weights to acting face weights, clamping each channel to 1 and the sum to
/// [`EMOTION_BUDGET`].
pub fn mix(base: FaceWeights, layer: FaceWeights) -> FaceWeights {
    if layer == FaceWeights::default() {
        return base;
    }
    let c = |a: f32, b: f32| (a + b).clamp(0., 1.);
    let mut m = FaceWeights {
        smile: c(base.smile, layer.smile),
        sad: c(base.sad, layer.sad),
        angry: c(base.angry, layer.angry),
        fear: c(base.fear, layer.fear),
        surprise: c(base.surprise, layer.surprise),
    };
    let sum = m.smile + m.sad + m.angry + m.fear + m.surprise;
    if sum > EMOTION_BUDGET {
        let k = EMOTION_BUDGET / sum;
        m.smile *= k;
        m.sad *= k;
        m.angry *= k;
        m.fear *= k;
        m.surprise *= k;
    }
    m
}

impl crate::CinematicTrack {
    pub fn facial_for(&self, actor: &str) -> Option<&FacialTrack> {
        self.facial.iter().find(|f| f.target == actor)
    }

    /// Every facial target must be a unique actor of this track with an acting track;
    /// speech dynamics need that acting track's viseme keys.
    pub fn validate_facial(&self) -> Result<(), String> {
        if self.facial.len() > 64 {
            return Err("Use up to 64 facial tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.facial {
            if !self.actors.iter().any(|a| a.target == f.target) || !seen.insert(f.target.as_str()) {
                return Err(format!(
                    "Facial target {} must be a unique actor of the track",
                    f.target
                ));
            }
            let acting = self.acting_for(&f.target).ok_or_else(|| {
                format!(
                    "Facial target {} needs an acting track (one with only its target is enough)",
                    f.target
                )
            })?;
            if f.speech.is_some() && acting.visemes.is_empty() {
                return Err(format!(
                    "Facial speech for {} needs imported viseme keys (lipsync)",
                    f.target
                ));
            }
            f.validate(self.duration())?;
        }
        Ok(())
    }
}

/// Options of the articulated Spanish import.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Articulation {
    /// Shortest silence between spoken letters, in seconds, that closes the mouth to rest
    /// (0.04 to 2), default 0.18. Shorter gaps, spaces and punctuation keep speaking.
    #[serde(default = "pause")]
    pub pause: f32,
    /// Skip bracketed direction tags such as `[whispers]`, also when split over several
    /// character entries, default true.
    #[serde(default = "yes")]
    pub tags: bool,
    /// Spanish place assimilation and lenition: `n` before `b`, `v`, `m` or `p` closes the
    /// lips, and `b`/`v` between vowels only nearly closes them, default true.
    #[serde(default = "yes")]
    pub assimilation: bool,
}

impl Default for Articulation {
    fn default() -> Self {
        Self {
            pause: pause(),
            tags: true,
            assimilation: true,
        }
    }
}

/// Timing diagnostics of one articulated import, in timeline seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ArticulationReport {
    pub characters: usize,
    /// Letters that produced or continued a mouth shape.
    pub spoken: usize,
    pub keys: usize,
    /// First spoken onset and closing rest, or `None` when nothing is spoken.
    pub speech: Option<[f32; 2]>,
    /// Silences that close the mouth to rest.
    pub pauses: Vec<[f32; 2]>,
    /// Onsets of full bilabial closures.
    pub closures: Vec<f32>,
    /// Spans of skipped bracketed tags.
    pub ignored: Vec<[f32; 2]>,
}

/// Converts Spanish character timing into viseme keys shifted by `offset` seconds, keeping
/// every onset at its imported start time. See [`Articulation`].
pub fn visemes_from_alignment_articulated(
    alignment: &Alignment,
    offset: f32,
    articulation: &Articulation,
) -> Result<(Vec<VisemeKey>, ArticulationReport), String> {
    // Same shape and time checks as the legacy import.
    visemes_from_alignment(alignment, offset)?;
    let art = articulation;
    if !(art.pause.is_finite() && (0.04..=2.).contains(&art.pause)) {
        return Err("Articulation pause must be 0.04 to 2 s".into());
    }
    let Alignment {
        characters,
        character_start_times_seconds: starts,
        character_end_times_seconds: ends,
    } = alignment;
    let mut report = ArticulationReport {
        characters: characters.len(),
        ..Default::default()
    };
    // First visible character of each entry outside bracketed tags. Tags may span several
    // entries ("[", "su", "rra]"); their time only counts as silence.
    let mut depth = 0usize;
    let mut last_tag: Option<usize> = None;
    let mut visible: Vec<(usize, char)> = Vec::new();
    for (i, entry) in characters.iter().enumerate() {
        let (mut first, mut tagged) = (None, false);
        for ch in entry.chars() {
            if art.tags && ch == '[' {
                depth += 1;
                tagged = true;
            } else if art.tags && ch == ']' {
                if depth == 0 {
                    return Err(format!("Unmatched ] in character {i}"));
                }
                depth -= 1;
                tagged = true;
            } else if depth > 0 {
                tagged = true;
            } else if first.is_none() {
                first = ch.to_lowercase().next();
            }
        }
        match first {
            Some(c) => visible.push((i, c)),
            None if tagged => {
                let span = [offset + starts[i], offset + ends[i]];
                match report.ignored.last_mut() {
                    Some(last) if last_tag == i.checked_sub(1) => last[1] = span[1],
                    _ => report.ignored.push(span),
                }
                last_tag = Some(i);
            }
            None => {}
        }
    }
    if depth > 0 {
        return Err("Unclosed [ direction tag".into());
    }
    let is_vowel = |c: char| "aeiouáéíóúü".contains(c);
    // Letters of one phrase: no pause between the end of one and the start of the next.
    let joined = |a: usize, b: usize| starts[b] - ends[a] < art.pause;
    let letters: Vec<usize> = (0..visible.len())
        .filter(|&j| visible[j].1.is_alphabetic())
        .collect();
    // (start, end, viseme, weight) of every pronounced letter.
    let mut spoken: Vec<(f32, f32, Viseme, f32)> = Vec::new();
    for (p, &j) in letters.iter().enumerate() {
        let (i, c) = visible[j];
        let next = visible.get(j + 1).map(|v| v.1);
        let prev = j.checked_sub(1).map(|q| visible[q].1);
        let Some((mut viseme, mut weight)) = letter_viseme(c, next.as_ref(), prev) else {
            continue;
        };
        if art.assimilation {
            let before = p.checked_sub(1).map(|q| visible[letters[q]]);
            let after = letters.get(p + 1).map(|&q| visible[q]);
            if c == 'n' && after.is_some_and(|(k, n)| "bvmp".contains(n) && joined(i, k)) {
                (viseme, weight) = (Viseme::Mbp, 1.);
            }
            if matches!(c, 'b' | 'v')
                && before.is_some_and(|(k, v)| is_vowel(v) && joined(k, i))
                && after.is_some_and(|(k, v)| is_vowel(v) && joined(i, k))
            {
                weight = 0.7;
            }
        }
        spoken.push((offset + starts[i], offset + ends[i], viseme, weight));
    }
    let mut out: Vec<VisemeKey> = Vec::new();
    for (p, &(start, end, viseme, weight)) in spoken.iter().enumerate() {
        push_viseme(&mut out, start, viseme, weight);
        let close = end.max(start + 0.02);
        match spoken.get(p + 1) {
            Some(n) if n.0 - end >= art.pause => {
                push_viseme(&mut out, close, Viseme::Rest, 1.);
                report.pauses.push([close, n.0]);
            }
            None => push_viseme(&mut out, close, Viseme::Rest, 1.),
            _ => {}
        }
    }
    if out.len() > MAX_VISEMES {
        return Err(format!(
            "Alignment produced more than {MAX_VISEMES} viseme keys"
        ));
    }
    report.spoken = spoken.len();
    report.keys = out.len();
    report.speech = out.first().zip(out.last()).map(|(a, b)| [a.time, b.time]);
    report.closures = out
        .iter()
        .filter(|k| k.viseme == Viseme::Mbp && k.weight == 1.)
        .map(|k| k.time)
        .collect();
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActingTrack, ActorKey, ActorTrack, CinematicTrack};
    use Expression::*;
    use Viseme::*;

    fn layer() -> FacialTrack {
        FacialTrack {
            target: "Elias".into(),
            ..Default::default()
        }
    }
    fn emotion(expression: Expression, start: f32, end: f32, weight: f32) -> EmotionCue {
        EmotionCue {
            expression,
            start,
            end,
            weight,
            attack: 0.25,
            release: 0.4,
        }
    }
    fn key(time: f32, viseme: Viseme, weight: f32) -> VisemeKey {
        VisemeKey {
            time,
            viseme,
            weight,
        }
    }
    fn film(f: FacialTrack, visemes: Vec<VisemeKey>) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.actors = vec![ActorTrack {
            target: "Elias".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0., 0.85, 0.],
                yaw: 0.,
                clip: String::new(),
                speed: 1.,
                ease: false,
            }],
        }];
        t.acting = vec![ActingTrack {
            target: "Elias".into(),
            visemes,
            ..Default::default()
        }];
        t.facial = vec![f];
        t
    }
    /// Synthetic alignment for tests only: (entry, start, end) in seconds.
    fn alignment(entries: &[(&str, f32, f32)]) -> Alignment {
        Alignment {
            characters: entries.iter().map(|e| e.0.to_string()).collect(),
            character_start_times_seconds: entries.iter().map(|e| e.1).collect(),
            character_end_times_seconds: entries.iter().map(|e| e.2).collect(),
        }
    }

    #[test]
    fn tracks_without_facial_serialize_as_before_and_layers_roundtrip() {
        let plain = CinematicTrack::preset_boss_reveal();
        assert!(!ron::to_string(&plain).unwrap().contains("facial"));
        let mut f = layer();
        f.emotions.push(emotion(Smile, 0.5, 2., 0.6));
        f.micro.push(MicroCue {
            time: 1.,
            expression: Angry,
            weight: 0.3,
            onset: 0.05,
            hold: 0.05,
            release: 0.1,
        });
        f.speech = Some(SpeechDynamics::default());
        let t = film(f, vec![key(1., A, 1.)]);
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<CinematicTrack>(&text).unwrap(), t);
        let d: FacialTrack =
            ron::from_str("(target:\"Elias\",blinks:[(time:1.0)],speech:Some((lead:0.02)))")
                .unwrap();
        assert_eq!((d.blinks[0].close, d.blinks[0].release), (0.07, 0.15));
        assert_eq!(d.speech.unwrap().bilabial, 0.06);
        assert!(ron::from_str::<FacialTrack>("(target:\"Elias\",smile:1.0)").is_err());
    }

    #[test]
    fn overlapping_emotions_add_ease_in_and_out_and_stay_in_budget() {
        let mut f = layer();
        f.emotions = vec![emotion(Smile, 0.5, 2., 0.6), emotion(Sad, 1.5, 3., 0.5)];
        assert_eq!(f.sample(0.4), FacialSample::default());
        let mid = f.sample(0.625).face.smile;
        assert!(mid > 0.1 && mid < 0.5, "{mid}");
        let both = f.sample(1.8).face;
        assert!(
            (both.smile - 0.6).abs() < 1e-5 && (both.sad - 0.5).abs() < 1e-5,
            "{both:?}"
        );
        let fading = f.sample(2.2).face.smile;
        assert!(fading > 0. && fading < 0.6, "{fading}");
        assert_eq!(f.sample(3.5), FacialSample::default());
        f.emotions.push(emotion(Smile, 1., 2., 1.));
        f.emotions.push(emotion(Surprise, 1., 2., 1.));
        let s = f.sample(1.8).face;
        let sum = s.smile + s.sad + s.angry + s.fear + s.surprise;
        assert!(s.smile <= 1. && sum <= EMOTION_BUDGET + 1e-5, "{s:?}");
        let base = FaceWeights {
            smile: 0.7,
            ..Default::default()
        };
        let m = mix(base, f.sample(1.8).face);
        assert!(m.smile <= 1. && m.smile > 0.3 && m.surprise > 0.3, "{m:?}");
        assert_eq!(mix(base, FaceWeights::default()), base);
    }

    #[test]
    fn microexpressions_are_short_and_return_to_zero() {
        let mut f = layer();
        f.micro = vec![MicroCue {
            time: 1.,
            expression: Angry,
            weight: 0.4,
            onset: 0.05,
            hold: 0.08,
            release: 0.16,
        }];
        assert_eq!(f.sample(0.99).face.angry, 0.);
        assert!((f.sample(1.08).face.angry - 0.4).abs() < 1e-5);
        let r = f.sample(1.2).face.angry;
        assert!(r > 0. && r < 0.4, "{r}");
        assert_eq!(f.sample(1.3), FacialSample::default());
    }

    #[test]
    fn eye_darts_jump_hold_and_return_and_blinks_release_slowly() {
        let mut f = layer();
        f.darts = vec![EyeDart {
            time: 1.,
            yaw: 6.,
            pitch: -3.,
            hold: 0.2,
            saccade: 0.035,
        }];
        assert_eq!(f.sample(0.99).eye, [0.; 2]);
        assert_eq!(f.sample(1.1).eye, [6., -3.]);
        let back = f.sample(1.25).eye[0];
        assert!(back > 0. && back < 6., "{back}");
        assert_eq!(f.sample(1.3).eye, [0.; 2]);
        let blink = |time, weight| BlinkCue {
            time,
            weight,
            close: 0.07,
            release: 0.15,
        };
        f.blinks = vec![blink(2., 1.), blink(3., 0.5)];
        assert_eq!(f.sample(2.).blink, 1.);
        assert!(
            f.sample(2.035).blink > f.sample(1.965).blink + 0.2,
            "the lid opens more slowly than it closes"
        );
        assert_eq!((f.sample(1.92).blink, f.sample(2.16).blink), (0., 0.));
        assert!((f.sample(3.).blink - 0.5).abs() < 1e-6);
        assert_eq!(f.sample(2.04), f.sample(2.04));
    }

    #[test]
    fn speech_dynamics_hold_bilabials_shut_lag_the_jaw_and_recover_rest() {
        let keys = vec![
            key(1., Mbp, 1.),
            key(1.1, A, 1.),
            key(1.25, Mbp, 1.),
            key(1.35, A, 1.),
            key(1.6, Rest, 1.),
        ];
        let mut f = layer();
        assert!(f.speech(&keys, 1.2).is_none(), "off unless enabled");
        f.speech = Some(SpeechDynamics::default());
        assert!(f.speech(&[], 1.).is_none());
        for t in [1., 1.03, 1.25, 1.28] {
            let s = f.speech(&keys, t).unwrap();
            assert!(s.closure == 1. && s.mouth.jaw < 1e-6, "{t}: {s:?}");
        }
        let open = f.speech(&keys, 1.2).unwrap();
        assert!(open.closure == 0. && open.mouth.jaw > 0.7, "{open:?}");
        let old = ActingTrack {
            visemes: keys.clone(),
            ..Default::default()
        };
        for t in [0.5, 2.2, 4.] {
            assert_eq!(
                f.speech(&keys, t).unwrap().mouth,
                old.mouth(t).unwrap(),
                "{t}"
            );
        }
        let mut last = f.speech(&keys, 0.9).unwrap().mouth.jaw;
        for i in 1..240 {
            let t = 0.9 + i as f32 / 240.;
            let jaw = f.speech(&keys, t).unwrap().mouth.jaw;
            assert!(
                (jaw - last).abs() < 0.3,
                "jaw jumps at {t}: {last} -> {jaw}"
            );
            last = jaw;
        }
        assert_eq!(f.speech(&keys, 1.17), f.speech(&keys, 1.17));
        let vowels = vec![
            key(1., E, 1.),
            key(1.1, S, 1.),
            key(1.2, O, 1.),
            key(1.4, Rest, 1.),
        ];
        let mut dry = f.clone();
        dry.speech.as_mut().unwrap().coarticulation = 0.;
        assert_ne!(
            f.speech(&vowels, 1.16).unwrap().mouth,
            dry.speech(&vowels, 1.16).unwrap().mouth,
            "consonants borrow from neighbouring vowels"
        );
    }

    fn spoken_line() -> Alignment {
        alignment(&[
            ("[", 0., 0.05),
            ("su", 0.05, 0.1),
            ("su", 0.1, 0.2),
            ("rra", 0.2, 0.25),
            ("]", 0.25, 0.3),
            (" ", 0.3, 0.5),
            ("U", 0.5, 0.6),
            ("n", 0.6, 0.65),
            (" ", 0.65, 0.66),
            ("b", 0.66, 0.72),
            ("e", 0.72, 0.8),
            ("s", 0.8, 0.88),
            ("o", 0.88, 0.98),
            (",", 0.98, 1.3),
            (" ", 1.3, 1.3),
            ("¿", 1.3, 1.3),
            ("v", 1.3, 1.36),
            ("a", 1.36, 1.46),
            ("l", 1.46, 1.52),
            ("e", 1.52, 1.62),
            ("?", 1.62, 1.7),
            (" ", 1.7, 1.75),
            ("[", 1.75, 1.8),
            ("pau", 1.8, 1.9),
            ("sa]", 1.9, 2.),
            (" ", 2., 2.05),
            ("M", 2.05, 2.12),
            ("a", 2.12, 2.22),
            ("m", 2.22, 2.28),
            ("á", 2.28, 2.4),
            (".", 2.4, 2.5),
        ])
    }

    #[test]
    fn articulated_spanish_skips_tags_keeps_timing_and_closes_only_for_pauses() {
        let line = spoken_line();
        let (keys, report) =
            visemes_from_alignment_articulated(&line, 1., &Articulation::default()).unwrap();
        let seq: Vec<Viseme> = keys.iter().map(|k| k.viseme).collect();
        assert_eq!(
            seq,
            [U, Mbp, E, S, O, Rest, Mbp, A, L, E, Rest, Mbp, A, Mbp, A, Rest],
            "{keys:?}"
        );
        let near = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let times = [
            1.5, 1.6, 1.72, 1.8, 1.88, 1.98, 2.3, 2.36, 2.46, 2.52, 2.62, 3.05, 3.12, 3.22, 3.28,
            3.4,
        ];
        for (k, t) in keys.iter().zip(times) {
            assert!(near(k.time, t), "{k:?} vs {t}");
        }
        assert!(keys
            .iter()
            .all(|k| !(1.0..1.3).contains(&k.time) && !(2.75..3.0).contains(&k.time)));
        assert!(keys.iter().all(|k| k.weight == 1.));
        assert_eq!((report.characters, report.keys), (31, 16));
        assert!(near(report.speech.unwrap()[0], 1.5) && near(report.speech.unwrap()[1], 3.4));
        assert_eq!(report.pauses.len(), 2);
        assert!(near(report.pauses[0][0], 1.98) && near(report.pauses[0][1], 2.3));
        assert!(near(report.pauses[1][0], 2.62) && near(report.pauses[1][1], 3.05));
        assert_eq!(report.closures.len(), 4);
        assert!(near(report.closures[1], 2.3) && near(report.closures[3], 3.22));
        assert_eq!(report.ignored.len(), 2);
        assert!(near(report.ignored[0][0], 1.) && near(report.ignored[0][1], 1.3));
        assert!(near(report.ignored[1][0], 2.75) && near(report.ignored[1][1], 3.));
        // The legacy import still animates the tag letters and every space.
        let legacy = visemes_from_alignment(&line, 1.).unwrap();
        assert!(legacy
            .iter()
            .any(|k| (1.0..1.3).contains(&k.time) && k.viseme != Rest));
        // Lenition: b between vowels of one phrase only nearly closes the lips.
        let soft = alignment(&[
            ("l", 0., 0.06),
            ("a", 0.06, 0.15),
            (" ", 0.15, 0.16),
            ("b", 0.16, 0.22),
            ("o", 0.22, 0.3),
        ]);
        let (keys, report) =
            visemes_from_alignment_articulated(&soft, 0., &Articulation::default()).unwrap();
        let b = keys.iter().find(|k| k.viseme == Mbp).unwrap();
        assert!(
            near(b.time, 0.16) && b.weight < 1. && b.weight > 0.5,
            "{b:?}"
        );
        assert!(report.closures.is_empty() && report.pauses.is_empty());
    }

    #[test]
    fn articulated_import_never_invents_speech_and_rejects_bad_data() {
        let tags_only = alignment(&[("[", 0., 0.1), ("risa", 0.1, 0.9), ("]", 0.9, 1.)]);
        let (keys, report) =
            visemes_from_alignment_articulated(&tags_only, 0., &Articulation::default()).unwrap();
        assert!(keys.is_empty() && report.speech.is_none() && report.ignored.len() == 1);
        let art = Articulation::default();
        let unclosed = alignment(&[("[", 0., 0.1), ("a", 0.1, 0.2)]);
        assert!(visemes_from_alignment_articulated(&unclosed, 0., &art).is_err());
        let stray = alignment(&[("a", 0., 0.1), ("]", 0.1, 0.2)]);
        assert!(visemes_from_alignment_articulated(&stray, 0., &art).is_err());
        let mut bad = spoken_line();
        bad.character_start_times_seconds[7] = f32::NAN;
        assert!(visemes_from_alignment_articulated(&bad, 0., &art).is_err());
        let short = Articulation { pause: 0.01, ..art };
        assert!(visemes_from_alignment_articulated(&spoken_line(), 0., &short).is_err());
        let plain = Articulation { tags: false, ..art };
        let (keys, _) = visemes_from_alignment_articulated(&spoken_line(), 0., &plain).unwrap();
        assert!(
            keys.iter().any(|k| k.time < 0.3),
            "tags animate when disabled"
        );
    }

    #[test]
    fn facial_validation_rejects_bad_targets_ranges_and_overlaps() {
        let mut f = layer();
        f.emotions.push(emotion(Smile, 0.5, 2., 0.6));
        f.micro.push(MicroCue {
            time: 1.,
            expression: Fear,
            weight: 0.3,
            onset: 0.05,
            hold: 0.05,
            release: 0.1,
        });
        f.darts.push(EyeDart {
            time: 1.,
            yaw: 5.,
            pitch: 2.,
            hold: 0.2,
            saccade: 0.03,
        });
        f.blinks.push(BlinkCue {
            time: 2.,
            weight: 1.,
            close: 0.07,
            release: 0.15,
        });
        f.speech = Some(SpeechDynamics::default());
        let good = film(f, vec![key(1., A, 1.), key(1.5, Rest, 1.)]);
        good.validate_facial().unwrap();
        type Edit = fn(&mut CinematicTrack);
        let bad: [Edit; 18] = [
            |t| t.facial[0].target = "Ghost".into(),
            |t| t.facial.push(t.facial[0].clone()),
            |t| t.acting.clear(),
            |t| t.acting[0].visemes.clear(),
            |t| t.facial[0].emotions[0].end = 0.2,
            |t| t.facial[0].emotions[0].end = 9.,
            |t| t.facial[0].emotions[0].weight = 1.5,
            |t| t.facial[0].emotions[0].start = f32::NAN,
            |t| t.facial[0].emotions[0].attack = 4.,
            |t| t.facial[0].micro[0].weight = 0.9,
            |t| t.facial[0].micro[0].hold = 0.5,
            |t| t.facial[0].darts[0].yaw = 20.,
            |t| {
                let d = t.facial[0].darts[0].clone();
                t.facial[0].darts.push(EyeDart { time: 1.1, ..d })
            },
            |t| {
                let b = t.facial[0].blinks[0].clone();
                t.facial[0].blinks.push(BlinkCue { time: 2.1, ..b })
            },
            |t| t.facial[0].blinks[0].release = 0.01,
            |t| t.facial[0].speech.as_mut().unwrap().bilabial = 0.5,
            |t| t.facial[0].speech.as_mut().unwrap().jaw = 0.,
            |t| {
                let b = t.facial[0].blinks[0].clone();
                t.facial[0].blinks = vec![b; MAX_KEYS + 1]
            },
        ];
        for (i, edit) in bad.iter().enumerate() {
            let mut t = good.clone();
            edit(&mut t);
            assert!(t.validate_facial().is_err(), "case {i}");
        }
    }
}
