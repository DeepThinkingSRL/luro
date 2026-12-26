//! Opt-in preflight review before a video export (Cinema 27).
//!
//! One read-only report combines:
//! - `timeline`: a camera gap before the first key and shots shorter than
//!   [`MIN_SHOT_SECONDS`];
//! - `framing`: for explicitly selected subjects at bounded sample times, the final drawn head,
//!   chest and hips points are projected with the exact export camera of every output aspect
//!   ([`luro_render::movie::frame_camera`]: shot framing plus lens handheld) and tested for
//!   leaving the frame and for static scene occluders between the camera and the point;
//! - `motion`, `surface` and `pose`: the motion audit, surface audit and posed limb intrusion
//!   audit of the same scene;
//! - `motion_quality` (only when listed in `checks`): pops, angular snaps and implausible arm
//!   poses of the final drawn poses ([`luro_render::motion_quality`]).
//!
//! Findings carry a severity (`error`, `warning`, `info`). The status is `clean` only when no
//! warning or error was found and every requested check ran with complete coverage;
//! otherwise it is `issues` or `incomplete`. Nothing is rendered or written.
use glam::Vec3;
use luro_core::{CinematicTrack, GlobalTransform, LuroWorld, Name, SceneDocument};
use luro_render::attach::{bone_world, drawn_pose, MotionClips, RigCache};
use luro_render::movie::{frame_camera, Framing};
use luro_render::motion_quality::MotionQualityRequest;
use luro_render::pose_audit::PoseAuditRequest;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Subjects per preflight.
pub const MAX_SUBJECTS: usize = 8;
/// Explicit times per subject.
pub const MAX_SUBJECT_TIMES: usize = 64;
/// Sample times per subject; a finer step is coarsened and reported as partial coverage.
pub const MAX_SUBJECT_SAMPLES: usize = 120;
/// Shots shorter than this are reported as flash cuts.
pub const MIN_SHOT_SECONDS: f32 = 0.25;
const DEFAULT_STEP: f32 = 0.5;
const EYE_ABOVE_HEAD_JOINT: f32 = crate::visibility::EYE_ABOVE_HEAD_JOINT;

/// Limitations reported with every preflight.
pub const LIMITATIONS: &str = "Read-only review; nothing is rendered or written. Framing projects the final drawn head (eye level), chest and hips joints of each selected subject with the export camera (authored keys, cuts, auto/fit/native framing, lens handheld) for every output aspect; it does not measure silhouettes, limbs, props or depth of field. Occlusion tests the segment from the camera to each point against static builtin:// meshes only (exact boxes for builtin://cube, renderer triangles for other built-ins); other actors, worn attachments, project GLBs and terrain are not occluders, and static meshes that are not modelled are listed in coverage.partial. Subjects without a drawn rig use their root position as a single point. Samples are discrete; events between samples can be missed. The motion, surface and pose checks keep their own limitations, included under details.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Check {
    Timeline,
    Framing,
    Motion,
    Surface,
    Pose,
    /// Opt-in only: never part of the default checks.
    MotionQuality,
    /// Opt-in only: continuity across cuts (Cinema 39).
    Continuity,
    /// Opt-in only: lower-body gait audit (Cinema 46).
    Gait,
}

/// Checks run when `checks` is omitted.
const ALL_CHECKS: [Check; 5] = [
    Check::Timeline,
    Check::Framing,
    Check::Motion,
    Check::Surface,
    Check::Pose,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Part {
    /// Head, chest and hips; the head leaving the frame is a warning.
    #[default]
    Body,
    /// Head only.
    Head,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Subject {
    target: String,
    #[serde(default)]
    times: Vec<f32>,
    start: Option<f32>,
    end: Option<f32>,
    #[serde(default)]
    part: Part,
}

/// Options of a preflight request.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preflight {
    #[serde(default)]
    subjects: Vec<Subject>,
    step: Option<f32>,
    checks: Option<Vec<Check>>,
    pose: Option<PoseAuditRequest>,
    /// `true` or options for the `motion_quality` check; requires it in `checks`.
    #[serde(default, deserialize_with = "motion_quality_options")]
    motion_quality: Option<MotionQualityRequest>,
    /// Options for the `continuity` check; requires it in `checks`.
    #[serde(default)]
    continuity: Option<crate::continuity::Continuity>,
    /// Options for the `gait` check; requires it in `checks`.
    #[serde(default)]
    gait: Option<luro_render::gait_audit::GaitAuditRequest>,
}

fn motion_quality_options<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<MotionQualityRequest>, D::Error> {
    let v = Value::deserialize(d)?;
    crate::motion_quality::parse(Some(&v)).map_err(serde::de::Error::custom)
}

/// JSON schema of the preflight options (shared by `luro_direct_3d` and `luro_export_video`).
pub(crate) fn schema() -> Value {
    json!({"description":"Read-only preflight review. true uses defaults. subjects lists entities to check for framing and occlusion at explicit times or over start-end every step seconds (default 0.5, at most 120 samples each). checks defaults to all of timeline, framing, motion, surface, pose; motion_quality runs only when listed. pose passes pose_audit options; motion_quality (true or options, only with that check) passes motion_quality options. Status is clean only when every requested check ran completely and found no warning or error.",
        "oneOf":[{"type":"boolean"},{"type":"object","additionalProperties":false,"properties":{
            "subjects":{"type":"array","maxItems":MAX_SUBJECTS,"items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
                "target":{"type":"string"},"times":{"type":"array","maxItems":MAX_SUBJECT_TIMES,"items":{"type":"number","minimum":0}},
                "start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},"part":{"enum":["body","head"],"default":"body"}}}},
            "step":{"type":"number","minimum":0.05,"maximum":5,"default":DEFAULT_STEP},
            "checks":{"type":"array","minItems":1,"items":{"enum":["timeline","framing","motion","surface","pose","motion_quality","continuity","gait"]}},
            "gait":crate::gait_audit::schema()["oneOf"][1].clone(),
            "continuity":crate::continuity::schema()["oneOf"][1].clone(),
            "pose":crate::pose_audit::schema()["oneOf"][1].clone(),
            "motion_quality":crate::motion_quality::schema()}}]})
}

/// `None` when absent or false, the defaults for `true`, else the parsed object.
pub(crate) fn parse(value: Option<&Value>) -> Result<Option<Preflight>, String> {
    let p = match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => Preflight::default(),
        Some(o @ Value::Object(_)) => {
            serde_json::from_value(o.clone()).map_err(|e| format!("preflight: {e}"))?
        }
        Some(_) => return Err("preflight must be true, false or an options object".into()),
    };
    p.check()?;
    Ok(Some(p))
}

impl Preflight {
    fn check(&self) -> Result<(), String> {
        if self.subjects.len() > MAX_SUBJECTS {
            return Err(format!("preflight accepts up to {MAX_SUBJECTS} subjects"));
        }
        if self.step.is_some_and(|s| !(0.05..=5.).contains(&s)) {
            return Err("preflight step must be 0.05 to 5 seconds".into());
        }
        if self.checks.as_ref().is_some_and(|c| c.is_empty()) {
            return Err("preflight checks must list at least one check".into());
        }
        for s in &self.subjects {
            let ok = |v: f32| v.is_finite() && v >= 0.;
            if s.times.len() > MAX_SUBJECT_TIMES || s.times.iter().any(|t| !ok(*t)) {
                return Err(format!(
                    "preflight subject {} needs up to {MAX_SUBJECT_TIMES} non-negative times",
                    s.target
                ));
            }
            if !s.times.is_empty() && (s.start.is_some() || s.end.is_some()) {
                return Err(format!(
                    "preflight subject {}: use times or start/end, not both",
                    s.target
                ));
            }
            if s.start.is_some_and(|v| !ok(v)) || s.end.is_some_and(|v| !ok(v)) {
                return Err(format!(
                    "preflight subject {}: invalid start or end",
                    s.target
                ));
            }
        }
        if let Some(p) = &self.pose {
            p.validate()?;
        }
        if let Some(m) = &self.motion_quality {
            m.validate()?;
            if !self
                .checks
                .as_ref()
                .is_some_and(|c| c.contains(&Check::MotionQuality))
            {
                return Err(
                    "preflight motion_quality options need \"motion_quality\" in checks".into(),
                );
            }
        }
        if let Some(c) = &self.continuity {
            c.check()?;
            if !self
                .checks
                .as_ref()
                .is_some_and(|c| c.contains(&Check::Continuity))
            {
                return Err("preflight continuity options need \"continuity\" in checks".into());
            }
        }
        if let Some(g) = &self.gait {
            g.validate()?;
            if !self.checks.as_ref().is_some_and(|c| c.contains(&Check::Gait)) {
                return Err("preflight gait options need \"gait\" in checks".into());
            }
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn finding(
    source: &str,
    code: &str,
    severity: &str,
    subject: Option<String>,
    start: Option<f32>,
    end: Option<f32>,
    message: String,
    evidence: Value,
) -> Value {
    json!({"source":source,"code":code,"severity":severity,"subject":subject,"start":start,"end":end,"message":message,"evidence":evidence})
}

fn low(name: &str) -> String {
    name.rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

/// Named world points of a subject at `t` and whether they are only estimated from its root.
fn subject_points(
    world: &LuroWorld,
    track: &CinematicTrack,
    cache: &mut RigCache,
    clips: &mut MotionClips,
    target: &str,
    t: f32,
) -> Option<(Vec<(&'static str, Vec3)>, bool)> {
    if let Some((uri, model, pose)) = drawn_pose(world, t, cache, clips, target) {
        if let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()) {
            let joint = |names: &[&str]| {
                names
                    .iter()
                    .find_map(|n| rig.bones.iter().find(|b| low(&b.name) == *n))
                    .and_then(|b| bone_world(rig, Some(&pose), &b.name))
                    .map(|m| model.transform_point3(m.w_axis.truncate()))
            };
            if let Some(head) = joint(&["head"]) {
                let up = model.y_axis.truncate().length() * EYE_ABOVE_HEAD_JOINT;
                let mut points = vec![("head", head + Vec3::Y * up)];
                if let Some(c) = joint(&["chest", "upperchest", "spine2", "spine1", "spine"]) {
                    points.push(("chest", c));
                }
                if let Some(h) = joint(&["hips", "pelvis"]) {
                    points.push(("hips", h));
                }
                return Some((points, false));
            }
        }
    }
    let global = {
        let mut q = world.ecs.query::<(&Name, &GlobalTransform)>();
        q.iter()
            .find(|(_, (n, _))| n.0 == target)
            .map(|(_, (_, g))| g.0)?
    };
    let model = track
        .actors
        .iter()
        .find(|a| a.target == target)
        .and_then(|a| a.sample(t, global.to_scale_rotation_translation().0))
        .map_or(global, |s| s.model);
    Some((vec![("head", model.w_axis.truncate())], true))
}

fn sample_times(s: &Subject, duration: f32, step: f32, partial: &mut Vec<String>) -> Vec<f32> {
    if !s.times.is_empty() {
        let mut t = s.times.clone();
        t.sort_by(f32::total_cmp);
        t.dedup();
        return t;
    }
    let (a, b) = (
        s.start.unwrap_or(0.),
        s.end.unwrap_or(duration).min(duration),
    );
    let mut n = ((b - a) / step - 1e-4).ceil().max(0.) as usize + 1;
    let mut st = step;
    if n > MAX_SUBJECT_SAMPLES {
        n = MAX_SUBJECT_SAMPLES;
        st = (b - a) / (n - 1) as f32;
        partial.push(format!(
            "framing of {}: step raised from {step:.3} s to {st:.3} s ({MAX_SUBJECT_SAMPLES} samples)",
            s.target
        ));
    }
    (0..n)
        .map(|i| {
            if i + 1 == n && n > 1 {
                b
            } else {
                a + i as f32 * st
            }
        })
        .collect()
}

struct Span {
    code: &'static str,
    severity: &'static str,
    start: f32,
    last: f32,
    samples: usize,
    occluder: Option<String>,
}

/// Runs the requested checks on a validated timeline of `duration` seconds for outputs of the
/// given pixel `sizes`. Never mutates `doc` and never writes.
pub(crate) fn run(
    doc: &SceneDocument,
    duration: f32,
    sizes: &[(u32, u32)],
    framing: Framing,
    req: &Preflight,
) -> Result<Value, String> {
    req.check()?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("Preflight needs a cinematic track")?;
    for s in &req.subjects {
        if !doc.entities.iter().any(|e| e.name == s.target) {
            return Err(format!(
                "preflight subject {} is not a scene entity",
                s.target
            ));
        }
        let (a, b) = (s.start.unwrap_or(0.), s.end.unwrap_or(duration));
        if s.times.iter().any(|t| *t > duration + 1e-4) || a > b || b > duration + 1e-4 {
            return Err(format!(
                "preflight subject {}: times must lie inside the track (0-{duration} s)",
                s.target
            ));
        }
    }
    let mut checks: Vec<Check> = Vec::new();
    for c in req.checks.clone().unwrap_or_else(|| ALL_CHECKS.to_vec()) {
        if !checks.contains(&c) {
            checks.push(c);
        }
    }
    let step = req.step.unwrap_or(DEFAULT_STEP);
    let mut findings: Vec<Value> = Vec::new();
    let mut ran: Vec<Check> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let mut partial: Vec<String> = Vec::new();
    let mut details = serde_json::Map::new();
    let mut framing_samples = 0usize;
    for check in &checks {
        match check {
            Check::Timeline => {
                let first = track
                    .keyframes
                    .iter()
                    .map(|k| k.time)
                    .fold(f32::INFINITY, f32::min);
                if first > 1e-3 {
                    findings.push(finding("timeline", "timeline_gap", "warning", None, Some(0.), Some(first),
                        format!("No camera key before {first:.2} s; frames hold the first key until then. Add a key at 0 s."),
                        json!({"first_key":first})));
                }
                let mut bounds = vec![0f32];
                let mut cuts: Vec<f32> = track
                    .cuts
                    .iter()
                    .copied()
                    .filter(|c| *c > 0. && *c < duration)
                    .collect();
                cuts.sort_by(f32::total_cmp);
                cuts.dedup();
                bounds.extend(cuts);
                bounds.push(duration);
                for w in bounds.windows(2) {
                    if w[1] - w[0] < MIN_SHOT_SECONDS {
                        findings.push(finding("timeline", "short_shot", "warning", None, Some(w[0]), Some(w[1]),
                            format!("Shot of {:.3} s reads as a flash cut; keep shots at least {MIN_SHOT_SECONDS} s or remove the cut", w[1] - w[0]),
                            json!({"seconds":w[1] - w[0]})));
                    }
                }
                details.insert(
                    "timeline".into(),
                    json!({"shots":bounds.windows(2).map(|w| [w[0], w[1]]).collect::<Vec<_>>()}),
                );
                ran.push(*check);
            }
            Check::Framing => {
                if req.subjects.is_empty() {
                    skipped.push(json!({"check":"framing","reason":"no subjects selected; list preflight.subjects with times to check framing and occlusion"}));
                    continue;
                }
                let geometry = crate::visibility::static_occluders(doc, &track.actors);
                if !geometry.ignored.is_empty() {
                    partial.push(format!(
                        "occlusion ignores {} static meshes: {}",
                        geometry.ignored.len(),
                        geometry
                            .ignored
                            .iter()
                            .take(8)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join("; ")
                    ));
                }
                let world = LuroWorld::from_scene(doc);
                let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
                for subject in &req.subjects {
                    let times = sample_times(subject, duration, step, &mut partial);
                    let mut open: Vec<Option<Span>> = sizes.iter().map(|_| None).collect();
                    let mut estimated = false;
                    let flush = |span: Span, size: (u32, u32), findings: &mut Vec<Value>| {
                        let label = if size.0 >= size.1 {
                            "horizontal"
                        } else {
                            "vertical"
                        };
                        let message = match span.code {
                            "subject_out_of_frame" => {
                                format!("{} is out of the {label} frame", subject.target)
                            }
                            "head_out_of_frame" => format!(
                                "The head of {} is cut off in the {label} frame",
                                subject.target
                            ),
                            "subject_occluded" => format!(
                                "{} is hidden behind {} in the {label} frame",
                                subject.target,
                                span.occluder.as_deref().unwrap_or("scene geometry")
                            ),
                            _ => format!(
                                "The face of {} is hidden behind {} in the {label} frame",
                                subject.target,
                                span.occluder.as_deref().unwrap_or("scene geometry")
                            ),
                        };
                        findings.push(finding("framing", span.code, span.severity, Some(subject.target.clone()), Some(span.start), Some(span.last), message,
                            json!({"aspect":label,"width":size.0,"height":size.1,"framing":framing,"samples":span.samples,"occluder":span.occluder})));
                    };
                    for &t in &times {
                        let Some((points, approx)) = subject_points(
                            &world,
                            track,
                            &mut cache,
                            &mut clips,
                            &subject.target,
                            t,
                        ) else {
                            partial.push(format!(
                                "framing of {}: no position at {t:.2} s",
                                subject.target
                            ));
                            continue;
                        };
                        estimated |= approx;
                        let points: Vec<_> = if subject.part == Part::Head {
                            points.into_iter().take(1).collect()
                        } else {
                            points
                        };
                        framing_samples += 1;
                        for (si, &(w, h)) in sizes.iter().enumerate() {
                            let cam = frame_camera(track, t, w as f32 / h as f32, framing)?;
                            let vp = cam.view_projection();
                            let states: Vec<(bool, Option<String>)> = points
                                .iter()
                                .map(|(_, p)| {
                                    let c = vp * p.extend(1.);
                                    let inside =
                                        c.w > cam.near && c.x.abs() <= c.w && c.y.abs() <= c.w;
                                    let blocker = inside
                                        .then(|| {
                                            geometry
                                                .obstruction(cam.position, *p)
                                                .map(str::to_owned)
                                        })
                                        .flatten();
                                    (inside, blocker)
                                })
                                .collect();
                            let head = &states[0];
                            let verdict: Option<(&'static str, &'static str, Option<String>)> =
                                if !states.iter().any(|s| s.0) {
                                    Some(("subject_out_of_frame", "error", None))
                                } else if subject.part == Part::Body && states.len() > 1 && !head.0
                                {
                                    Some(("head_out_of_frame", "warning", None))
                                } else if !states.iter().any(|s| s.0 && s.1.is_none()) {
                                    let by = states.iter().find_map(|s| s.1.clone());
                                    Some(("subject_occluded", "error", by))
                                } else if head.0 && head.1.is_some() {
                                    Some(("head_occluded", "warning", head.1.clone()))
                                } else {
                                    None
                                };
                            match verdict {
                                Some((code, _, occluder))
                                    if open[si].as_ref().is_some_and(|s| {
                                        s.code == code && s.occluder == occluder
                                    }) =>
                                {
                                    if let Some(s) = open[si].as_mut() {
                                        s.last = t;
                                        s.samples += 1;
                                    }
                                }
                                Some((code, severity, occluder)) => {
                                    if let Some(s) = open[si].take() {
                                        flush(s, (w, h), &mut findings);
                                    }
                                    open[si] = Some(Span {
                                        code,
                                        severity,
                                        start: t,
                                        last: t,
                                        samples: 1,
                                        occluder,
                                    });
                                }
                                None => {
                                    if let Some(s) = open[si].take() {
                                        flush(s, (w, h), &mut findings);
                                    }
                                }
                            }
                        }
                    }
                    for (si, &size) in sizes.iter().enumerate() {
                        if let Some(s) = open[si].take() {
                            flush(s, size, &mut findings);
                        }
                    }
                    if estimated {
                        partial.push(format!(
                            "framing of {}: no drawn rig, tested its root position only",
                            subject.target
                        ));
                    }
                }
                ran.push(*check);
            }
            Check::Motion => {
                let r = crate::motion_audit::report(doc, duration);
                for f in r["findings"].as_array().into_iter().flatten() {
                    findings.push(finding(
                        "motion_audit",
                        f["code"].as_str().unwrap_or("motion"),
                        "warning",
                        f["target"].as_str().map(str::to_owned),
                        f["start"].as_f64().map(|v| v as f32),
                        f["end"].as_f64().map(|v| v as f32),
                        f["suggestion"].as_str().unwrap_or_default().to_owned(),
                        json!({"limb":f["limb"],"evidence":f["evidence"]}),
                    ));
                }
                details.insert("motion_audit".into(), r);
                ran.push(*check);
            }
            Check::Surface => {
                let r = crate::surface_audit::report(doc);
                for f in r["findings"].as_array().into_iter().flatten() {
                    let entities: Vec<&str> = f["entities"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| e.as_str())
                        .collect();
                    findings.push(finding("surface_audit", f["code"].as_str().unwrap_or("surface"), "warning",
                        Some(entities.join(", ")), None, None,
                        format!("{} {}", f["reason"].as_str().unwrap_or_default(), f["suggestion"].as_str().unwrap_or_default()).trim().to_owned(),
                        json!({"mesh_uri":f["mesh_uri"],"materials":f["materials"],"overlap_area":f["overlap_area"]})));
                }
                if r["coverage"]["complete"] != json!(true) {
                    let mut why: Vec<String> = r["coverage"]["partial"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect();
                    why.extend(
                        r["coverage"]["assets_skipped"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(|s| {
                                format!(
                                    "{}: {}",
                                    s["mesh_uri"].as_str().unwrap_or("?"),
                                    s["reason"].as_str().unwrap_or("?")
                                )
                            }),
                    );
                    partial.push(format!(
                        "surface_audit coverage is partial: {}",
                        why.join("; ")
                    ));
                }
                details.insert("surface_audit".into(), r);
                ran.push(*check);
            }
            Check::Pose => {
                let options = req.pose.clone().unwrap_or_default();
                let r = luro_render::pose_audit::audit(doc, &options)?;
                for f in &r.findings {
                    findings.push(finding("pose_audit", f.code, f.severity, Some(f.actor.clone()), Some(f.start), Some(f.end),
                        f.suggestion.clone(),
                        json!({"limb":f.limb,"segment":f.segment,"region":f.region,"peak_time":f.peak_time,"peak_depth_m":f.peak_depth_m,"reach_weight":f.reach_weight})));
                }
                if !r.coverage.complete {
                    let mut why: Vec<String> = r
                        .coverage
                        .skipped
                        .iter()
                        .map(|s| format!("{}: {}", s.actor, s.reason))
                        .collect();
                    why.extend(r.coverage.partial.iter().cloned());
                    partial.push(format!(
                        "pose_audit coverage is partial: {}",
                        why.join("; ")
                    ));
                }
                details.insert(
                    "pose_audit".into(),
                    serde_json::to_value(&r).map_err(|e| e.to_string())?,
                );
                ran.push(*check);
            }
            Check::Gait => {
                let options = req.gait.clone().unwrap_or_default();
                let r = luro_render::gait_audit::audit(doc, &options)?;
                for f in &r.findings {
                    findings.push(finding("gait_audit", f.code, f.severity, Some(f.actor.clone()), Some(f.start), Some(f.end),
                        f.detail.clone(),
                        json!({"side":f.side,"peak_time":f.peak_time,"peak_m":f.peak_m,"phase":f.phase,"class":f.class,"evidence":f.evidence,"estimate":f.estimate})));
                }
                if !r.coverage.complete {
                    let mut why: Vec<String> = r
                        .coverage
                        .skipped
                        .iter()
                        .map(|s| format!("{}: {}", s.actor, s.reason))
                        .collect();
                    why.extend(r.coverage.partial.iter().cloned());
                    partial.push(format!("gait_audit coverage is partial: {}", why.join("; ")));
                }
                details.insert(
                    "gait_audit".into(),
                    serde_json::to_value(&r).map_err(|e| e.to_string())?,
                );
                ran.push(*check);
            }
            Check::Continuity => {
                let options = req.continuity.clone().unwrap_or_default();
                let r = crate::continuity::audit(doc, duration, sizes, framing, &options, None)?;
                for f in r["findings"].as_array().into_iter().flatten() {
                    let subjects: Vec<&str> = f["subjects"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|s| s.as_str())
                        .collect();
                    findings.push(finding(
                        "continuity",
                        f["code"].as_str().unwrap_or("continuity"),
                        f["severity"].as_str().unwrap_or("warning"),
                        Some(subjects.join(", ")),
                        f["start"].as_f64().map(|v| v as f32),
                        f["end"].as_f64().map(|v| v as f32),
                        f["message"].as_str().unwrap_or_default().to_owned(),
                        f.clone(),
                    ));
                }
                if r["coverage"]["complete"] != json!(true) {
                    let why: Vec<String> = r["coverage"]["partial"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p.as_str().map(str::to_owned))
                        .collect();
                    partial.push(format!("continuity coverage is partial: {}", why.join("; ")));
                }
                details.insert("continuity".into(), r);
                ran.push(*check);
            }
            Check::MotionQuality => {
                let options = req.motion_quality.clone().unwrap_or_default();
                let r = luro_render::motion_quality::audit(doc, &options)?;
                for f in &r.findings {
                    findings.push(finding("motion_quality", f.code, f.severity, Some(f.actor.clone()), Some(f.start), Some(f.end),
                        f.recommendation.clone(),
                        json!({"group":f.group,"limb":f.limb,"bone":f.bone,"peak_time":f.peak_time,"evidence":f.evidence})));
                }
                if !r.coverage.complete {
                    let mut why: Vec<String> = r
                        .coverage
                        .skipped
                        .iter()
                        .map(|s| format!("{}: {}", s.actor, s.reason))
                        .collect();
                    why.extend(r.coverage.partial.iter().cloned());
                    partial.push(format!(
                        "motion_quality coverage is partial: {}",
                        why.join("; ")
                    ));
                }
                details.insert(
                    "motion_quality".into(),
                    serde_json::to_value(&r).map_err(|e| e.to_string())?,
                );
                ran.push(*check);
            }
        }
    }
    let count = |s: &str| findings.iter().filter(|f| f["severity"] == s).count();
    let (errors, warnings, info) = (count("error"), count("warning"), count("info"));
    let complete = skipped.is_empty() && partial.is_empty();
    let status = if errors + warnings > 0 {
        "issues"
    } else if complete {
        "clean"
    } else {
        "incomplete"
    };
    let not_requested: Vec<Check> = ALL_CHECKS
        .into_iter()
        .filter(|c| !checks.contains(c))
        .collect();
    Ok(json!({
        "status": status,
        "summary": {"errors":errors,"warnings":warnings,"info":info},
        "findings": findings,
        "coverage": {"complete":complete,"checks_run":ran,"checks_skipped":skipped,"checks_not_requested":not_requested,
            "partial":partial,"framing_samples":framing_samples,
            "aspects":sizes.iter().map(|(w, h)| json!({"width":w,"height":h})).collect::<Vec<_>>(),"framing":framing,"seconds":duration},
        "details": details,
        "limitations": LIMITATIONS,
        "rendered": false
    }))
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{EntityBlueprint, MeshComponent, SceneDocument, SceneMode};
    use luro_vault::VaultIndex;
    use serde_json::{json, Value};

    fn server() -> McpServer {
        McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// MaraA at the origin, the starter ground, and a wall between MaraA and the last camera.
    fn scene(wall: bool) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("luro_preflight_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        doc.entities
            .retain(|e| e.mesh.is_none() || e.name == "Ground");
        let mut e = EntityBlueprint::new("MaraA");
        e.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        if wall {
            let mut w = EntityBlueprint::new("Wall");
            w.transform.position = glam::Vec3::new(0., 1.5, -3.);
            w.transform.scale = glam::Vec3::new(4., 4., 0.2);
            w.mesh = Some(MeshComponent::primitive("builtin://cube", [1.; 4]));
            doc.entities.push(w);
        }
        doc.save_to_file(&path).unwrap();
        path
    }

    fn cam(t: f32, pos: [f32; 3], target: [f32; 3]) -> Value {
        json!({"time":t,"camera_pos":pos,"camera_target":target,"fov_degrees":50})
    }

    /// 0-2 s MaraA framed from the front, 2-4 s the camera looks away, 4-6 s from behind the wall.
    fn request(path: &std::path::Path) -> Value {
        let (front, at) = ([0., 1.6, 6.], [0., 1.4, 0.]);
        let back = [0., 1.6, -6.];
        json!({"scene_path":path,"preview":true,"format":"both",
            "cameras":[cam(0.,front,at),cam(1.9,front,at),cam(2.,front,[10.,1.6,6.]),cam(3.9,front,[10.,1.6,6.]),cam(4.,back,at),cam(6.,back,at)],
            "cuts":[2.,4.],
            "actors":[{"target":"MaraA","keys":[{"time":0,"position":[0,0.85,0],"yaw":0,"clip":"Idle"},{"time":6,"position":[0,0.85,0],"yaw":0,"clip":"Idle"}]}]})
    }

    fn spans<'a>(report: &'a Value, code: &str, aspect: &str) -> Vec<&'a Value> {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == code && f["evidence"]["aspect"] == aspect)
            .collect()
    }

    #[test]
    fn preflight_reports_framing_and_occlusion_without_writing() {
        let server = server();
        let path = scene(true);
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("preflight").is_none(),
            "default response must not change"
        );
        req["preflight"] = json!({"subjects":[{"target":"MaraA","start":0,"end":6}],"step":0.5,"checks":["timeline","framing","pose"]});
        let out = meta(&server.direct(&req).unwrap());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "preflight never writes"
        );
        assert_eq!(out["track"], plain["track"]);
        let report = &out["preflight"];
        assert_eq!(report["rendered"], false);
        assert_eq!(report["status"], "issues", "{report}");
        let away = spans(report, "subject_out_of_frame", "horizontal");
        assert_eq!(away.len(), 1, "{report}");
        assert_eq!(away[0]["severity"], "error");
        assert_eq!(away[0]["start"], 2.0);
        assert_eq!(away[0]["end"], 3.5);
        let hidden = spans(report, "subject_occluded", "horizontal");
        assert_eq!(hidden.len(), 1, "{report}");
        assert_eq!(hidden[0]["evidence"]["occluder"], "Wall");
        assert_eq!(hidden[0]["start"], 4.0);
        assert_eq!(hidden[0]["end"], 6.0);
        assert!(
            report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .all(|f| f["start"].as_f64().is_none_or(|s| s >= 2.) || f["source"] != "framing"),
            "MaraA is clear in the first shot: {report}"
        );
        assert!(!spans(report, "subject_out_of_frame", "vertical").is_empty());
        assert_eq!(report["coverage"]["framing_samples"], 13);
        assert_eq!(
            report["coverage"]["checks_run"],
            json!(["timeline", "framing", "pose"])
        );
        assert_eq!(
            report["coverage"]["checks_not_requested"],
            json!(["motion", "surface"])
        );

        req["preflight"] = json!({"subjects":[{"target":"Nobody","times":[1]}]});
        assert!(server.direct(&req).is_err());
        req["preflight"] = json!({"subjects":[{"target":"MaraA","times":[99]}]});
        assert!(server.direct(&req).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn preflight_is_clean_only_with_complete_coverage() {
        let server = server();
        let path = scene(false);
        let mut req = request(&path);
        req["format"] = json!("horizontal");
        req["preflight"] = json!({"subjects":[{"target":"MaraA","times":[0.5,1,1.5]}],"checks":["timeline","framing"]});
        let out = meta(&server.direct(&req).unwrap());
        let report = &out["preflight"];
        assert_eq!(report["status"], "clean", "{report}");
        assert_eq!(report["coverage"]["complete"], true);
        // Without subjects the framing check is skipped, so the report is never clean.
        req["preflight"] = json!({"checks":["timeline","framing"]});
        let out = meta(&server.direct(&req).unwrap());
        let report = &out["preflight"];
        assert_eq!(report["status"], "incomplete", "{report}");
        assert_eq!(report["coverage"]["checks_skipped"][0]["check"], "framing");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn export_preflight_only_returns_a_report_without_rendering_or_files() {
        let path = scene(true);
        let mut save = request(&path);
        save["preview"] = json!(false);
        meta(&server().direct(&save).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        let dir = std::env::temp_dir().join(format!("luro_preflight_out_{}", uuid::Uuid::new_v4()));
        let video = dir.join("take.mp4");
        let args = json!({"scene_path":path,"output_path":video,"format":"both","preflight_only":true,
            "preflight":{"subjects":[{"target":"MaraA","times":[1,3,5]}],"checks":["timeline","framing"]}});
        let out = server().call_tool("luro_export_video", &args);
        let text = out["content"][0]["text"].as_str().unwrap();
        let out: Value = serde_json::from_str(text).unwrap_or_else(|_| panic!("{text}"));
        assert_eq!(out["rendered"], false);
        assert_eq!(out["files_written"], json!([]));
        assert_eq!(out["planned_outputs"].as_array().unwrap().len(), 2);
        assert_eq!(out["preflight"]["status"], "issues");
        assert_eq!(out["preflight"]["coverage"]["aspects"][0]["width"], 1280);
        assert!(
            !dir.exists() && !video.exists(),
            "preflight must not create files"
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // Preflight options never combine silently with a render.
        let mut both = args.clone();
        both.as_object_mut().unwrap().remove("preflight_only");
        let out = server().call_tool("luro_export_video", &both);
        assert!(
            out["isError"] == true
                || out["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("preflight_only"),
            "{out}"
        );
        assert!(!video.exists());
        std::fs::remove_file(path).unwrap();
    }
}
