//! Opt-in, read-only motion quality audit (Cinema 28).
//!
//! Samples the final drawn pose of each selected actor through [`crate::attach::drawn_pose`]
//! (the same shared pose the renderer, storyboards and exports use) at fixed timeline times
//! and looks for discontinuities that read as pops on screen.
//!
//! Probes: the hips (world position and world rotation, so root keys are covered), chest and
//! head (rotation relative to their parent), and for each supported arm the upper arm
//! (local rotation), forearm and hand (local rotation and position in rig space, so root
//! motion never shows up as an arm pop). Checks:
//! - `pose_pop`: the second difference of a probe position over three consecutive samples is
//!   at least [`POP_MIN_M`] and at least [`POP_RATIO`] times the median of the same value
//!   two to four samples away (smooth fast motion keeps a high neighbourhood median);
//! - `angular_snap`: one sample step turns a probe by at least [`SNAP_MIN_DEG`] and at least
//!   [`SNAP_RATIO`] times the neighbourhood median step;
//! - `implausible_joint`: an elbow folded below [`ELBOW_FOLD_DEG`], a hand swung more than
//!   [`WRIST_MAX_DEG`] from where the forearm carries it in bind pose, or an upper arm or
//!   forearm longer or shorter than in bind pose by [`STRETCH_MAX`], held for
//!   [`JOINT_MIN_SECONDS`].
//! Sample windows that span a camera cut are not tested, so re-staging at a cut is never a
//! pop. Looping clips are sampled like any other motion: a seamless loop produces nothing,
//! and a loop seam that really jumps is reported. Events of one actor group and code closer
//! than [`MERGE_SECONDS`] are merged into one finding. Thresholds are fixed and conservative;
//! nothing is mutated or written.

use crate::attach::{drawn_pose, MotionClips, RigCache};
use crate::skeleton::SkinnedAsset;
use glam::{Mat4, Quat, Vec3};
use luro_core::acting::Limb;
use luro_core::{LuroWorld, SceneDocument};
use serde::{Deserialize, Serialize};

/// A probe position whose one-sample change differs sharply from its neighbours.
pub const CODE_POP: &str = "pose_pop";
/// A bone rotation that turns far more in one sample than around it.
pub const CODE_SNAP: &str = "angular_snap";
/// An arm held in a folded, over-bent or stretched pose for a sustained interval.
pub const CODE_JOINT: &str = "implausible_joint";
/// Actors audited per request.
pub const MAX_ACTORS: usize = 16;
/// Pose samples per actor; a finer step is coarsened and reported as partial coverage.
pub const MAX_SAMPLES_PER_ACTOR: usize = 1800;
/// Final drawn poses evaluated per request over all actors.
pub const MAX_POSE_EVALUATIONS: usize = 7200;
/// Findings listed per report.
pub const MAX_FINDINGS: usize = 64;

/// Smallest second difference of a probe position that can be a pop, in metres.
pub const POP_MIN_M: f32 = 0.06;
/// A pop must also exceed this multiple of the neighbourhood median.
pub const POP_RATIO: f32 = 4.;
/// Smallest one-step rotation that can be a snap, in degrees.
pub const SNAP_MIN_DEG: f32 = 30.;
/// A snap must also exceed this multiple of the neighbourhood median step.
pub const SNAP_RATIO: f32 = 4.;
/// Interior elbow angle below which the forearm is folded through the upper arm, in degrees.
pub const ELBOW_FOLD_DEG: f32 = 20.;
/// Hand swing from its forearm-carried bind direction above which the wrist is implausible.
pub const WRIST_MAX_DEG: f32 = 110.;
/// Relative change of upper arm or forearm length beyond which the limb is stretched.
pub const STRETCH_MAX: f32 = 0.15;
/// Shortest reported implausible joint interval, in seconds.
pub const JOINT_MIN_SECONDS: f32 = 0.1;
/// Events of one group and code closer than this are one finding, in seconds.
pub const MERGE_SECONDS: f32 = 0.25;
const WINDOW: usize = 4;
const POP_SLACK_M: f32 = 0.005;
const SNAP_SLACK_DEG: f32 = 2.;

/// Limitations reported with every motion quality audit.
pub const LIMITATIONS: &str = "Advisory check of final drawn poses (clip, crossfade, motion layers, footing, reach IK, grasp, secondary and strands, as rendered) at fixed sample times. It probes the hips (world position and rotation), chest and head (local rotation) and, where the rig has connected arm chains, upper arm, forearm and hand (local rotation; forearm and hand positions in rig space). Discontinuities are judged against neighbouring samples, so their sensitivity depends on the step: a velocity change smaller than pop_min_m divided by the step is not reported, and events shorter than a step can be missed. Sample windows spanning a camera cut are skipped. Legs, fingers, face, strands, props, attachments and other actors are not probed; joint limits are generic, not per-rig, and do not model twist. Rigs without a hips or pelvis bone are listed as unsupported.";

/// Options of the `motion_quality` input. Thresholds are fixed and not adjustable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MotionQualityRequest {
    /// Actor entity names; empty means every actor and acting target of the track.
    #[serde(default)]
    pub actors: Vec<String>,
    /// First audited timeline second (default 0).
    #[serde(default)]
    pub start: Option<f32>,
    /// Last audited timeline second (default the track duration).
    #[serde(default)]
    pub end: Option<f32>,
    /// Seconds between pose samples, 1/60 to 0.25.
    #[serde(default = "default_step")]
    pub step: f32,
}

fn default_step() -> f32 {
    1. / 30.
}

impl Default for MotionQualityRequest {
    fn default() -> Self {
        Self {
            actors: Vec::new(),
            start: None,
            end: None,
            step: default_step(),
        }
    }
}

impl MotionQualityRequest {
    /// Rejects out-of-range options; nothing is clamped silently.
    pub fn validate(&self) -> Result<(), String> {
        if self.actors.len() > MAX_ACTORS {
            return Err(format!("motion_quality accepts up to {MAX_ACTORS} actors"));
        }
        for (i, a) in self.actors.iter().enumerate() {
            if a.is_empty() || self.actors[..i].contains(a) {
                return Err(format!("motion_quality actor '{a}' is empty or repeated"));
            }
        }
        let ok = |v: Option<f32>| v.is_none_or(|v| v.is_finite() && v >= 0.);
        if !ok(self.start) || !ok(self.end) {
            return Err("motion_quality start and end must be non-negative seconds".into());
        }
        if let (Some(s), Some(e)) = (self.start, self.end) {
            if s >= e {
                return Err("motion_quality start must be before end".into());
            }
        }
        if !(1. / 60. - 1e-6..=0.25).contains(&self.step) {
            return Err("motion_quality step must be between 1/60 and 0.25 seconds".into());
        }
        Ok(())
    }
}

/// Measurements behind a [`QualityFinding`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityEvidence {
    pub metric: &'static str,
    pub unit: &'static str,
    pub peak_value: f32,
    /// Effective threshold at the peak (fixed floor or the neighbourhood ratio, whichever is larger).
    pub threshold: f32,
    /// Median of the same metric over neighbouring samples, for discontinuity checks.
    pub local_median: Option<f32>,
    /// Raw sample events merged into this finding.
    pub events: usize,
}

/// One interval of one actor body group with a motion quality problem.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityFinding {
    pub code: &'static str,
    pub severity: &'static str,
    pub actor: String,
    /// `body`, `left_arm` or `right_arm`.
    pub group: &'static str,
    pub limb: Option<Limb>,
    pub bone: String,
    pub start: f32,
    pub end: f32,
    pub peak_time: f32,
    pub evidence: QualityEvidence,
    pub recommendation: String,
}

/// What was audited for one actor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityActor {
    pub actor: String,
    pub rig: String,
    pub samples: usize,
    /// Probed bone names per group.
    pub probes: Vec<String>,
    pub arms: Vec<Limb>,
}

/// An actor that could not be audited, with the reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualitySkip {
    pub actor: String,
    pub reason: String,
}

/// Coverage of a motion quality audit. `complete` is false when anything was skipped or capped.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct QualityCoverage {
    pub complete: bool,
    pub actors_audited: Vec<QualityActor>,
    pub skipped: Vec<QualitySkip>,
    pub partial: Vec<String>,
    /// Camera cut times inside the interval; sample windows spanning them are not tested.
    pub cuts_excluded: Vec<f32>,
    pub pose_evaluations: usize,
}

/// Fixed thresholds of a report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct QualityThresholds {
    pub pop_min_m: f32,
    pub pop_ratio: f32,
    pub snap_min_deg: f32,
    pub snap_ratio: f32,
    pub elbow_fold_deg: f32,
    pub wrist_max_deg: f32,
    pub stretch_max: f32,
    pub joint_min_seconds: f32,
    pub merge_seconds: f32,
}

/// The `meta.motion_quality` report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MotionQuality {
    pub interval: [f32; 2],
    pub step: f32,
    pub findings: Vec<QualityFinding>,
    pub coverage: QualityCoverage,
    pub thresholds: QualityThresholds,
    pub limitations: &'static str,
}

fn bind(rig: &SkinnedAsset, i: usize) -> Mat4 {
    rig.bones[i].inverse_bind_matrix.inverse()
}

fn find(rig: &SkinnedAsset, names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| {
        rig.bones
            .iter()
            .position(|b| crate::acting::norm(&b.name) == *n)
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Pos {
    None,
    World,
    Rig,
}

struct Probe {
    bone: usize,
    group: &'static str,
    limb: Option<Limb>,
    pos: Pos,
    world_rot: bool,
}

fn group_of(limb: Limb) -> &'static str {
    if limb.is_left() {
        "left_arm"
    } else {
        "right_arm"
    }
}

/// Bind-pose references of one arm.
struct ArmRef {
    chain: [usize; 3],
    upper: f32,
    fore: f32,
    children: Vec<usize>,
    hand_dir: Option<Vec3>,
}

/// Worst joint violation of one sample: metric, unit, value, threshold, score (> 1).
type JointBad = (&'static str, &'static str, f32, f32, f32);

impl ArmRef {
    fn new(rig: &SkinnedAsset, chain: [usize; 3]) -> Self {
        let p = |i: usize| bind(rig, i).w_axis.truncate();
        let children: Vec<usize> = (0..rig.bones.len())
            .filter(|&i| rig.bones[i].parent == Some(chain[2]))
            .collect();
        let hand_dir = (!children.is_empty())
            .then(|| {
                let mean = children.iter().map(|&i| p(i)).sum::<Vec3>() / children.len() as f32;
                (mean - p(chain[2])).try_normalize()
            })
            .flatten();
        Self {
            chain,
            upper: (p(chain[1]) - p(chain[0])).length(),
            fore: (p(chain[2]) - p(chain[1])).length(),
            children,
            hand_dir,
        }
    }

    fn check(&self, rig: &SkinnedAsset, pose: &[Mat4]) -> Option<JointBad> {
        let at = |i: usize| (pose[i] * bind(rig, i)).w_axis.truncate();
        let (s, e, w) = (at(self.chain[0]), at(self.chain[1]), at(self.chain[2]));
        let mut worst: Option<JointBad> = None;
        let mut consider = |metric, unit, value: f32, threshold: f32, score: f32| {
            if value.is_finite() && score > 1. && worst.is_none_or(|b| score > b.4) {
                worst = Some((metric, unit, value, threshold, score));
            }
        };
        let elbow = (s - e).angle_between(w - e).to_degrees();
        consider(
            "elbow_angle_deg",
            "deg",
            elbow,
            ELBOW_FOLD_DEG,
            ELBOW_FOLD_DEG / elbow.max(1e-3),
        );
        if self.upper > 1e-4 && self.fore > 1e-4 {
            let stretch = ((e - s).length() / self.upper - 1.)
                .abs()
                .max(((w - e).length() / self.fore - 1.).abs());
            consider(
                "segment_stretch",
                "ratio",
                stretch,
                STRETCH_MAX,
                stretch / STRETCH_MAX,
            );
        }
        if let Some(d0) = self.hand_dir {
            let mean =
                self.children.iter().map(|&i| at(i)).sum::<Vec3>() / self.children.len() as f32;
            let carried = pose[self.chain[1]].transform_vector3(d0);
            let bend = (mean - w).angle_between(carried).to_degrees();
            consider(
                "wrist_bend_deg",
                "deg",
                bend,
                WRIST_MAX_DEG,
                bend / WRIST_MAX_DEG,
            );
        }
        worst
    }
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// Median of `values` two to [`WINDOW`] samples away from `i`.
fn neighbourhood(values: &[Option<f32>], i: usize) -> f32 {
    let lo = i.saturating_sub(WINDOW);
    let hi = (i + WINDOW).min(values.len().saturating_sub(1));
    median(
        (lo..=hi)
            .filter(|&j| j.abs_diff(i) >= 2)
            .filter_map(|j| values[j])
            .collect(),
    )
}

/// Pop events `(sample, value, threshold, median)` of one probe position series.
fn pops(
    ts: &[f32],
    pts: &[Vec3],
    blocked: &dyn Fn(f32, f32) -> bool,
) -> Vec<(usize, f32, f32, f32)> {
    let n = pts.len();
    let d2: Vec<Option<f32>> = (0..n)
        .map(|i| {
            (i > 0 && i + 1 < n && !blocked(ts[i - 1], ts[i + 1]))
                .then(|| (pts[i + 1] - pts[i] * 2. + pts[i - 1]).length())
                .filter(|v| v.is_finite())
        })
        .collect();
    let mut out = Vec::new();
    for i in 0..n {
        let Some(v) = d2[i] else { continue };
        let med = neighbourhood(&d2, i);
        let threshold = POP_MIN_M.max(POP_RATIO * med + POP_SLACK_M);
        if v >= threshold {
            out.push((i, v, threshold, med));
        }
    }
    out
}

/// Snap events `(step start sample, degrees, threshold, median)` of one rotation series.
fn snaps(
    ts: &[f32],
    rots: &[Quat],
    blocked: &dyn Fn(f32, f32) -> bool,
) -> Vec<(usize, f32, f32, f32)> {
    let steps: Vec<Option<f32>> = (0..rots.len().saturating_sub(1))
        .map(|k| {
            (!blocked(ts[k], ts[k + 1]))
                .then(|| rots[k].angle_between(rots[k + 1]).to_degrees())
                .filter(|v| v.is_finite())
        })
        .collect();
    let mut out = Vec::new();
    for k in 0..steps.len() {
        let Some(v) = steps[k] else { continue };
        let med = neighbourhood(&steps, k);
        let threshold = SNAP_MIN_DEG.max(SNAP_RATIO * med + SNAP_SLACK_DEG);
        if v >= threshold {
            out.push((k, v, threshold, med));
        }
    }
    out
}

struct Event {
    group: &'static str,
    limb: Option<Limb>,
    code: &'static str,
    metric: &'static str,
    unit: &'static str,
    start: f32,
    end: f32,
    peak_time: f32,
    value: f32,
    threshold: f32,
    score: f32,
    median: Option<f32>,
    bone: String,
    events: usize,
}

fn round(x: f32, k: f32) -> f32 {
    (x * k).round() / k
}

fn recommend(actor: &str, e: &Event) -> String {
    let who = match e.limb {
        Some(l) if l.is_left() => format!("the left arm of {actor}"),
        Some(_) => format!("the right arm of {actor}"),
        None => actor.to_string(),
    };
    match (e.code, e.group) {
        (CODE_POP, "body") => format!(
            "{who} jumps {:.2} m between samples near {:.2} s. If this starts a new shot, put a camera cut at the jump (cut windows are not tested); otherwise spread the actor keys or ease them over at least 0.2 s.",
            e.value, e.peak_time
        ),
        (CODE_POP, _) => format!(
            "{} of {who} jumps near {:.2} s. Usually a reach key, weight or plant that switches within one frame, or a clip change without crossfade: add an intermediate reach key or fade the weight over at least 0.2 s.",
            e.bone, e.peak_time
        ),
        (CODE_SNAP, "body") => format!(
            "{} of {who} turns {:.0} degrees in one sample near {:.2} s. Spread the yaw keys over at least 0.2 s, or cut the camera at the turn.",
            e.bone, e.value, e.peak_time
        ),
        (CODE_SNAP, _) => format!(
            "{} of {who} rotates {:.0} degrees in one sample near {:.2} s. Fade the reach or grasp in over at least 0.2 s, add a pole, or add an intermediate key.",
            e.bone, e.value, e.peak_time
        ),
        _ => format!(
            "{who} holds an implausible pose ({} {:.2}, limit {:.2}) from {:.2} to {:.2} s. Move the reach target within comfortable arm length in front of the body, set an elbow pole, or lower the reach weight.",
            e.metric, e.value, e.threshold, e.start, e.end
        ),
    }
}

/// Audits the final drawn poses of the selected actors. Never mutates `doc`.
pub fn audit(doc: &SceneDocument, req: &MotionQualityRequest) -> Result<MotionQuality, String> {
    req.validate()?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("motion_quality needs a cinematic track")?;
    let duration = track.duration();
    let start = req.start.unwrap_or(0.);
    let end = req.end.unwrap_or(duration);
    if end > duration + 1e-4 || start >= end {
        return Err(format!(
            "motion_quality interval {start}-{end} s must lie inside the track (0-{duration} s)"
        ));
    }
    let end = end.min(duration);
    let mut coverage = QualityCoverage::default();
    let mut actors: Vec<String> = if req.actors.is_empty() {
        let mut all: Vec<String> = Vec::new();
        for name in track
            .actors
            .iter()
            .map(|a| &a.target)
            .chain(track.acting.iter().map(|a| &a.target))
        {
            if !all.contains(name) {
                all.push(name.clone());
            }
        }
        all
    } else {
        for a in &req.actors {
            if !doc.entities.iter().any(|e| &e.name == a) {
                return Err(format!("motion_quality actor {a} is not a scene entity"));
            }
        }
        req.actors.clone()
    };
    if actors.len() > MAX_ACTORS {
        coverage.partial.push(format!(
            "only the first {MAX_ACTORS} of {} actors were audited",
            actors.len()
        ));
        actors.truncate(MAX_ACTORS);
    }
    let per_actor = MAX_SAMPLES_PER_ACTOR.min(MAX_POSE_EVALUATIONS / actors.len().max(1));
    let span = end - start;
    let mut step = req.step;
    let mut n = (span / step - 1e-4).ceil().max(1.) as usize + 1;
    if n > per_actor {
        n = per_actor;
        step = span / (n - 1) as f32;
        coverage.partial.push(format!(
            "step raised from {:.4} s to {step:.4} s to stay within {per_actor} samples per actor",
            req.step
        ));
    }
    let times: Vec<f32> = (0..n)
        .map(|i| {
            if i + 1 == n {
                end
            } else {
                start + i as f32 * step
            }
        })
        .collect();
    let mut cuts: Vec<f32> = track
        .cuts
        .iter()
        .copied()
        .filter(|c| c.is_finite() && *c > start && *c <= end)
        .collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    coverage.cuts_excluded = cuts.clone();
    let blocked = |a: f32, b: f32| cuts.iter().any(|&c| a < c && c <= b);
    let world = LuroWorld::from_scene(doc);
    let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
    let mut findings = Vec::new();
    for actor in &actors {
        let Some((uri, model0, pose0)) =
            drawn_pose(&world, times[0], &mut cache, &mut clips, actor)
        else {
            coverage.skipped.push(QualitySkip {
                actor: actor.clone(),
                reason: "no loadable skinned rig drawn in an animated pose".into(),
            });
            continue;
        };
        coverage.pose_evaluations += 1;
        let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()).cloned() else {
            continue;
        };
        let Some(hips) = find(&rig, &["hips", "pelvis"]) else {
            coverage.skipped.push(QualitySkip {
                actor: actor.clone(),
                reason: format!("unsupported rig {uri}: no hips or pelvis bone"),
            });
            continue;
        };
        let mut probes = vec![Probe {
            bone: hips,
            group: "body",
            limb: None,
            pos: Pos::World,
            world_rot: true,
        }];
        for names in [
            &[
                "chest",
                "upperchest",
                "spine2",
                "spine_02",
                "spine02",
                "spine_03",
            ][..],
            &["head"][..],
        ] {
            if let Some(b) = find(&rig, names).filter(|b| *b != hips) {
                probes.push(Probe {
                    bone: b,
                    group: "body",
                    limb: None,
                    pos: Pos::None,
                    world_rot: false,
                });
            }
        }
        let mut arms = Vec::new();
        for limb in [Limb::LeftArm, Limb::RightArm] {
            match rig.chain(limb) {
                Some(c) => arms.push((limb, c)),
                None => coverage.partial.push(format!(
                    "{actor}: rig {uri} has no connected {} bones",
                    group_of(limb)
                )),
            }
        }
        for (limb, c) in &arms {
            for (bone, pos) in [(c[0], Pos::None), (c[1], Pos::Rig), (c[2], Pos::Rig)] {
                probes.push(Probe {
                    bone,
                    group: group_of(*limb),
                    limb: Some(*limb),
                    pos,
                    world_rot: false,
                });
            }
        }
        let refs: Vec<ArmRef> = arms.iter().map(|(_, c)| ArmRef::new(&rig, *c)).collect();
        let mut pos: Vec<Vec<Vec3>> = vec![Vec::new(); probes.len()];
        let mut rot: Vec<Vec<Quat>> = vec![Vec::new(); probes.len()];
        let mut joint: Vec<Vec<Option<JointBad>>> = vec![Vec::new(); arms.len()];
        let mut ts: Vec<f32> = Vec::new();
        let mut first = Some((model0, pose0));
        for &t in &times {
            let (model, pose) = match first.take() {
                Some(p) => p,
                None => match drawn_pose(&world, t, &mut cache, &mut clips, actor) {
                    Some((_, m, p)) => {
                        coverage.pose_evaluations += 1;
                        (m, p)
                    }
                    None => {
                        coverage
                            .partial
                            .push(format!("{actor}: no drawn pose from {t:.2} s on"));
                        break;
                    }
                },
            };
            ts.push(t);
            let g = |i: usize| pose[i] * bind(&rig, i);
            for (k, p) in probes.iter().enumerate() {
                let gi = g(p.bone);
                match p.pos {
                    Pos::World => pos[k].push(model.transform_point3(gi.w_axis.truncate())),
                    Pos::Rig => pos[k].push(gi.w_axis.truncate()),
                    Pos::None => {}
                }
                let m = if p.world_rot {
                    model * gi
                } else {
                    match rig.bones[p.bone].parent {
                        Some(parent) => g(parent).inverse() * gi,
                        None => gi,
                    }
                };
                rot[k].push(m.to_scale_rotation_translation().1.normalize());
            }
            for (a, r) in refs.iter().enumerate() {
                joint[a].push(r.check(&rig, &pose));
            }
        }
        let mut events: Vec<Event> = Vec::new();
        for (k, p) in probes.iter().enumerate() {
            let bone = rig.bones[p.bone].name.clone();
            let event =
                |code, metric, unit, start: f32, end: f32, v: f32, th: f32, med: f32| Event {
                    group: p.group,
                    limb: p.limb,
                    code,
                    metric,
                    unit,
                    start,
                    end,
                    peak_time: start,
                    value: v,
                    threshold: th,
                    score: v / th,
                    median: Some(med),
                    bone: bone.clone(),
                    events: 1,
                };
            if !pos[k].is_empty() {
                for (i, v, th, med) in pops(&ts, &pos[k], &blocked) {
                    events.push(event(
                        CODE_POP,
                        "position_second_difference_m",
                        "m",
                        ts[i],
                        ts[i],
                        v,
                        th,
                        med,
                    ));
                }
            }
            for (i, v, th, med) in snaps(&ts, &rot[k], &blocked) {
                events.push(event(
                    CODE_SNAP,
                    "rotation_step_deg",
                    "deg",
                    ts[i],
                    ts[i + 1],
                    v,
                    th,
                    med,
                ));
            }
        }
        for (a, (limb, c)) in arms.iter().enumerate() {
            let mut i = 0;
            while i < ts.len() {
                let Some(mut peak) = joint[a][i] else {
                    i += 1;
                    continue;
                };
                let (first_i, mut peak_t) = (i, ts[i]);
                while let Some(j) = joint[a].get(i).copied().flatten() {
                    if j.4 > peak.4 {
                        peak = j;
                        peak_t = ts[i];
                    }
                    i += 1;
                }
                let last = ts[i - 1];
                if last - ts[first_i] + 1e-4 >= JOINT_MIN_SECONDS {
                    events.push(Event {
                        group: group_of(*limb),
                        limb: Some(*limb),
                        code: CODE_JOINT,
                        metric: peak.0,
                        unit: peak.1,
                        start: ts[first_i],
                        end: last,
                        peak_time: peak_t,
                        value: peak.2,
                        threshold: peak.3,
                        score: peak.4,
                        median: None,
                        bone: rig.bones[c[1]].name.clone(),
                        events: i - first_i,
                    });
                }
            }
        }
        events.sort_by(|x, y| {
            (x.group, x.code)
                .cmp(&(y.group, y.code))
                .then(x.start.total_cmp(&y.start))
        });
        let mut merged: Vec<Event> = Vec::new();
        for ev in events {
            let joins = merged.last().is_some_and(|c| {
                c.group == ev.group && c.code == ev.code && ev.start - c.end <= MERGE_SECONDS
            });
            if !joins {
                merged.push(ev);
                continue;
            }
            let Some(cur) = merged.last_mut() else {
                continue;
            };
            let (s, e, count) = (cur.start, cur.end.max(ev.end), cur.events + ev.events);
            if ev.score > cur.score {
                *cur = ev;
            }
            cur.start = s;
            cur.end = e;
            cur.events = count;
        }
        for e in &merged {
            findings.push(QualityFinding {
                code: e.code,
                severity: "warning",
                actor: actor.clone(),
                group: e.group,
                limb: e.limb,
                bone: e.bone.clone(),
                start: round(e.start, 1000.),
                end: round(e.end, 1000.),
                peak_time: round(e.peak_time, 1000.),
                evidence: QualityEvidence {
                    metric: e.metric,
                    unit: e.unit,
                    peak_value: round(e.value, 10000.),
                    threshold: round(e.threshold, 10000.),
                    local_median: e.median.map(|m| round(m, 10000.)),
                    events: e.events,
                },
                recommendation: recommend(actor, e),
            });
        }
        coverage.actors_audited.push(QualityActor {
            actor: actor.clone(),
            rig: uri.clone(),
            samples: ts.len(),
            probes: probes
                .iter()
                .map(|p| format!("{}:{}", p.group, rig.bones[p.bone].name))
                .collect(),
            arms: arms.iter().map(|(l, _)| *l).collect(),
        });
    }
    findings.sort_by(|a, b| a.start.total_cmp(&b.start));
    if findings.len() > MAX_FINDINGS {
        coverage.partial.push(format!(
            "{} findings, only the first {MAX_FINDINGS} are listed",
            findings.len()
        ));
        findings.truncate(MAX_FINDINGS);
    }
    coverage.complete = coverage.skipped.is_empty() && coverage.partial.is_empty();
    Ok(MotionQuality {
        interval: [start, end],
        step,
        findings,
        coverage,
        thresholds: QualityThresholds {
            pop_min_m: POP_MIN_M,
            pop_ratio: POP_RATIO,
            snap_min_deg: SNAP_MIN_DEG,
            snap_ratio: SNAP_RATIO,
            elbow_fold_deg: ELBOW_FOLD_DEG,
            wrist_max_deg: WRIST_MAX_DEG,
            stretch_max: STRETCH_MAX,
            joint_min_seconds: JOINT_MIN_SECONDS,
            merge_seconds: MERGE_SECONDS,
        },
        limitations: LIMITATIONS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::acting::{ActingTrack, Anchor, ReachKey};
    use luro_core::{
        ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, MeshComponent, SceneMode,
    };

    fn key(time: f32, x: f32, yaw: f32) -> ActorKey {
        ActorKey {
            time,
            position: [x, 0.85, 0.],
            yaw,
            clip: "Idle".into(),
            speed: 1.,
            ease: false,
        }
    }

    /// MaraA idles for 14 s with the given root keys, reach keys and camera cuts.
    fn scene(keys: Vec<ActorKey>, reach: Vec<ReachKey>, cuts: Vec<f32>) -> SceneDocument {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut mara = EntityBlueprint::new("MaraA");
        mara.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(mara);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = 14.;
        t.cuts = cuts;
        t.effects.clear();
        t.actors = vec![ActorTrack {
            target: "MaraA".into(),
            keys,
        }];
        t.acting = if reach.is_empty() {
            vec![]
        } else {
            vec![ActingTrack {
                target: "MaraA".into(),
                reach,
                ..Default::default()
            }]
        };
        doc.cinematic_track = Some(t);
        doc
    }

    fn idle() -> Vec<ActorKey> {
        vec![key(0., 0., 0.), key(14., 0., 0.)]
    }

    fn rk(time: f32, target: [f32; 3], weight: f32) -> ReachKey {
        ReachKey {
            time,
            limb: Limb::RightArm,
            target: Anchor {
                position: target,
                relative_to: None,
            },
            weight,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: None,
        }
    }

    fn mara() -> MotionQualityRequest {
        MotionQualityRequest {
            actors: vec!["MaraA".into()],
            ..Default::default()
        }
    }

    fn codes(r: &MotionQuality, group: &str) -> Vec<&'static str> {
        r.findings
            .iter()
            .filter(|f| f.group == group)
            .map(|f| f.code)
            .collect()
    }

    /// World position of a bone of MaraA's drawn pose at `t`.
    fn bone_at(doc: &SceneDocument, t: f32, name: &str) -> [f32; 3] {
        let world = LuroWorld::from_scene(doc);
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        let (uri, model, pose) = drawn_pose(&world, t, &mut cache, &mut clips, "MaraA").unwrap();
        let rig = cache[&uri].as_ref().unwrap();
        let i = rig.bones.iter().position(|b| b.name == name).unwrap();
        let g = pose[i] * rig.bones[i].inverse_bind_matrix.inverse();
        model.transform_point3(g.w_axis.truncate()).to_array()
    }

    #[test]
    fn motion_quality_idle_loop_is_clean_and_read_only() {
        let doc = scene(idle(), vec![], vec![]);
        let before = format!("{:?}", doc.cinematic_track);
        let r = audit(&doc, &mara()).unwrap();
        assert_eq!(format!("{:?}", doc.cinematic_track), before);
        assert!(r.findings.is_empty(), "{:#?}", r.findings);
        assert!(r.coverage.complete, "{:?}", r.coverage);
        let a = &r.coverage.actors_audited[0];
        assert_eq!(a.arms, vec![Limb::LeftArm, Limb::RightArm]);
        assert!(
            a.samples >= 400 && a.samples <= MAX_SAMPLES_PER_ACTOR,
            "{a:?}"
        );
        assert!(!a.probes.is_empty());
        assert!(!r.limitations.is_empty());
        // Deterministic.
        assert_eq!(r, audit(&doc, &mara()).unwrap());
    }

    #[test]
    fn motion_quality_flags_root_teleport_but_not_across_a_cut() {
        let jump = vec![
            key(0., 0., 0.),
            key(5., 0., 0.),
            key(5.02, 1., 0.),
            key(14., 1., 0.),
        ];
        let r = audit(&scene(jump.clone(), vec![], vec![]), &mara()).unwrap();
        let body: Vec<_> = r.findings.iter().filter(|f| f.group == "body").collect();
        assert_eq!(body.len(), 1, "{:#?}", r.findings);
        let f = body[0];
        assert_eq!(f.code, CODE_POP);
        assert_eq!(f.actor, "MaraA");
        assert!(f.start >= 4.9 && f.end <= 5.15, "{f:?}");
        assert!(f.evidence.peak_value >= 0.5, "{f:?}");
        assert!(f.evidence.peak_value >= f.evidence.threshold);
        assert!(!f.recommendation.is_empty());
        // Root motion does not leak into arm probes (they are measured in rig space).
        assert!(
            codes(&r, "left_arm").is_empty() && codes(&r, "right_arm").is_empty(),
            "{:#?}",
            r.findings
        );

        let cut = audit(&scene(jump, vec![], vec![5.01]), &mara()).unwrap();
        assert!(cut.findings.is_empty(), "{:#?}", cut.findings);
        assert_eq!(cut.coverage.cuts_excluded, vec![5.01]);
        assert!(cut.coverage.complete);
    }

    #[test]
    fn motion_quality_flags_yaw_snap() {
        let snap = vec![
            key(0., 0., 0.),
            key(5., 0., 0.),
            key(5.02, 0., 120.),
            key(14., 0., 120.),
        ];
        let r = audit(&scene(snap, vec![], vec![]), &mara()).unwrap();
        let f = r
            .findings
            .iter()
            .find(|f| f.code == CODE_SNAP && f.group == "body")
            .unwrap_or_else(|| panic!("{:#?}", r.findings));
        assert!(f.evidence.peak_value >= 90., "{f:?}");
        assert!(f.start >= 4.9 && f.end <= 5.15, "{f:?}");
        // The same turn eased over a second is not a snap.
        let eased = vec![
            key(0., 0., 0.),
            key(5., 0., 0.),
            key(6., 0., 120.),
            key(14., 0., 120.),
        ];
        let r = audit(&scene(eased, vec![], vec![]), &mara()).unwrap();
        assert!(r.findings.is_empty(), "{:#?}", r.findings);
    }

    #[test]
    fn motion_quality_flags_reach_weight_switch_but_not_a_faded_one() {
        let base = scene(idle(), vec![], vec![]);
        let chest = bone_at(&base, 6., "Chest");
        let front = [chest[0] - 0.15, chest[1], chest[2] + 0.35];
        let abrupt = vec![
            rk(6., front, 0.),
            rk(6.02, front, 1.),
            rk(9., front, 1.),
            rk(10., front, 0.),
        ];
        let r = audit(&scene(idle(), abrupt, vec![]), &mara()).unwrap();
        let arm: Vec<_> = r
            .findings
            .iter()
            .filter(|f| f.group == "right_arm")
            .collect();
        assert!(!arm.is_empty(), "{:#?}", r.findings);
        assert!(arm.iter().all(|f| f.limb == Some(Limb::RightArm)));
        assert!(
            arm.iter()
                .any(|f| f.code == CODE_POP && f.start >= 5.9 && f.start <= 6.15),
            "{arm:#?}"
        );
        assert!(codes(&r, "left_arm").is_empty(), "{:#?}", r.findings);
        let faded = vec![
            rk(6., front, 0.),
            rk(6.6, front, 1.),
            rk(9., front, 1.),
            rk(10., front, 0.),
        ];
        let r = audit(&scene(idle(), faded, vec![]), &mara()).unwrap();
        assert!(r.findings.is_empty(), "{:#?}", r.findings);
    }

    #[test]
    fn motion_quality_flags_sustained_folded_arm() {
        let base = scene(idle(), vec![], vec![]);
        let shoulder = bone_at(&base, 7., "UpperArm.R");
        let fold = vec![
            rk(5., shoulder, 0.),
            rk(6., shoulder, 1.),
            rk(9., shoulder, 1.),
            rk(10., shoulder, 0.),
        ];
        let r = audit(&scene(idle(), fold, vec![]), &mara()).unwrap();
        let f = r
            .findings
            .iter()
            .find(|f| f.code == CODE_JOINT && f.group == "right_arm")
            .unwrap_or_else(|| panic!("{:#?}", r.findings));
        assert!(f.end - f.start >= JOINT_MIN_SECONDS, "{f:?}");
        assert!(f.start >= 5. && f.end <= 10.1, "{f:?}");
    }

    #[test]
    fn motion_quality_validates_and_bounds_requests() {
        let doc = scene(idle(), vec![], vec![]);
        for bad in [
            MotionQualityRequest {
                step: 0.,
                ..Default::default()
            },
            MotionQualityRequest {
                step: 0.5,
                ..Default::default()
            },
            MotionQualityRequest {
                start: Some(5.),
                end: Some(4.),
                ..Default::default()
            },
            MotionQualityRequest {
                actors: vec!["A".into(), "A".into()],
                ..Default::default()
            },
        ] {
            assert!(audit(&doc, &bad).is_err(), "{bad:?}");
        }
        let ghost = MotionQualityRequest {
            actors: vec!["Ghost".into()],
            ..Default::default()
        };
        assert!(audit(&doc, &ghost).unwrap_err().contains("Ghost"));
        let late = MotionQualityRequest {
            end: Some(99.),
            ..Default::default()
        };
        assert!(audit(&doc, &late).is_err());
        let fine = MotionQualityRequest {
            step: 1. / 60.,
            ..mara()
        };
        let r = audit(&doc, &fine).unwrap();
        assert!(r.coverage.pose_evaluations <= MAX_POSE_EVALUATIONS);
        assert!(r.coverage.actors_audited[0].samples <= MAX_SAMPLES_PER_ACTOR);
    }
}
