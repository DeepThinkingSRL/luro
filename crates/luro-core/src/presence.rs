//! Optional living presence for directed actors (Cinema 30 to 33).
//!
//! A [`PresenceTrack`] adds four coordinated, purely time-sampled performance layers to one
//! actor that also has an acting track:
//!
//! - breathing with a short inhale and a longer exhale, chest lift and slightly uneven
//!   shoulders, restrained weight transfer through the pelvis and spine, and subtle
//!   deterministic micro-movement with a per-actor phase (`seed`) and `intensity`;
//! - emotional beats (fear, nervousness, surprise, anger, sadness) that ramp in, hold and
//!   release, each with its own facial response on the supported expression channels;
//! - motivated looks where the eyes lead and the head follows after `lead` seconds;
//! - body language choreographed with the same beats: fearful withdrawal, nervous
//!   asymmetry, surprise recoil then settle, angry forward tension and a sad slump.
//!
//! Every value is a pure function of timeline time, so seeking, scrubbing, storyboards,
//! replays and exports agree and nothing accumulates. Outside `start`..`end` (and outside
//! every beat and look) the layer is exactly the identity. Tracks are stored in
//! `CinematicTrack.presence`, omitted when empty; without them poses and files are unchanged.
//! `luro-render` (`presence`) applies the body before reach IK and footing, keeps feet where
//! the animation put them, applies looks under the authored acting gaze and mixes the face
//! into the shared face pass without touching mouth shapes or blinks.
use crate::acting::{Anchor, FaceWeights};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// Most emotional beats per actor.
pub const MAX_BEATS: usize = 256;
/// Most look cues per actor.
pub const MAX_LOOKS: usize = 256;
/// Largest rotation offset of one bone group in radians (about 17 degrees).
pub const MAX_ANGLE: f32 = 0.3;
/// Largest pelvis displacement in metres.
pub const MAX_SHIFT: f32 = 0.05;

fn one() -> f32 {
    1.
}
fn yes() -> bool {
    true
}
fn half() -> f32 {
    0.5
}
fn breath_rate() -> f32 {
    14.
}
fn asymmetry() -> f32 {
    0.3
}
fn shift_period() -> f32 {
    9.
}
fn beat_attack() -> f32 {
    0.3
}
fn beat_hold() -> f32 {
    1.
}
fn beat_release() -> f32 {
    0.8
}
fn eye_time() -> f32 {
    0.1
}
fn look_lead() -> f32 {
    0.18
}
fn head_time() -> f32 {
    0.5
}
fn head_share() -> f32 {
    0.75
}
fn max_eye() -> f32 {
    25.
}
fn max_head() -> f32 {
    60.
}

fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 128
}

/// Emotions with a choreographed face and body response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Emotion {
    Fear,
    Nervous,
    Surprise,
    Anger,
    Sadness,
}

/// Natural breathing: short eased inhale (40% of the cycle), longer exhale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breath {
    /// Breaths per minute (6 to 30), default 14.
    #[serde(default = "breath_rate")]
    pub rate: f32,
    /// Chest and shoulder scale (0 to 2), default 1.
    #[serde(default = "one")]
    pub depth: f32,
    /// How unevenly the right side follows the left (0 to 1), default 0.3.
    #[serde(default = "asymmetry")]
    pub asymmetry: f32,
}

/// Restrained weight transfer from foot to foot through the pelvis and spine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeightShift {
    /// Seconds for a full left-right-left transfer (4 to 30), default 9.
    #[serde(default = "shift_period")]
    pub period: f32,
    /// Scale (0 to 1), default 0.5.
    #[serde(default = "half")]
    pub amount: f32,
}

/// Subtle deterministic micro-movement of head, neck and chest.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MicroMotion {
    /// Scale (0 to 1), default 0.5.
    #[serde(default = "half")]
    pub amount: f32,
}

/// A timed emotion: eased ramp over `attack`, `hold`, eased release over `release`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmotionBeat {
    pub emotion: Emotion,
    /// Timeline seconds at which the ramp starts.
    pub start: f32,
    /// Ramp seconds (0.05 to 3), default 0.3.
    #[serde(default = "beat_attack")]
    pub attack: f32,
    /// Seconds at full strength (0 to 30), default 1.
    #[serde(default = "beat_hold")]
    pub hold: f32,
    /// Release seconds (0.05 to 5), default 0.8.
    #[serde(default = "beat_release")]
    pub release: f32,
    /// Peak strength (0 to 1), default 1.
    #[serde(default = "one")]
    pub intensity: f32,
    /// Facial response on the supported expression channels, default true.
    #[serde(default = "yes")]
    pub face: bool,
    /// Body language, default true.
    #[serde(default = "yes")]
    pub body: bool,
}

/// A motivated look: the eyes turn first, the head follows after `lead`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookCue {
    /// Timeline seconds at which the eyes start to move.
    pub start: f32,
    /// Timeline seconds at which the eyes start to return (the head follows after `lead`).
    pub end: f32,
    /// A point, or a point relative to an actor or entity (followed while it moves).
    pub target: Anchor,
    /// Strength (0 to 1), default 1.
    #[serde(default = "one")]
    pub weight: f32,
    /// Eye turn seconds (0.03 to 0.4), default 0.1.
    #[serde(default = "eye_time")]
    pub eye_time: f32,
    /// Seconds the head waits after the eyes start (0 to 1), default 0.18.
    #[serde(default = "look_lead")]
    pub lead: f32,
    /// Head blend seconds (0.1 to 2), default 0.5.
    #[serde(default = "head_time")]
    pub head_time: f32,
    /// Share of the turn taken by neck and head (0 to 1), default 0.75; the eyes cover the
    /// rest. Rigs without eye joints use 1.
    #[serde(default = "head_share")]
    pub head_share: f32,
    /// Eye rotation limit in degrees (5 to 35), default 25.
    #[serde(default = "max_eye")]
    pub max_eye: f32,
    /// Neck plus head rotation limit in degrees (5 to 80), default 60.
    #[serde(default = "max_head")]
    pub max_head: f32,
}

impl LookCue {
    /// Timeline seconds at which both eyes and head are back to neutral.
    pub fn released(&self) -> f32 {
        self.end + self.eye_time.max(self.lead + self.head_time)
    }
}

/// Optional presence layer for one actor with an acting track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceTrack {
    /// An actor target of the same cinematic track, with an acting track.
    pub target: String,
    /// Per-actor phase of breathing, weight shift and micro-movement.
    #[serde(default)]
    pub seed: u32,
    /// Body scale (0 to 1.5), default 1.
    #[serde(default = "one")]
    pub intensity: f32,
    /// Timeline seconds at which the layer starts to fade in, default 0.
    #[serde(default)]
    pub start: f32,
    /// Timeline seconds at which the layer has faded out; open-ended when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f32>,
    /// Fade seconds inside `start`..`end` (0 to 3), default 0.5.
    #[serde(default = "half")]
    pub fade: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breathing: Option<Breath>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_shift: Option<WeightShift>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub micro: Option<MicroMotion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beats: Vec<EmotionBeat>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub looks: Vec<LookCue>,
}

/// Rotation offsets in radians about the actor's X (pitch, positive leans forward), Y (yaw,
/// positive toward the actor's left) and Z (roll), plus a pelvis displacement in metres in
/// the actor frame (+X left, +Y up, +Z forward). Shoulder values are `[left, right]`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BodyOffsets {
    pub pelvis: Vec3,
    pub pelvis_shift: Vec3,
    pub spine: Vec3,
    pub chest: Vec3,
    pub neck: Vec3,
    pub head: Vec3,
    /// Positive raises the shoulder.
    pub shoulder_lift: [f32; 2],
    /// Positive rolls the shoulder forward.
    pub shoulder_forward: [f32; 2],
}

impl BodyOffsets {
    pub fn is_zero(&self) -> bool {
        *self == Self::default()
    }
}

/// Body offsets and additive face weights at one instant.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PresenceSample {
    pub body: BodyOffsets,
    pub face: FaceWeights,
}

/// The active look at one instant: eye and head weights (0 to 1) and its cue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LookSample<'a> {
    pub cue: &'a LookCue,
    pub eyes: f32,
    pub head: f32,
}

impl PresenceTrack {
    /// Layer weight (0 to 1) at `time`: 0 outside `start`..`end`, eased over `fade`.
    pub fn window(&self, time: f32) -> f32 {
        if !time.is_finite() || time < self.start {
            return 0.;
        }
        let fade_in = rise(time, self.start, self.fade);
        let fade_out = self
            .end
            .map_or(1., |end| 1. - rise(time, end - self.fade, self.fade));
        (fade_in * fade_out).clamp(0., 1.)
    }

    /// Stable phase in cycles (0 to 1) of oscillator `k` for this actor's seed.
    fn phase(&self, k: u32) -> f32 {
        let h = self
            .seed
            .wrapping_add(1)
            .wrapping_mul(2_654_435_761)
            .wrapping_add(k.wrapping_mul(40_503))
            .rotate_left(13)
            .wrapping_mul(2_246_822_519);
        (h % 10_000) as f32 / 10_000.
    }

    /// Body and face offsets at `time`.
    pub fn sample(&self, time: f32) -> PresenceSample {
        let w = self.window(time);
        if w <= 0. {
            return PresenceSample::default();
        }
        let mut body = BodyOffsets::default();
        let mut face = FaceWeights::default();
        // Emotional beats first: nervousness also feeds the fidget of the micro-movement.
        let mut fidget = 0f32;
        for b in &self.beats {
            let (env, settle) = envelope(b, time);
            if env <= 0. {
                continue;
            }
            if b.body {
                let k = if b.emotion == Emotion::Surprise {
                    // Recoil at the end of the ramp, then settle to a third while held.
                    env * (1. - 0.65 * settle)
                } else {
                    env
                };
                add(&mut body, &emotion_body(b.emotion), k);
                if b.emotion == Emotion::Nervous {
                    fidget += env;
                }
            }
            if b.face {
                let k = if b.emotion == Emotion::Surprise {
                    env * (1. - 0.3 * settle)
                } else {
                    env
                };
                let f = emotion_face(b.emotion);
                face.smile += f.smile * k;
                face.sad += f.sad * k;
                face.angry += f.angry * k;
                face.fear += f.fear * k;
                face.surprise += f.surprise * k;
            }
        }
        if let Some(br) = &self.breathing {
            let cycles = br.rate / 60. * time + self.phase(0);
            let l = breath_curve(cycles) * br.depth;
            let r =
                breath_curve(cycles - 0.05 * br.asymmetry) * br.depth * (1. - 0.4 * br.asymmetry);
            let m = 0.5 * (l + r);
            // A negative pitch lifts and opens the chest; the neck keeps the head steady.
            body.chest.x -= 0.022 * m;
            body.spine.x -= 0.008 * m;
            body.neck.x += 0.024 * m;
            body.chest.z += 0.004 * (r - l);
            body.shoulder_lift[0] += 0.035 * l;
            body.shoulder_lift[1] += 0.035 * r;
        }
        if let Some(ws) = &self.weight_shift {
            let a = ws.amount;
            let u = TAU * (time / ws.period + self.phase(1));
            // Flattened sine: the weight lingers on each foot and crosses over smoothly.
            let s = (u.sin() + (3. * u).sin() / 9.) / 0.95;
            body.pelvis_shift.x += 0.014 * a * s;
            body.pelvis_shift.y -= 0.005 * a * (0.5 + 0.5 * s * s);
            // The unloaded hip drops; spine and chest counter so the head stays level.
            body.pelvis.z += 0.03 * a * s;
            body.pelvis.y += 0.012 * a * (0.5 * u + TAU * self.phase(2)).sin();
            body.spine.z -= 0.02 * a * s;
            body.chest.z -= 0.01 * a * s;
            body.head.z -= 0.003 * a * s;
        }
        let amount = self.micro.map_or(0., |m| m.amount) + fidget;
        if amount > 0. {
            let wave = |k: u32, hz: f32| (TAU * (time * hz + self.phase(k))).sin();
            body.head += Vec3::new(
                0.006 * wave(3, 0.23) + 0.003 * wave(4, 0.61),
                0.009 * wave(5, 0.13) + 0.003 * wave(6, 0.47),
                0.004 * wave(7, 0.31),
            ) * amount;
            body.neck += Vec3::new(0.003 * wave(8, 0.17), 0.004 * wave(9, 0.11), 0.) * amount;
            body.chest += Vec3::new(0., 0.003 * wave(10, 0.09), 0.002 * wave(11, 0.27)) * amount;
        }
        let k = w * self.intensity;
        let angle = |v: Vec3| (v * k).clamp(Vec3::splat(-MAX_ANGLE), Vec3::splat(MAX_ANGLE));
        let scalar = |v: f32| (v * k).clamp(-MAX_ANGLE, MAX_ANGLE);
        let body = BodyOffsets {
            pelvis: angle(body.pelvis),
            pelvis_shift: (body.pelvis_shift * k).clamp_length_max(MAX_SHIFT),
            spine: angle(body.spine),
            chest: angle(body.chest),
            neck: angle(body.neck),
            head: angle(body.head),
            shoulder_lift: body.shoulder_lift.map(scalar),
            shoulder_forward: body.shoulder_forward.map(scalar),
        };
        let c = |v: f32| (v * w).clamp(0., 1.);
        PresenceSample {
            body,
            face: FaceWeights {
                smile: c(face.smile),
                sad: c(face.sad),
                angry: c(face.angry),
                fear: c(face.fear),
                surprise: c(face.surprise),
            },
        }
    }

    /// The look active at `time`, if any: eyes ramp from `start` over `eye_time`, the head
    /// from `start + lead` over `head_time`; both return from `end` in the same order.
    pub fn look(&self, time: f32) -> Option<LookSample<'_>> {
        let i = self.looks.partition_point(|c| c.start <= time);
        let cue = self.looks.get(i.checked_sub(1)?)?;
        let w = self.window(time) * cue.weight;
        let eyes =
            w * rise(time, cue.start, cue.eye_time) * (1. - rise(time, cue.end, cue.eye_time));
        let head = w
            * rise(time, cue.start + cue.lead, cue.head_time)
            * (1. - rise(time, cue.end + cue.lead, cue.head_time));
        (eyes > 1e-4 || head > 1e-4).then_some(LookSample { cue, eyes, head })
    }

    pub fn validate(&self, duration: f32, exists: &dyn Fn(&str) -> bool) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Invalid presence {what} for {}", self.target));
        let fin = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        let time = |t: f32| fin(t, 0., duration);
        if !name_ok(&self.target) {
            return fail("target");
        }
        if !fin(self.intensity, 0., 1.5) || !fin(self.fade, 0., 3.) || !time(self.start) {
            return fail("intensity (0 to 1.5), fade (0 to 3 s) or start (inside the take)");
        }
        if self
            .end
            .is_some_and(|e| !time(e) || e < self.start + 2. * self.fade)
        {
            return fail("end (inside the take, at least start + 2 fade)");
        }
        if self.breathing.is_none()
            && self.weight_shift.is_none()
            && self.micro.is_none()
            && self.beats.is_empty()
            && self.looks.is_empty()
        {
            return fail("layer (add breathing, weight_shift, micro, beats or looks)");
        }
        if self.breathing.is_some_and(|b| {
            !fin(b.rate, 6., 30.) || !fin(b.depth, 0., 2.) || !fin(b.asymmetry, 0., 1.)
        }) {
            return fail("breathing (rate 6 to 30, depth 0 to 2, asymmetry 0 to 1)");
        }
        if self
            .weight_shift
            .is_some_and(|s| !fin(s.period, 4., 30.) || !fin(s.amount, 0., 1.))
        {
            return fail("weight_shift (period 4 to 30 s, amount 0 to 1)");
        }
        if self.micro.is_some_and(|m| !fin(m.amount, 0., 1.)) {
            return fail("micro amount (0 to 1)");
        }
        if self.beats.len() > MAX_BEATS || self.looks.len() > MAX_LOOKS {
            return fail("beat or look count (up to 256 each)");
        }
        if self.beats.iter().any(|b| {
            !time(b.start)
                || !fin(b.attack, 0.05, 3.)
                || !fin(b.hold, 0., 30.)
                || !fin(b.release, 0.05, 5.)
                || !fin(b.intensity, 0., 1.)
        }) {
            return fail("beat (start inside the take, attack 0.05 to 3, hold 0 to 30, release 0.05 to 5 s, intensity 0 to 1)");
        }
        for c in &self.looks {
            let anchor_ok = Vec3::from_array(c.target.position).is_finite()
                && c.target
                    .relative_to
                    .as_deref()
                    .is_none_or(|n| name_ok(n) && exists(n));
            if !time(c.start)
                || !time(c.end)
                || c.end <= c.start
                || !fin(c.weight, 0., 1.)
                || !fin(c.eye_time, 0.03, 0.4)
                || !fin(c.lead, 0., 1.)
                || !fin(c.head_time, 0.1, 2.)
                || !fin(c.head_share, 0., 1.)
                || !fin(c.max_eye, 5., 35.)
                || !fin(c.max_head, 5., 80.)
                || !anchor_ok
            {
                return fail("look (start before end inside the take, weight 0 to 1, eye_time 0.03 to 0.4, lead 0 to 1, head_time 0.1 to 2 s, head_share 0 to 1, max_eye 5 to 35, max_head 5 to 80 degrees, finite target and existing relative_to)");
            }
        }
        if self.looks.windows(2).any(|w| w[1].start < w[0].released()) {
            return fail("looks (in order; each starts after the previous one is released: end + max(eye_time, lead + head_time))");
        }
        Ok(())
    }
}

/// Eased beat strength (ramp, hold, release, times intensity) and how far the hold has
/// settled (0 to 1 over the first 0.5 s after the ramp).
fn envelope(b: &EmotionBeat, t: f32) -> (f32, f32) {
    let peak = b.start + b.attack;
    let fade = peak + b.hold;
    let env = b.intensity * rise(t, b.start, b.attack) * (1. - rise(t, fade, b.release));
    (env, rise(t, peak, 0.5))
}

/// Inhale over the first 40% of the cycle, exhale over the rest; 0 at both ends.
fn breath_curve(cycles: f32) -> f32 {
    const INHALE: f32 = 0.4;
    let p = cycles.rem_euclid(1.);
    if p < INHALE {
        smooth(p / INHALE)
    } else {
        1. - smooth((p - INHALE) / (1. - INHALE))
    }
}

/// Body language of one emotion at full strength.
fn emotion_body(e: Emotion) -> BodyOffsets {
    let v = Vec3::new;
    match e {
        // Withdrawal: weight back, chest pulled back, shoulders raised and hunched, chin in.
        Emotion::Fear => BodyOffsets {
            pelvis_shift: v(0., 0., -0.015),
            spine: v(-0.03, 0., 0.),
            chest: v(-0.05, 0., 0.),
            neck: v(-0.02, 0., 0.),
            head: v(0.07, 0., 0.),
            shoulder_lift: [0.09, 0.09],
            shoulder_forward: [0.05, 0.05],
            ..Default::default()
        },
        // Asymmetry: one shoulder up, chest turned a little, head tilted.
        Emotion::Nervous => BodyOffsets {
            spine: v(0., 0., 0.015),
            chest: v(0., 0.03, 0.),
            head: v(0.03, 0., 0.035),
            shoulder_lift: [0.06, 0.015],
            shoulder_forward: [0.03, 0.],
            ..Default::default()
        },
        // Recoil: chest and head thrown back, shoulders up, weight back.
        Emotion::Surprise => BodyOffsets {
            pelvis_shift: v(0., 0., -0.02),
            spine: v(-0.04, 0., 0.),
            chest: v(-0.1, 0., 0.),
            neck: v(-0.02, 0., 0.),
            head: v(-0.08, 0., 0.),
            shoulder_lift: [0.1, 0.1],
            ..Default::default()
        },
        // Forward tension: weight forward, chest in, head level and jutting.
        Emotion::Anger => BodyOffsets {
            pelvis_shift: v(0., 0., 0.012),
            spine: v(0.03, 0., 0.),
            chest: v(0.07, 0., 0.),
            neck: v(0.02, 0., 0.),
            head: v(-0.07, 0., 0.),
            shoulder_lift: [0.04, 0.04],
            shoulder_forward: [0.03, 0.03],
            ..Default::default()
        },
        // Slump: chest caved, head down, shoulders dropped and rolled forward.
        Emotion::Sadness => BodyOffsets {
            pelvis_shift: v(0., -0.006, 0.),
            spine: v(0.05, 0., 0.),
            chest: v(0.1, 0., 0.),
            neck: v(0.06, 0., 0.),
            head: v(0.1, 0., 0.),
            shoulder_lift: [-0.05, -0.05],
            shoulder_forward: [0.08, 0.08],
            ..Default::default()
        },
    }
}

/// Facial response of one emotion at full strength, on the supported channels.
fn emotion_face(e: Emotion) -> FaceWeights {
    let z = FaceWeights::default();
    match e {
        Emotion::Fear => FaceWeights {
            fear: 0.8,
            surprise: 0.15,
            ..z
        },
        Emotion::Nervous => FaceWeights {
            fear: 0.35,
            smile: 0.2,
            sad: 0.1,
            ..z
        },
        Emotion::Surprise => FaceWeights {
            surprise: 0.9,
            fear: 0.1,
            ..z
        },
        Emotion::Anger => FaceWeights { angry: 0.85, ..z },
        Emotion::Sadness => FaceWeights { sad: 0.85, ..z },
    }
}

fn add(into: &mut BodyOffsets, o: &BodyOffsets, k: f32) {
    into.pelvis += o.pelvis * k;
    into.pelvis_shift += o.pelvis_shift * k;
    into.spine += o.spine * k;
    into.chest += o.chest * k;
    into.neck += o.neck * k;
    into.head += o.head * k;
    for i in 0..2 {
        into.shoulder_lift[i] += o.shoulder_lift[i] * k;
        into.shoulder_forward[i] += o.shoulder_forward[i] * k;
    }
}

impl crate::CinematicTrack {
    pub fn presence_for(&self, actor: &str) -> Option<&PresenceTrack> {
        self.presence.iter().find(|p| p.target == actor)
    }

    /// Every presence target must be a unique actor of this track with an acting track;
    /// look anchors must name scene entities (`exists`).
    pub fn validate_presence(&self, exists: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if self.presence.len() > 64 {
            return Err("Use up to 64 presence tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for p in &self.presence {
            if !self.actors.iter().any(|a| a.target == p.target) || !seen.insert(p.target.as_str())
            {
                return Err(format!(
                    "Presence target {} must be a unique actor of the track",
                    p.target
                ));
            }
            if self.acting_for(&p.target).is_none() {
                return Err(format!(
                    "Presence target {} needs an acting track (one with only its target is enough)",
                    p.target
                ));
            }
            p.validate(self.duration(), exists)?;
        }
        Ok(())
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActingTrack, ActorKey, ActorTrack, CinematicTrack};

    fn clerk() -> PresenceTrack {
        PresenceTrack {
            target: "Clerk".into(),
            seed: 7,
            intensity: 1.,
            start: 0.5,
            end: Some(9.),
            fade: 0.5,
            breathing: Some(Breath {
                rate: 15.,
                depth: 1.,
                asymmetry: 0.4,
            }),
            weight_shift: Some(WeightShift {
                period: 6.,
                amount: 0.6,
            }),
            micro: Some(MicroMotion { amount: 0.5 }),
            beats: vec![],
            looks: vec![],
        }
    }

    fn beat(emotion: Emotion, start: f32) -> EmotionBeat {
        EmotionBeat {
            emotion,
            start,
            attack: 0.3,
            hold: 1.,
            release: 0.6,
            intensity: 1.,
            face: true,
            body: true,
        }
    }

    fn look(start: f32, end: f32) -> LookCue {
        LookCue {
            start,
            end,
            target: Anchor {
                position: [0.6, 1.0, 0.8],
                relative_to: None,
            },
            weight: 1.,
            eye_time: 0.1,
            lead: 0.2,
            head_time: 0.5,
            head_share: 0.75,
            max_eye: 25.,
            max_head: 60.,
        }
    }

    fn film(p: PresenceTrack) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.actors = vec![ActorTrack {
            target: "Clerk".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0.; 3],
                yaw: 0.,
                clip: String::new(),
                speed: 1.,
                ease: false,
            }],
        }];
        t.acting = vec![ActingTrack {
            target: "Clerk".into(),
            ..Default::default()
        }];
        let mut last = t.keyframes.last().unwrap().clone();
        last.time = 10.;
        t.keyframes.push(last);
        t.presence = vec![p];
        t
    }

    fn max_abs(b: &BodyOffsets) -> f32 {
        [b.pelvis, b.pelvis_shift, b.spine, b.chest, b.neck, b.head]
            .iter()
            .map(|v| v.abs().max_element())
            .chain(
                b.shoulder_lift
                    .iter()
                    .chain(&b.shoulder_forward)
                    .map(|v| v.abs()),
            )
            .fold(0., f32::max)
    }

    fn diff(a: &PresenceSample, b: &PresenceSample) -> f32 {
        let body = BodyOffsets {
            pelvis: a.body.pelvis - b.body.pelvis,
            pelvis_shift: a.body.pelvis_shift - b.body.pelvis_shift,
            spine: a.body.spine - b.body.spine,
            chest: a.body.chest - b.body.chest,
            neck: a.body.neck - b.body.neck,
            head: a.body.head - b.body.head,
            shoulder_lift: [
                a.body.shoulder_lift[0] - b.body.shoulder_lift[0],
                a.body.shoulder_lift[1] - b.body.shoulder_lift[1],
            ],
            shoulder_forward: [
                a.body.shoulder_forward[0] - b.body.shoulder_forward[0],
                a.body.shoulder_forward[1] - b.body.shoulder_forward[1],
            ],
        };
        let f = |x: &FaceWeights| [x.smile, x.sad, x.angry, x.fear, x.surprise];
        let face = f(&a.face)
            .iter()
            .zip(f(&b.face))
            .map(|(x, y)| (x - y).abs())
            .fold(0., f32::max);
        max_abs(&body).max(face)
    }

    #[test]
    fn presence_is_omitted_by_legacy_tracks_and_roundtrips() {
        let mut t = CinematicTrack::preset_boss_reveal();
        let text = ron::to_string(&t).unwrap();
        assert!(!text.contains("presence"));
        let mut p = clerk();
        p.beats.push(beat(Emotion::Surprise, 3.));
        p.looks.push(look(2., 4.));
        t.presence.push(p);
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<CinematicTrack>(&text).unwrap(), t);
        let minimal: PresenceTrack =
            ron::from_str(r#"(target:"Clerk",breathing:Some((depth:1.0)))"#).unwrap();
        assert_eq!(minimal.breathing.unwrap().rate, 14.);
        assert_eq!(
            (minimal.intensity, minimal.fade, minimal.end),
            (1., 0.5, None)
        );
        assert!(ron::from_str::<PresenceTrack>(r#"(target:"Clerk",swagger:1)"#).is_err());
    }

    #[test]
    fn breathing_is_asymmetric_phased_per_actor_and_bounded() {
        let p = clerk();
        // One breath every 4 s at 15 bpm. Inside the window, sample chest lift (negative pitch).
        let lift = |p: &PresenceTrack, t: f32| -p.sample(t).body.chest.x;
        let times: Vec<f32> = (0..400).map(|i| 2. + i as f32 * 0.01).collect();
        let values: Vec<f32> = times.iter().map(|&t| lift(&p, t)).collect();
        let (hi, lo) = (
            values.iter().cloned().fold(f32::MIN, f32::max),
            values.iter().cloned().fold(f32::MAX, f32::min),
        );
        assert!(hi - lo > 0.01, "visible chest motion: {lo} {hi}");
        // Rising samples (inhale) are fewer than falling ones (exhale).
        let rising = values.windows(2).filter(|w| w[1] > w[0] + 1e-6).count();
        let falling = values.windows(2).filter(|w| w[1] < w[0] - 1e-6).count();
        assert!(
            rising * 4 < falling * 3,
            "short inhale, long exhale: {rising} {falling}"
        );
        let s = p.sample(3.1).body;
        assert!(
            s.shoulder_lift[0] > 0. && (s.shoulder_lift[0] - s.shoulder_lift[1]).abs() > 1e-4,
            "{s:?}"
        );
        let mut other = clerk();
        other.seed = 8;
        assert_ne!(other.sample(3.1), p.sample(3.1), "per-actor phase");
        for t in &times {
            assert!(max_abs(&p.sample(*t).body) <= MAX_ANGLE);
            assert!(p.sample(*t).body.pelvis_shift.length() <= MAX_SHIFT);
        }
    }

    #[test]
    fn identity_outside_the_window_and_continuous_inside() {
        let mut p = clerk();
        p.beats.push(beat(Emotion::Fear, 4.));
        p.looks.push(look(2., 3.));
        for t in [0., 0.49, 9., 9.5, 30.] {
            assert_eq!(p.sample(t), PresenceSample::default(), "t={t}");
            assert!(p.look(t).is_none(), "t={t}");
        }
        assert!(p.sample(1.5) != PresenceSample::default());
        let mut worst = 0f32;
        for i in 0..10_000 {
            let t = i as f32 * 0.001;
            worst = worst.max(diff(&p.sample(t), &p.sample(t + 0.001)));
        }
        assert!(worst < 0.01, "no discontinuities: {worst}");
        // Pure function of time: replay and out-of-order seeks agree bit for bit.
        let a = p.sample(5.123);
        let _ = p.sample(0.7);
        let _ = p.sample(8.9);
        assert_eq!(p.sample(5.123), a);
    }

    #[test]
    fn emotional_beats_ramp_hold_release_with_distinct_faces_and_bodies() {
        use Emotion::*;
        let mut base = clerk();
        base.breathing = None;
        base.weight_shift = None;
        base.micro = None;
        let at = |e: Emotion, t: f32| {
            let mut p = base.clone();
            p.beats = vec![beat(e, 2.)];
            p.sample(t)
        };
        let dominant = |f: FaceWeights| {
            let c = [f.smile, f.sad, f.angry, f.fear, f.surprise];
            (0..5).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap()
        };
        // Indices: smile 0, sad 1, angry 2, fear 3, surprise 4.
        assert_eq!(dominant(at(Fear, 2.8).face), 3);
        assert_eq!(dominant(at(Surprise, 2.3).face), 4);
        assert_eq!(dominant(at(Anger, 2.8).face), 2);
        assert_eq!(dominant(at(Sadness, 2.8).face), 1);
        let nervous = at(Nervous, 2.8).face;
        assert!(
            nervous.fear > 0.2 && nervous.smile > 0.1 && nervous.fear < at(Fear, 2.8).face.fear
        );
        for e in [Fear, Nervous, Surprise, Anger, Sadness] {
            assert_eq!(at(e, 1.99), PresenceSample::default(), "{e:?} before");
            let ramp = at(e, 2.15).face;
            let peak = at(e, 2.5).face;
            let sum = |f: FaceWeights| f.smile + f.sad + f.angry + f.fear + f.surprise;
            assert!(sum(ramp) > 0. && sum(ramp) < sum(peak), "{e:?} ramps");
            assert_eq!(at(e, 3.95), PresenceSample::default(), "{e:?} released");
        }
        let fear = at(Fear, 2.8).body;
        assert!(
            fear.chest.x < -0.02 && fear.shoulder_lift[0] > 0.05 && fear.pelvis_shift.z < 0.,
            "withdrawal {fear:?}"
        );
        let nerv = at(Nervous, 2.8).body;
        assert!(
            nerv.shoulder_lift[0] > nerv.shoulder_lift[1] + 0.02,
            "asymmetry {nerv:?}"
        );
        let recoil = at(Surprise, 2.3).body.chest.x;
        let settled = at(Surprise, 3.1).body.chest.x;
        assert!(
            recoil < -0.07 && settled > recoil * 0.5 && settled < 0.,
            "recoil then settle {recoil} {settled}"
        );
        let anger = at(Anger, 2.8).body;
        assert!(
            anger.chest.x > 0.04 && anger.pelvis_shift.z > 0. && anger.head.x < 0.,
            "forward tension {anger:?}"
        );
        let sad = at(Sadness, 2.8).body;
        assert!(
            sad.chest.x > 0.06 && sad.head.x > 0.06 && sad.shoulder_lift[0] < 0.,
            "slump {sad:?}"
        );
        let mut quiet = base.clone();
        quiet.beats = vec![EmotionBeat {
            face: false,
            ..beat(Fear, 2.)
        }];
        assert_eq!(quiet.sample(2.8).face, FaceWeights::default());
        assert!(!quiet.sample(2.8).body.is_zero());
    }

    #[test]
    fn eyes_lead_and_head_follows_then_both_release() {
        let mut p = clerk();
        p.looks = vec![look(2., 4.)];
        let l = |t: f32| p.look(t).map_or((0., 0.), |s| (s.eyes, s.head));
        assert_eq!(l(1.99), (0., 0.));
        assert!(l(2.1).0 > 0.99 && l(2.1).1 == 0., "eyes first {:?}", l(2.1));
        assert!(
            l(2.45).1 > 0.2 && l(2.45).1 < 0.9,
            "head blending {:?}",
            l(2.45)
        );
        assert!(l(3.).1 > 0.99);
        assert!(
            l(4.1).0 < 0.01 && l(4.1).1 > 0.99,
            "eyes release first {:?}",
            l(4.1)
        );
        assert!(p.look(p.looks[0].released()).is_none());
    }

    #[test]
    fn renames_and_deletions_keep_presence_references_consistent() {
        use crate::cinema_refs::{plan_delete, references, remove_actor, rename, RefKind};
        let mut p = clerk();
        p.looks = vec![look(1., 2.)];
        p.looks[0].target.relative_to = Some("Photograph".into());
        let mut track = Some(film(p));
        let names: Vec<String> = ["Clerk", "Photograph"].map(String::from).to_vec();
        let refs = references(track.as_ref(), &[], "Photograph");
        assert!(refs
            .iter()
            .any(|r| r.kind == RefKind::GazeAnchor && r.owner == "Clerk"));
        let plan = plan_delete(track.as_ref(), &[], &names, &["Photograph".into()]);
        assert!(!plan.blocking.is_empty(), "a look follows the photograph");
        rename(&mut track, &mut vec![], &names, "Photograph", "Picture").unwrap();
        rename(
            &mut track,
            &mut vec![],
            &["Clerk".into(), "Picture".into()],
            "Clerk",
            "Desk",
        )
        .unwrap();
        let t = track.as_mut().unwrap();
        assert_eq!(t.presence[0].target, "Desk");
        assert_eq!(
            t.presence[0].looks[0].target.relative_to.as_deref(),
            Some("Picture")
        );
        t.validate_presence(&|n| n == "Picture" || n == "Desk")
            .unwrap();
        remove_actor(t, "Desk");
        assert!(t.presence.is_empty());
    }

    #[test]
    fn validation_rejects_out_of_range_and_unbound_presence() {
        let all = |_: &str| true;
        let mut good = clerk();
        good.beats.push(beat(Emotion::Anger, 3.));
        good.looks = vec![look(1., 2.), look(3., 4.)];
        film(good.clone()).validate_presence(&all).unwrap();
        let cases: Vec<Box<dyn Fn(&mut PresenceTrack)>> = vec![
            Box::new(|p| p.intensity = 2.),
            Box::new(|p| p.fade = -1.),
            Box::new(|p| p.end = Some(0.6)),
            Box::new(|p| p.breathing.as_mut().unwrap().rate = 50.),
            Box::new(|p| p.breathing.as_mut().unwrap().depth = f32::NAN),
            Box::new(|p| p.weight_shift.as_mut().unwrap().period = 1.),
            Box::new(|p| p.micro.as_mut().unwrap().amount = 3.),
            Box::new(|p| p.beats[0].attack = 0.),
            Box::new(|p| p.beats[0].intensity = 1.5),
            Box::new(|p| p.beats[0].start = 99.),
            Box::new(|p| p.looks[0].max_eye = 60.),
            Box::new(|p| p.looks[0].head_share = 1.2),
            Box::new(|p| p.looks[1].start = 2.1),
            Box::new(|p| p.looks[0].end = 0.5),
            Box::new(|p| p.looks[0].target.position[1] = f32::INFINITY),
            Box::new(|p| p.looks[0].target.relative_to = Some("Ghost".into())),
            Box::new(|p| p.target = "Ghost".into()),
            Box::new(|p| {
                p.breathing = None;
                p.weight_shift = None;
                p.micro = None;
                p.beats.clear();
                p.looks.clear();
            }),
        ];
        let exists = |n: &str| n != "Ghost";
        for (i, case) in cases.iter().enumerate() {
            let mut p = good.clone();
            case(&mut p);
            assert!(film(p).validate_presence(&exists).is_err(), "case {i}");
        }
        let mut no_acting = film(good.clone());
        no_acting.acting.clear();
        assert!(no_acting.validate_presence(&all).is_err());
        let mut twice = film(good.clone());
        twice.presence.push(good);
        assert!(twice.validate_presence(&all).is_err());
    }
}
