//! Optional ground foot lock for directed actors.
//!
//! A [`FootingTrack`] lists explicit foot plants for one actor of a cinematic track. While a
//! plant is active the renderer keeps that ankle at the world position it has in the
//! animated pose at the plant's anchor time, fits the sole to the ground height, and blends
//! the lock in before `start` and out after `end`. Timing comes only from the user (no gait
//! phase is assumed for any model), and every sample is a pure function of timeline time, so
//! seeking gives the same pose as playback. Tracks without footing serialize exactly as before.
use crate::acting::Limb;
use serde::{Deserialize, Serialize};

/// Upper bound for plants on one footing track.
pub const MAX_PLANTS: usize = 1024;
const MAX_COORD: f32 = 10_000.;
/// On support surfaces, a sole deeper than this many leg lengths below the support is
/// passing through a riser and is not a contact.
const SINK: f32 = 0.25;

fn one() -> f32 {
    1.
}
fn blend() -> f32 {
    0.06
}
fn smooth(u: f32) -> f32 {
    u * u * (3. - 2. * u)
}

/// One foot contact with the ground, in timeline seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootPlant {
    /// `left_leg` or `right_leg`.
    pub limb: Limb,
    /// The lock is complete from `start` to `end`.
    pub start: f32,
    pub end: f32,
    /// Seconds to plant before `start` and to release after `end` (0 to 1, default 0.06).
    #[serde(default = "blend")]
    pub blend: f32,
    /// Time whose animated ankle position is held, within `start..=end`. Defaults to the
    /// middle of the plant, which splits the clip's own slide between entry and exit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<f32>,
    /// Lock strength, 0 to 1.
    #[serde(default = "one")]
    pub weight: f32,
}

impl FootPlant {
    pub fn anchor_time(&self) -> f32 {
        self.anchor.unwrap_or(0.5 * (self.start + self.end))
    }
}

/// Explicit foot plants of one actor.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootingTrack {
    /// An actor target of the same cinematic track.
    pub target: String,
    /// World height of the flat ground the soles are fitted to while planted.
    #[serde(default)]
    pub ground: f32,
    #[serde(default)]
    pub plants: Vec<FootPlant>,
}

/// Active lock of one foot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlantSample {
    /// Eased lock weight, 0 to 1.
    pub weight: f32,
    /// Timeline time whose animated ankle position is held.
    pub anchor: f32,
}

impl FootingTrack {
    /// The plant of `limb` active at `time`, if any. Valid tracks have at most one.
    pub fn plant(&self, limb: Limb, time: f32) -> Option<PlantSample> {
        self.plants.iter().filter(|p| p.limb == limb).find_map(|p| {
            if !(time >= p.start - p.blend && time <= p.end + p.blend) {
                return None;
            }
            let outside = (p.start - time).max(time - p.end).max(0.);
            let ramp = if p.blend > 0. {
                smooth((1. - outside / p.blend).clamp(0., 1.))
            } else {
                1.
            };
            let weight = p.weight * ramp;
            (weight > 0.).then(|| PlantSample {
                weight,
                anchor: p.anchor_time(),
            })
        })
    }

    pub fn validate(&self, duration: f32) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Invalid footing {what} for {}", self.target));
        if self.target.is_empty() || self.target.len() > 256 {
            return fail("target");
        }
        if !(self.ground.is_finite() && self.ground.abs() <= MAX_COORD) {
            return fail("ground height");
        }
        if self.plants.len() > MAX_PLANTS {
            return fail("plant count");
        }
        let unit = |v: f32| (0.0..=1.).contains(&v);
        for p in &self.plants {
            let times = p.start.is_finite()
                && p.end.is_finite()
                && p.start >= 0.
                && p.start < p.end
                && p.end <= duration;
            if p.limb.is_arm()
                || !times
                || !unit(p.blend)
                || !unit(p.weight)
                || p.anchor.is_some_and(|a| !(a >= p.start && a <= p.end))
            {
                return fail("plant (legs only, 0 <= start < end <= take, blend and weight 0 to 1, anchor inside the plant)");
            }
        }
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            let mut last = f32::NEG_INFINITY;
            for p in self.plants.iter().filter(|p| p.limb == limb) {
                if p.start - p.blend < last {
                    return fail("plant order (increasing per leg, blends may not overlap)");
                }
                last = p.end + p.blend;
            }
        }
        Ok(())
    }
}

fn auto_fps() -> f32 {
    24.
}
fn auto_height() -> f32 {
    0.04
}
fn auto_speed() -> f32 {
    2.5
}
fn auto_min_contact() -> f32 {
    0.08
}

/// Most samples per actor for automatic detection (600 s at 24 fps).
pub const MAX_DETECT_FRAMES: usize = 14_401;

/// Request to derive foot plants from an actor's posed animation. Detection runs once when
/// the direction is previewed or saved; only the resulting ordinary plants are stored, so
/// playback never repeats it. Tolerances scale with the rig's own leg length.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoFooting {
    /// An actor target of the same cinematic track.
    pub target: String,
    /// World height of the flat ground, also stored in the produced footing track.
    #[serde(default)]
    pub ground: f32,
    /// Samples per second of timeline (1 to 120, default 24). Use the export frame rate.
    #[serde(default = "auto_fps")]
    pub fps: f32,
    /// Shortest plant and release seconds (0 to 1, default 0.06). Each plant's blend is then
    /// chosen in whole samples, up to 1 s and within half the gap to the leg's neighbouring
    /// contacts, to minimise the predicted peak ankle acceleration of the locked foot.
    #[serde(default = "blend")]
    pub blend: f32,
    /// Contact height tolerance in leg lengths (default 0.04): the sole must be this close
    /// to its lowest height relative to the actor root over the take, and to the ground.
    #[serde(default = "auto_height")]
    pub height: f32,
    /// Speed margin in leg lengths per second (default 2.5). A low foot is a contact unless
    /// its horizontal speed exceeds the body's speed by more than this (a skimming swing);
    /// a foot dragged by a crossfade while the body brakes stays planted.
    #[serde(default = "auto_speed")]
    pub speed: f32,
    /// Shortest contact that is locked, seconds (0 to 2, default 0.08; at least two samples).
    #[serde(default = "auto_min_contact")]
    pub min_contact: f32,
}

impl AutoFooting {
    /// Defaults for `target`.
    pub fn new(target: &str) -> Self {
        Self {
            target: target.into(),
            ground: 0.,
            fps: auto_fps(),
            blend: blend(),
            height: auto_height(),
            speed: auto_speed(),
            min_contact: auto_min_contact(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let ok = !self.target.is_empty()
            && self.target.len() <= 256
            && self.ground.is_finite()
            && self.ground.abs() <= MAX_COORD
            && (1.0..=120.).contains(&self.fps)
            && (0.0..=1.).contains(&self.blend)
            && self.height > 0.
            && self.height <= 0.5
            && self.speed > 0.
            && self.speed <= 10.
            && (0.0..=2.).contains(&self.min_contact);
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Invalid automatic footing for {} (fps 1 to 120, blend 0 to 1, height 0 to 0.5, speed 0 to 10, min_contact 0 to 2, finite ground)",
                self.target
            ))
        }
    }

    /// Number of samples at `fps` from 0 to `duration` inclusive.
    pub fn frame_count(&self, duration: f32) -> usize {
        (duration * self.fps + 1e-3).floor().max(0.) as usize + 1
    }
}

/// One posed sample of a foot before any foot lock, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootFrame {
    /// Ankle joint.
    pub ankle: [f32; 3],
    /// Height of the lowest sole point.
    pub sole: f32,
    /// Actor root (model origin).
    pub root: [f32; 3],
}

/// Samples of one leg at `AutoFooting::fps`; `None` where the actor has no clip.
#[derive(Debug, Clone, PartialEq)]
pub struct LegSamples {
    pub limb: Limb,
    /// Thigh plus shin length in world metres.
    pub length: f32,
    pub frames: Vec<Option<FootFrame>>,
}

/// One detected contact with its measurements on the uncorrected pose.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contact {
    pub limb: Limb,
    pub first_frame: usize,
    pub last_frame: usize,
    pub start: f32,
    pub end: f32,
    pub blend: f32,
    /// Largest horizontal ankle travel from the first contact frame, metres.
    pub slide: f32,
    /// Lowest and highest sole height above the ground during the contact, metres.
    pub sole_min: f32,
    pub sole_max: f32,
    /// Predicted largest frame-to-frame ankle acceleration around this plant with the chosen
    /// blend, metres/frame² (ignores the reach limit of the leg IK).
    pub predicted_peak: f32,
}

pub(crate) fn plant_weight(t: f32, start: f32, end: f32, b: f32) -> f32 {
    let outside = (start - t).max(t - end).max(0.);
    if outside <= 0. {
        1.
    } else if b > 0. {
        smooth((1. - outside / b).clamp(0., 1.))
    } else {
        0.
    }
}

/// Blend in `[min_b, max_b]` (whole samples) whose eased lock gives the smallest predicted
/// peak ankle acceleration over the plant and its ramps, with that peak.
fn best_blend(
    leg: &[Option<FootFrame>],
    (first, last): (usize, usize),
    (start, end): (f32, f32),
    dt: f32,
    ground: f32,
    (min_b, max_b): (f32, f32),
) -> (f32, f32) {
    let at = |f: usize| leg.get(f).copied().flatten();
    let mid = 0.5 * (start + end) / dt;
    let i0 = mid.floor().max(0.) as usize;
    let u = mid - i0 as f32;
    let anchor = match (at(i0), at(i0 + 1)) {
        (Some(a), Some(b)) => {
            std::array::from_fn::<f32, 3, _>(|k| a.ankle[k] + u * (b.ankle[k] - a.ankle[k]))
        }
        (Some(a), None) => a.ankle,
        _ => return (min_b.min(max_b), 0.),
    };
    let corrected = |f: usize, b: f32| -> Option<[f32; 3]> {
        let fr = at(f)?;
        let w = plant_weight(f as f32 * dt, start, end, b);
        Some([
            fr.ankle[0] + w * (anchor[0] - fr.ankle[0]),
            fr.ankle[1] - w * (fr.sole - ground),
            fr.ankle[2] + w * (anchor[2] - fr.ankle[2]),
        ])
    };
    let lo_b = min_b.min(max_b);
    let steps = ((max_b - lo_b) / dt + 1e-4).floor().max(0.) as usize;
    let mut best = (lo_b, f32::MAX);
    for k in 0..=steps {
        let b = lo_b + k as f32 * dt;
        let reach = (b / dt).ceil() as usize + 2;
        let lo = first.saturating_sub(reach).max(1);
        let hi = (last + reach).min(leg.len().saturating_sub(2));
        let mut peak = 0f32;
        for f in lo..=hi {
            let (a, c, e) = (corrected(f - 1, b), corrected(f, b), corrected(f + 1, b));
            if let (Some(a), Some(c), Some(e)) = (a, c, e) {
                let d: [f32; 3] = std::array::from_fn(|i| e[i] - 2. * c[i] + a[i]);
                peak = peak.max((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
            }
        }
        if peak < best.1 - 1e-6 {
            best = (b, peak);
        }
    }
    best
}

/// Result of automatic detection: an ordinary footing track and its diagnostics.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detection {
    pub target: String,
    pub fps: f32,
    pub frames: usize,
    /// Height and speed tolerances used per leg (left, right), metres and metres/second.
    pub height_tolerance: [f32; 2],
    pub speed_tolerance: [f32; 2],
    /// Largest frame-to-frame ankle acceleration of the uncorrected pose, metres/frame².
    pub peak_acceleration: [f32; 2],
    pub contacts: Vec<Contact>,
    pub warnings: Vec<String>,
    #[serde(skip)]
    pub track: FootingTrack,
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Detects foot contacts from posed samples. A sample is a contact when its sole is within
/// the height tolerance of that foot's lowest height relative to the actor root over the
/// take and of the ground, and its ankle does not outrun the body by more than the speed
/// margin. Runs shorter than `min_contact` are dropped. Pure and bounded: linear in the
/// number of samples.
pub fn detect_plants(
    auto: &AutoFooting,
    legs: &[LegSamples],
    duration: f32,
) -> Result<Detection, String> {
    detect_plants_on(auto, legs, duration, None)
}

/// [`detect_plants`] over support surfaces: `support(x, z)` is the world support height
/// under a point (see `terrain::Terrain::support`). A sample is level when its sole is within
/// the height tolerance above the support under its ankle and not sunk more than a quarter
/// leg below it, and its horizontal ankle speed must stay below the speed margin in absolute
/// terms (not added to the body speed), so lifted (flight) feet and swings that dip into a
/// raised tread are never locked; a foot dragged faster than the margin by a braking
/// crossfade is not locked either. Diagnostics and blend prediction use the same support.
/// `None` is exactly [`detect_plants`].
pub fn detect_plants_on(
    auto: &AutoFooting,
    legs: &[LegSamples],
    duration: f32,
    support: Option<&dyn Fn(f32, f32) -> f32>,
) -> Result<Detection, String> {
    auto.validate()?;
    let fail = |what: &str| Err(format!("Automatic footing for {}: {what}", auto.target));
    if !(duration.is_finite() && duration > 0.) {
        return fail("take duration must be positive");
    }
    let n = auto.frame_count(duration);
    if n > MAX_DETECT_FRAMES {
        return fail("too many samples (lower fps or shorten the take)");
    }
    if legs.is_empty() || legs.len() > 2 || legs.iter().any(|l| l.limb.is_arm()) {
        return fail("expected left and right leg samples");
    }
    let dt = 1. / auto.fps;
    let ground_at = |f: &FootFrame| support.map_or(auto.ground, |s| s(f.ankle[0], f.ankle[2]));
    let min_frames = ((auto.min_contact * auto.fps - 1e-3).ceil() as usize).max(2);
    let mut out = Detection {
        target: auto.target.clone(),
        fps: auto.fps,
        frames: n,
        height_tolerance: [0.; 2],
        speed_tolerance: [0.; 2],
        peak_acceleration: [0.; 2],
        contacts: vec![],
        warnings: vec![],
        track: FootingTrack {
            target: auto.target.clone(),
            ground: auto.ground,
            plants: vec![],
        },
    };
    for leg in legs {
        if leg.frames.len() != n {
            return fail("sample count does not match the take");
        }
        if !(leg.length.is_finite() && leg.length > 1e-3) {
            return fail("leg length must be positive");
        }
        let finite = |f: &FootFrame| {
            f.sole.is_finite()
                && f.ankle.iter().all(|v| v.is_finite())
                && f.root.iter().all(|v| v.is_finite())
        };
        if leg.frames.iter().flatten().any(|f| !finite(f)) {
            return fail("non-finite posed sample");
        }
        let side = usize::from(!leg.limb.is_left());
        let tol_h = auto.height * leg.length;
        let tol_v = auto.speed * leg.length;
        out.height_tolerance[side] = tol_h;
        out.speed_tolerance[side] = tol_v;
        let peak = leg
            .frames
            .windows(3)
            .filter_map(|w| {
                let [a, b, c] = [w[0]?, w[1]?, w[2]?].map(|f| f.ankle);
                let d: [f32; 3] = std::array::from_fn(|k| c[k] - 2. * b[k] + a[k]);
                Some((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
            })
            .fold(0., f32::max);
        out.peak_acceleration[side] = peak;
        let begin = out.contacts.len();
        let Some(low) = leg
            .frames
            .iter()
            .flatten()
            .map(|f| f.sole - f.root[1])
            .reduce(f32::min)
        else {
            return fail("no posed frames (actor keys need a clip)");
        };
        // Horizontal speeds by central differences over posed neighbours.
        let speed = |i: usize, pick: fn(&FootFrame) -> [f32; 3]| -> f32 {
            let at = |j: usize| leg.frames.get(j).copied().flatten().map(|f| pick(&f));
            let (a, b) = (i.checked_sub(1).and_then(at), at(i + 1));
            let c = at(i).unwrap_or([0.; 3]);
            match (a, b) {
                (Some(a), Some(b)) => horizontal(a, b) / (2. * dt),
                (Some(a), None) => horizontal(a, c) / dt,
                (None, Some(b)) => horizontal(c, b) / dt,
                (None, None) => 0.,
            }
        };
        let contact: Vec<bool> = (0..n)
            .map(|i| {
                leg.frames[i].is_some_and(|f| {
                    let level = match support {
                        None => f.sole - f.root[1] <= low + tol_h && f.sole - auto.ground <= tol_h,
                        Some(s) => {
                            let rel = f.sole - s(f.ankle[0], f.ankle[2]);
                            rel <= tol_h && rel >= -SINK * leg.length
                        }
                    };
                    // On surfaces the margin is absolute: a stance foot is still in the world.
                    let body = if support.is_some() { 0. } else { speed(i, |f| f.root) };
                    level && speed(i, |f| f.ankle) <= tol_v + body
                })
            })
            .collect();
        let mut i = 0;
        while i < n {
            if !contact[i] {
                i += 1;
                continue;
            }
            let first = i;
            while i + 1 < n && contact[i + 1] {
                i += 1;
            }
            let last = i;
            i += 1;
            if last + 1 - first < min_frames {
                continue;
            }
            let start = first as f32 * dt;
            let end = if last + 1 == n {
                duration
            } else {
                last as f32 * dt
            };
            if end <= start {
                continue;
            }
            let frames = || leg.frames[first..=last].iter().flatten();
            let origin = leg.frames[first].map_or([0.; 3], |f| f.ankle);
            let slide = frames()
                .map(|f| horizontal(f.ankle, origin))
                .fold(0., f32::max);
            out.contacts.push(Contact {
                limb: leg.limb,
                first_frame: first,
                last_frame: last,
                start,
                end,
                blend: auto.blend,
                slide,
                predicted_peak: 0.,
                sole_min: frames()
                    .map(|f| f.sole - ground_at(f))
                    .fold(f32::MAX, f32::min),
                sole_max: frames()
                    .map(|f| f.sole - ground_at(f))
                    .fold(f32::MIN, f32::max),
            });
        }
        // Blends: never overlapping a neighbour's, then the smoothest in that range.
        let mine = begin..out.contacts.len();
        for k in mine.clone() {
            let prev = (k > mine.start).then(|| out.contacts[k - 1].end);
            let next = (k + 1 < mine.end).then(|| out.contacts[k + 1].start);
            let c = &out.contacts[k];
            let max_b = [
                prev.map(|p| 0.499 * (c.start - p)),
                next.map(|n| 0.499 * (n - c.end)),
            ]
            .into_iter()
            .flatten()
            .fold(1f32, f32::min);
            let (b, p) = best_blend(
                &leg.frames,
                (c.first_frame, c.last_frame),
                (c.start, c.end),
                dt,
                leg.frames[c.first_frame].map_or(auto.ground, |f| ground_at(&f)),
                (auto.blend, max_b),
            );
            out.contacts[k].blend = b;
            out.contacts[k].predicted_peak = p;
        }
        if !out.contacts.iter().any(|c| c.limb == leg.limb) {
            out.warnings.push(format!(
                "{:?} never rests on the ground (lowest sole {:.3} m above it)",
                leg.limb,
                leg.frames
                    .iter()
                    .flatten()
                    .map(|f| f.sole - ground_at(f))
                    .fold(f32::MAX, f32::min)
            ));
        }
    }
    // Shorten blends of close contacts of one leg so they never overlap.
    out.contacts.sort_by(|a, b| {
        b.limb
            .is_left()
            .cmp(&a.limb.is_left())
            .then(a.start.total_cmp(&b.start))
    });
    out.track.plants = out
        .contacts
        .iter()
        .map(|c| FootPlant {
            limb: c.limb,
            start: c.start,
            end: c.end,
            blend: c.blend,
            anchor: None,
            weight: 1.,
        })
        .collect();
    out.track.validate(duration)?;
    Ok(out)
}

/// Seconds left free between the parts of a split grounded contact.
pub const SPLIT_GAP: f32 = 0.25;
/// Shortest part of a split grounded contact that is still held, seconds.
pub const MIN_SPLIT_HOLD: f32 = 0.3;

/// Plants for a grounded actor (Cinema 47a): [`detect_plants_on`] on the grounded heights,
/// then two changes that only matter when the route and the clip travel at different speeds.
/// A contact during which the actor root moves more than `max_reach` metres horizontally away
/// from the held (middle) ankle is split, leaving `SPLIT_GAP` seconds free between the parts,
/// because a foot cannot stay planted while the body walks away from it (for example an idle
/// stance merged with the first step by a crossfade); the foot then eases on the ground from
/// one hold to the next, reported in `warnings`. Each other plant is widened by its own blend
/// (at most a quarter of the gap to the leg's neighbouring plants), so the foot is fully held
/// on every sample it touches the ground and the ease toward the animated foot, which carries
/// the stride catch-up, happens while the foot is lifted. Pure and bounded by the samples.
pub fn detect_grounded_plants(
    auto: &AutoFooting,
    legs: &[LegSamples],
    duration: f32,
    support: Option<&dyn Fn(f32, f32) -> f32>,
    max_reach: f32,
) -> Result<Detection, String> {
    if !(max_reach.is_finite() && max_reach > 0.) {
        return Err(format!("Grounded footing for {}: max_reach must be positive", auto.target));
    }
    let mut out = detect_plants_on(auto, legs, duration, support)?;
    let dt = 1. / auto.fps;
    let min_frames = ((auto.min_contact * auto.fps - 1e-3).ceil() as usize).max(2);
    let gap = ((SPLIT_GAP * auto.fps).ceil() as usize).max(1);
    // (contact, split before, split after)
    let mut parts: Vec<(Contact, bool, bool)> = Vec::with_capacity(out.contacts.len());
    for c in &out.contacts {
        let Some(leg) = legs.iter().find(|l| l.limb == c.limb) else {
            continue;
        };
        let at = |f: usize| leg.frames.get(f).copied().flatten();
        let mut todo = vec![(c.first_frame, c.last_frame, false, false)];
        let mut done = Vec::new();
        while let Some((a, b, before, after)) = todo.pop() {
            if b < a || b + 1 - a < min_frames {
                continue;
            }
            let Some(anchor) = at((a + b) / 2).map(|f| f.ankle) else {
                done.push((a, b, before, after));
                continue;
            };
            let worst = (a..=b)
                .filter_map(|f| at(f).map(|x| (f, horizontal(x.root, anchor))))
                .filter(|&(_, d)| d > max_reach)
                .max_by(|x, y| x.1.total_cmp(&y.1));
            match worst {
                None => done.push((a, b, before, after)),
                Some((f, _)) if f > (a + b) / 2 => {
                    todo.push((f.saturating_sub(gap / 2).max(a), b, true, after));
                    todo.push((a, f.saturating_sub(gap / 2 + gap % 2 + 1), before, true));
                }
                Some((f, _)) => {
                    todo.push((f + gap / 2 + 1, b, true, after));
                    todo.push((a, f.saturating_sub(gap - gap / 2).max(a).min(b), before, true));
                }
            }
        }
        done.sort_by_key(|p| p.0);
        if done.len() > 1 {
            out.warnings.push(format!(
                "{:?} contact {:.2}-{:.2} s split in {} holds: the body moves more than {max_reach:.2} m from the planted foot, which eases on the ground between them",
                c.limb, c.start, c.end, done.len()
            ));
        }
        let several = done.len() > 1;
        for (a, b, before, after) in done {
            // Short holds left by a split are released: the body is walking away.
            if several && ((b + 1 - a) as f32) * dt < MIN_SPLIT_HOLD {
                continue;
            }
            let origin = at(a).map_or([0.; 3], |f| f.ankle);
            let mut piece = c.clone();
            piece.first_frame = a;
            piece.last_frame = b;
            piece.start = if a == c.first_frame { c.start } else { a as f32 * dt };
            piece.end = if b == c.last_frame { c.end } else { b as f32 * dt };
            piece.slide = (a..=b)
                .filter_map(|f| at(f).map(|x| horizontal(x.ankle, origin)))
                .fold(0., f32::max);
            if piece.end > piece.start {
                parts.push((piece, before, after));
            }
        }
    }
    // Hold through every sample near the ground and ease only around the highest sample of
    // each swing: a plant is held until `blend` before the swing apex and the next one from
    // `blend` after it, so the stride catch-up happens while the foot is lifted. Plants with
    // no neighbour on that side are widened by their blend.
    let split_after: Vec<bool> = parts.iter().map(|p| p.2).collect();
    let split_before: Vec<bool> = parts.iter().map(|p| p.1).collect();
    let mut parts: Vec<Contact> = parts.into_iter().map(|p| p.0).collect();
    let apex = |limb: Limb, a: usize, b: usize| -> Option<f32> {
        let leg = legs.iter().find(|l| l.limb == limb)?;
        (a..=b)
            .filter_map(|f| leg.frames.get(f).copied().flatten().map(|x| (f, x.sole)))
            .max_by(|x, y| x.1.total_cmp(&y.1))
            .map(|(f, _)| f as f32 * dt)
    };
    let mut ends: Vec<(f32, f32, f32)> = parts.iter().map(|c| (c.start, c.end, c.blend)).collect();
    for k in 0..parts.len() {
        let next = (k + 1..parts.len()).find(|&j| parts[j].limb == parts[k].limb);
        let (c, b0) = (&parts[k], parts[k].blend);
        match next {
            Some(j) if parts[j].first_frame > c.last_frame + 1 => {
                let n = &parts[j];
                let top = apex(c.limb, c.last_frame + 1, n.first_frame - 1)
                    .unwrap_or(0.5 * (c.end + n.start))
                    .clamp(c.end, n.start);
                let bk = b0.min(0.9 * (top - c.end)).max(0.);
                let bj = n.blend.min(0.9 * (n.start - top)).max(0.);
                // A small margin keeps the two eases strictly apart despite rounding.
                // A split edge is not held longer: the body walks away from it.
                ends[k].1 = if split_after[k] { c.end } else { top - bk - 1e-4 };
                ends[k].2 = ends[k].2.min(bk);
                ends[j].0 = if split_before[j] { n.start } else { top + bj + 1e-4 };
                ends[j].2 = bj;
            }
            Some(_) => {}
            None => ends[k].1 = (c.end + ends[k].2).min(duration),
        }
        let first = !(0..k).any(|j| parts[j].limb == parts[k].limb);
        if first {
            ends[k].0 = (parts[k].start - ends[k].2).max(0.);
        }
    }
    for (c, (s, e, b)) in parts.iter_mut().zip(ends) {
        c.start = s;
        c.end = e;
        c.blend = b.max(0.);
    }
    // Very short holds between close swings: shrink eases so they never overlap.
    for limb in [Limb::LeftLeg, Limb::RightLeg] {
        let mut last = f32::NEG_INFINITY;
        for c in parts.iter_mut().filter(|c| c.limb == limb) {
            c.start = c.start.max(last + 1e-4).min(c.end - 1e-3);
            c.blend = c.blend.min((c.start - last - 1e-4).max(0.));
            last = c.end + c.blend;
        }
    }
    out.contacts = parts;
    out.track.plants = out
        .contacts
        .iter()
        .map(|c| FootPlant {
            limb: c.limb,
            start: c.start,
            end: c.end,
            blend: c.blend,
            anchor: None,
            weight: 1.,
        })
        .collect();
    out.track.validate(duration)?;
    Ok(out)
}

#[cfg(test)]
mod grounded_tests {
    use super::*;

    /// 24 fps, 4 s: idle until 1 s, then the root walks +X at 1 m/s while the clip's stance
    /// foot only sweeps 0.1 m back per 0.5 s stance (it travels with the body at 0.8 m/s, a
    /// mismatched in-place style clip). The left idle stance runs into its first step.
    fn mismatch() -> Vec<LegSamples> {
        [Limb::LeftLeg, Limb::RightLeg]
            .into_iter()
            .map(|limb| {
                let phase = if limb.is_left() { 0 } else { 12 };
                let frames = (0..97)
                    .map(|i: usize| {
                        let t = i as f32 / 24.;
                        let rx = (t - 1.).max(0.);
                        let (x, sole) = if i < 24 {
                            (if limb.is_left() { 0. } else { 0.02 }, 0.)
                        } else {
                            let c = (i - 24 + phase) % 24;
                            if c < 12 {
                                (rx + 0.05 - 0.1 * c as f32 / 12., 0.)
                            } else {
                                let u = (c - 12) as f32 / 12.;
                                (rx - 0.05 + 0.1 * u, 0.1 * (std::f32::consts::PI * u).sin())
                            }
                        };
                        Some(FootFrame { ankle: [x, sole + 0.07, 0.], sole, root: [rx, 0.85, 0.] })
                    })
                    .collect();
                LegSamples { limb, length: 0.8, frames }
            })
            .collect()
    }

    #[test]
    fn grounded_plants_hold_every_low_sample_ease_at_the_apex_and_split_walk_aways() {
        let auto = AutoFooting { speed: 10., ..AutoFooting::new("Mara") };
        let legs = mismatch();
        let d = detect_grounded_plants(&auto, &legs, 4., None, 0.4).unwrap();
        assert_eq!(d, detect_grounded_plants(&auto, &legs, 4., None, 0.4).unwrap());
        let text = format!("{:#?}", d.track.plants);
        assert!(d.warnings.iter().any(|w| w.contains("split")), "{:?}\n{text}", d.warnings);
        d.track.validate(4.).unwrap();
        for leg in &legs {
            for (i, f) in leg.frames.iter().enumerate().skip(48).take(42) {
                if f.unwrap().sole <= 1e-4 {
                    let w = d.track.plant(leg.limb, i as f32 / 24.).map_or(0., |p| p.weight);
                    assert_eq!(w, 1., "{:?} frame {i} touches the ground unheld\n{text}", leg.limb);
                }
            }
            let mine: Vec<_> = d.track.plants.iter().filter(|p| p.limb == leg.limb && p.start > 1.5).collect();
            for pair in mine.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let apex = (a.end + a.blend).max(b.start - b.blend);
                assert!(a.end + a.blend <= b.start - b.blend + 1e-3, "{text}");
                let f = (apex * 24.).round() as usize;
                assert!(leg.frames[f].unwrap().sole >= 0.08, "ease meets near the swing apex {f}\n{text}");
            }
        }
        assert!(detect_grounded_plants(&auto, &legs, 4., None, 0.).is_err());
    }
}

impl crate::CinematicTrack {
    pub fn footing_for(&self, actor: &str) -> Option<&FootingTrack> {
        self.footing.iter().find(|f| f.target == actor)
    }

    /// Every footing target must be a unique actor of this track.
    pub fn validate_footing(&self) -> Result<(), String> {
        if self.footing.len() > 64 {
            return Err("Use up to 64 footing tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for f in &self.footing {
            if !self.actors.iter().any(|a| a.target == f.target) || !seen.insert(&f.target) {
                return Err(format!(
                    "Footing target {} must be a unique actor of the track",
                    f.target
                ));
            }
            f.validate(self.duration())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActorKey, ActorTrack, CinematicTrack};

    fn plant(limb: Limb, start: f32, end: f32) -> FootPlant {
        FootPlant {
            limb,
            start,
            end,
            blend: 0.1,
            anchor: None,
            weight: 1.,
        }
    }
    fn track(plants: Vec<FootPlant>) -> FootingTrack {
        FootingTrack {
            target: "Mara".into(),
            ground: 0.,
            plants,
        }
    }

    #[test]
    fn plants_ramp_in_hold_and_release() {
        let f = track(vec![plant(Limb::LeftLeg, 1., 2.)]);
        assert!(f.plant(Limb::LeftLeg, 0.85).is_none());
        assert!(f.plant(Limb::RightLeg, 1.5).is_none());
        let w = |t| f.plant(Limb::LeftLeg, t).map_or(0., |s| s.weight);
        assert_eq!(w(1.), 1.);
        assert_eq!(w(2.), 1.);
        assert!((w(0.95) - 0.5).abs() < 1e-4 && (w(2.05) - 0.5).abs() < 1e-4);
        assert!(w(0.92) < w(0.95) && w(2.08) < w(2.05));
        assert_eq!(f.plant(Limb::LeftLeg, 1.2).unwrap().anchor, 1.5);
        let mut g = f.clone();
        g.plants[0].anchor = Some(1.1);
        g.plants[0].blend = 0.;
        assert_eq!(g.plant(Limb::LeftLeg, 1.2).unwrap().anchor, 1.1);
        assert!(g.plant(Limb::LeftLeg, 0.99).is_none());
        // Sampling depends only on time.
        assert_eq!(f.plant(Limb::LeftLeg, 0.97), f.plant(Limb::LeftLeg, 0.97));
    }

    #[test]
    fn validation_rejects_bad_plants() {
        let ok = track(vec![
            plant(Limb::LeftLeg, 0., 1.),
            plant(Limb::RightLeg, 0.5, 1.5),
            plant(Limb::LeftLeg, 1.2, 2.),
        ]);
        assert!(ok.validate(3.).is_ok());
        let bad = |edit: &dyn Fn(&mut FootingTrack)| {
            let mut t = ok.clone();
            edit(&mut t);
            t.validate(3.).is_err()
        };
        assert!(bad(&|t| t.plants[0].limb = Limb::LeftArm));
        assert!(bad(&|t| t.plants[0].end = 0.));
        assert!(bad(&|t| t.plants[2].end = 3.5));
        assert!(bad(&|t| t.plants[2].start = 1.05));
        assert!(bad(&|t| t.plants[0].blend = 2.));
        assert!(bad(&|t| t.plants[0].weight = -0.1));
        assert!(bad(&|t| t.plants[0].anchor = Some(1.2)));
        assert!(bad(&|t| t.plants[0].start = f32::NAN));
        assert!(bad(&|t| t.ground = f32::INFINITY));
        assert!(bad(&|t| t.target.clear()));
    }

    /// Synthetic posed samples at 24 fps: the root walks +X at 1 m/s; each listed stance
    /// keeps that foot low and still in the world, otherwise it is lifted and swings ahead.
    fn legs(left: &[(usize, usize)], right: &[(usize, usize)], frames: usize) -> Vec<LegSamples> {
        [Limb::LeftLeg, Limb::RightLeg]
            .into_iter()
            .zip([left, right])
            .map(|(limb, list)| {
                let mut x = 0.;
                let frames = (0..frames)
                    .map(|i| {
                        let root = [i as f32 / 24., 0.85, 0.];
                        let down = list.iter().any(|&(a, b)| (a..=b).contains(&i));
                        if !down {
                            x += 2. / 24.;
                        }
                        Some(FootFrame {
                            ankle: [x, if down { 0.07 } else { 0.15 }, 0.],
                            sole: if down { 0.002 } else { 0.09 },
                            root,
                        })
                    })
                    .collect();
                LegSamples {
                    limb,
                    length: 0.8,
                    frames,
                }
            })
            .collect()
    }

    #[test]
    fn detection_finds_low_still_contacts_only() {
        let auto = AutoFooting::new("Mara");
        let walk = legs(&[(4, 12), (30, 38)], &[(0, 1), (17, 25), (43, 48)], 49);
        let d = detect_plants(&auto, &walk, 2.).unwrap();
        let got: Vec<_> = d
            .contacts
            .iter()
            .map(|c| (c.limb, c.first_frame, c.last_frame))
            .collect();
        assert_eq!(
            got,
            vec![
                (Limb::LeftLeg, 4, 12),
                (Limb::LeftLeg, 30, 38),
                (Limb::RightLeg, 0, 1),
                (Limb::RightLeg, 17, 25),
                (Limb::RightLeg, 43, 48),
            ]
        );
        // The last contact reaches the end of the take; plants are ordinary and valid.
        assert_eq!(d.track.plants.last().unwrap().end, 2.);
        assert_eq!(d.track.plants[0].start, 4. / 24.);
        assert!(d.track.validate(2.).is_ok());
        assert_eq!(d, detect_plants(&auto, &walk, 2.).unwrap(), "deterministic");
        // A one-frame touch is shorter than min_contact and is not locked.
        let blip = legs(&[(20, 20)], &[(0, 48)], 49);
        let d = detect_plants(&auto, &blip, 2.).unwrap();
        assert!(d.contacts.iter().all(|c| c.limb == Limb::RightLeg));
        assert_eq!(d.track.plants.len(), 1);
        // Close contacts shorten their blends so they never overlap.
        let close = legs(&[(2, 10), (12, 22)], &[], 49);
        let d = detect_plants(&auto, &close, 2.).unwrap();
        assert_eq!(d.track.plants.len(), 2);
        assert!(d.track.plants.iter().all(|p| p.blend < 0.06));
        assert!(d.track.validate(2.).is_ok());
    }

    #[test]
    fn detection_rejects_invalid_input() {
        let ok = legs(&[(4, 12)], &[(17, 25)], 49);
        let auto = AutoFooting::new("Mara");
        assert!(detect_plants(&auto, &ok, 2.).is_ok());
        let bad = |edit: &dyn Fn(&mut AutoFooting)| {
            let mut a = auto.clone();
            edit(&mut a);
            detect_plants(&a, &ok, 2.).is_err()
        };
        assert!(bad(&|a| a.fps = 0.));
        assert!(bad(&|a| a.fps = f32::NAN));
        assert!(bad(&|a| a.height = -0.1));
        assert!(bad(&|a| a.speed = 0.));
        assert!(bad(&|a| a.blend = 2.));
        assert!(bad(&|a| a.min_contact = -1.));
        assert!(bad(&|a| a.ground = f32::INFINITY));
        assert!(bad(&|a| a.target.clear()));
        assert!(
            detect_plants(&auto, &ok, 3.).is_err(),
            "sample count must match"
        );
        assert!(detect_plants(&auto, &ok, f32::NAN).is_err());
        let mut short = ok.clone();
        short[0].length = 0.;
        assert!(detect_plants(&auto, &short, 2.).is_err());
        let mut gone = ok.clone();
        gone[1].frames.iter_mut().for_each(|f| *f = None);
        assert!(detect_plants(&auto, &gone, 2.).is_err(), "no posed frames");
        let mut nan = ok;
        nan[0].frames[3].as_mut().unwrap().sole = f32::NAN;
        assert!(detect_plants(&auto, &nan, 2.).is_err());
        assert!(ron::from_str::<AutoFooting>(r#"(target:"Mara",phase:0.5)"#).is_err());
        let parsed: AutoFooting = ron::from_str(r#"(target:"Mara")"#).unwrap();
        assert_eq!(parsed, auto);
    }

    #[test]
    fn track_footing_is_optional_and_checked() {
        let mut t = CinematicTrack::preset_boss_reveal();
        let text = ron::to_string(&t).unwrap();
        assert!(!text.contains("footing"));
        assert!(t.validate_footing().is_ok());
        t.footing.push(track(vec![plant(Limb::LeftLeg, 0., 1.)]));
        assert!(t.validate_footing().is_err(), "target must be an actor");
        t.actors.push(ActorTrack {
            target: "Mara".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0.; 3],
                yaw: 0.,
                clip: "Walk".into(),
                speed: 1.,
                ease: false,
            }],
        });
        assert!(t.validate_footing().is_ok());
        assert_eq!(t.footing_for("Mara").unwrap().plants.len(), 1);
        let back: CinematicTrack = ron::from_str(&ron::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        t.footing.push(t.footing[0].clone());
        assert!(t.validate_footing().is_err(), "unique targets");
    }
}
