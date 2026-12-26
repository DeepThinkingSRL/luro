//! Optional per-actor acting: limb reach (two-bone IK targets), gaze, facial expression,
//! blinks, viseme timing and retargeted motion layers. This module holds data, validation
//! and deterministic sampling only; `luro-render` applies the samples to named bones.
//! Scenes without acting tracks are unaffected and serialize exactly as before.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Upper bound for every key list on one track except visemes.
pub const MAX_KEYS: usize = 1024;
/// Upper bound for viseme keys on one track (about ten minutes of speech).
pub const MAX_VISEMES: usize = 8192;
const MAX_COORD: f32 = 10_000.;

fn one() -> f32 {
    1.
}
fn quarter() -> f32 {
    0.25
}
fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}
fn smooth(u: f32) -> f32 {
    u * u * (3. - 2. * u)
}

/// Surrounding key indices and the eased factor for keys sorted by time.
/// `None` before the first key; the last key holds afterwards.
fn span<K>(keys: &[K], time: impl Fn(&K) -> f32, t: f32) -> Option<(usize, usize, f32)> {
    let n = keys.partition_point(|k| time(k) <= t);
    let i = n.checked_sub(1)?;
    let Some(next) = keys.get(i + 1) else {
        return Some((i, i, 0.));
    };
    let (a, b) = (time(&keys[i]), time(next));
    Some((
        i,
        i + 1,
        smooth(((t - a) / (b - a).max(1e-4)).clamp(0., 1.)),
    ))
}

/// Default handle radius for [`Grasp`], in metres (a slim lantern or bag handle).
pub const HANDLE_RADIUS: f32 = 0.011;

fn handle_radius() -> f32 {
    HANDLE_RADIUS
}
fn is_zero3(v: &[f32; 3]) -> bool {
    *v == [0.; 3]
}

fn increasing(times: impl IntoIterator<Item = f32>, ok: impl Fn(f32) -> bool) -> bool {
    let mut last = f32::NEG_INFINITY;
    times.into_iter().all(|t| {
        let good = ok(t) && t > last;
        last = t;
        good
    })
}

/// Project-relative motion sources or bundled humanoids only; no absolute or parent paths.
fn source_ok(s: &str) -> bool {
    if let Some(id) = s.strip_prefix("builtin://") {
        return !id.is_empty()
            && id.len() <= 64
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    }
    let lower = s.to_ascii_lowercase();
    !s.is_empty()
        && s.len() <= 512
        && !s.starts_with(['/', '\\'])
        && !s.contains(':')
        && !s.split(['/', '\\']).any(|p| p == "..")
        && [".bvh", ".glb", ".gltf"].iter().any(|e| lower.ends_with(e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limb {
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

impl Limb {
    pub const ALL: [Self; 4] = [Self::LeftArm, Self::RightArm, Self::LeftLeg, Self::RightLeg];
    pub fn is_arm(self) -> bool {
        matches!(self, Self::LeftArm | Self::RightArm)
    }
    pub fn is_left(self) -> bool {
        matches!(self, Self::LeftArm | Self::LeftLeg)
    }
}

/// A point in metres. Without `relative_to` it is a world position. With it, the point is
/// expressed in the yaw and translation frame of that actor or entity, sampled at the same
/// timeline time, so a hand can stay on a moving object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub position: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative_to: Option<String>,
}

/// Two-bone IK target for one limb. Keys of the same limb interpolate with smoothstep.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReachKey {
    pub time: f32,
    pub limb: Limb,
    pub target: Anchor,
    /// Blend between the animated limb (0) and the IK solution (1).
    #[serde(default = "one")]
    pub weight: f32,
    /// Elbow or knee hint. Defaults to the bend of the animated pose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<Anchor>,
    /// Finger curl for arms, 0 open to 1 closed fist.
    #[serde(default)]
    pub grip: f32,
    /// Resolve the anchor once at the key time and keep it fixed in the world
    /// (foot planting, a hand resting on a surface while the body moves).
    #[serde(default)]
    pub plant: bool,
    /// Optional handle grasp for arms. It wraps the fingers around a cylindrical handle and
    /// can orient the wrist; the scalar `grip` still applies when it is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grasp: Option<Grasp>,
}

/// A power grasp around a horizontal cylindrical handle held in the palm.
///
/// The renderer places the handle axis in a canonical socket of the hand: origin on the
/// handle axis inside the curled fingers, +X along the knuckles, +Y toward the wrist (up
/// when the arm hangs) and +Z out of the palm. Finger curls are solved per digit so each
/// phalanx wraps the cylinder; the thumb closes over the fingers from the opposite side.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grasp {
    /// Handle radius in metres, 0.004 to 0.05 (default 0.011).
    #[serde(default = "handle_radius")]
    pub radius: f32,
    /// Closure, 0 keeps the animated fingers and 1 wraps the handle.
    #[serde(default = "one")]
    pub amount: f32,
    /// Thumb opposition, 0 keeps the animated thumb and 1 closes it over the fingers.
    #[serde(default = "one")]
    pub thumb: f32,
    /// Extra wrist rotation `[yaw, pitch, roll]` in degrees about the socket axes
    /// (Y, X, Z), each within 90.
    #[serde(default, skip_serializing_if = "is_zero3")]
    pub wrist: [f32; 3],
    /// Turn the wrist so the socket +Y points up in the world (a hanging lantern stays
    /// upright), within the natural wrist range relative to the forearm.
    #[serde(default)]
    pub upright: bool,
    /// Optional precision pen grip: the reach target becomes the pen tip and the fingers
    /// form a tripod around a slim shaft. Absent keeps the cylinder grasp unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pen: Option<crate::pen::PenGrip>,
    /// Optional world-oriented contact: the reach target becomes the handle axis point or
    /// the palm skin point and the hand takes the given palm and finger directions.
    /// Absent keeps the grasp unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<crate::contact::HandContact>,
}

impl Default for Grasp {
    fn default() -> Self {
        Self {
            radius: HANDLE_RADIUS,
            amount: 1.,
            thumb: 1.,
            wrist: [0.; 3],
            upright: false,
            pen: None,
            contact: None,
        }
    }
}

impl Grasp {
    fn valid(&self) -> bool {
        (0.004..=0.05).contains(&self.radius)
            && (0.0..=1.).contains(&self.amount)
            && (0.0..=1.).contains(&self.thumb)
            && self.wrist.iter().all(|w| (-90.0..=90.).contains(w))
    }
}

/// Interpolated grasp. `blend` fades the whole grasp in or out when a neighbouring key has
/// none; the other values come from the key that has one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraspSample {
    pub blend: f32,
    pub radius: f32,
    pub amount: f32,
    pub thumb: f32,
    pub wrist: [f32; 3],
    /// 0 keeps the animated wrist, 1 aims the socket +Y up.
    pub upright: f32,
    /// Pen grip when either key holds a pen.
    pub pen: Option<crate::pen::PenSample>,
    /// World-oriented contact when either key has one.
    pub contact: Option<crate::contact::ContactSample>,
}

fn grasp_sample(a: Option<&Grasp>, b: Option<&Grasp>, u: f32) -> Option<GraspSample> {
    let has = |g: Option<&Grasp>| if g.is_some() { 1. } else { 0. };
    let blend = lerp(has(a), has(b), u);
    let (x, y) = (a.or(b)?, b.or(a)?);
    (blend > 0.).then(|| GraspSample {
        blend,
        radius: lerp(x.radius, y.radius, u),
        amount: lerp(x.amount, y.amount, u),
        thumb: lerp(x.thumb, y.thumb, u),
        wrist: [0, 1, 2].map(|i| lerp(x.wrist[i], y.wrist[i], u)),
        pen: crate::pen::sample(
            a.and_then(|g| g.pen.as_ref()),
            b.and_then(|g| g.pen.as_ref()),
            u,
        ),
        contact: crate::contact::sample(
            a.and_then(|g| g.contact.as_ref()),
            b.and_then(|g| g.contact.as_ref()),
            u,
        ),
        upright: lerp(
            has(Some(x).filter(|g| g.upright)),
            has(Some(y).filter(|g| g.upright)),
            u,
        ),
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GazeKey {
    pub time: f32,
    pub target: Anchor,
    #[serde(default = "one")]
    pub weight: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Expression {
    #[default]
    Neutral,
    Smile,
    Sad,
    Angry,
    Fear,
    Surprise,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceKey {
    pub time: f32,
    pub expression: Expression,
    #[serde(default = "one")]
    pub weight: f32,
}

/// Mouth classes for lip sync. Keys mark the onset of each sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Viseme {
    Rest,
    A,
    E,
    I,
    O,
    U,
    Mbp,
    Fv,
    L,
    S,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VisemeKey {
    pub time: f32,
    pub viseme: Viseme,
    #[serde(default = "one")]
    pub weight: f32,
}

/// A rotation layer from an imported motion (BVH or a skinned glTF clip), retargeted by
/// bone name to the actor's skeleton when the scene is played.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionKey {
    pub time: f32,
    /// Project-relative `.bvh`, `.glb` or `.gltf`, or a `builtin://` humanoid.
    pub source: String,
    /// glTF animation name. Ignored for BVH.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub clip: String,
    #[serde(default = "one")]
    pub speed: f32,
    #[serde(default = "one")]
    pub weight: f32,
    /// Seconds to fade this layer in; the next motion key fades it out over its own fade.
    #[serde(default = "quarter")]
    pub fade: f32,
    #[serde(default)]
    pub looping: bool,
    /// Optional layer length in seconds; otherwise it lasts until the next motion key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<f32>,
    /// Extra target-bone to source-bone names, checked before the built-in name table.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bones: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActingTrack {
    /// An actor target of the same cinematic track.
    pub target: String,
    /// Seconds to crossfade between body clips of this actor (default 0.10).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossfade: Option<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reach: Vec<ReachKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaze: Vec<GazeKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub face: Vec<FaceKey>,
    /// Times at which the eyes are fully closed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blinks: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub visemes: Vec<VisemeKey>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionKey>,
}

pub struct ReachSample<'a> {
    pub from: &'a ReachKey,
    /// Timeline time at which `from.target` must be resolved.
    pub from_time: f32,
    pub to: &'a ReachKey,
    pub to_time: f32,
    /// Eased blend from `from` to `to`.
    pub u: f32,
    pub weight: f32,
    pub grip: f32,
    /// `None` unless one of the two keys has a grasp.
    pub grasp: Option<GraspSample>,
}

pub struct GazeSample<'a> {
    pub from: &'a Anchor,
    pub to: &'a Anchor,
    pub u: f32,
    pub weight: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FaceWeights {
    pub smile: f32,
    pub sad: f32,
    pub angry: f32,
    pub fear: f32,
    pub surprise: f32,
}

/// Mouth scale relative to the bind pose plus a normalized jaw opening (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MouthShape {
    pub width: f32,
    pub height: f32,
    pub jaw: f32,
}

pub struct MotionSample<'a> {
    pub key: &'a MotionKey,
    /// Seconds into the source motion.
    pub seconds: f32,
    pub weight: f32,
}

impl ActingTrack {
    pub fn reach(&self, limb: Limb, time: f32) -> Option<ReachSample<'_>> {
        let keys: Vec<&ReachKey> = self.reach.iter().filter(|k| k.limb == limb).collect();
        let (i, j, u) = span(&keys, |k| k.time, time)?;
        let (a, b) = (keys[i], keys[j]);
        let at = |k: &ReachKey| if k.plant { k.time } else { time };
        Some(ReachSample {
            from: a,
            from_time: at(a),
            to: b,
            to_time: at(b),
            u,
            weight: lerp(a.weight, b.weight, u),
            grip: lerp(a.grip, b.grip, u),
            grasp: grasp_sample(a.grasp.as_ref(), b.grasp.as_ref(), u),
        })
    }

    pub fn gaze(&self, time: f32) -> Option<GazeSample<'_>> {
        let (i, j, u) = span(&self.gaze, |k| k.time, time)?;
        let (a, b) = (&self.gaze[i], &self.gaze[j]);
        Some(GazeSample {
            from: &a.target,
            to: &b.target,
            u,
            weight: lerp(a.weight, b.weight, u),
        })
    }

    pub fn face(&self, time: f32) -> FaceWeights {
        let Some((i, j, u)) = span(&self.face, |k| k.time, time) else {
            return FaceWeights::default();
        };
        let (a, b) = (&self.face[i], &self.face[j]);
        let (x, y) = (
            a.expression.weights(a.weight),
            b.expression.weights(b.weight),
        );
        FaceWeights {
            smile: lerp(x.smile, y.smile, u),
            sad: lerp(x.sad, y.sad, u),
            angry: lerp(x.angry, y.angry, u),
            fear: lerp(x.fear, y.fear, u),
            surprise: lerp(x.surprise, y.surprise, u),
        }
    }

    /// Eyelid closure from explicit blink keys, 0 open to 1 closed.
    pub fn blink(&self, time: f32) -> f32 {
        const CLOSE: f32 = 0.07;
        const OPEN: f32 = 0.11;
        let n = self.blinks.partition_point(|&b| b <= time + CLOSE);
        self.blinks[..n]
            .iter()
            .rev()
            .take(2)
            .map(|&b| {
                let d = time - b;
                if d < 0. {
                    (1. + d / CLOSE).max(0.)
                } else {
                    (1. - d / OPEN).max(0.)
                }
            })
            .fold(0., f32::max)
    }

    /// `None` when the track has no viseme keys, so dialogue phones keep driving the mouth.
    pub fn mouth(&self, time: f32) -> Option<MouthShape> {
        if self.visemes.is_empty() {
            return None;
        }
        let n = self.visemes.partition_point(|k| k.time <= time);
        let held = n.checked_sub(1).map_or(Viseme::Rest.shape(1.), |i| {
            let k = &self.visemes[i];
            k.viseme.shape(k.weight)
        });
        // Hold each sound, then move to the next one shortly before its onset.
        let (width, height) = match self.visemes.get(n) {
            Some(next) => {
                let start = n
                    .checked_sub(1)
                    .map_or(next.time - 0.14, |i| self.visemes[i].time);
                let blend = ((next.time - start) * 0.5).clamp(1e-4, 0.07);
                let u = smooth(((time - (next.time - blend)) / blend).clamp(0., 1.));
                let target = next.viseme.shape(next.weight);
                (lerp(held.0, target.0, u), lerp(held.1, target.1, u))
            }
            None => held,
        };
        Some(MouthShape {
            width,
            height,
            jaw: ((height - 0.48) / 3.07).clamp(0., 1.),
        })
    }

    /// Active motion layers with their fade weights, oldest first.
    pub fn motions(&self, time: f32) -> Vec<MotionSample<'_>> {
        let mut out = Vec::new();
        for (i, key) in self.motions.iter().enumerate() {
            if time < key.time {
                break;
            }
            let ramp = |elapsed: f32, fade: f32| {
                if fade > 0. {
                    (elapsed / fade).min(1.)
                } else {
                    1.
                }
            };
            let mut weight = ramp(time - key.time, key.fade);
            if let Some(next) = self.motions.get(i + 1).filter(|n| time >= n.time) {
                weight *= 1. - ramp(time - next.time, next.fade);
            }
            if let Some(end) = key.duration.map(|d| key.time + d) {
                weight *= if time >= end {
                    0.
                } else {
                    ramp(end - time, key.fade)
                };
            }
            weight *= key.weight;
            if weight > 1e-4 {
                out.push(MotionSample {
                    key,
                    seconds: (time - key.time) * key.speed,
                    weight,
                });
            }
        }
        out
    }

    /// `known` must accept every actor or entity name an anchor may follow.
    pub fn validate(&self, duration: f32, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Invalid acting {what} for {}", self.target));
        let time = |t: f32| t.is_finite() && (0.0..=duration).contains(&t);
        let unit = |v: f32| (0.0..=1.).contains(&v);
        let anchor = |a: &Anchor| {
            a.position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
                && a.relative_to
                    .as_deref()
                    .is_none_or(|n| !n.is_empty() && n.len() <= 256 && known(n))
        };
        if self.target.is_empty() || self.target.len() > 256 {
            return fail("target");
        }
        if self.crossfade.is_some_and(|c| !(0.0..=2.).contains(&c)) {
            return fail("crossfade (0 to 2 s)");
        }
        let counts = [
            self.reach.len(),
            self.gaze.len(),
            self.face.len(),
            self.blinks.len(),
            self.motions.len(),
        ];
        if counts.iter().any(|&n| n > MAX_KEYS) || self.visemes.len() > MAX_VISEMES {
            return fail("key count");
        }
        for limb in Limb::ALL {
            if !increasing(
                self.reach.iter().filter(|k| k.limb == limb).map(|k| k.time),
                time,
            ) {
                return fail("reach times (increasing per limb, inside the take)");
            }
        }
        if self.reach.iter().any(|k| {
            !unit(k.weight)
                || !unit(k.grip)
                || !anchor(&k.target)
                || k.pole.as_ref().is_some_and(|p| !anchor(p))
        }) {
            return fail("reach target, pole, weight or grip");
        }
        if self
            .reach
            .iter()
            .any(|k| k.grasp.is_some_and(|g| !k.limb.is_arm() || !g.valid()))
        {
            return fail("reach grasp (arms only, radius 0.004 to 0.05 m, amount and thumb 0 to 1, wrist within 90 degrees)");
        }
        if self.reach.iter().any(|k| {
            k.grasp.is_some_and(|g| {
                g.pen
                    .is_some_and(|p| !p.valid() || g.upright || g.wrist != [0.; 3])
            })
        }) {
            return fail("reach pen (radius 0.003 to 0.01 m, tip 0.01 to 0.04 m, finite non-zero paper normal, incline 30 to 80, heading -90 to 90, roll -60 to 60 degrees; no upright or wrist)");
        }
        for limb in Limb::ALL {
            let keys: Vec<&ReachKey> = self.reach.iter().filter(|k| k.limb == limb).collect();
            if keys.windows(2).any(|w| match (w[0].grasp, w[1].grasp) {
                (Some(a), Some(b)) => a.pen.is_some() != b.pen.is_some(),
                _ => false,
            }) {
                return fail("reach pen (separate cylinder and pen grasp keys with a key without grasp)");
            }
        }
        crate::ink::check(self)?;
        crate::contact::check(self)?;
        if !increasing(self.gaze.iter().map(|k| k.time), time)
            || self
                .gaze
                .iter()
                .any(|k| !unit(k.weight) || !anchor(&k.target))
        {
            return fail("gaze");
        }
        if !increasing(self.face.iter().map(|k| k.time), time)
            || self.face.iter().any(|k| !unit(k.weight))
        {
            return fail("face");
        }
        if !increasing(self.blinks.iter().copied(), time) {
            return fail("blinks");
        }
        if !increasing(self.visemes.iter().map(|k| k.time), time)
            || self.visemes.iter().any(|k| !unit(k.weight))
        {
            return fail("visemes");
        }
        if !increasing(self.motions.iter().map(|k| k.time), time)
            || self.motions.iter().any(|m| {
                !(0.05..=4.).contains(&m.speed)
                    || !unit(m.weight)
                    || !(0.0..=5.).contains(&m.fade)
                    || m.duration.is_some_and(|d| !(d > 0. && d <= 600.))
                    || !source_ok(&m.source)
                    || m.clip.len() > 128
                    || m.bones.len() > 256
                    || m.bones.iter().any(|(a, b)| {
                        a.is_empty() || b.is_empty() || a.len() > 128 || b.len() > 128
                    })
            })
        {
            return fail("motion (source, speed 0.05 to 4, fade 0 to 5, duration up to 600)");
        }
        Ok(())
    }
}

impl crate::CinematicTrack {
    pub fn acting_for(&self, actor: &str) -> Option<&ActingTrack> {
        self.acting.iter().find(|a| a.target == actor)
    }

    /// Every acting target must be a unique actor of this track.
    pub fn validate_acting(&self, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if self.acting.len() > 64 {
            return Err("Use up to 64 acting tracks".into());
        }
        let duration = self.duration();
        let is_actor = |n: &str| self.actors.iter().any(|a| a.target == n);
        let followable = |n: &str| is_actor(n) || known(n);
        let mut seen = std::collections::HashSet::new();
        for a in &self.acting {
            if !is_actor(&a.target) || !seen.insert(a.target.as_str()) {
                return Err(format!(
                    "Acting target {} must be a unique actor of the track",
                    a.target
                ));
            }
            a.validate(duration, &followable)?;
        }
        Ok(())
    }
}

/// Character timing as returned by a text-to-speech service with timestamps (for example
/// the `alignment` object of ElevenLabs). Only imported data is used; nothing is requested.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alignment {
    pub characters: Vec<String>,
    pub character_start_times_seconds: Vec<f32>,
    pub character_end_times_seconds: Vec<f32>,
}

/// Converts Spanish character timing into viseme keys shifted by `offset` seconds.
pub fn visemes_from_alignment(
    alignment: &Alignment,
    offset: f32,
) -> Result<Vec<VisemeKey>, String> {
    let Alignment {
        characters,
        character_start_times_seconds: starts,
        character_end_times_seconds: ends,
    } = alignment;
    let n = characters.len();
    if n == 0
        || n > 20_000
        || starts.len() != n
        || ends.len() != n
        || !(0.0..=600.).contains(&offset)
    {
        return Err("Expected matching characters, start and end arrays (1 to 20000) and an offset of 0 to 600 s".into());
    }
    let mut last = 0f32;
    for (&s, &e) in starts.iter().zip(ends) {
        if !(s.is_finite() && e.is_finite() && s >= last && e >= s && e <= 600.) {
            return Err("Alignment times must be finite, non-negative and non-decreasing".into());
        }
        last = s;
    }
    let chars: Vec<char> = characters
        .iter()
        .map(|c| {
            c.chars()
                .next()
                .and_then(|c| c.to_lowercase().next())
                .unwrap_or(' ')
        })
        .collect();
    let mut out: Vec<VisemeKey> = Vec::new();
    for i in 0..n {
        let (c, next, prev) = (
            chars[i],
            chars.get(i + 1),
            i.checked_sub(1).map(|p| chars[p]),
        );
        let Some((viseme, weight)) = letter_viseme(c, next, prev) else {
            continue;
        };
        push_viseme(&mut out, offset + starts[i], viseme, weight);
    }
    push_viseme(&mut out, offset + ends[n - 1], Viseme::Rest, 1.);
    if out.len() > MAX_VISEMES {
        return Err(format!(
            "Alignment produced more than {MAX_VISEMES} viseme keys"
        ));
    }
    Ok(out)
}

/// Mouth class of a lowercase Spanish letter given its neighbours, or `None` for letters
/// that are not pronounced (`h`, the `u` of `qu`, `gue` and `gui`).
pub(crate) fn letter_viseme(
    c: char,
    next: Option<&char>,
    prev: Option<char>,
) -> Option<(Viseme, f32)> {
    let vowel = |c: Option<&char>| c.is_some_and(|c| "aeiouáéíóúü".contains(*c));
    let front = |c: Option<&char>| matches!(c, Some('e' | 'i' | 'é' | 'í'));
    use Viseme::*;
    // Spanish spelling is close to phonemic, so letters map to mouth classes directly.
    Some(match c {
        'h' => return None,
        'u' if prev == Some('q') || (prev == Some('g') && front(next)) => return None,
        'a' | 'á' | 'à' => (A, 1.),
        'e' | 'é' | 'è' => (E, 1.),
        'i' | 'í' | 'ì' => (I, 1.),
        'o' | 'ó' | 'ò' => (O, 1.),
        'u' | 'ú' | 'ü' | 'w' => (U, 1.),
        'y' if vowel(next) => (E, 0.6),
        'y' => (I, 1.),
        'b' | 'v' | 'm' | 'p' => (Mbp, 1.),
        'f' => (Fv, 1.),
        's' | 'z' | 'x' => (S, 1.),
        'c' if next == Some(&'h') || front(next) => (S, 1.),
        'l' | 'r' | 'n' | 'ñ' | 'd' | 't' => (L, 1.),
        c if c.is_alphabetic() => (E, 0.5),
        _ => (Rest, 1.),
    })
}

/// Appends a key, merging repeats and keys that share a start time.
pub(crate) fn push_viseme(out: &mut Vec<VisemeKey>, time: f32, viseme: Viseme, weight: f32) {
    if let Some(last) = out.last_mut() {
        if last.viseme == viseme && last.weight == weight {
            return;
        }
        if time <= last.time + 1e-4 {
            last.viseme = viseme;
            last.weight = weight;
            let n = out.len();
            if n >= 2 && out[n - 2].viseme == viseme && out[n - 2].weight == weight {
                out.pop();
            }
            return;
        }
    }
    out.push(VisemeKey {
        time,
        viseme,
        weight,
    });
}

impl Viseme {
    /// Mouth (width, height) scale at `weight`, blended from the rest shape.
    pub fn shape(self, weight: f32) -> (f32, f32) {
        let (w, h) = match self {
            Self::Rest => (1., 0.82),
            Self::A => (1.18, 3.55),
            Self::E => (1.34, 1.84),
            Self::I => (1.38, 1.5),
            Self::O => (0.76, 2.85),
            Self::U => (0.63, 1.96),
            Self::Mbp => (1.03, 0.48),
            Self::Fv | Self::S => (1.18, 1.18),
            Self::L => (1., 1.55),
        };
        (lerp(1., w, weight), lerp(0.82, h, weight))
    }
}

impl Expression {
    pub(crate) fn weights(self, w: f32) -> FaceWeights {
        let mut f = FaceWeights::default();
        match self {
            Self::Neutral => {}
            Self::Smile => f.smile = w,
            Self::Sad => f.sad = w,
            Self::Angry => f.angry = w,
            Self::Fear => f.fear = w,
            Self::Surprise => f.surprise = w,
        }
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(x: f32, rel: Option<&str>) -> Anchor {
        Anchor {
            position: [x, 0., 0.],
            relative_to: rel.map(Into::into),
        }
    }
    fn reach(time: f32, x: f32, plant: bool, weight: f32) -> ReachKey {
        ReachKey {
            time,
            limb: Limb::RightArm,
            target: anchor(x, None),
            weight,
            pole: None,
            grip: weight,
            plant,
            grasp: None,
        }
    }
    fn track() -> ActingTrack {
        ActingTrack {
            target: "Mara".into(),
            crossfade: None,
            reach: vec![],
            gaze: vec![],
            face: vec![],
            blinks: vec![],
            visemes: vec![],
            motions: vec![],
        }
    }
    #[test]
    fn grasp_is_optional_on_reach_keys_and_roundtrips() {
        let legacy = reach(1., 0.5, false, 0.4);
        let text = ron::to_string(&legacy).unwrap();
        assert!(!text.contains("grasp"), "legacy keys serialize unchanged");
        assert_eq!(ron::from_str::<ReachKey>(&text).unwrap(), legacy);
        let g: Grasp = ron::from_str("(upright:true)").unwrap();
        assert_eq!(
            (g.radius, g.amount, g.thumb, g.wrist, g.upright),
            (0.011, 1., 1., [0.; 3], true)
        );
        assert_eq!(Grasp::default().radius, HANDLE_RADIUS);
        assert!(ron::from_str::<Grasp>("(curl:1.0)").is_err());
        let mut held = legacy.clone();
        held.grasp = Some(Grasp {
            wrist: [10., -20., 30.],
            ..g
        });
        let text = ron::to_string(&held).unwrap();
        assert_eq!(ron::from_str::<ReachKey>(&text).unwrap(), held);
    }

    #[test]
    fn grasp_blends_in_and_out_with_reach_keys() {
        let mut a = track();
        let mut held = reach(2., 0., false, 1.);
        held.grasp = Some(Grasp {
            radius: 0.02,
            wrist: [0., 40., 0.],
            upright: true,
            ..Grasp::default()
        });
        a.reach = vec![reach(0., 0., false, 1.), held];
        assert!(a.reach(Limb::RightArm, 0.).unwrap().grasp.is_none());
        let s = a.reach(Limb::RightArm, 1.).unwrap().grasp.unwrap();
        assert!((s.blend - 0.5).abs() < 1e-6 && s.upright == 1.);
        // The missing side borrows the present shape, so only the blend changes.
        assert_eq!((s.radius, s.wrist[1], s.amount), (0.02, 40., 1.));
        let end = a.reach(Limb::RightArm, 3.).unwrap().grasp.unwrap();
        assert_eq!((end.blend, end.amount, end.upright), (1., 1., 1.));
        let release = reach(4., 0., false, 1.);
        a.reach.push(release);
        let out = a.reach(Limb::RightArm, 3.).unwrap().grasp.unwrap();
        assert!((out.blend - 0.5).abs() < 1e-6);
        assert!(a.reach(Limb::RightArm, 4.).unwrap().grasp.is_none());
    }

    #[test]
    fn grasp_validation_rejects_unbounded_values_and_legs() {
        let known = |_: &str| false;
        let mut a = track();
        let mut k = reach(1., 0., false, 1.);
        k.grasp = Some(Grasp::default());
        a.reach = vec![k];
        assert!(a.validate(5., &known).is_ok());
        let bad: [fn(&mut Grasp); 8] = [
            |g| g.radius = 0.001,
            |g| g.radius = 0.2,
            |g| g.radius = f32::NAN,
            |g| g.amount = 1.5,
            |g| g.thumb = -0.1,
            |g| g.wrist[0] = 120.,
            |g| g.wrist[1] = -90.5,
            |g| g.wrist[2] = f32::INFINITY,
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut b = a.clone();
            f(b.reach[0].grasp.as_mut().unwrap());
            assert!(b.validate(5., &known).is_err(), "case {i}");
        }
        a.reach[0].limb = Limb::LeftLeg;
        assert!(a.validate(5., &known).is_err(), "legs cannot grasp");
    }

    fn motion(time: f32, fade: f32, source: &str) -> MotionKey {
        MotionKey {
            time,
            source: source.into(),
            clip: String::new(),
            speed: 1.,
            weight: 1.,
            fade,
            looping: false,
            duration: None,
            bones: BTreeMap::new(),
        }
    }

    #[test]
    fn legacy_tracks_do_not_serialize_acting_and_acting_roundtrips() {
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        let text = ron::to_string(&t).unwrap();
        assert!(!text.contains("acting"));
        assert_eq!(ron::from_str::<crate::CinematicTrack>(&text).unwrap(), t);
        let mut a = track();
        a.reach.push(reach(1., 0.5, true, 1.));
        a.visemes.push(VisemeKey {
            time: 1.,
            viseme: Viseme::Mbp,
            weight: 1.,
        });
        t.acting.push(a);
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<crate::CinematicTrack>(&text).unwrap(), t);
    }

    #[test]
    fn reach_interpolates_and_planted_keys_resolve_at_their_own_time() {
        let mut a = track();
        a.reach = vec![reach(1., 0., true, 0.), reach(3., 2., false, 1.)];
        assert!(a.reach(Limb::RightArm, 0.5).is_none());
        assert!(a.reach(Limb::LeftArm, 2.).is_none());
        let s = a.reach(Limb::RightArm, 2.).unwrap();
        assert_eq!((s.from_time, s.to_time), (1., 2.));
        assert!((s.u - 0.5).abs() < 1e-6);
        assert!((s.weight - 0.5).abs() < 1e-6 && (s.grip - 0.5).abs() < 1e-6);
        let end = a.reach(Limb::RightArm, 9.).unwrap();
        assert_eq!((end.weight, end.to_time), (1., 9.));
        assert_eq!(a.reach(Limb::RightArm, 2.).unwrap().u, s.u);
    }

    #[test]
    fn gaze_blends_between_targets() {
        let mut a = track();
        a.gaze = vec![
            GazeKey {
                time: 0.,
                target: anchor(0., None),
                weight: 0.,
            },
            GazeKey {
                time: 2.,
                target: anchor(1., Some("Cup")),
                weight: 1.,
            },
        ];
        let g = a.gaze(1.).unwrap();
        assert_eq!(g.to.relative_to.as_deref(), Some("Cup"));
        assert!((g.weight - 0.5).abs() < 1e-6 && (g.u - 0.5).abs() < 1e-6);
    }

    #[test]
    fn spanish_alignment_becomes_viseme_keys() {
        let text = "Hola, ¿qué tal?";
        let characters: Vec<String> = text.chars().map(String::from).collect();
        let starts: Vec<f32> = (0..characters.len()).map(|i| i as f32 * 0.1).collect();
        let ends: Vec<f32> = starts.iter().map(|s| s + 0.1).collect();
        let mut alignment = Alignment {
            characters,
            character_start_times_seconds: starts,
            character_end_times_seconds: ends,
        };
        let keys = visemes_from_alignment(&alignment, 2.).unwrap();
        use Viseme::*;
        let seq: Vec<Viseme> = keys.iter().map(|k| k.viseme).collect();
        assert_eq!(seq, [O, L, A, Rest, E, E, Rest, L, A, L, Rest]);
        assert!((keys[0].time - 2.1).abs() < 1e-5);
        assert!((keys[4].time - 2.7).abs() < 1e-5 && keys[4].weight < 1.);
        assert!(keys.windows(2).all(|w| w[1].time > w[0].time));
        alignment.character_end_times_seconds.pop();
        assert!(visemes_from_alignment(&alignment, 0.).is_err());
        alignment.character_end_times_seconds.push(f32::NAN);
        assert!(visemes_from_alignment(&alignment, 0.).is_err());
        alignment.character_end_times_seconds.pop();
        alignment.character_end_times_seconds.push(1.6);
        alignment.character_start_times_seconds[3] = 0.05;
        assert!(visemes_from_alignment(&alignment, 0.).is_err());
    }

    #[test]
    fn mouth_opens_on_vowels_closes_on_bilabials_and_is_seek_stable() {
        let mut a = track();
        assert!(a.mouth(1.).is_none());
        a.visemes = vec![
            VisemeKey {
                time: 1.,
                viseme: Viseme::A,
                weight: 1.,
            },
            VisemeKey {
                time: 1.5,
                viseme: Viseme::Mbp,
                weight: 1.,
            },
            VisemeKey {
                time: 2.,
                viseme: Viseme::Rest,
                weight: 1.,
            },
        ];
        let open = a.mouth(1.3).unwrap();
        let closed = a.mouth(1.7).unwrap();
        assert!(open.jaw > 0.9 && closed.jaw < 0.05, "{open:?} {closed:?}");
        assert!(a.mouth(0.5).unwrap().jaw < 0.2);
        let mid = a.mouth(1.465).unwrap();
        assert!(mid.jaw < open.jaw && mid.jaw > closed.jaw);
        assert_eq!(a.mouth(1.465), a.mouth(1.465));
    }

    #[test]
    fn faces_blend_blinks_peak_and_motions_crossfade() {
        let mut a = track();
        a.face = vec![
            FaceKey {
                time: 0.,
                expression: Expression::Neutral,
                weight: 1.,
            },
            FaceKey {
                time: 2.,
                expression: Expression::Smile,
                weight: 0.8,
            },
        ];
        assert!((a.face(1.).smile - 0.4).abs() < 1e-5);
        assert!((a.face(5.).smile - 0.8).abs() < 1e-6);
        a.blinks = vec![1., 4.];
        assert_eq!(a.blink(1.), 1.);
        assert_eq!(a.blink(2.), 0.);
        assert!(a.blink(4.05) > 0.4 && a.blink(4.05) < 1.);
        a.motions = vec![
            motion(1., 0.5, "assets/motions/wave.bvh"),
            motion(3., 1., "assets/motions/sit.bvh"),
        ];
        assert!(a.motions(0.5).is_empty());
        let w = |t| a.motions(t).iter().map(|s| s.weight).collect::<Vec<_>>();
        assert_eq!(w(1.25), vec![0.5]);
        assert_eq!(w(2.), vec![1.]);
        let x = w(3.5);
        assert!((x[0] - 0.5).abs() < 1e-6 && (x[1] - 0.5).abs() < 1e-6);
        assert_eq!(w(4.5), vec![1.]);
        assert!((a.motions(3.5)[1].seconds - 0.5).abs() < 1e-6);
    }

    #[test]
    fn validation_rejects_unbounded_or_unknown_data() {
        let known = |n: &str| n == "Cup";
        let mut a = track();
        a.reach = vec![reach(1., 0., false, 1.)];
        assert!(a.validate(5., &known).is_ok());
        a.reach[0].target.relative_to = Some("Ghost".into());
        assert!(a.validate(5., &known).is_err());
        a.reach[0].target.relative_to = Some("Cup".into());
        assert!(a.validate(5., &known).is_ok());
        a.reach[0].target.position[1] = f32::NAN;
        assert!(a.validate(5., &known).is_err());
        a.reach[0].target.position[1] = 0.;
        a.reach.push(reach(0.5, 0., false, 1.));
        assert!(a.validate(5., &known).is_err());
        a.reach.pop();
        a.reach[0].grip = 1.5;
        assert!(a.validate(5., &known).is_err());
        a.reach[0].grip = 0.;
        a.reach[0].time = 6.;
        assert!(a.validate(5., &known).is_err());
        a.reach[0].time = 1.;
        a.blinks = vec![2., 2.];
        assert!(a.validate(5., &known).is_err());
        a.blinks = vec![2.];
        for bad in [
            "../secret.bvh",
            "C:/x.bvh",
            "/abs/x.bvh",
            "assets/m.txt",
            "",
        ] {
            a.motions = vec![motion(1., 0.2, bad)];
            assert!(a.validate(5., &known).is_err(), "{bad}");
        }
        for good in [
            "assets/motions/wave.bvh",
            "builtin://elias",
            "assets/models/hero.glb",
        ] {
            a.motions = vec![motion(1., 0.2, good)];
            assert!(a.validate(5., &known).is_ok(), "{good}");
        }
        a.crossfade = Some(3.);
        assert!(a.validate(5., &known).is_err());
    }

    #[test]
    fn track_requires_unique_known_actors() {
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        t.acting.push(track());
        assert!(t.validate_acting(&|_| false).is_err());
        t.actors.push(crate::ActorTrack {
            target: "Mara".into(),
            keys: vec![],
        });
        assert!(t.validate_acting(&|_| false).is_ok());
        assert_eq!(t.acting_for("Mara").unwrap().target, "Mara");
        t.acting.push(track());
        assert!(t.validate_acting(&|_| false).is_err());
    }
}
