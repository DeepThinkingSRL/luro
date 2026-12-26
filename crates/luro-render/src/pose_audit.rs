//! Opt-in, read-only posed limb intrusion audit (Cinema 26).
//!
//! For each selected actor the final drawn pose is sampled at fixed timeline times through
//! [`crate::attach::drawn_pose`], the same shared body pose the renderer, attachments,
//! storyboards and exports use (clip and crossfade, motion layers, footing and terrain, reach
//! IK with grasp, pen and contacts, face, secondary motion and strands). Rigs and retargeted
//! clips are loaded once per request and reused for every sample.
//!
//! The torso is approximated by two oriented ellipsoids built from rig landmarks: abdomen
//! (hips joint to chest joint) and chest (chest joint to neck joint), side axis across the
//! upper-arm roots. Their front-back and side semi-axes are measured once in bind space from
//! the vertices skinned mostly to those torso bones (90th percentile, shrunk to 85 % so the
//! core stays inside the body), then posed with the anchor bones every sample. An adjustable
//! `clothing_margin` grows the envelope for garments that are not part of the body mesh.
//! Forearm centre lines (from 40 % past the elbow to the wrist) and hand centre lines (wrist
//! to an estimated fingertip) are tested; upper arms, shoulders and elbows are not, so arms
//! hanging at the sides and shoulder connections are not reported. Depth is a conservative
//! lower bound of the distance to the envelope surface, `(1 - r) * min_semi_axis`, and
//! shallow or brief contacts below `min_depth` or `min_seconds` are ignored as grazing.
//! Rigs without the landmarks are reported as unsupported; nothing is mutated or written.
use crate::attach::{drawn_pose, MotionClips, RigCache};
use crate::skeleton::SkinnedAsset;
use glam::{Mat4, Vec3};
use luro_core::acting::Limb;
use luro_core::{LuroWorld, SceneDocument};
use serde::{Deserialize, Serialize};

/// Diagnostic code of a forearm or hand buried in the torso of its own actor.
pub const CODE: &str = "limb_torso_intrusion";
/// Actors audited per request.
pub const MAX_ACTORS: usize = 16;
/// Pose samples per actor; a finer step is coarsened and reported as partial coverage.
pub const MAX_SAMPLES_PER_ACTOR: usize = 1800;
/// Final drawn poses evaluated per request over all actors.
pub const MAX_POSE_EVALUATIONS: usize = 7200;
/// Findings listed per report.
pub const MAX_FINDINGS: usize = 64;

/// Options of the `pose_audit` input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoseAuditRequest {
    /// Actor entity names; empty means every actor and acting target of the track.
    #[serde(default)]
    pub actors: Vec<String>,
    /// First audited timeline second (default 0).
    #[serde(default)]
    pub start: Option<f32>,
    /// Last audited timeline second (default the track duration).
    #[serde(default)]
    pub end: Option<f32>,
    /// Seconds between pose samples, 1/60 to 2.
    #[serde(default = "default_step")]
    pub step: f32,
    /// Metres that clothing adds around the measured torso core, 0 to 0.15.
    #[serde(default)]
    pub clothing_margin: f32,
    /// Smallest reported depth inside the torso envelope, in metres (0.005 to 0.25).
    #[serde(default = "default_min_depth")]
    pub min_depth: f32,
    /// Shortest reported intrusion, in seconds (0 to 5).
    #[serde(default = "default_min_seconds")]
    pub min_seconds: f32,
}

fn default_step() -> f32 {
    1. / 15.
}
fn default_min_depth() -> f32 {
    0.04
}
fn default_min_seconds() -> f32 {
    0.2
}

impl Default for PoseAuditRequest {
    fn default() -> Self {
        Self {
            actors: Vec::new(),
            start: None,
            end: None,
            step: default_step(),
            clothing_margin: 0.,
            min_depth: default_min_depth(),
            min_seconds: default_min_seconds(),
        }
    }
}

impl PoseAuditRequest {
    /// Rejects out-of-range options; nothing is clamped silently.
    pub fn validate(&self) -> Result<(), String> {
        if self.actors.len() > MAX_ACTORS {
            return Err(format!("pose_audit accepts up to {MAX_ACTORS} actors"));
        }
        for (i, a) in self.actors.iter().enumerate() {
            if a.is_empty() || self.actors[..i].contains(a) {
                return Err(format!("pose_audit actor '{a}' is empty or repeated"));
            }
        }
        let finite = |v: Option<f32>| v.is_none_or(|v| v.is_finite() && v >= 0.);
        if !finite(self.start) || !finite(self.end) {
            return Err("pose_audit start and end must be non-negative seconds".into());
        }
        if let (Some(s), Some(e)) = (self.start, self.end) {
            if s >= e {
                return Err("pose_audit start must be before end".into());
            }
        }
        if !(1. / 60. - 1e-6..=2.).contains(&self.step) {
            return Err("pose_audit step must be between 1/60 and 2 seconds".into());
        }
        if !(0.0..=0.15).contains(&self.clothing_margin) {
            return Err("pose_audit clothing_margin must be 0 to 0.15 m".into());
        }
        if !(0.005..=0.25).contains(&self.min_depth) {
            return Err("pose_audit min_depth must be 0.005 to 0.25 m".into());
        }
        if !(0.0..=5.).contains(&self.min_seconds) {
            return Err("pose_audit min_seconds must be 0 to 5 s".into());
        }
        Ok(())
    }
}

/// One interval in which a forearm or hand stays inside its own torso envelope.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoseFinding {
    pub code: &'static str,
    pub severity: &'static str,
    pub actor: String,
    pub limb: Limb,
    pub segment: &'static str,
    pub region: &'static str,
    pub start: f32,
    pub end: f32,
    pub seconds: f32,
    pub peak_time: f32,
    pub peak_depth_m: f32,
    pub peak_point: [f32; 3],
    pub reach_weight: Option<f32>,
    pub suggestion: String,
}

/// A torso volume as it was measured for one actor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegionInfo {
    pub name: &'static str,
    pub anchor_bone: String,
    /// Lateral, vertical and front-back semi-axes in metres at the actor scale.
    pub half_extents_m: [f32; 3],
    /// True when any semi-axis comes from rig landmarks instead of skinned vertices: too few
    /// vertices were found, or the measured width was implausibly narrow and was floored.
    pub estimated: bool,
    /// Where the lateral semi-axis comes from: `skinned_vertices`, `landmark_proportions`
    /// (too few vertices) or `hip_joint_landmarks` (vertex width below the hip joints).
    pub lateral_basis: &'static str,
    /// Lateral semi-axis before any landmark floor, in metres at the actor scale.
    pub lateral_measured_m: f32,
}

/// What was audited for one actor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActorCoverage {
    pub actor: String,
    pub rig: String,
    pub samples: usize,
    pub arms: Vec<Limb>,
    pub regions: Vec<RegionInfo>,
}

/// An actor that could not be audited, with the reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoseSkip {
    pub actor: String,
    pub reason: String,
}

/// Coverage of a pose audit. `complete` is false when anything was skipped or capped.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct PoseCoverage {
    pub complete: bool,
    pub actors_audited: Vec<ActorCoverage>,
    pub skipped: Vec<PoseSkip>,
    pub partial: Vec<String>,
    pub pose_evaluations: usize,
}

/// Thresholds used by a report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thresholds {
    pub clothing_margin_m: f32,
    pub min_depth_m: f32,
    pub min_seconds: f32,
    pub severe_depth_m: f32,
    pub core_shrink: f32,
    pub extent_quantile: f32,
}

/// The `meta.pose_audit` report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoseAudit {
    pub interval: [f32; 2],
    pub step: f32,
    pub findings: Vec<PoseFinding>,
    pub coverage: PoseCoverage,
    pub thresholds: Thresholds,
    pub limitations: &'static str,
}

/// Depth at or above which a finding is an error rather than a warning, in metres.
pub const SEVERE_DEPTH: f32 = 0.08;
/// Lateral semi-axis measured from skinned vertices.
pub const LATERAL_VERTICES: &str = "skinned_vertices";
/// Lateral semi-axis from landmark proportions because too few vertices were found.
pub const LATERAL_LANDMARKS: &str = "landmark_proportions";
/// Lateral abdomen semi-axis raised to half the spacing of the hip joints (upper-leg roots).
/// Joint centres lie inside the body, so the waist surface is at least that wide; a narrower
/// vertex measurement comes from a sparse band (a seam or a central strip), not the body.
pub const LATERAL_HIP_JOINTS: &str = "hip_joint_landmarks";
const CORE_SHRINK: f32 = 0.85;
const EXTENT_QUANTILE: f32 = 0.9;
/// Vertical semi-axis as a multiple of half the landmark segment, so the abdomen and chest
/// volumes overlap at the chest joint instead of both tapering to nothing there.
const VERTICAL_OVERLAP: f32 = 1.25;
const MIN_BAND_VERTICES: usize = 24;
/// Forearm samples from the elbow (0) to the wrist (1); the elbow end is left out so a
/// tucked elbow against the ribs is not reported.
const FOREARM_POINTS: [f32; 4] = [0.4, 0.6, 0.8, 1.0];
/// Hand samples from the wrist (0) to the estimated fingertip (1).
const HAND_POINTS: [f32; 2] = [0.5, 1.0];

/// Limitations reported with every pose audit.
pub const LIMITATIONS: &str = "Advisory self-intrusion check of final drawn poses (clip, crossfade, motion layers, footing, reach IK, grasp, secondary and strands, as rendered) at fixed sample times. Each actor's forearm and hand centre lines are tested against two oriented ellipsoids of the same actor's torso (abdomen: hips to chest joints; chest: chest to neck joints) posed with those bones. Semi-axes come from bind-pose vertices skinned mostly to the torso bones (90th percentile shrunk to 85 %) plus clothing_margin; rigs with too few such vertices use landmark proportions and are marked estimated, and an abdomen narrower than half its hip joint spacing (a sparse or seam-only waist band) is raised to that spacing and labelled hip_joint_landmarks. Depth is a conservative lower bound of the distance to the envelope surface. Upper arms, shoulders, elbows, legs, neck and head, other actors, props, attachments and morphs are not tested; separate garment meshes count only through clothing_margin. Hands resting on the surface stay below min_depth by design, and intrusions shorter than the sample step can be missed. Rigs without hips, chest and neck bones or arm chains are listed as unsupported.";

/// One posed torso volume: rig space to the unit-free ellipsoid frame via its anchor bone.
struct Region {
    name: &'static str,
    anchor: usize,
    /// Inverse ellipsoid frame times the anchor's bind global (applied after the inverse posed
    /// anchor global).
    to_local: Mat4,
    axes: Vec3,
    estimated: bool,
    lateral_basis: &'static str,
    /// Lateral semi-axis before any landmark floor, in rig units.
    lateral_measured: f32,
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

/// Bones from `from` up the parent chain to `to`, inclusive; `None` when `to` is no ancestor.
fn ancestry(rig: &SkinnedAsset, from: usize, to: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    let mut cur = Some(from);
    while let Some(i) = cur {
        if out.len() > rig.bones.len() {
            return None;
        }
        out.push(i);
        if i == to {
            return Some(out);
        }
        cur = rig.bones[i].parent;
    }
    None
}

fn quantile(values: &mut [f32], q: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * q).round() as usize]
}

fn dominant(rig: &SkinnedAsset, v: usize) -> Option<usize> {
    let sv = &rig.vertices[v];
    let best = (0..4).max_by(|&a, &b| sv.weights[a].total_cmp(&sv.weights[b]))?;
    (sv.weights[best] > 0.).then_some(sv.joints[best] as usize)
}

#[allow(clippy::too_many_arguments)]
fn region(
    rig: &SkinnedAsset,
    name: &'static str,
    bottom: Vec3,
    top: Vec3,
    anchor: usize,
    bones: &[usize],
    lateral: Vec3,
    span: f32,
    lateral_floor: Option<f32>,
) -> Result<Region, String> {
    let axis = top - bottom;
    let len = axis.length();
    if !(len.is_finite() && len > 1e-4) {
        return Err(format!("degenerate {name} landmarks"));
    }
    let up = axis / len;
    let side = (lateral - up * lateral.dot(up))
        .try_normalize()
        .unwrap_or_else(|| up.any_orthonormal_vector());
    let forward = side.cross(up);
    let center = (bottom + top) * 0.5;
    let frame = Mat4::from_cols(
        side.extend(0.),
        up.extend(0.),
        forward.extend(0.),
        center.extend(1.),
    );
    let inverse = frame.inverse();
    let half = len * 0.5;
    let (mut xs, mut zs) = (Vec::new(), Vec::new());
    for v in 0..rig.vertices.len() {
        if !dominant(rig, v).is_some_and(|j| bones.contains(&j)) {
            continue;
        }
        let l = inverse.transform_point3(Vec3::from_array(rig.vertices[v].base.position));
        if l.y.abs() <= half && l.is_finite() {
            xs.push(l.x.abs());
            zs.push(l.z.abs());
        }
    }
    let estimated = xs.len() < MIN_BAND_VERTICES;
    let (x, z) = if estimated {
        (0.3 * span, 0.2 * span)
    } else {
        (
            quantile(&mut xs, EXTENT_QUANTILE) * CORE_SHRINK,
            quantile(&mut zs, EXTENT_QUANTILE) * CORE_SHRINK,
        )
    };
    let lateral_measured = x;
    let (x, lateral_basis, estimated) = match lateral_floor {
        _ if estimated => (x, LATERAL_LANDMARKS, true),
        Some(floor) if floor.is_finite() && x < floor => (floor, LATERAL_HIP_JOINTS, true),
        _ => (x, LATERAL_VERTICES, false),
    };
    let axes = Vec3::new(x, half * VERTICAL_OVERLAP, z);
    if !axes.is_finite() || axes.min_element() < 1e-3 {
        return Err(format!("could not size the {name} volume"));
    }
    Ok(Region {
        name,
        anchor,
        to_local: inverse * bind(rig, anchor),
        axes,
        estimated,
        lateral_basis,
        lateral_measured,
    })
}

/// Abdomen and chest volumes of a rig, or why the rig is unsupported.
fn measure(rig: &SkinnedAsset) -> Result<Vec<Region>, String> {
    let hips = find(rig, &["hips", "pelvis"]).ok_or("no hips or pelvis bone")?;
    let chest = find(
        rig,
        &[
            "chest",
            "upperchest",
            "spine2",
            "spine_02",
            "spine02",
            "spine_03",
        ],
    )
    .ok_or("no chest bone (Chest, UpperChest or Spine2)")?;
    let neck = find(rig, &["neck", "neck_01", "neck1"]).ok_or("no neck bone")?;
    let down = ancestry(rig, chest, hips).ok_or("the chest bone is not below the hips")?;
    let up = ancestry(rig, neck, chest).ok_or("the neck bone is not below the chest")?;
    if down.len() < 2 || up.len() < 2 {
        return Err("hips, chest and neck must be distinct bones".into());
    }
    let p = |i: usize| bind(rig, i).w_axis.truncate();
    let (lateral, span) = match (rig.chain(Limb::LeftArm), rig.chain(Limb::RightArm)) {
        (Some(l), Some(r)) => (p(l[0]) - p(r[0]), (p(l[0]) - p(r[0])).length()),
        _ => (Vec3::X, 2. * (p(neck) - p(hips)).length() * 0.6),
    };
    // Half the hip joint spacing: a lower bound of the waist half-width, used only when the
    // vertex measurement falls below it. Rigs without both leg chains get no floor.
    let hip_floor = match (rig.chain(Limb::LeftLeg), rig.chain(Limb::RightLeg)) {
        (Some(l), Some(r)) => Some((p(l[0]) - p(r[0])).length() * 0.5),
        _ => None,
    };
    Ok(vec![
        region(
            rig,
            "abdomen",
            p(hips),
            p(chest),
            down[1],
            &down[1..],
            lateral,
            span,
            hip_floor,
        )?,
        region(
            rig,
            "chest",
            p(chest),
            p(neck),
            chest,
            &up[1..],
            lateral,
            span,
            None,
        )?,
    ])
}

/// Forearm and hand centre-line points of an arm in rig space.
fn arm_points(rig: &SkinnedAsset, pose: &[Mat4], chain: [usize; 3]) -> Vec<(&'static str, Vec3)> {
    let at = |i: usize| (pose[i] * bind(rig, i)).w_axis.truncate();
    let (elbow, wrist) = (at(chain[1]), at(chain[2]));
    let children: Vec<Vec3> = (0..rig.bones.len())
        .filter(|&i| rig.bones[i].parent == Some(chain[2]))
        .map(at)
        .collect();
    let tip = if children.is_empty() {
        wrist + (wrist - elbow) * 0.35
    } else {
        let mean = children.iter().copied().sum::<Vec3>() / children.len() as f32;
        wrist + (mean - wrist) * 1.5
    };
    let mut out: Vec<(&'static str, Vec3)> = FOREARM_POINTS
        .iter()
        .map(|&u| ("forearm", elbow.lerp(wrist, u)))
        .collect();
    out.extend(HAND_POINTS.iter().map(|&u| ("hand", wrist.lerp(tip, u))));
    out
}

struct Episode {
    start: f32,
    last: f32,
    samples: usize,
    depth: f32,
    time: f32,
    point: Vec3,
    segment: &'static str,
    region: &'static str,
}

fn limb_name(limb: Limb) -> &'static str {
    match limb {
        Limb::LeftArm => "left arm",
        Limb::RightArm => "right arm",
        Limb::LeftLeg => "left leg",
        Limb::RightLeg => "right leg",
    }
}

/// Audits the final drawn poses of the selected actors. Never mutates `doc`.
pub fn audit(doc: &SceneDocument, req: &PoseAuditRequest) -> Result<PoseAudit, String> {
    req.validate()?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("pose_audit needs a cinematic track")?;
    let duration = track.duration();
    let start = req.start.unwrap_or(0.);
    let end = req.end.unwrap_or(duration);
    if end > duration + 1e-4 || start >= end {
        return Err(format!(
            "pose_audit interval {start}-{end} s must lie inside the track (0-{duration} s)"
        ));
    }
    let end = end.min(duration);
    let mut coverage = PoseCoverage::default();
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
                return Err(format!("pose_audit actor {a} is not a scene entity"));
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
    let world = LuroWorld::from_scene(doc);
    let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
    let mut findings = Vec::new();
    for actor in &actors {
        let Some((uri, model, pose)) = drawn_pose(&world, times[0], &mut cache, &mut clips, actor)
        else {
            coverage.skipped.push(PoseSkip {
                actor: actor.clone(),
                reason: "no loadable skinned rig drawn in an animated pose".into(),
            });
            continue;
        };
        coverage.pose_evaluations += 1;
        let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()).cloned() else {
            continue;
        };
        let regions = match measure(&rig) {
            Ok(r) => r,
            Err(why) => {
                coverage.skipped.push(PoseSkip {
                    actor: actor.clone(),
                    reason: format!("unsupported rig {uri}: {why}"),
                });
                continue;
            }
        };
        let mut arms = Vec::new();
        for limb in [Limb::LeftArm, Limb::RightArm] {
            match rig.chain(limb) {
                Some(c) => arms.push((limb, c)),
                None => coverage.partial.push(format!(
                    "{actor}: rig {uri} has no connected {} bones",
                    limb_name(limb)
                )),
            }
        }
        if arms.is_empty() {
            coverage.skipped.push(PoseSkip {
                actor: actor.clone(),
                reason: format!("unsupported rig {uri}: no arm chains"),
            });
            continue;
        }
        let acting = track.acting_for(actor);
        let mut open: Vec<Option<Episode>> = arms.iter().map(|_| None).collect();
        let mut first = Some((model, pose));
        let mut samples = 0;
        let mut scale_seen = 1f32;
        let close = |ep: Episode, limb: Limb, findings: &mut Vec<PoseFinding>| {
            if (ep.samples as f32) * step + 1e-4 < req.min_seconds {
                return;
            }
            let reach_weight = acting
                .and_then(|a| a.reach(limb, ep.time))
                .map(|s| s.weight);
            let suggestion = if reach_weight.is_some_and(|w| w > 0.05) {
                format!(
                    "Fade the {} reach weight to 0 over this interval, or move its target out in front of the torso (outside the coat) and set an elbow pole",
                    limb_name(limb)
                )
            } else {
                format!(
                    "The clip, motion layer or grasp drives the {} through the torso here; adjust it or add a reach key that holds the hand outside the body",
                    limb_name(limb)
                )
            };
            findings.push(PoseFinding {
                code: CODE,
                severity: if ep.depth >= SEVERE_DEPTH {
                    "error"
                } else {
                    "warning"
                },
                actor: actor.clone(),
                limb,
                segment: ep.segment,
                region: ep.region,
                start: ep.start,
                end: ep.last,
                seconds: ep.samples as f32 * step,
                peak_time: ep.time,
                peak_depth_m: ep.depth,
                peak_point: ep.point.to_array(),
                reach_weight,
                suggestion,
            });
        };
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
            samples += 1;
            let s = model.to_scale_rotation_translation().0.abs();
            let scale = ((s.x + s.y + s.z) / 3.).max(1e-6);
            scale_seen = scale;
            let margin = req.clothing_margin / scale;
            let locals: Vec<Mat4> = regions
                .iter()
                .map(|r| r.to_local * (pose[r.anchor] * bind(&rig, r.anchor)).inverse())
                .collect();
            for (a, (limb, chain)) in arms.iter().enumerate() {
                let mut best: Option<(f32, &'static str, &'static str, Vec3)> = None;
                for (segment, q) in arm_points(&rig, &pose, *chain) {
                    for (r, local) in regions.iter().zip(&locals) {
                        let axes = r.axes + Vec3::splat(margin);
                        let radius = (local.transform_point3(q) / axes).length();
                        if !(radius < 1.) {
                            continue;
                        }
                        let depth = (1. - radius) * axes.min_element() * scale;
                        if best.is_none_or(|b| depth > b.0) {
                            best = Some((depth, segment, r.name, q));
                        }
                    }
                }
                match best.filter(|b| b.0 >= req.min_depth) {
                    Some((depth, segment, region, q)) => {
                        let ep = open[a].get_or_insert(Episode {
                            start: t,
                            last: t,
                            samples: 0,
                            depth: 0.,
                            time: t,
                            point: Vec3::ZERO,
                            segment,
                            region,
                        });
                        ep.last = t;
                        ep.samples += 1;
                        if depth > ep.depth {
                            ep.depth = depth;
                            ep.time = t;
                            ep.point = model.transform_point3(q);
                            ep.segment = segment;
                            ep.region = region;
                        }
                    }
                    None => {
                        if let Some(ep) = open[a].take() {
                            close(ep, *limb, &mut findings);
                        }
                    }
                }
            }
        }
        for (a, (limb, _)) in arms.iter().enumerate() {
            if let Some(ep) = open[a].take() {
                close(ep, *limb, &mut findings);
            }
        }
        coverage.actors_audited.push(ActorCoverage {
            actor: actor.clone(),
            rig: uri.clone(),
            samples,
            arms: arms.iter().map(|(l, _)| *l).collect(),
            regions: regions
                .iter()
                .map(|r| RegionInfo {
                    name: r.name,
                    anchor_bone: rig.bones[r.anchor].name.clone(),
                    half_extents_m: (r.axes * scale_seen).to_array(),
                    estimated: r.estimated,
                    lateral_basis: r.lateral_basis,
                    lateral_measured_m: r.lateral_measured * scale_seen,
                })
                .collect(),
        });
    }
    if findings.len() > MAX_FINDINGS {
        coverage.partial.push(format!(
            "{} findings, only the first {MAX_FINDINGS} are listed",
            findings.len()
        ));
        findings.truncate(MAX_FINDINGS);
    }
    coverage.complete = coverage.skipped.is_empty() && coverage.partial.is_empty();
    Ok(PoseAudit {
        interval: [start, end],
        step,
        findings,
        coverage,
        thresholds: Thresholds {
            clothing_margin_m: req.clothing_margin,
            min_depth_m: req.min_depth,
            min_seconds: req.min_seconds,
            severe_depth_m: SEVERE_DEPTH,
            core_shrink: CORE_SHRINK,
            extent_quantile: EXTENT_QUANTILE,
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

    fn key(time: f32, x: f32, clip: &str) -> ActorKey {
        ActorKey {
            time,
            position: [x, 0.85, 0.],
            yaw: 0.,
            clip: clip.into(),
            speed: 1.,
            ease: false,
        }
    }

    /// MaraA idles at the origin for 14 s; a static PropBox is a second, unrigged actor.
    fn scene(reach: Vec<ReachKey>) -> SceneDocument {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut mara = EntityBlueprint::new("MaraA");
        mara.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(mara);
        let mut cube = EntityBlueprint::new("PropBox");
        cube.mesh = Some(MeshComponent::primitive("builtin://cube", [1.; 4]));
        doc.entities.push(cube);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = 14.;
        t.cuts.clear();
        t.effects.clear();
        t.actors = vec![
            ActorTrack {
                target: "MaraA".into(),
                keys: vec![key(0., 0., "Idle"), key(14., 0., "Idle")],
            },
            ActorTrack {
                target: "PropBox".into(),
                keys: vec![key(0., 2., "")],
            },
        ];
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

    /// A point left of the sternum (actor left is +X in rig space), inside the coat: where
    /// the old take forced the right wrist. Measured from the drawn pose, not hard-coded.
    fn buried_target(doc: &SceneDocument, t: f32) -> [f32; 3] {
        let world = LuroWorld::from_scene(doc);
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        let (uri, model, pose) = drawn_pose(&world, t, &mut cache, &mut clips, "MaraA").unwrap();
        let rig = cache[&uri].as_ref().unwrap();
        let at = |name: &str| {
            let i = rig.bones.iter().position(|b| b.name == name).unwrap();
            (pose[i] * rig.bones[i].inverse_bind_matrix.inverse())
                .w_axis
                .truncate()
        };
        let p = at("Chest").lerp(at("Neck"), 0.35) + Vec3::X * 0.04;
        model.transform_point3(p).to_array()
    }

    fn reach(target: [f32; 3], weights: [f32; 4]) -> Vec<ReachKey> {
        [8.5, 9.0, 12.0, 12.5]
            .into_iter()
            .zip(weights)
            .map(|(time, weight)| ReachKey {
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
            })
            .collect()
    }

    fn only_mara() -> PoseAuditRequest {
        PoseAuditRequest {
            actors: vec!["MaraA".into()],
            start: Some(8.),
            end: Some(13.),
            ..Default::default()
        }
    }

    #[test]
    fn pose_audit_finds_right_wrist_buried_in_coat_and_clears_faded_reach() {
        let target = buried_target(&scene(vec![]), 10.5);
        let old = scene(reach(target, [0., 1., 1., 0.]));
        crate::movie::validate(&old).unwrap();
        let r = audit(&old, &only_mara()).unwrap();
        assert_eq!(r.interval, [8., 13.]);
        let right: Vec<_> = r
            .findings
            .iter()
            .filter(|f| f.actor == "MaraA" && f.limb == Limb::RightArm)
            .collect();
        assert_eq!(right.len(), 1, "{:#?}", r.findings);
        let f = right[0];
        assert_eq!(f.code, CODE);
        assert!(f.start <= 9.3 && f.end >= 11.7 && f.end <= 12.6, "{f:?}");
        assert!((9.0..=12.0).contains(&f.peak_time), "{f:?}");
        assert!(f.peak_depth_m >= only_mara().min_depth, "{f:?}");
        assert!(["chest", "abdomen"].contains(&f.region), "{f:?}");
        assert!(["forearm", "hand"].contains(&f.segment), "{f:?}");
        assert!(f.reach_weight.is_some_and(|w| w > 0.5), "{f:?}");
        assert!(!f.suggestion.is_empty());
        assert!(r.findings.iter().all(|f| f.limb == Limb::RightArm));
        assert!(r.coverage.complete, "{:?}", r.coverage);
        assert_eq!(r.coverage.actors_audited.len(), 1);
        assert!(r.coverage.actors_audited[0].samples >= 60);
        assert!(!r.limitations.is_empty());

        // The corrected take fades the reach out over the same interval.
        let fixed = scene(reach(target, [0.; 4]));
        let r = audit(&fixed, &only_mara()).unwrap();
        assert!(r.findings.is_empty(), "{:#?}", r.findings);
        assert!(r.coverage.complete);
    }

    /// builtin://mara with every abdomen-band vertex off the central strip removed, the shape
    /// of a rig whose waist band is only a sparse seam: the measured width collapses.
    fn narrow_waist_rig() -> SkinnedAsset {
        let mut rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let y = |rig: &SkinnedAsset, n: &str| {
            let i = rig.bones.iter().position(|b| b.name == n).unwrap();
            bind(rig, i).w_axis.y
        };
        let (lo, hi) = (y(&rig, "Hips"), y(&rig, "Chest"));
        rig.vertices.retain(|v| {
            let p = v.base.position;
            !(p[1] > lo && p[1] < hi && p[0].abs() > 0.02)
        });
        rig
    }

    #[test]
    fn pose_audit_floors_implausibly_narrow_abdomen_at_hip_joints() {
        let mara = SkinnedAsset::load_character("builtin://mara").unwrap();
        let legs = |rig: &SkinnedAsset| {
            let p = |c: [usize; 3]| bind(rig, c[0]).w_axis.truncate();
            (p(rig.chain(Limb::LeftLeg).unwrap()) - p(rig.chain(Limb::RightLeg).unwrap())).length() * 0.5
        };
        let hip_half = legs(&mara);
        let normal = measure(&mara).unwrap();
        assert_eq!(normal[0].name, "abdomen");
        // A well-sampled waist is measured from vertices and left alone.
        assert_eq!(normal[0].lateral_basis, LATERAL_VERTICES);
        assert!(!normal[0].estimated);
        assert!(normal[0].axes.x > hip_half, "{:?}", normal[0].axes);
        assert_eq!(normal[1].lateral_basis, LATERAL_VERTICES);

        let narrow = narrow_waist_rig();
        let r = measure(&narrow).unwrap();
        let abdomen = &r[0];
        assert!(abdomen.lateral_measured < 0.05, "measured {}", abdomen.lateral_measured);
        assert_eq!(abdomen.lateral_basis, LATERAL_HIP_JOINTS);
        assert!(abdomen.estimated, "a floored width must be labelled as estimated");
        assert!((abdomen.axes.x - hip_half).abs() < 1e-4, "{:?} vs {hip_half}", abdomen.axes);
        // Only the lateral semi-axis changes; depth, height and the chest stay measured.
        assert!(abdomen.axes.z > 0.05 && abdomen.axes.z < 0.15, "{:?}", abdomen.axes);
        assert_eq!(r[1].axes, normal[1].axes);
        assert_eq!(r[1].lateral_basis, LATERAL_VERTICES);

        // The report labels the basis of every lateral semi-axis.
        let rep = audit(&scene(vec![]), &only_mara()).unwrap();
        let regions = &rep.coverage.actors_audited[0].regions;
        assert!(regions.iter().all(|g| g.lateral_basis == LATERAL_VERTICES && g.lateral_measured_m > 0.));
    }

    #[test]
    fn pose_audit_ignores_idle_arms_and_reports_unsupported_rigs() {
        let doc = scene(vec![]);
        let before = format!("{:?}", doc.cinematic_track);
        let r = audit(&doc, &PoseAuditRequest::default()).unwrap();
        assert_eq!(format!("{:?}", doc.cinematic_track), before);
        assert!(
            r.findings.is_empty(),
            "arms at the sides: {:#?}",
            r.findings
        );
        assert_eq!(r.interval, [0., 14.]);
        let mara = &r.coverage.actors_audited;
        assert_eq!(mara.len(), 1, "{:?}", r.coverage);
        assert_eq!(mara[0].arms, vec![Limb::LeftArm, Limb::RightArm]);
        assert_eq!(mara[0].regions.len(), 2);
        assert!(mara[0].samples <= MAX_SAMPLES_PER_ACTOR);
        assert!(
            !r.coverage.complete,
            "an unsupported actor makes coverage partial"
        );
        assert!(r
            .coverage
            .skipped
            .iter()
            .any(|s| s.actor == "PropBox" && !s.reason.is_empty()));

        let ghost = PoseAuditRequest {
            actors: vec!["Ghost".into()],
            ..Default::default()
        };
        assert!(audit(&doc, &ghost).unwrap_err().contains("Ghost"));
        let bad = PoseAuditRequest {
            step: 0.,
            ..Default::default()
        };
        assert!(audit(&doc, &bad).is_err());
        let fine = PoseAuditRequest {
            actors: vec!["MaraA".into()],
            step: 1. / 60.,
            ..Default::default()
        };
        let r = audit(&doc, &fine).unwrap();
        assert!(r.coverage.pose_evaluations <= MAX_POSE_EVALUATIONS);
        assert!(r.coverage.actors_audited[0].samples <= MAX_SAMPLES_PER_ACTOR);
    }
}
