//! Opt-in continuity audit across camera cuts (Cinema 39).
//!
//! `continuity` on `luro_direct_3d` (true or options) adds a read-only `meta.continuity`;
//! the opt-in preflight check `continuity` reports the same findings. For every cut the
//! audit composes the export camera ([`luro_render::movie::frame_camera`]) and the world
//! state one frame before the cut and at the cut, for every output aspect, and reports:
//!
//! - `screen_order_flip`: two characters visible on both sides swap their screen order;
//! - `line_crossed`: the camera jumps to the other side of the line between two characters
//!   (180 degree rule) while at least one of them is visible on each side;
//! - `eyeline_mismatch`: authored gaze (acting `gaze` keys aimed at a named entity) reads in
//!   inconsistent screen directions across the cut;
//! - `actor_position_jump`, `actor_orientation_jump`, `prop_position_jump`: the world state
//!   jumps at the cut beyond what the motion just before it predicts;
//! - `prop_holder_change`: the hands holding a prop (arm reach keys anchored to it with
//!   weight and grip) differ across the cut;
//! - `focus_target_off_screen`: while a focus cue holds a target, that target leaves the
//!   composed frame.
//!
//! Sides of a cut with no character in frame (inserts, cutaways) are neutral for axis and
//! eyeline checks. Explicit `expected` windows mark planned handoffs, inserts, time jumps
//! and deliberate line crosses; matching findings are kept as `info` with the window
//! attached. Nothing is edited, rendered or written; authored cues are never changed.
use crate::director::Aspect;
use crate::film::{FocusCue, FocusTarget};
use glam::{Mat4, Vec3};
use luro_core::{acting::Limb, SceneDocument};
use luro_render::movie::{frame_camera, Framing};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// One output frame at 30 fps: the "before" side of a cut is sampled this long before it.
pub const FRAME: f32 = 1. / 30.;
/// Unpredicted actor root travel across a cut that is reported, metres.
pub const ACTOR_JUMP_M: f32 = 0.15;
/// Unpredicted actor yaw change across a cut that is reported, degrees.
pub const ACTOR_TURN_DEG: f32 = 20.;
/// Unpredicted prop travel across a cut that is reported, metres.
pub const PROP_JUMP_M: f32 = 0.05;
/// Cameras closer than this to the line between two characters are neutral, metres.
pub const NEUTRAL_SIDE_M: f32 = 0.15;
/// Gaze directions shorter than this on screen (normalised units) are not compared.
pub const GAZE_NEUTRAL: f32 = 0.02;
/// Sampling step of focus targets while a cue holds them, seconds.
pub const FOCUS_STEP: f32 = 1. / 24.;
/// Consecutive off-screen focus samples needed for a finding.
pub const MIN_FOCUS_SAMPLES: usize = 2;
/// Cuts checked per audit; later cuts are listed as partial coverage.
pub const MAX_CUTS: usize = 256;
const MAX_FOCUS_SAMPLES: usize = 7200;
const MAX_NAMES: usize = 64;

/// Limitations reported with every continuity audit.
pub const LIMITATIONS: &str = "Read-only; nothing is edited, rendered or written and authored focus cues are never changed. Each cut is compared one frame (1/30 s) before it and at it with the export camera of every audited aspect. Characters are actor tracks with a measured drawn head (or the listed actors); their visibility is the eye point inside the frame, not the silhouette, and occlusion is not tested. The line of action joins character roots; cameras within 0.15 m of it are neutral. Eyeline uses authored acting gaze keys aimed at named entities (weight 0.5 or more); world-space gaze anchors, presence looks and drawn eye bones are not compared. Jumps compare roots and prop origins against the motion of the frame before; prop holders come from arm reach keys anchored to the prop with weight and grip (or grasp) of 0.5 or more, not from drawn contact. Focus checks need cue targets: from the director's focus in the same request, or continuity.focus for saved shots; cues without a target are skipped. Samples are discrete.";

/// What an expected continuity window allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    /// A planned prop handoff: holder changes are expected.
    Handoff,
    /// A planned insert or cutaway: axis and eyeline changes are expected.
    Insert,
    /// A deliberate time jump: positions, holders and axis may change.
    TimeJump,
    /// A deliberate line cross.
    LineCross,
}

impl Kind {
    fn allows(self, code: &str) -> bool {
        let axis = matches!(
            code,
            "screen_order_flip" | "line_crossed" | "eyeline_mismatch"
        );
        match self {
            Kind::Handoff => code == "prop_holder_change",
            Kind::Insert | Kind::LineCross => axis,
            Kind::TimeJump => axis || code != "focus_target_off_screen",
        }
    }
}

/// A time window in which some discontinuities are intended.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Expected {
    kind: Kind,
    start: f32,
    end: f32,
    /// Entities the window applies to; empty applies to every subject.
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    note: String,
}

/// A focus cue to check on a saved shot: from `time` focus holds `target`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FocusCheck {
    time: f32,
    #[serde(default)]
    target: Option<FocusTarget>,
    /// Accepted so director focus cues can be pasted as is; the audit uses the hold only.
    #[serde(default)]
    rack: Option<f32>,
    #[serde(default)]
    settle: Option<f32>,
}

/// Options of a continuity audit.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Continuity {
    #[serde(default)]
    expected: Vec<Expected>,
    /// Characters for axis, eyeline and jump checks; defaults to tracks with a drawn head.
    #[serde(default)]
    actors: Option<Vec<String>>,
    /// Props for jump and holder checks; defaults to the other tracks.
    #[serde(default)]
    props: Option<Vec<String>>,
    /// Focus cues to check; defaults to the director's focus cues of the same request.
    #[serde(default)]
    focus: Option<Vec<FocusCheck>>,
    /// Aspects to audit; defaults to the request's output formats.
    #[serde(default)]
    aspects: Option<Vec<Aspect>>,
}

/// JSON schema of the `continuity` input (shared by `luro_direct_3d` and preflight).
pub(crate) fn schema() -> Value {
    let target = json!({"type":"object","additionalProperties":false,"required":["name"],"properties":{
        "name":{"type":"string","maxLength":128},"point":{"enum":["eyes","head","origin"],"default":"eyes"},
        "offset":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":-2,"maximum":2}}}});
    json!({"description":"Read-only continuity audit across camera cuts in meta.continuity. Compares the export camera and world state one frame before and at each cut for every aspect: screen order and the 180 degree line of characters, eyeline from authored gaze, actor and prop position or orientation jumps, prop holder changes, and focus targets that leave the frame while a focus cue holds them. Sides without a character in frame (inserts) are neutral. expected windows (handoff, insert, time_jump, line_cross) turn matching findings into info. focus lists cues for saved shots (defaults to the director focus of the same request). Never edits tracks or cues.",
        "oneOf":[{"type":"boolean"},{"type":"object","additionalProperties":false,"properties":{
            "expected":{"type":"array","maxItems":MAX_NAMES,"items":{"type":"object","additionalProperties":false,"required":["kind","start","end"],"properties":{
                "kind":{"enum":["handoff","insert","time_jump","line_cross"]},"start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},
                "targets":{"type":"array","maxItems":MAX_NAMES,"items":{"type":"string"}},"note":{"type":"string","maxLength":200}}}},
            "actors":{"type":"array","maxItems":MAX_NAMES,"items":{"type":"string"}},
            "props":{"type":"array","maxItems":MAX_NAMES,"items":{"type":"string"}},
            "focus":{"type":"array","maxItems":256,"items":{"type":"object","additionalProperties":false,"required":["time"],"properties":{
                "time":{"type":"number","minimum":0},"target":target,"rack":{"type":"number","minimum":0,"maximum":5},"settle":{"type":"number","minimum":0,"maximum":2}}}},
            "aspects":{"type":"array","minItems":1,"maxItems":2,"items":{"enum":["horizontal","vertical"]}}}}]})
}

/// `None` when absent or false, the defaults for `true`, else the parsed object.
pub(crate) fn parse(value: Option<&Value>) -> Result<Option<Continuity>, String> {
    let c = match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => return Ok(None),
        Some(Value::Bool(true)) => Continuity::default(),
        Some(o @ Value::Object(_)) => {
            serde_json::from_value(o.clone()).map_err(|e| format!("continuity: {e}"))?
        }
        Some(_) => return Err("continuity must be true, false or an options object".into()),
    };
    c.check()?;
    Ok(Some(c))
}

impl Continuity {
    pub(crate) fn check(&self) -> Result<(), String> {
        let ok = |v: f32| v.is_finite() && v >= 0.;
        if self.expected.len() > MAX_NAMES
            || self.actors.as_ref().is_some_and(|v| v.len() > MAX_NAMES)
            || self.props.as_ref().is_some_and(|v| v.len() > MAX_NAMES)
        {
            return Err(format!(
                "continuity accepts up to {MAX_NAMES} expected windows, actors and props"
            ));
        }
        for e in &self.expected {
            if !ok(e.start)
                || !ok(e.end)
                || e.end < e.start
                || e.targets.len() > MAX_NAMES
                || e.note.chars().count() > 200
            {
                return Err(format!(
                    "continuity expected {:?} window needs finite 0 <= start <= end",
                    e.kind
                ));
            }
        }
        if let Some(cues) = &self.focus {
            if cues.len() > 256 {
                return Err("continuity focus accepts up to 256 cues".into());
            }
            let mut last = -1f32;
            for c in cues {
                if !ok(c.time) || c.time <= last {
                    return Err(
                        "continuity focus cue times must be finite, non-negative and increasing"
                            .into(),
                    );
                }
                last = c.time;
                if c.rack.is_some_and(|v| !(0.0..=5.).contains(&v))
                    || c.settle.is_some_and(|v| !(0.0..=2.).contains(&v))
                {
                    return Err("continuity focus rack must be 0 to 5 s and settle 0 to 2 s".into());
                }
                if c.target
                    .as_ref()
                    .is_some_and(|t| t.offset.iter().any(|v| !v.is_finite() || v.abs() > 2.))
                {
                    return Err("continuity focus offset must be finite and within 2 m".into());
                }
            }
        }
        if self
            .aspects
            .as_ref()
            .is_some_and(|a| a.is_empty() || a.len() > 2)
        {
            return Err("continuity aspects must list horizontal and/or vertical".into());
        }
        Ok(())
    }
}

/// Audits the validated timeline of `doc` (`duration` seconds) for output `sizes`.
/// `director_focus` are the focus cues of a director compiled in the same request.
/// Never mutates `doc` and never writes.
pub(crate) fn audit(
    doc: &SceneDocument,
    duration: f32,
    sizes: &[(u32, u32)],
    framing: Framing,
    req: &Continuity,
    director_focus: Option<&[FocusCue]>,
) -> Result<Value, String> {
    req.check()?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("Continuity needs a cinematic track")?;
    let actors = &track.actors;
    let index = |n: &str| actors.iter().position(|a| a.target == n);
    let known = |n: &str| {
        index(n).ok_or_else(|| format!("continuity: {n} is not an actor track of the timeline"))
    };
    for e in &req.expected {
        if e.end > duration + 1e-4 {
            return Err(format!(
                "continuity expected window {}-{} s must lie inside the take (0-{duration} s)",
                e.start, e.end
            ));
        }
        for t in &e.targets {
            known(t)?;
        }
    }
    let cues: Option<Vec<(f32, Option<FocusTarget>)>> = match (&req.focus, director_focus) {
        (Some(c), _) => Some(c.iter().map(|c| (c.time, c.target.clone())).collect()),
        (None, Some(c)) => Some(c.iter().map(|c| (c.time, c.target.clone())).collect()),
        (None, None) => None,
    };
    for (t, g) in cues.iter().flatten() {
        if *t > duration + 1e-4 {
            return Err(format!(
                "continuity focus cue at {t} s is past the take ({duration} s)"
            ));
        }
        if let Some(g) = g {
            known(&g.name)?;
        }
    }
    let geo = crate::visibility::from_scene(doc, actors, duration)?;
    let measured = |i: usize| geo.face(i, 0.).is_some();
    let mut partial: Vec<String> = Vec::new();
    let mut skipped: Vec<Value> = Vec::new();
    let chars: Vec<usize> = match &req.actors {
        Some(v) => v.iter().map(|n| known(n)).collect::<Result<_, _>>()?,
        None => (0..actors.len()).filter(|&i| measured(i)).collect(),
    };
    for &i in &chars {
        if !measured(i) {
            partial.push(format!(
                "{} has no measured drawn head; its eye point is estimated from the root",
                actors[i].target
            ));
        }
    }
    let props: Vec<usize> = match &req.props {
        Some(v) => v.iter().map(|n| known(n)).collect::<Result<_, _>>()?,
        None => (0..actors.len()).filter(|i| !chars.contains(i)).collect(),
    };
    let mut ratios: Vec<(&'static str, f32)> = match &req.aspects {
        Some(a) => a
            .iter()
            .map(|a| match a {
                Aspect::Vertical => ("vertical", 9. / 16.),
                Aspect::Horizontal => ("horizontal", 16. / 9.),
            })
            .collect(),
        None => sizes
            .iter()
            .map(|&(w, h)| {
                (
                    if w >= h { "horizontal" } else { "vertical" },
                    w as f32 / h as f32,
                )
            })
            .collect(),
    };
    ratios.dedup_by(|a, b| a.0 == b.0);
    let name = |i: usize| actors[i].target.as_str();
    let root = |i: usize, t: f32| -> Option<(Vec3, f32)> {
        let m = actors[i].sample(t, Vec3::ONE)?.model;
        let (_, r, p) = m.to_scale_rotation_translation();
        let f = r * Vec3::Z;
        Some((p, f.x.atan2(f.z).to_degrees()))
    };
    let eye = |i: usize, t: f32| {
        geo.face(i, t)
            .or_else(|| root(i, t).map(|(p, _)| p + Vec3::Y * crate::director::HEAD))
    };
    let world = luro_core::LuroWorld::from_scene(doc);
    let fixed = |n: &str| -> Option<Mat4> {
        let mut q = world
            .ecs
            .query::<(&luro_core::Name, &luro_core::GlobalTransform)>();
        q.iter().find(|(_, (x, _))| x.0 == n).map(|(_, (_, g))| g.0)
    };
    let resolve = |a: &luro_core::acting::Anchor, t: f32| -> Option<Vec3> {
        let local = Vec3::from_array(a.position);
        let Some(n) = &a.relative_to else {
            return Some(local);
        };
        let m = match index(n) {
            Some(i) => actors[i].sample(t, Vec3::ONE)?.model,
            None => fixed(n)?,
        };
        let (_, r, p) = m.to_scale_rotation_translation();
        Some(p + r * local)
    };
    let world_gaze = std::cell::Cell::new(false);
    let gaze_at = |i: usize, t: f32| -> Option<(String, Vec3)> {
        let g = track.acting.iter().find(|a| a.target == name(i))?.gaze(t)?;
        if g.weight < 0.5 {
            return None;
        }
        let anchor = if g.u < 0.5 { g.from } else { g.to };
        let Some(n) = anchor.relative_to.clone() else {
            world_gaze.set(true);
            return None;
        };
        Some((n, resolve(anchor, t)?))
    };
    let holders = |prop: &str, t: f32| -> Vec<String> {
        let mut out = Vec::new();
        for a in &track.acting {
            for (limb, label) in [(Limb::LeftArm, "left_arm"), (Limb::RightArm, "right_arm")] {
                let Some(s) = a.reach(limb, t) else { continue };
                let anchor = if s.u < 0.5 {
                    &s.from.target
                } else {
                    &s.to.target
                };
                let grip = s.grip >= 0.5 || s.grasp.is_some_and(|g| g.blend >= 0.5);
                if s.weight >= 0.5 && grip && anchor.relative_to.as_deref() == Some(prop) {
                    out.push(format!("{}.{label}", a.target));
                }
            }
        }
        out.sort();
        out
    };
    let view = |t: f32, ratio: f32| -> Result<View, String> {
        let c = frame_camera(track, t, ratio, framing)?;
        Ok(View {
            vp: c.view_projection(),
            near: c.near,
            pos: c.position,
        })
    };
    let mut findings: Vec<Value> = Vec::new();
    let mut cuts: Vec<f32> = track
        .cuts
        .iter()
        .copied()
        .filter(|c| *c > 0. && *c < duration)
        .collect();
    cuts.sort_by(f32::total_cmp);
    cuts.dedup();
    if cuts.len() > MAX_CUTS {
        partial.push(format!(
            "only the first {MAX_CUTS} of {} cuts were checked",
            cuts.len()
        ));
        cuts.truncate(MAX_CUTS);
    }
    let mut cut_reports = Vec::new();
    for &c in &cuts {
        let (t0, tb, ta) = (c - 2. * FRAME, c - FRAME, c);
        if t0 < 0. {
            partial.push(format!(
                "cut at {c:.3} s is within two frames of the start; not checked"
            ));
            continue;
        }
        let mut seen_chars = vec![false; chars.len()];
        let (mut sides_b, mut sides_a) = (Vec::new(), Vec::new());
        for &(label, ratio) in &ratios {
            let (vb, va) = (view(tb, ratio)?, view(ta, ratio)?);
            let eyes = |v: &View, t: f32| -> Vec<Option<[f32; 2]>> {
                chars
                    .iter()
                    .map(|&i| eye(i, t).and_then(|p| ndc(v, p)))
                    .collect()
            };
            let (eb, ea) = (eyes(&vb, tb), eyes(&va, ta));
            let vis_b: Vec<bool> = eb.iter().map(|q| inside(*q)).collect();
            let vis_a: Vec<bool> = ea.iter().map(|q| inside(*q)).collect();
            for (x, s) in seen_chars.iter_mut().enumerate() {
                *s |= vis_b[x] || vis_a[x];
            }
            let side_report = |vis: &[bool], v: &View, t: f32| {
                let shown: Vec<&str> = chars
                    .iter()
                    .zip(vis)
                    .filter(|(_, s)| **s)
                    .map(|(&i, _)| name(i))
                    .collect();
                let shown_props: Vec<&str> = props
                    .iter()
                    .filter(|&&q| root(q, t).is_some_and(|(p, _)| inside(ndc(v, p))))
                    .map(|&q| name(q))
                    .collect();
                let kind = if !shown.is_empty() {
                    "characters"
                } else if !shown_props.is_empty() {
                    "insert"
                } else {
                    "no_subject"
                };
                json!({"aspect":label,"kind":kind,"characters":shown,"props":shown_props})
            };
            sides_b.push(side_report(&vis_b, &vb, tb));
            sides_a.push(side_report(&vis_a, &va, ta));
            for x in 0..chars.len() {
                for y in x + 1..chars.len() {
                    let (i, j) = (chars[x], chars[y]);
                    let subjects = vec![name(i).to_string(), name(j).to_string()];
                    let side = |v: &View, t: f32| -> Option<f32> {
                        let (a, b) = (root(i, t)?.0, root(j, t)?.0);
                        let d = b - a;
                        let l = (d.x * d.x + d.z * d.z).sqrt();
                        let w = v.pos - a;
                        (l > 1e-3).then(|| (d.x * w.z - d.z * w.x) / l)
                    };
                    let (sb, sa) = (side(&vb, tb), side(&va, ta));
                    let sgn = |s: Option<f32>| match s {
                        Some(s) if s.abs() >= NEUTRAL_SIDE_M => s.signum() as i32,
                        _ => 0,
                    };
                    let state = |e: &[Option<[f32; 2]>], s: Option<f32>| {
                        let mut xs = serde_json::Map::new();
                        xs.insert(name(i).into(), json!(e[x].map(|q| q[0])));
                        xs.insert(name(j).into(), json!(e[y].map(|q| q[0])));
                        json!({"screen_x":xs,"camera_side_m":s})
                    };
                    let crossed = sgn(sb) * sgn(sa) < 0;
                    if vis_b[x] && vis_b[y] && vis_a[x] && vis_a[y] {
                        let d = |e: &[Option<[f32; 2]>]| {
                            e[x].map_or(0., |q| q[0]) - e[y].map_or(0., |q| q[0])
                        };
                        let (db, da) = (d(&eb), d(&ea));
                        if db.abs() > 0.02 && da.abs() > 0.02 && db.signum() != da.signum() {
                            findings.push(make(req, "screen_order_flip", "warning", c, c, subjects,
                                state(&eb, sb), state(&ea, sa), json!({"aspect":label,"camera_crossed_line":crossed}),
                                format!("{} and {} swap screen order across the cut at {c:.2} s in the {label} frame", name(i), name(j)),
                                "Keep the camera on one side of the line between them, or bridge the cross with a neutral on-axis shot, an insert or a visible camera move; mark a deliberate cross with an expected line_cross window."));
                            continue;
                        }
                    }
                    if crossed && (vis_b[x] || vis_b[y]) && (vis_a[x] || vis_a[y]) {
                        findings.push(make(req, "line_crossed", "warning", c, c, subjects,
                            state(&eb, sb), state(&ea, sa), json!({"aspect":label}),
                            format!("The camera jumps across the line between {} and {} at {c:.2} s in the {label} frame", name(i), name(j)),
                            "Stay on the established side of the 180 degree line, cut through a neutral or insert shot, or mark the cross with an expected line_cross window."));
                    }
                }
            }
            let gazers = |vis: &[bool], v: &View, t: f32| -> Vec<(usize, String, f32)> {
                chars
                    .iter()
                    .zip(vis)
                    .filter(|(_, s)| **s)
                    .filter_map(|(&i, _)| {
                        let (target, p) = gaze_at(i, t)?;
                        let e = eye(i, t)?;
                        let d = (p - e).normalize_or_zero();
                        let (qe, qp) = (ndc(v, e)?, ndc(v, e + d * 0.3)?);
                        let dx = qp[0] - qe[0];
                        (d != Vec3::ZERO && dx.abs() >= GAZE_NEUTRAL).then_some((i, target, dx))
                    })
                    .collect()
            };
            let (gb, ga) = (gazers(&vis_b, &vb, tb), gazers(&vis_a, &va, ta));
            let mut reported = std::collections::HashSet::new();
            for (i, ti, dxb) in &gb {
                for (j, tj, dxa) in &ga {
                    let same = i == j && ti == tj && dxb.signum() != dxa.signum();
                    let reverse =
                        i != j && ti == name(*j) && tj == name(*i) && dxb.signum() == dxa.signum();
                    if (same || reverse) && reported.insert((*i.min(j), *i.max(j))) {
                        let mut subjects = vec![
                            name(*i).to_string(),
                            ti.clone(),
                            name(*j).to_string(),
                            tj.clone(),
                        ];
                        subjects.sort();
                        subjects.dedup();
                        let dir = |dx: f32| if dx > 0. { "right" } else { "left" };
                        findings.push(make(req, "eyeline_mismatch", "warning", c, c, subjects,
                            json!({"looker":name(*i),"at":ti,"screen_dx":dxb,"looks":dir(*dxb)}),
                            json!({"looker":name(*j),"at":tj,"screen_dx":dxa,"looks":dir(*dxa)}),
                            json!({"aspect":label,"rule":if same { "same look must keep its screen direction" } else { "two people looking at each other must look in opposite screen directions" }}),
                            format!("Authored gaze reads inconsistently across the cut at {c:.2} s in the {label} frame: {} looks {} at {ti}, then {} looks {} at {tj}", name(*i), dir(*dxb), name(*j), dir(*dxa)),
                            "Place the reverse on the same side of the line so eyelines oppose, or adjust the gaze anchors; never relies on the drawn eyes."));
                    }
                }
            }
        }
        let tracked: Vec<(usize, bool)> = chars
            .iter()
            .map(|&i| (i, true))
            .chain(props.iter().map(|&q| (q, false)))
            .collect();
        for (k, &(i, is_char)) in tracked.iter().enumerate() {
            let (Some((p0, y0)), Some((pb, yb)), Some((pa, ya))) =
                (root(i, t0), root(i, tb), root(i, ta))
            else {
                continue;
            };
            let shown = if is_char { seen_chars[k] } else { true };
            let severity = if shown { "warning" } else { "info" };
            let dist = (pa - (pb + (pb - p0))).length();
            let limit = if is_char { ACTOR_JUMP_M } else { PROP_JUMP_M };
            if dist > limit {
                let code = if is_char {
                    "actor_position_jump"
                } else {
                    "prop_position_jump"
                };
                findings.push(make(req, code, severity, c, c, vec![name(i).to_string()],
                    json!({"position":pb.to_array()}), json!({"position":pa.to_array()}),
                    json!({"distance_m":round3(dist),"threshold_m":limit,"in_frame":shown}),
                    format!("{} jumps {:.2} m across the cut at {c:.2} s", name(i), dist),
                    "Key the move continuously through the cut, or mark a deliberate time jump with an expected time_jump window."));
            }
            let turn = wrap(ya - (yb + wrap(yb - y0))).abs();
            if is_char && turn > ACTOR_TURN_DEG {
                findings.push(make(req, "actor_orientation_jump", severity, c, c, vec![name(i).to_string()],
                    json!({"yaw_degrees":yb}), json!({"yaw_degrees":ya}),
                    json!({"degrees":round3(turn),"threshold_degrees":ACTOR_TURN_DEG,"in_frame":shown}),
                    format!("{} turns {turn:.0} degrees across the cut at {c:.2} s", name(i)),
                    "Keep the facing continuous through the cut or mark a time jump."));
            }
        }
        for &q in &props {
            let (hb, ha) = (holders(name(q), tb), holders(name(q), ta));
            if hb != ha {
                let frame = |t: f32| -> Result<Vec<Value>, String> {
                    ratios
                        .iter()
                        .map(|&(label, ratio)| {
                            let v = view(t, ratio)?;
                            Ok(json!({"aspect":label,"in_frame":root(q, t).is_some_and(|(p, _)| inside(ndc(&v, p)))}))
                        })
                        .collect()
                };
                findings.push(make(req, "prop_holder_change", "warning", c, c, vec![name(q).to_string()],
                    json!({"holders":hb,"visibility":frame(tb)?}), json!({"holders":ha,"visibility":frame(ta)?}),
                    json!({"source":"arm reach keys anchored to the prop"}),
                    format!("{} changes hands across the cut at {c:.2} s: {:?} before, {:?} after", name(q), hb, ha),
                    "Show the handoff inside a shot, or mark it with an expected handoff window that covers the cut."));
            }
        }
        cut_reports.push(json!({"time":c,"before":sides_b,"after":sides_a}));
    }
    if world_gaze.get() {
        partial.push(
            "world-space gaze anchors (without relative_to) are not compared for eyeline".into(),
        );
    }
    let mut focus_checked = 0usize;
    match &cues {
        None => skipped.push(json!({"check":"focus","reason":"no focus cues: the request has no director focus; pass continuity.focus to check a saved shot"})),
        Some(list) => {
            for (k, (time, target)) in list.iter().enumerate() {
                let until = list.get(k + 1).map_or(duration, |n| n.0).min(duration);
                let Some(g) = target else {
                    partial.push(format!("focus cue at {time:.2} s returns to the shot subject; not checked"));
                    continue;
                };
                focus_checked += 1;
                let n = (((until - time) / FOCUS_STEP).ceil().max(0.) as usize).min(MAX_FOCUS_SAMPLES);
                if n == MAX_FOCUS_SAMPLES {
                    partial.push(format!("focus cue at {time:.2} s: only the first {MAX_FOCUS_SAMPLES} samples were checked"));
                }
                for &(label, ratio) in &ratios {
                    let mut open: Option<FocusSpan> = None;
                    let close = |s: FocusSpan, findings: &mut Vec<Value>| {
                        if s.samples < MIN_FOCUS_SAMPLES {
                            return;
                        }
                        let axis = match (s.horizontal, s.vertical, s.behind) {
                            (_, _, true) => "behind_camera",
                            (true, true, _) => "horizontal_and_vertical",
                            (true, false, _) => "horizontal",
                            _ => "vertical",
                        };
                        findings.push(make(req, "focus_target_off_screen", "warning", s.start, s.last, vec![g.name.clone()],
                            json!({"ndc":s.first}), json!({"ndc":s.extreme}),
                            json!({"aspect":label,"axis":axis,"cue_time":time,"active_until":until,"samples":s.samples,"point":g.point}),
                            format!("Focus holds on {} while it is outside the {label} frame ({axis}) from {:.2} to {:.2} s; the cue at {time:.2} s stays active until {until:.2} s and is kept as authored", g.name, s.start, s.last),
                            "Start the next rack at or before the target leaves the frame, reframe to keep it visible, or retarget the cue; the audit never changes authored cues."));
                    };
                    for s in 0..n {
                        let t = time + s as f32 * FOCUS_STEP;
                        let v = view(t, ratio)?;
                        let Some(p) = crate::film::target_point(actors, &geo, g, t) else { continue };
                        let cl = v.vp * p.extend(1.);
                        let (q, behind) = if cl.w <= v.near { (None, true) } else { (Some([cl.x / cl.w, cl.y / cl.w]), false) };
                        let (h, ve) = q.map_or((false, false), |q| (q[0].abs() > 1., q[1].abs() > 1.));
                        if !(behind || h || ve) {
                            if let Some(sp) = open.take() {
                                close(sp, &mut findings);
                            }
                            continue;
                        }
                        let sp = open.get_or_insert(FocusSpan { start: t, last: t, samples: 0, horizontal: false, vertical: false, behind: false, first: q.map(round2), extreme: q.map(round2) });
                        sp.last = t;
                        sp.samples += 1;
                        sp.horizontal |= h;
                        sp.vertical |= ve;
                        sp.behind |= behind;
                        if let (Some(q), Some(e)) = (q, sp.extreme) {
                            if q[0].abs().max(q[1].abs()) > e[0].abs().max(e[1].abs()) {
                                sp.extreme = Some(round2(q));
                            }
                        }
                    }
                    if let Some(sp) = open.take() {
                        close(sp, &mut findings);
                    }
                }
            }
        }
    }
    let count = |s: &str| findings.iter().filter(|f| f["severity"] == s).count();
    let (errors, warnings, info) = (count("error"), count("warning"), count("info"));
    let complete = partial.is_empty() && skipped.is_empty();
    let status = if errors + warnings > 0 {
        "issues"
    } else if complete {
        "clean"
    } else {
        "incomplete"
    };
    Ok(json!({
        "status": status,
        "summary": {"errors":errors,"warnings":warnings,"info":info},
        "findings": findings,
        "cuts": cut_reports,
        "coverage": {"complete":complete,"partial":partial,"skipped":skipped,"cuts_checked":cut_reports.len(),
            "aspects":ratios.iter().map(|r| r.0).collect::<Vec<_>>(),
            "characters":chars.iter().map(|&i| name(i)).collect::<Vec<_>>(),
            "props":props.iter().map(|&i| name(i)).collect::<Vec<_>>(),
            "focus_cues_checked":focus_checked,"seconds":duration,"framing":framing},
        "thresholds": {"frame_s":FRAME,"actor_jump_m":ACTOR_JUMP_M,"actor_turn_degrees":ACTOR_TURN_DEG,"prop_jump_m":PROP_JUMP_M,
            "neutral_side_m":NEUTRAL_SIDE_M,"gaze_neutral":GAZE_NEUTRAL,"focus_step_s":FOCUS_STEP,"min_focus_samples":MIN_FOCUS_SAMPLES},
        "limitations": LIMITATIONS,
        "read_only": true
    }))
}

/// Projection of one composed export camera.
struct View {
    vp: Mat4,
    near: f32,
    pos: Vec3,
}

struct FocusSpan {
    start: f32,
    last: f32,
    samples: usize,
    horizontal: bool,
    vertical: bool,
    behind: bool,
    first: Option<[f32; 2]>,
    extreme: Option<[f32; 2]>,
}

/// Normalised screen position, or `None` behind the camera.
fn ndc(v: &View, p: Vec3) -> Option<[f32; 2]> {
    let c = v.vp * p.extend(1.);
    (c.w > v.near).then(|| [c.x / c.w, c.y / c.w])
}

fn inside(q: Option<[f32; 2]>) -> bool {
    q.is_some_and(|q| q[0].abs() <= 1. && q[1].abs() <= 1.)
}

/// Signed smallest angle in degrees.
fn wrap(d: f32) -> f32 {
    (d + 540.).rem_euclid(360.) - 180.
}

fn round3(v: f32) -> f32 {
    (v * 1000.).round() / 1000.
}

fn round2(q: [f32; 2]) -> [f32; 2] {
    q.map(|v| (v * 1000.).round() / 1000.)
}

/// A finding; an expected window covering it keeps the evidence as `info`.
#[allow(clippy::too_many_arguments)]
fn make(
    req: &Continuity,
    code: &str,
    severity: &str,
    start: f32,
    end: f32,
    subjects: Vec<String>,
    before: Value,
    after: Value,
    evidence: Value,
    message: String,
    suggestion: &str,
) -> Value {
    let hit = req.expected.iter().find(|e| {
        e.kind.allows(code)
            && end >= e.start - 1e-4
            && start <= e.end + 1e-4
            && (e.targets.is_empty() || subjects.iter().any(|s| e.targets.contains(s)))
    });
    let (severity, message) = match hit {
        Some(e) => (
            "info",
            format!(
                "{message} (expected: {:?} window {:.2}-{:.2} s)",
                e.kind, e.start, e.end
            ),
        ),
        None => (severity, message),
    };
    json!({"code":code,"severity":severity,"time":start,"start":start,"end":end,"subjects":subjects,
        "before":before,"after":after,"evidence":evidence,"message":message,"suggestion":suggestion,"expected":hit})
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

    /// A (Mara) and B (Elias) face each other across X; P is a small coin prop between them.
    fn scene() -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("luro_continuity_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        doc.entities
            .retain(|e| e.mesh.is_none() || e.name == "Ground");
        for (name, mesh) in [
            ("A", "builtin://mara"),
            ("B", "builtin://elias"),
            ("P", "builtin://coin"),
        ] {
            let mut e = EntityBlueprint::new(name);
            e.mesh = Some(MeshComponent::primitive(mesh, [1.; 4]));
            doc.entities.push(e);
        }
        doc.save_to_file(&path).unwrap();
        path
    }

    type Shot = ([f32; 3], [f32; 3], f32);
    const FRONT: Shot = ([0., 1.5, 4.], [0., 1.3, 0.], 45.);

    fn cam(t: f32, s: Shot) -> Value {
        json!({"time":t,"camera_pos":s.0,"camera_target":s.1,"fov_degrees":s.2})
    }

    fn key(t: f32, p: [f32; 3], yaw: f32) -> Value {
        json!({"time":t,"position":p,"yaw":yaw,"clip":"Idle"})
    }

    /// Shots of `(start, camera)` with cuts at every start after 0, over 4 s.
    fn request(path: &std::path::Path, shots: &[(f32, Shot)]) -> Value {
        let mut cams = Vec::new();
        let mut cuts = Vec::new();
        for (k, (start, s)) in shots.iter().enumerate() {
            if k > 0 {
                cuts.push(*start);
            }
            cams.push(cam(*start, *s));
            // Hold each camera until just before the next cut so both sides are pure shots.
            let end = shots.get(k + 1).map_or(4., |n| n.0 - 0.001);
            cams.push(cam(end, *s));
        }
        json!({"scene_path":path,"preview":true,"cameras":cams,"cuts":cuts,
            "actors":[{"target":"A","keys":[key(0.,[-0.7,0.85,0.],90.),key(4.,[-0.7,0.85,0.],90.)]},
                {"target":"B","keys":[key(0.,[0.7,0.85,0.],-90.),key(4.,[0.7,0.85,0.],-90.)]},
                {"target":"P","keys":[{"time":0,"position":[-0.3,1.0,0.1]},{"time":4,"position":[-0.3,1.0,0.1]}]}]})
    }

    fn codes<'a>(report: &'a Value, code: &str) -> Vec<&'a Value> {
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == code)
            .collect()
    }

    const AXIS: [&str; 3] = ["screen_order_flip", "line_crossed", "eyeline_mismatch"];

    #[test]
    fn swapped_screen_order_is_reported_and_same_side_cut_is_clean() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let back: Shot = ([0., 1.5, -4.], [0., 1.3, 0.], 45.);
        let mut req = request(&path, &[(0., FRONT), (2., back)]);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("continuity").is_none(),
            "default response must not change"
        );
        req["continuity"] = json!(true);
        let out = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original, "never writes");
        assert_eq!(out["track"], plain["track"], "never edits the track");
        let r = &out["continuity"];
        assert_eq!(r["status"], "issues", "{r}");
        let flip = codes(r, "screen_order_flip");
        assert_eq!(flip.len(), 1, "{r}");
        let f = flip[0];
        assert_eq!(f["severity"], "warning");
        assert_eq!(f["time"], 2.0);
        assert_eq!(f["subjects"], json!(["A", "B"]));
        let x = |side: &str, who: &str| f[side]["screen_x"][who].as_f64().unwrap();
        assert!(x("before", "A") < x("before", "B"), "{f}");
        assert!(x("after", "A") > x("after", "B"), "{f}");
        assert!(f["suggestion"].as_str().is_some_and(|s| !s.is_empty()));
        for code in [
            "actor_position_jump",
            "actor_orientation_jump",
            "prop_position_jump",
        ] {
            assert!(codes(r, code).is_empty(), "{code}: {r}");
        }
        // Positive control: the second camera stays on the same side of the line.
        let side: Shot = ([1.2, 1.6, 3.2], [0.2, 1.3, 0.], 40.);
        let mut ok = request(&path, &[(0., FRONT), (2., side)]);
        ok["continuity"] = json!(true);
        let r = meta(&server.direct(&ok).unwrap())["continuity"].clone();
        for code in AXIS {
            assert!(codes(&r, code).is_empty(), "{code}: {r}");
        }
        assert_eq!(r["coverage"]["cuts_checked"], 1, "{r}");
        // The same audit as an opt-in preflight check.
        req.as_object_mut().unwrap().remove("continuity");
        req["preflight"] = json!({"checks":["continuity"],"continuity":{"aspects":["horizontal"]}});
        let p = meta(&server.direct(&req).unwrap())["preflight"].clone();
        assert_eq!(p["status"], "issues", "{p}");
        assert!(
            p["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["source"] == "continuity" && f["code"] == "screen_order_flip"),
            "{p}"
        );
        req["preflight"] = json!({"checks":["timeline"],"continuity":{}});
        assert!(
            server.direct(&req).is_err(),
            "continuity options need the check"
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn eyeline_from_authored_gaze_flips_only_when_the_line_is_crossed() {
        let server = server();
        let path = scene();
        let on_a: Shot = ([-0.4, 1.55, 1.6], [-0.7, 1.5, 0.], 30.);
        let gaze = json!([
            {"target":"A","gaze":[{"time":0,"target":{"position":[0,0.7,0],"relative_to":"B"}}]},
            {"target":"B","gaze":[{"time":0,"target":{"position":[0,0.7,0],"relative_to":"A"}}]}]);
        let run = |on_b: Shot| {
            let mut req = request(&path, &[(0., on_a), (2., on_b)]);
            req["acting"] = gaze.clone();
            req["continuity"] = json!({"aspects":["horizontal"]});
            meta(&server.direct(&req).unwrap())["continuity"].clone()
        };
        let crossed = run(([0.4, 1.55, -1.6], [0.7, 1.5, 0.], 30.));
        let m = codes(&crossed, "eyeline_mismatch");
        assert_eq!(m.len(), 1, "{crossed}");
        assert_eq!(m[0]["time"], 2.0);
        assert!(m[0]["subjects"].as_array().unwrap().contains(&json!("A")));
        assert!(m[0]["subjects"].as_array().unwrap().contains(&json!("B")));
        // Control: a matching reverse from the same side of the line.
        let matched = run(([0.4, 1.55, 1.6], [0.7, 1.5, 0.], 30.));
        for code in AXIS {
            assert!(codes(&matched, code).is_empty(), "{code}: {matched}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn actor_and_prop_jumps_and_holder_changes_respect_expected_windows() {
        let server = server();
        let path = scene();
        let side: Shot = ([1.2, 1.6, 3.2], [0.2, 1.3, 0.], 40.);
        let hold = |actor: &str, w: [f32; 3]| {
            let reach: Vec<Value> = [0f32, 1.99, 2.]
                .iter()
                .zip(w)
                .map(|(t, w)| json!({"time":t,"limb":"right_arm","weight":w,"grip":w,"target":{"position":[0,0,0],"relative_to":"P"}}))
                .collect();
            json!({"target":actor,"reach":reach})
        };
        let mut req = request(&path, &[(0., FRONT), (2., side)]);
        req["actors"][0]["keys"] = json!([
            key(0., [-0.7, 0.85, 0.], 90.),
            key(1.99, [-0.7, 0.85, 0.], 90.),
            key(2., [-0.4, 0.85, 0.], 90.),
            key(4., [-0.4, 0.85, 0.], 90.)
        ]);
        req["actors"][2]["keys"] = json!([{"time":0,"position":[-0.3,1.0,0.1]},{"time":1.99,"position":[-0.3,1.0,0.1]},{"time":2,"position":[0.3,1.0,0.1]},{"time":4,"position":[0.3,1.0,0.1]}]);
        req["acting"] = json!([hold("A", [1., 1., 0.]), hold("B", [0., 0., 1.])]);
        req["continuity"] = json!({"aspects":["horizontal"]});
        let r = meta(&server.direct(&req).unwrap())["continuity"].clone();
        let one = |code: &str| {
            let v = codes(&r, code);
            assert_eq!(v.len(), 1, "{code}: {r}");
            v[0].clone()
        };
        let jump = one("actor_position_jump");
        assert_eq!(
            (jump["severity"].as_str(), jump["subjects"].clone()),
            (Some("warning"), json!(["A"]))
        );
        assert!(
            (jump["evidence"]["distance_m"].as_f64().unwrap() - 0.3).abs() < 0.02,
            "{jump}"
        );
        let prop = one("prop_position_jump");
        assert_eq!(prop["subjects"], json!(["P"]));
        let holder = one("prop_holder_change");
        assert_eq!(
            holder["before"]["holders"],
            json!(["A.right_arm"]),
            "{holder}"
        );
        assert_eq!(
            holder["after"]["holders"],
            json!(["B.right_arm"]),
            "{holder}"
        );
        assert_eq!(holder["severity"], "warning");
        // Expected windows keep the evidence as info and name the window.
        req["continuity"] = json!({"aspects":["horizontal"],"expected":[
            {"kind":"handoff","start":1.5,"end":2.5,"targets":["P"]},
            {"kind":"time_jump","start":1.9,"end":2.1,"targets":["A","P"],"note":"later that night"}]});
        let r = meta(&server.direct(&req).unwrap())["continuity"].clone();
        for (code, kind) in [
            ("actor_position_jump", "time_jump"),
            ("prop_position_jump", "time_jump"),
            ("prop_holder_change", "handoff"),
        ] {
            let v = codes(&r, code);
            assert_eq!(v.len(), 1, "{code}: {r}");
            assert_eq!(v[0]["severity"], "info", "{code}");
            assert_eq!(v[0]["expected"]["kind"], kind, "{code}");
        }
        assert_ne!(r["status"], "issues", "{r}");
        // Control: smooth continuous motion through the cut is not a jump.
        let mut smooth = request(&path, &[(0., FRONT), (2., side)]);
        smooth["actors"][2]["keys"] =
            json!([{"time":0,"position":[-0.3,1.0,0.1]},{"time":4,"position":[0.3,1.0,0.1]}]);
        smooth["actors"][0]["keys"] = json!([
            key(0., [-0.9, 0.85, 0.], 60.),
            key(4., [-0.5, 0.85, 0.], 120.)
        ]);
        smooth["continuity"] = json!({"aspects":["horizontal"]});
        let r = meta(&server.direct(&smooth).unwrap())["continuity"].clone();
        for code in [
            "actor_position_jump",
            "actor_orientation_jump",
            "prop_position_jump",
            "prop_holder_change",
        ] {
            assert!(codes(&r, code).is_empty(), "{code}: {r}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn insert_between_opposite_sides_is_neutral_not_a_false_positive() {
        let server = server();
        let path = scene();
        let insert: Shot = ([-0.3, 1.05, -0.45], [-0.3, 1.0, 0.1], 25.);
        let back: Shot = ([0., 1.5, -4.], [0., 1.3, 0.], 45.);
        let mut req = request(&path, &[(0., FRONT), (2., insert), (3., FRONT)]);
        req["continuity"] = json!({"aspects":["horizontal"]});
        let r = meta(&server.direct(&req).unwrap())["continuity"].clone();
        for code in AXIS {
            assert!(codes(&r, code).is_empty(), "{code}: {r}");
        }
        assert_eq!(r["cuts"][0]["after"][0]["kind"], "insert", "{r}");
        assert_eq!(r["cuts"][1]["before"][0]["kind"], "insert", "{r}");
        // An insert followed by a cut to the other side is still neutral; the deliberate
        // cross straight from FRONT to back is not, unless it is marked as expected.
        let mut cross = request(&path, &[(0., FRONT), (2., back)]);
        cross["continuity"] =
            json!({"aspects":["horizontal"],"expected":[{"kind":"line_cross","start":2,"end":2}]});
        let r = meta(&server.direct(&cross).unwrap())["continuity"].clone();
        let flip = codes(&r, "screen_order_flip");
        assert_eq!(flip.len(), 1, "{r}");
        assert_eq!(flip[0]["severity"], "info");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn continuity_options_are_validated() {
        let server = server();
        let path = scene();
        for bad in [
            json!({"expected":[{"kind":"handoff","start":3,"end":1}]}),
            json!({"expected":[{"kind":"handoff","start":1,"end":2,"targets":["Ghost"]}]}),
            json!({"expected":[{"kind":"handoff","start":1,"end":9}]}),
            json!({"expected":[{"kind":"teleport","start":1,"end":2}]}),
            json!({"focus":[{"time":2},{"time":1}]}),
            json!({"focus":[{"time":1e39}]}),
            json!({"focus":[{"time":1,"target":{"name":"Ghost"}}]}),
            json!({"actors":["Ghost"]}),
            json!({"aspects":[]}),
            json!({"colour":true}),
            json!(3),
        ] {
            let mut req = request(&path, &[(0., FRONT), (2., FRONT)]);
            req["continuity"] = bad.clone();
            assert!(server.direct(&req).is_err(), "{bad}");
        }
        std::fs::remove_file(path).unwrap();
    }

    /// The real photo-reveal recipe composed for 9:16: the lowered photo leaves the vertical
    /// frame at the 3.6 s reveal while the authored focus still holds it until 4.2 s.
    #[test]
    fn photo_reveal_focus_on_a_photo_leaving_the_vertical_frame_is_reported_not_overridden() {
        use luro_core::asset_studio as lib;
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/photo-reveal.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), manifest.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let mut args = Value::Null;
        for step in example["requests"].as_array().unwrap() {
            let mut a = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                a["project_dir"] = json!(root);
                server.assets_3d(&a).unwrap();
            } else {
                a["scene_path"] = json!(scene);
                args = a;
            }
        }
        args["preview"] = json!(true);
        args["format"] = json!("vertical");
        args["framing"] = json!("native");
        args.as_object_mut().unwrap().remove("times");
        args["director"]["visibility"] = json!({"aspect":"vertical"});
        let plain = meta(&server.direct(&args).unwrap());
        args["continuity"] = json!(true);
        let out = meta(&server.direct(&args).unwrap());
        assert_eq!(
            out["track"], plain["track"],
            "authored focus is never overridden"
        );
        let r = &out["continuity"];
        let off: Vec<_> = codes(r, "focus_target_off_screen")
            .into_iter()
            .filter(|f| f["subjects"] == json!(["Photo.card"]))
            .collect();
        assert_eq!(off.len(), 1, "{r}");
        let f = off[0];
        assert_eq!(f["severity"], "warning");
        assert_eq!(f["evidence"]["aspect"], "vertical");
        // Measured: the lowered photo exits the 9:16 frame at its side edge (ndc x < -1).
        assert_ne!(f["evidence"]["axis"], "behind_camera", "{f}");
        let (s, e) = (f["start"].as_f64().unwrap(), f["end"].as_f64().unwrap());
        assert!((3.55..=3.75).contains(&s), "{f}");
        assert!((3.9..=4.25).contains(&e), "{f}");
        assert!((f["evidence"]["cue_time"].as_f64().unwrap() - 1.6).abs() < 1e-4);
        assert!((f["evidence"]["active_until"].as_f64().unwrap() - 4.2).abs() < 1e-4);
        // Saved-shot review: the same check from continuity.focus on the saved track.
        args["preview"] = json!(false);
        args.as_object_mut().unwrap().remove("continuity");
        server.direct(&args).unwrap();
        let review = meta(
            &server
                .direct(
                    &json!({"scene_path":scene,"format":"vertical","framing":"native",
            "continuity":{"focus":args["director"]["focus"]["cues"].clone()}}),
                )
                .unwrap(),
        );
        assert_eq!(review["saved"], false);
        assert_eq!(
            codes(&review["continuity"], "focus_target_off_screen")
                .iter()
                .filter(|f| f["subjects"] == json!(["Photo.card"]))
                .count(),
            1,
            "{}",
            review["continuity"]
        );
    }
}
