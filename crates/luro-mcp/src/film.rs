//! Opt-in film direction for the `director` input of `luro_direct_3d` (Cinema 36 to 38).
//!
//! * `beats` (Cinema 36): narrative beats with an intent, a named primary and optional
//!   secondary, explicit timing and intensity, planned into motivated coverage (master,
//!   over-the-shoulder, singles, action and inserts on small moving props) by the
//!   intelligent director, which keeps the screen axis, headroom, static occlusion and the
//!   output aspect.
//! * `camera` on a beat (Cinema 37): locked, follow, shoulder handheld, steadicam or a slow
//!   push-in, baked into ordinary camera keys played on the camera rail.
//! * `focus` (Cinema 38): focus that tracks named actors (eyes or head) and objects (origin
//!   or offset) with timed eased rack pulls, baked as ordinary lens focus keys measured
//!   from the final camera.
//!
//! Everything compiles once to existing tracks; playback needs nothing from this module.
use glam::Vec3;
use luro_core::{
    film_direction::{self as fd, CameraMove, CameraStyle},
    film_lens::{FilmLens, FocusKey},
    ActorTrack,
};
use serde::{Deserialize, Serialize};

/// What a beat is about; it chooses the default framing and camera move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Establish,
    Dialogue,
    Tension,
    Reveal,
    Reaction,
    Action,
}

/// An insert shot on a small moving prop, framed at its origin plus `offset` (prop space).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Insert {
    pub prop: String,
    #[serde(default)]
    pub offset: [f32; 3],
    /// Insert length from the beat start; defaults to the whole beat.
    #[serde(default)]
    pub duration: Option<f32>,
}

fn mid() -> f32 {
    0.5
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Beat {
    pub start: f32,
    pub duration: f32,
    pub intent: Intent,
    pub primary: String,
    #[serde(default)]
    pub secondary: Option<String>,
    /// 0 (restrained) to 1 (strong): tightens the lens and strengthens the default move.
    #[serde(default = "mid")]
    pub intensity: f32,
    #[serde(default)]
    pub insert: Option<Insert>,
    /// Reveal beats only: absolute time of the cut to the revealed primary.
    #[serde(default)]
    pub reveal_at: Option<f32>,
    /// Camera move of the beat's shots; defaults depend on the intent.
    #[serde(default)]
    pub camera: Option<CameraMove>,
    #[serde(default)]
    pub text: String,
}

/// Which point of a target the focus tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Point {
    /// Measured eye point of the drawn head (or the classic head height without a rig).
    #[default]
    Eyes,
    /// 6 cm above the eye point.
    Head,
    /// The track origin plus `offset` in the target's own space (props).
    Origin,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FocusTarget {
    pub name: String,
    #[serde(default)]
    pub point: Point,
    #[serde(default)]
    pub offset: [f32; 3],
}

fn rack() -> f32 {
    0.6
}
fn settle() -> f32 {
    0.15
}
fn strength() -> f32 {
    0.95
}
fn range() -> f32 {
    1.25
}

/// From `time`, pull focus to `target` (or back to the shot's subject when omitted) over
/// `rack` seconds plus an ease-out `settle`, then hold on it while it moves.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusCue {
    pub time: f32,
    #[serde(default)]
    pub target: Option<FocusTarget>,
    #[serde(default = "rack")]
    pub rack: f32,
    #[serde(default = "settle")]
    pub settle: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusPlan {
    #[serde(default)]
    pub cues: Vec<FocusCue>,
    #[serde(default = "strength")]
    pub strength: f32,
    #[serde(default = "range")]
    pub range: f32,
}

/// Framing of one planned shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Frame {
    Master,
    Single,
    OverShoulder,
    Action,
    Insert,
}

/// One shot planned from a beat.
#[derive(Debug, Clone)]
pub(crate) struct Part {
    pub start: f32,
    pub frame: Frame,
    pub subject: Option<usize>,
    pub partner: Option<usize>,
    pub fov: f32,
    pub style: CameraMove,
    pub intent: Intent,
    pub reason: String,
    pub focus: FocusTarget,
}

/// Measured diagnostics of one final shot.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FilmShot {
    pub start: f32,
    pub end: f32,
    pub intent: Option<Intent>,
    pub kind: &'static str,
    pub subject: Option<String>,
    pub style: CameraStyle,
    pub reason: String,
    /// Largest camera travel between 1/60 s samples of the final camera inside the shot.
    pub max_step_m: f32,
    /// Fraction of 1/24 s samples with the subject point inside the frame.
    pub in_frame: f32,
    /// Fraction of samples whose face keeps 12 cm of headroom inside the frame (1 for inserts).
    pub headroom: f32,
    /// Normalised screen position of the subject point at the start, middle and end.
    pub screen: Vec<[f32; 2]>,
    /// What automatic focus tracks in this shot.
    pub auto_focus: FocusTarget,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FocusSample {
    pub time: f32,
    pub target: String,
    /// Axial depth computed from the final camera.
    pub depth: f32,
    /// Depth the lens track gives at that time (what the renderer uses).
    pub lens: f32,
    pub blend: f32,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct FocusReport {
    pub keys: usize,
    pub samples: Vec<FocusSample>,
    /// Times where the target was nearer than the 1 m lens minimum and was clamped.
    pub clamped_near: Vec<f32>,
    /// Behind-camera or unavailable targets and the depth held instead.
    pub guarded: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct FilmReport {
    pub shots: Vec<FilmShot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<FocusReport>,
    pub partial: Vec<String>,
}

/// Known limits reported with every film direction result.
pub const LIMITS: &[&str] = &[
    "Coverage is planned from actor roots, measured eye points and static scene meshes; skinned limbs, props and project GLBs do not occlude.",
    "Insert framing uses the prop origin plus offset, not the prop's drawn extent.",
    "Handheld and steadicam are baked as camera keys on the rail; roll is not modelled because camera keys have no roll.",
    "Focus depths below the 1 m lens minimum are clamped and listed in clamped_near.",
    "Focus keys are measured for the composed aspect; other formats or auto framing may shift framing but keep the camera position.",
];

fn finite3(v: [f32; 3], max: f32) -> bool {
    let v = Vec3::from_array(v);
    v.is_finite() && v.length() <= max
}

/// Validate beats and plan their shots in time order. `index` resolves a track name.
pub(crate) fn parts(
    beats: &[Beat],
    duration: f32,
    min_shot: f32,
    index: &dyn Fn(&str) -> Option<usize>,
) -> Result<Vec<Part>, String> {
    if beats.len() > 64 {
        return Err("Up to 64 beats".into());
    }
    let known = |n: &str| index(n).ok_or_else(|| format!("Unknown beat target {n}"));
    let mut out = Vec::new();
    let mut last_end = 0f32;
    for (k, b) in beats.iter().enumerate() {
        let end = b.start + b.duration;
        if !b.start.is_finite() || !b.duration.is_finite() || b.start < last_end - 1e-4 {
            return Err(format!(
                "Beat {k} must start at or after the end of the previous beat"
            ));
        }
        if b.duration < min_shot - 1e-4 || end > duration + 1e-4 {
            return Err(format!(
                "Beat {k} must last at least min_shot and end within the take"
            ));
        }
        if !(0.0..=1.).contains(&b.intensity) || b.text.chars().count() > 500 {
            return Err(format!(
                "Beat {k} needs intensity 0 to 1 and text up to 500 characters"
            ));
        }
        let p = known(&b.primary)?;
        let s = match &b.secondary {
            Some(n) => {
                let s = known(n)?;
                if s == p {
                    return Err(format!("Beat {k} has the same primary and secondary"));
                }
                Some(s)
            }
            None => None,
        };
        if let Some(c) = &b.camera {
            c.validate()?;
        }
        let insert = match &b.insert {
            Some(i) => {
                let q = known(&i.prop)?;
                if Some(q) == s || q == p {
                    return Err(format!(
                        "Beat {k}: the insert prop must not be the primary or secondary"
                    ));
                }
                if !finite3(i.offset, 2.) {
                    return Err(format!(
                        "Beat {k}: insert offset must be finite and within 2 m"
                    ));
                }
                let len = i.duration.unwrap_or(b.duration);
                if b.reveal_at.is_some() && i.duration.is_some() {
                    return Err(format!(
                        "Beat {k}: a reveal insert lasts until reveal_at; omit its duration"
                    ));
                }
                if !(len >= min_shot - 1e-4 && len <= b.duration + 1e-4)
                    || (len < b.duration - 1e-4 && b.duration - len < min_shot - 1e-4)
                {
                    return Err(format!("Beat {k}: insert and the rest of the beat must each last at least min_shot"));
                }
                Some((q, len, i.offset))
            }
            None => None,
        };
        let reveal = match b.reveal_at {
            Some(_) if b.intent != Intent::Reveal => {
                return Err(format!("Beat {k}: reveal_at needs intent reveal"));
            }
            Some(r) => {
                let late = r <= end - min_shot + 1e-4;
                let early = (r - b.start).abs() < 1e-4 || r - b.start >= min_shot - 1e-4;
                if !(r.is_finite() && r >= b.start - 1e-4 && late && early) {
                    return Err(format!("Beat {k}: reveal_at must leave min_shot before and after the cut inside the beat"));
                }
                r
            }
            None => b.start,
        };
        if b.reveal_at.is_some() && reveal > b.start && insert.is_none() && s.is_none() {
            // A wide hold before the reveal is fine; nothing to reject.
        }
        last_end = end;
        let i = b.intensity;
        let mv = |style, strength: f32, push: f32| CameraMove {
            strength,
            push,
            ..CameraMove::new(style)
        };
        let style = b.camera.unwrap_or(match b.intent {
            Intent::Establish => mv(CameraStyle::Steadicam, 0.35, 0.2),
            Intent::Dialogue => mv(CameraStyle::Follow, 0.5, 0.2),
            Intent::Tension => mv(CameraStyle::PushIn, 0.5, 0.12 + 0.18 * i),
            Intent::Reveal => mv(CameraStyle::PushIn, 0.5, 0.08 + 0.14 * i),
            Intent::Reaction => mv(CameraStyle::Locked, 0.5, 0.2),
            Intent::Action => mv(CameraStyle::Handheld, 0.35 + 0.5 * i, 0.2),
        });
        let eyes = |n: &str| FocusTarget {
            name: n.to_string(),
            point: Point::Eyes,
            offset: [0.; 3],
        };
        let name = |x: usize| {
            if x == p {
                b.primary.as_str()
            } else {
                b.secondary.as_deref().unwrap_or_default()
            }
        };
        let part = |start: f32,
                    frame,
                    subject: Option<usize>,
                    partner,
                    fov: f32,
                    style,
                    reason: String,
                    focus| Part {
            start,
            frame,
            subject,
            partner,
            fov,
            style,
            intent: b.intent,
            reason,
            focus,
        };
        let mut main_start = b.start;
        let insert_part = |(q, _, off): (usize, f32, [f32; 3]), why: String| {
            let prop = &b.insert.as_ref().expect("insert").prop;
            let follow = b.camera.unwrap_or(CameraMove::new(CameraStyle::Follow));
            part(
                b.start,
                Frame::Insert,
                Some(q),
                None,
                22. - 6. * i,
                follow,
                why,
                FocusTarget {
                    name: prop.clone(),
                    point: Point::Origin,
                    offset: off,
                },
            )
        };
        if b.intent == Intent::Reveal {
            if reveal > b.start + 1e-4 {
                let pre = if let Some(ins) = insert {
                    insert_part(
                        ins,
                        format!(
                            "reveal: withhold {} on an insert of {} until {reveal:.2} s",
                            b.primary,
                            b.insert.as_ref().expect("insert").prop
                        ),
                    )
                } else if let Some(s) = s {
                    part(
                        b.start,
                        Frame::Single,
                        Some(s),
                        None,
                        30. - 8. * i,
                        style,
                        format!(
                            "reveal: hold on {} before {} is revealed at {reveal:.2} s",
                            name(s),
                            b.primary
                        ),
                        eyes(name(s)),
                    )
                } else {
                    part(
                        b.start,
                        Frame::Master,
                        None,
                        None,
                        40. - 8. * i,
                        style,
                        format!(
                            "reveal: wide hold before {} is revealed at {reveal:.2} s",
                            b.primary
                        ),
                        eyes(&b.primary),
                    )
                };
                out.push(pre);
            }
            out.push(part(
                reveal,
                Frame::Single,
                Some(p),
                None,
                30. - 10. * i,
                style,
                format!(
                    "reveal: cut on the reveal to {} at {reveal:.2} s",
                    b.primary
                ),
                eyes(&b.primary),
            ));
            continue;
        }
        if let Some(ins) = insert {
            let prop = &b.insert.as_ref().expect("insert").prop;
            out.push(insert_part(
                ins,
                format!(
                    "{:?}: insert on the moving prop {prop}, framed at its origin",
                    b.intent
                )
                .to_lowercase(),
            ));
            main_start = b.start + ins.1;
            if main_start >= end - 1e-4 {
                continue;
            }
        }
        let (frame, partner, fov, why) = match (b.intent, s) {
            (Intent::Establish, _) => (
                Frame::Master,
                None,
                40. - 8. * i,
                "establish: wide master sets the geography".to_string(),
            ),
            (Intent::Dialogue, Some(s)) => (
                Frame::OverShoulder,
                Some(s),
                32. - 8. * i,
                format!(
                    "dialogue: over the shoulder of {} onto {}, camera side of the axis",
                    name(s),
                    b.primary
                ),
            ),
            (Intent::Dialogue, None) => (
                Frame::Single,
                None,
                30. - 8. * i,
                format!("dialogue: single on {}", b.primary),
            ),
            (Intent::Tension, _) => (
                Frame::Single,
                None,
                28. - 10. * i,
                format!("tension: tightening single on {}", b.primary),
            ),
            (Intent::Reaction, _) => (
                Frame::Single,
                None,
                26. - 8. * i,
                format!("reaction: single on {}", b.primary),
            ),
            (Intent::Action, _) => (
                Frame::Action,
                None,
                48. - 8. * i,
                format!("action: wide enough to read {}'s full body", b.primary),
            ),
            (Intent::Reveal, _) => unreachable!(),
        };
        let subject = (frame != Frame::Master).then_some(p);
        out.push(part(
            main_start,
            frame,
            subject,
            partner,
            fov,
            style,
            why,
            eyes(&b.primary),
        ));
    }
    Ok(out)
}

/// Validate a focus plan against the take and the directed names.
pub(crate) fn validate_focus(
    plan: &FocusPlan,
    duration: f32,
    known: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    if plan.cues.len() > 256
        || !(0.0..=1.5).contains(&plan.strength)
        || !(1.0..=500.).contains(&plan.range)
    {
        return Err("Focus needs up to 256 cues, strength 0 to 1.5 and range 1 to 500".into());
    }
    let mut free = -1f32;
    for c in &plan.cues {
        if !c.time.is_finite() || !(0.0..=duration).contains(&c.time) || c.time < free - 1e-4 {
            return Err(format!("Focus cue at {} s must be inside the take and start after the previous pull has settled", c.time));
        }
        if !(0.0..=5.).contains(&c.rack) || !(0.0..=2.).contains(&c.settle) {
            return Err("Focus rack must be 0 to 5 s and settle 0 to 2 s".into());
        }
        if let Some(t) = &c.target {
            if !known(&t.name) {
                return Err(format!("Unknown focus target {}", t.name));
            }
            if !finite3(t.offset, 2.) {
                return Err("Focus offset must be finite and within 2 m".into());
            }
        }
        free = c.time + c.rack + c.settle;
    }
    Ok(())
}

/// World point of a focus target at `t`, or `None` when the track has no sample.
pub fn target_point(
    actors: &[ActorTrack],
    geo: &crate::visibility::Geometry,
    target: &FocusTarget,
    t: f32,
) -> Option<Vec3> {
    let i = actors.iter().position(|a| a.target == target.name)?;
    let s = actors[i].sample(t, Vec3::ONE)?;
    let off = Vec3::from_array(target.offset);
    let eyes = || {
        geo.face(i, t)
            .unwrap_or(s.model.w_axis.truncate() + Vec3::Y * crate::director::HEAD)
    };
    Some(match target.point {
        Point::Origin => s.model.transform_point3(off),
        Point::Eyes => eyes() + off,
        Point::Head => eyes() + Vec3::Y * 0.06 + off,
    })
}

fn label(t: &FocusTarget) -> String {
    let p = match t.point {
        Point::Eyes => "eyes",
        Point::Head => "head",
        Point::Origin => "origin",
    };
    format!("{}:{p}", t.name)
}

/// Camera at `t` as `(eye, forward)`.
pub type CameraAt<'a> = &'a dyn Fn(f32) -> Option<(Vec3, Vec3)>;
/// World point of a focus target at `t`.
pub type PointAt<'a> = &'a dyn Fn(&FocusTarget, f32) -> Option<Vec3>;

/// Bake focus keys from the final camera: dense keys every 1/12 s (fewer for long takes),
/// a key just before and at every cut, and keys at each pull's start, rack end and settle.
/// Depths are axial and camera-relative, interpolated in optical power during pulls,
/// clamped to the 1 m lens minimum and held at the last valid depth when a target is behind
/// the camera or has no sample.
pub fn plan_focus(
    plan: &FocusPlan,
    shots: &[FilmShot],
    cuts: &[f32],
    duration: f32,
    sample_times: &[f32],
    camera: CameraAt,
    point: PointAt,
) -> Result<(FilmLens, FocusReport), String> {
    let step = (1f32 / 12.).max(duration / 800.);
    let n = (duration / step).ceil() as usize;
    let mut times: Vec<f32> = (0..=n).map(|k| (k as f32 * step).min(duration)).collect();
    for &c in cuts {
        times.extend([c - 0.004, c].into_iter().filter(|t| *t > 0.));
    }
    for c in &plan.cues {
        times.extend(
            [c.time, c.time + c.rack, c.time + c.rack + c.settle]
                .into_iter()
                .filter(|t| *t <= duration),
        );
    }
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let auto = |t: f32| {
        shots
            .iter()
            .rev()
            .find(|s| s.start <= t + 1e-5)
            .or(shots.first())
            .map(|s| s.auto_focus.clone())
    };
    let cues = &plan.cues;
    let mut report = FocusReport::default();
    let mut last: Option<f32> = None;
    let mut eval = |t: f32, report: &mut FocusReport, record: bool| -> Option<(f32, String, f32)> {
        let (eye, fwd) = camera(t)?;
        let k = cues.partition_point(|c| c.time <= t);
        let to = if k == 0 {
            auto(t)
        } else {
            cues[k - 1].target.clone().or_else(|| auto(t))
        };
        let (from, b) = if k == 0 {
            (None, 1.)
        } else {
            let prev = if k >= 2 {
                cues[k - 2].target.clone().or_else(|| auto(t))
            } else {
                auto(t)
            };
            let c = &cues[k - 1];
            (prev, fd::rack_blend(t, c.time, c.rack, c.settle))
        };
        let depth = |g: &Option<FocusTarget>| {
            g.as_ref()
                .and_then(|g| point(g, t))
                .and_then(|p| fd::axial_depth(eye, fwd, p))
        };
        let dt = depth(&to);
        let df = if b < 1. { depth(&from) } else { None };
        let name = to.as_ref().map_or("none".to_string(), label);
        let raw = match (df, dt) {
            (Some(a), Some(c)) => Some(fd::optical_mix(a.max(fd::MIN_AXIAL), c, b)),
            (None, Some(c)) => Some(c),
            (Some(a), None) => Some(a),
            (None, None) => None,
        };
        let d = match raw {
            Some(d) => d,
            None => {
                let held = last.unwrap_or(3.);
                if record && report.guarded.len() < 32 {
                    let why = match to.as_ref().and_then(|g| point(g, t)) {
                        Some(_) => "is behind the camera",
                        None => "has no sample",
                    };
                    report
                        .guarded
                        .push(format!("{t:.3} s: {name} {why}; held {held:.2} m"));
                }
                held
            }
        };
        if dt.is_none() && raw.is_some() && record && report.guarded.len() < 32 {
            report.guarded.push(format!(
                "{t:.3} s: {name} is behind the camera or has no sample during the pull"
            ));
        }
        if d < 1. && record && report.clamped_near.len() < 64 {
            report.clamped_near.push((t * 1000.).round() / 1000.);
        }
        let d = d.clamp(1., 500.);
        if record {
            last = Some(d);
        }
        Some((d, name, b))
    };
    let mut focus = Vec::with_capacity(times.len());
    for t in times {
        if let Some((d, _, _)) = eval(t, &mut report, true) {
            focus.push(FocusKey {
                time: t,
                distance: d,
            });
        }
    }
    let lens = FilmLens {
        focus,
        strength: plan.strength,
        range: plan.range,
        handheld: 0.,
    };
    lens.validate(duration)?;
    report.keys = lens.focus.len();
    let probes: Vec<f32> = if sample_times.is_empty() {
        (0..=((duration / 0.5) as usize).min(64))
            .map(|k| k as f32 * 0.5)
            .filter(|t| *t <= duration)
            .collect()
    } else {
        sample_times
            .iter()
            .copied()
            .filter(|t| (0.0..=duration).contains(t))
            .take(64)
            .collect()
    };
    let mut scratch = FocusReport::default();
    for t in probes {
        if let Some((d, target, blend)) = eval(t, &mut scratch, false) {
            let r = |v: f32| (v * 1000.).round() / 1000.;
            report.samples.push(FocusSample {
                time: t,
                target,
                depth: r(d),
                lens: r(lens.focus_at(t, cuts).unwrap_or(d)),
                blend: r(blend),
            });
        }
    }
    Ok((lens, report))
}

/// Two still keys spanning the take; replaced by the film bake before validation.
pub(crate) fn placeholder(duration: f32) -> Vec<luro_core::CinematicKeyframe> {
    [0., duration.max(0.1)]
        .into_iter()
        .map(|time| luro_core::CinematicKeyframe {
            time,
            camera_pos: [0., 1.6, 6.],
            camera_target: [0., 1., 0.],
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        })
        .collect()
}

/// Bake a director with beats or focus on the scene's final tracks (after choreography, so
/// compiled prop keys count), store the keys, cuts, rail and lens, and measure focus on the
/// export camera ([`luro_render::movie::frame_camera`]) for the composed aspect and framing.
pub(crate) fn compile_in_scene(
    doc: &mut luro_core::SceneDocument,
    director: crate::director::Director,
    format: luro_render::movie::VideoFormat,
    framing: luro_render::movie::Framing,
    times: Option<&[f32]>,
) -> Result<crate::director::Report, String> {
    use crate::director::Aspect;
    use luro_render::movie::{self, Framing, VideoFormat};
    let actors = doc
        .cinematic_track
        .as_ref()
        .ok_or("Missing track")?
        .actors
        .clone();
    let duration = director.duration;
    let vis = director.visibility.clone();
    let smart = !director.beats.is_empty() || vis.is_some();
    let mut geometry = crate::visibility::from_scene(doc, &actors, duration)?;
    if vis.as_ref().is_some_and(|v| !v.scene_geometry) {
        geometry.occluders.clear();
        geometry.ignored.clear();
    }
    let aspect = vis.as_ref().map_or(Aspect::Horizontal, |v| v.aspect);
    let plan = director.focus.clone().unwrap_or(FocusPlan {
        cues: vec![],
        strength: strength(),
        range: range(),
    });
    let (keys, cuts, lens, mut report) = director.bake_with(&actors, &geometry)?;
    {
        let t = doc.cinematic_track.as_mut().ok_or("Missing track")?;
        t.keyframes = keys;
        t.cuts = cuts;
        t.camera_rail = smart;
        t.lens = Some(lens);
    }
    let track = doc.cinematic_track.clone().ok_or("Missing track")?;
    let ratio = if aspect == Aspect::Vertical {
        9. / 16.
    } else {
        16. / 9.
    };
    if let Some(film) = report.film.as_mut() {
        let camera = |t: f32| {
            movie::frame_camera(&track, t, ratio, framing)
                .ok()
                .map(|c| (c.position, c.target - c.position))
        };
        let point = |g: &FocusTarget, t: f32| target_point(&actors, &geometry, g, t);
        let (mut l, rep) = plan_focus(
            &plan,
            &film.shots,
            &track.cuts,
            duration,
            times.unwrap_or(&[]),
            &camera,
            &point,
        )?;
        l.handheld = track.lens.as_ref().map_or(0., |x| x.handheld);
        film.focus = Some(rep);
        if let Some(t) = doc.cinematic_track.as_mut() {
            t.lens = Some(l);
        }
    }
    if smart {
        let matches = match aspect {
            Aspect::Vertical => format == VideoFormat::Vertical && framing == Framing::Native,
            Aspect::Horizontal => format == VideoFormat::Horizontal,
        };
        if !matches {
            report.warnings.push("Keys and focus are composed for the director aspect; frames in another format or framing are not composition-checked".into());
        }
    }
    Ok(report)
}

/// JSON schema of the `beats` property of `director`.
pub(crate) fn beats_schema() -> serde_json::Value {
    use serde_json::json;
    json!({"type":"array","maxItems":64,
        "description":"Opt-in narrative beats (replaces cues; turns on the intelligent director with default visibility). Each beat plans motivated coverage: establish = wide master, dialogue = over the shoulder of secondary onto primary (single without secondary), tension = tightening single with a push-in, reveal = hold on the secondary or an insert, then cut to the primary at reveal_at, reaction = locked single, action = handheld wide. An insert frames a small moving prop at its origin. Identical consecutive framings continue without a cut. Beats are in time order, never overlap and last at least min_shot.",
        "items":{"type":"object","additionalProperties":false,"required":["start","duration","intent","primary"],"properties":{
        "start":{"type":"number","minimum":0},"duration":{"type":"number","minimum":0.5,"maximum":600},
        "intent":{"enum":["establish","dialogue","tension","reveal","reaction","action"]},
        "primary":{"type":"string","maxLength":128},"secondary":{"type":"string","maxLength":128},
        "intensity":{"type":"number","minimum":0,"maximum":1,"default":0.5},
        "insert":{"type":"object","additionalProperties":false,"required":["prop"],"properties":{
            "prop":{"type":"string","maxLength":128},"offset":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":-2,"maximum":2}},
            "duration":{"type":"number","minimum":0.5,"maximum":600}}},
        "reveal_at":{"type":"number","minimum":0},
        "camera":camera_schema(),
        "text":{"type":"string","maxLength":500}}}})
}

/// JSON schema of a beat camera move.
pub(crate) fn camera_schema() -> serde_json::Value {
    serde_json::json!({"type":"object","additionalProperties":false,"required":["style"],
        "description":"locked: static. follow: rigid tracking. handheld: follow plus band-limited shoulder drift (up to 1.6 cm and 0.35 degrees at strength 1, 0.23 to 1.53 Hz). steadicam: smoothed tracking that leads the subject by lead seconds. push_in: eased dolly covering push of the distance by the shot end.",
        "properties":{"style":{"enum":["locked","follow","handheld","steadicam","push_in"]},
        "strength":{"type":"number","minimum":0,"maximum":1,"default":0.5},"lead":{"type":"number","minimum":0,"maximum":1.5,"default":0.35},
        "push":{"type":"number","minimum":0,"maximum":0.6,"default":0.2},"seed":{"type":"integer","minimum":0}}})
}

/// JSON schema of the `focus` property of `director`.
pub(crate) fn focus_schema() -> serde_json::Value {
    use serde_json::json;
    json!({"type":"object","additionalProperties":false,
        "description":"Opt-in dynamic focus baked into lens focus keys from the final camera (axial, camera-relative, clamped to 1 to 500 m). Before the first cue, focus tracks each shot's subject (eyes; inserts track the prop origin). A cue pulls to its target from time over rack seconds (eased in optical power) plus an ease-out settle, then holds on the moving target until the next cue, which may start only after the pull settled. Omit target to return to the shot subject. Behind-camera or missing samples hold the last depth and are reported.",
        "properties":{"strength":{"type":"number","minimum":0,"maximum":1.5,"default":0.95},"range":{"type":"number","minimum":1,"maximum":500,"default":1.25},
        "cues":{"type":"array","maxItems":256,"items":{"type":"object","additionalProperties":false,"required":["time"],"properties":{
            "time":{"type":"number","minimum":0},
            "target":{"type":"object","additionalProperties":false,"required":["name"],"properties":{
                "name":{"type":"string","maxLength":128},"point":{"enum":["eyes","head","origin"],"default":"eyes"},
                "offset":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":-2,"maximum":2}}}},
            "rack":{"type":"number","minimum":0,"maximum":5,"default":0.6},"settle":{"type":"number","minimum":0,"maximum":2,"default":0.15}}}}}})
}

/// Behavioural tests measured on the final camera the renderer samples (rail track).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::director::{Coverage, Director, HEAD};
    use crate::visibility::Geometry;
    use glam::Mat4;
    use luro_core::CinematicTrack;
    use serde_json::{json, Value};

    fn actors(v: Value) -> Vec<ActorTrack> {
        serde_json::from_value(v).unwrap()
    }
    /// A and B face each other across X; the photo P slides from A's hands to B's.
    fn stage() -> Vec<ActorTrack> {
        actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-0.7,0.85,0],"yaw":90}]},
            {"target":"B","keys":[{"time":0,"position":[0.7,0.85,0],"yaw":-90}]},
            {"target":"P","keys":[{"time":0,"position":[-0.35,1.0,0.05]},{"time":6,"position":[0.35,1.0,0.05]},{"time":12,"position":[0.35,1.0,0.05]}]}]))
    }
    /// Both actors stand still for 1 s, then walk 4 m along +Z in 4 s (a sudden start).
    fn walkers() -> Vec<ActorTrack> {
        actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-0.7,0.85,0]},{"time":1,"position":[-0.7,0.85,0]},{"time":5,"position":[-0.7,0.85,4]}]},
            {"target":"B","keys":[{"time":0,"position":[0.7,0.85,0]},{"time":1,"position":[0.7,0.85,0]},{"time":5,"position":[0.7,0.85,4]}]}]))
    }
    fn bake(v: Value, a: &[ActorTrack]) -> Result<Coverage, String> {
        serde_json::from_value::<Director>(v)
            .map_err(|e| e.to_string())?
            .bake_with(a, &Geometry::default())
    }
    fn film(c: &Coverage, a: &[ActorTrack]) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = c.0.clone();
        t.cuts = c.1.clone();
        t.actors = a.to_vec();
        t.camera_rail = true;
        t.lens = Some(c.2.clone());
        t
    }
    fn cam(t: &CinematicTrack, s: f32) -> (Vec3, Vec3, f32) {
        let k = t.sample(s).unwrap();
        (
            Vec3::from_array(k.camera_pos),
            Vec3::from_array(k.camera_target),
            k.fov_degrees,
        )
    }
    fn root(a: &[ActorTrack], n: &str, t: f32) -> Vec3 {
        a.iter()
            .find(|x| x.target == n)
            .unwrap()
            .sample(t, Vec3::ONE)
            .unwrap()
            .model
            .w_axis
            .truncate()
    }
    fn ndc(eye: Vec3, target: Vec3, fov: f32, p: Vec3) -> Vec3 {
        let c = Mat4::perspective_rh(fov.to_radians(), 16. / 9., 0.05, 1000.)
            * Mat4::look_at_rh(eye, target, Vec3::Y)
            * p.extend(1.);
        assert!(c.w > 0., "behind the camera");
        c.truncate() / c.w
    }
    fn beats() -> Value {
        json!({"duration":12,"min_shot":1,"beats":[
            {"start":0,"duration":2,"intent":"establish","primary":"A","secondary":"B"},
            {"start":2,"duration":2,"intent":"dialogue","primary":"A","secondary":"B","text":"Look."},
            {"start":4,"duration":2,"intent":"tension","primary":"B","insert":{"prop":"P"}},
            {"start":6,"duration":3,"intent":"reveal","primary":"B","secondary":"A","reveal_at":7},
            {"start":9,"duration":3,"intent":"reaction","primary":"A","intensity":0.8}]})
    }
    fn frames(from: f32, to: f32, hz: f32) -> Vec<f32> {
        let n = ((to - from) * hz) as usize;
        (0..n).map(|i| from + i as f32 / hz).collect()
    }

    #[test]
    fn beats_plan_motivated_coverage_on_one_side_with_tracked_insert() {
        let a = stage();
        let c = bake(beats(), &a).unwrap();
        assert_eq!(c.1, vec![2., 4., 6., 7., 9.]);
        let kinds: Vec<_> = c.3.shots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                "master",
                "over_shoulder",
                "insert",
                "single",
                "single",
                "single"
            ]
        );
        let who: Vec<_> =
            c.3.shots
                .iter()
                .map(|s| s.subject.clone().unwrap_or_default())
                .collect();
        assert_eq!(who, ["", "A", "P", "A", "B", "A"]);
        let f = c.3.film.as_ref().expect("film report");
        assert_eq!(f.shots.len(), 6);
        for s in &f.shots {
            assert!(s.intent.is_some() && !s.reason.is_empty(), "{s:?}");
            assert!(s.in_frame >= 0.95 && s.headroom >= 0.95, "{s:?}");
            assert_eq!(s.screen.len(), 3);
        }
        assert!(f.shots[4].reason.contains("reveal"), "{:?}", f.shots[4]);
        assert_eq!(c, bake(beats(), &a).unwrap(), "deterministic");
        assert_eq!(c.2.handheld, 0., "moves are baked, no runtime drift on top");
        // Screen axis: every camera key stays on one side of the A-B line (the X axis).
        let side = c.0[0].camera_pos[2].signum();
        assert!(
            c.0.iter().all(|k| k.camera_pos[2] * side > 0.3),
            "crossed the axis"
        );
        assert_eq!(c.0.iter().find(|k| k.time == 2.).unwrap().subtitle, "Look.");
        let track = film(&c, &a);
        // The insert tracks the moving prop near the frame centre and close to the lens.
        for t in frames(4.02, 5.98, 24.) {
            let (eye, target, fov) = cam(&track, t);
            let p = root(&a, "P", t);
            let s = ndc(eye, target, fov, p);
            assert!(s.x.abs() < 0.5 && s.y.abs() < 0.6, "prop at {s} at {t}");
            assert!(eye.distance(p) < 2.5, "insert too far at {t}");
        }
        // Singles keep the face inside the safe area with headroom.
        for (from, to, n) in [(6.02, 6.98, "A"), (7.02, 8.98, "B"), (9.02, 11.98, "A")] {
            for t in frames(from, to, 24.) {
                let (eye, target, fov) = cam(&track, t);
                let face = root(&a, n, t) + Vec3::Y * HEAD;
                let s = ndc(eye, target, fov, face);
                let top = ndc(eye, target, fov, face + Vec3::Y * 0.12);
                assert!(
                    s.x.abs() < 0.78 && s.y > -0.1 && top.y < 0.9,
                    "{n} at {s} at {t}"
                );
            }
        }
    }

    #[test]
    fn camera_is_continuous_except_at_authored_cuts() {
        let a = stage();
        let c = bake(beats(), &a).unwrap();
        let track = film(&c, &a);
        let dt = 1. / 240.;
        for t in frames(0., 11.99, 240.) {
            let crosses = c.1.iter().any(|&k| k > t && k <= t + dt);
            let step = cam(&track, t + dt).0.distance(cam(&track, t).0);
            assert!(crosses || step < 0.05, "jump of {step} m at {t}");
        }
        for &k in &c.1 {
            let before = cam(&track, k - 0.001).0;
            assert!(
                before.distance(cam(&track, k - 0.003).0) < 0.01,
                "interpolated into the next shot at {k}"
            );
            assert!(cam(&track, k).0.distance(before) > 0.05, "no cut at {k}");
        }
    }

    fn styled(camera: Value) -> (CinematicTrack, Coverage) {
        let a = walkers();
        let c = bake(json!({"duration":6,"min_shot":1,"beats":[{"start":0,"duration":6,"intent":"dialogue","primary":"A","secondary":"B","camera":camera}]}), &a).unwrap();
        (film(&c, &a), c)
    }

    #[test]
    fn camera_styles_move_as_specified() {
        let ts = frames(0., 5.99, 240.);
        let (follow, fc) = styled(json!({"style":"follow"}));
        assert!(fc.1.is_empty(), "one beat, one shot");
        let eye = |t: &CinematicTrack, s: f32| cam(t, s).0;
        // Locked: the camera never moves.
        let (locked, _) = styled(json!({"style":"locked"}));
        let e0 = eye(&locked, 0.);
        assert!(ts.iter().all(|&t| eye(&locked, t).distance(e0) < 1e-4));
        // Handheld: subtle drift around the follow path, continuous at 240 Hz.
        let (hand, _) = styled(json!({"style":"handheld","strength":1}));
        let (still, _) = styled(json!({"style":"handheld","strength":0}));
        let dev = ts
            .iter()
            .map(|&t| eye(&hand, t).distance(eye(&still, t)))
            .fold(0f32, f32::max);
        assert!(dev > 0.003 && dev < 0.03, "handheld deviation {dev}");
        let step = ts
            .windows(2)
            .map(|w| eye(&hand, w[1]).distance(eye(&hand, w[0])))
            .fold(0f32, f32::max);
        assert!(step < 0.02, "handheld step {step}");
        let (again, _) = styled(json!({"style":"handheld","strength":1}));
        assert_eq!(eye(&again, 2.345), eye(&hand, 2.345), "deterministic");
        // Steadicam: gentler acceleration than rigid follow at the sudden start, and a lead.
        let (steady, _) = styled(json!({"style":"steadicam","lead":0.4,"strength":0}));
        let accel = |t: &CinematicTrack| {
            let h = 1. / 24.;
            frames(0.1, 5.5, 48.)
                .into_iter()
                .map(|s| ((eye(t, s + h) - eye(t, s) * 2. + eye(t, s - h)) / (h * h)).length())
                .fold(0f32, f32::max)
        };
        assert!(
            accel(&steady) < accel(&follow) * 0.6,
            "{} vs {}",
            accel(&steady),
            accel(&follow)
        );
        let lead = eye(&steady, 3.).z - eye(&follow, 3.).z;
        assert!((lead - 0.4).abs() < 0.06, "lead {lead}");
        // Push-in: the camera closes in on the subject monotonically by the push fraction.
        let (push, _) = styled(json!({"style":"push_in","push":0.3}));
        let a = walkers();
        let dist = |s: f32| eye(&push, s).distance(root(&a, "A", s) + Vec3::Y * HEAD);
        assert!(
            ts.windows(2).all(|w| dist(w[1]) <= dist(w[0]) + 1e-3),
            "push-in must not back off"
        );
        let ratio = dist(6.) / dist(0.);
        assert!((ratio - 0.7).abs() < 0.03, "push ratio {ratio}");
    }

    fn focus_take(cues: Value) -> Result<(CinematicTrack, Coverage), String> {
        let a = stage();
        let c = bake(
            json!({"duration":6,"min_shot":1,"beats":[{"start":0,"duration":6,"intent":"dialogue","primary":"B","secondary":"A","camera":{"style":"locked"}}],
            "focus":{"cues":cues}}),
            &a,
        )?;
        Ok((film(&c, &a), c))
    }

    #[test]
    fn focus_tracks_prop_then_racks_to_face() {
        let a = stage();
        let (track, c) = focus_take(json!([
            {"time":0,"target":{"name":"P","point":"origin"},"rack":0,"settle":0},
            {"time":3,"target":{"name":"B"},"rack":1,"settle":0.2}]))
        .unwrap();
        let lens = track.lens.as_ref().unwrap();
        let depth = |t: f32, p: Vec3| {
            let (eye, target, _) = cam(&track, t);
            fd::axial_depth(eye, target - eye, p).unwrap().max(1.)
        };
        let face = |t: f32| root(&a, "B", t) + Vec3::Y * HEAD;
        let at = |t: f32| lens.focus_at(t, &track.cuts).unwrap();
        for t in frames(0., 2.95, 20.) {
            let want = depth(t, root(&a, "P", t));
            assert!(
                (at(t) - want).abs() / want < 0.03,
                "prop focus {} vs {want} at {t}",
                at(t)
            );
        }
        for t in frames(4.25, 5.95, 20.) {
            let want = depth(t, face(t));
            assert!(
                (at(t) - want).abs() / want < 0.03,
                "face focus {} vs {want} at {t}",
                at(t)
            );
        }
        for t in frames(3., 4.2, 20.) {
            let (x, y) = (depth(t, root(&a, "P", t)), depth(t, face(t)));
            assert!(
                at(t) >= x.min(y) * 0.99 && at(t) <= x.max(y) * 1.01,
                "rack leaves the range at {t}"
            );
        }
        assert!(lens
            .focus
            .iter()
            .all(|k| k.distance >= 1. && k.distance.is_finite()));
        let rep = c.3.film.as_ref().unwrap().focus.as_ref().unwrap();
        assert_eq!(rep.keys, lens.focus.len());
        assert!(
            !rep.samples.is_empty() && rep.samples.iter().all(|s| s.depth >= 1. && s.lens >= 1.)
        );
        assert!(
            rep.samples.iter().any(|s| s.target == "P:origin")
                && rep.samples.iter().any(|s| s.target == "B:eyes")
        );
        assert_eq!(
            c,
            focus_take(json!([
            {"time":0,"target":{"name":"P","point":"origin"},"rack":0,"settle":0},
            {"time":3,"target":{"name":"B"},"rack":1,"settle":0.2}]))
            .unwrap()
            .1
        );
        // Saved scenes reload to the same track.
        let text = serde_json::to_string(&track).unwrap();
        assert_eq!(
            serde_json::from_str::<CinematicTrack>(&text).unwrap(),
            track
        );
    }

    #[test]
    fn focus_guards_behind_camera_and_rejects_missing_targets() {
        // A camera at the origin looking down +Z; "Front" is 4 m ahead, "Back" 2 m behind until
        // 2 s, then 6 m ahead; "Gone" has no sample.
        let plan: FocusPlan = serde_json::from_value(json!({"cues":[
            {"time":0,"target":{"name":"Front"},"rack":0,"settle":0},
            {"time":1,"target":{"name":"Back"},"rack":0,"settle":0},
            {"time":3,"target":{"name":"Gone"},"rack":0,"settle":0}]}))
        .unwrap();
        let camera = |_: f32| Some((Vec3::ZERO, Vec3::Z));
        let point = |g: &FocusTarget, t: f32| match g.name.as_str() {
            "Front" => Some(Vec3::new(0.3, 0., 4.)),
            "Back" => Some(Vec3::new(0., 0., if t < 2. { -2. } else { 6. })),
            _ => None,
        };
        let (lens, rep) = plan_focus(&plan, &[], &[], 4., &[], &camera, &point).unwrap();
        assert!(
            rep.guarded
                .iter()
                .any(|g| g.contains("Back:eyes is behind the camera")),
            "{:?}",
            rep.guarded
        );
        assert!(
            rep.guarded
                .iter()
                .any(|g| g.contains("Gone:eyes has no sample")),
            "{:?}",
            rep.guarded
        );
        let at = |t: f32| lens.focus_at(t, &[]).unwrap();
        assert!((at(0.5) - 4.).abs() < 1e-4);
        assert!(
            (at(1.5) - 4.).abs() < 1e-4,
            "held the last valid depth, never negative"
        );
        assert!((at(2.5) - 6.).abs() < 1e-4);
        assert!((at(3.5) - 6.).abs() < 1e-4);
        assert!(lens
            .focus
            .iter()
            .all(|k| k.distance >= 1. && k.distance.is_finite()));
        assert!(focus_take(json!([{"time":0,"target":{"name":"Ghost"}}])).is_err());
        assert!(focus_take(json!([{"time":1,"target":{"name":"B"},"rack":1},{"time":1.5,"target":{"name":"A"}}])).is_err(), "overlapping pulls");
        assert!(focus_take(json!([{"time":1,"rack":9}])).is_err());
        assert!(focus_take(json!([{"time":7}])).is_err());
    }

    #[test]
    fn contradictory_or_invalid_beats_are_rejected() {
        let a = stage();
        let beat = |extra: Value| {
            let mut b =
                json!({"start":0,"duration":3,"intent":"dialogue","primary":"A","secondary":"B"});
            for (k, v) in extra.as_object().unwrap() {
                b[k] = v.clone();
            }
            json!({"duration":6,"min_shot":1,"beats":[b]})
        };
        let mut bad = vec![
            beat(json!({"primary":"Ghost"})),
            beat(json!({"secondary":"A"})),
            beat(json!({"reveal_at":1})),
            beat(json!({"intent":"reveal","reveal_at":2.5})),
            beat(json!({"duration":0.5})),
            beat(json!({"duration":7})),
            beat(json!({"intensity":2})),
            beat(json!({"insert":{"prop":"Ghost"}})),
            beat(json!({"insert":{"prop":"A"}})),
            beat(json!({"insert":{"prop":"P","duration":4}})),
            beat(json!({"insert":{"prop":"P","duration":2.5}})),
            beat(json!({"intent":"reveal","reveal_at":1,"insert":{"prop":"P","duration":1}})),
            beat(json!({"camera":{"style":"handheld","strength":2}})),
            beat(json!({"camera":{"style":"wobble"}})),
            json!({"duration":6,"beats":[{"start":0,"duration":3,"intent":"establish","primary":"A"},{"start":2,"duration":2,"intent":"reaction","primary":"B"}]}),
            json!({"duration":6,"cues":[{"time":1,"speaker":"A"}],"beats":[{"start":0,"duration":3,"intent":"establish","primary":"A","secondary":"B"}]}),
        ];
        // Three tracks and no secondary anywhere: the screen axis is undefined.
        bad.push(json!({"duration":6,"beats":[{"start":0,"duration":3,"intent":"reaction","primary":"A"}]}));
        for v in bad {
            assert!(bake(v.clone(), &a).is_err(), "{v}");
        }
        assert!(bake(beat(json!({})), &a).is_ok());
        assert!(bake(beat(json!({"intent":"reveal","reveal_at":1.5})), &a).is_ok());
    }

    #[test]
    fn photo_reveal_recipe_directs_compiled_prop_keys_and_racks_focus_on_the_export_camera() {
        use luro_core::{asset_studio as lib, SceneDocument};
        use luro_render::movie::{self, Framing};
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/photo-reveal.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), manifest.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let (mut args, mut out) = (Value::Null, Value::Null);
        for step in example["requests"].as_array().unwrap() {
            let mut a = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                a["project_dir"] = json!(root);
                server.assets_3d(&a).unwrap();
            } else {
                a["scene_path"] = json!(scene);
                out = server.direct(&a).unwrap();
                args = a;
            }
        }
        let content = out["content"].as_array().unwrap();
        let meta: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(content.iter().filter(|c| c["type"] == "image").count(), 4);
        assert_eq!(meta["saved"], true);
        let film = &meta["director"]["film"];
        let kinds: Vec<_> = film["shots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["kind"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(kinds, ["master", "insert", "single"], "{film}");
        assert_eq!(film["shots"][1]["subject"], "Photo.card");
        assert_eq!(
            film["focus"]["samples"].as_array().unwrap().len(),
            4,
            "{film}"
        );
        assert!(
            meta["choreography"].is_object(),
            "choreography still reported"
        );
        // Reload: ordinary keys, cuts, rail and lens focus keys.
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        movie::validate(&saved).unwrap();
        let track = saved.cinematic_track.clone().unwrap();
        assert_eq!(track.cuts, vec![1.6, 3.6]);
        assert!(track.camera_rail);
        let lens = track.lens.clone().unwrap();
        assert_eq!(lens.handheld, 0.);
        let cam = |t: f32| {
            let c = movie::frame_camera(&track, t, 16. / 9., Framing::Auto).unwrap();
            (c.position, c.target)
        };
        let geo = crate::visibility::from_scene(&saved, &track.actors, 5.5).unwrap();
        let card = |t: f32| {
            target_point(
                &track.actors,
                &geo,
                &FocusTarget {
                    name: "Photo.card".into(),
                    point: Point::Origin,
                    offset: [0.; 3],
                },
                t,
            )
            .unwrap()
        };
        let eyes = |t: f32| {
            target_point(
                &track.actors,
                &geo,
                &FocusTarget {
                    name: "Elias".into(),
                    point: Point::Eyes,
                    offset: [0.; 3],
                },
                t,
            )
            .unwrap()
        };
        let depth = |t: f32, p: Vec3| {
            let (e, tg) = cam(t);
            fd::axial_depth(e, tg - e, p).unwrap().clamp(1., 500.)
        };
        // The insert follows the photo as the compiled handoff keys carry it between the hands.
        let (a, b) = (card(1.7), card(3.5));
        assert!(a.distance(b) > 0.1, "the compiled prop keys move the photo");
        for t in frames(1.65, 3.55, 24.) {
            let (e, tg) = cam(t);
            let s = ndc(e, tg, track.sample(t).unwrap().fov_degrees, card(t));
            assert!(s.x.abs() < 0.7 && s.y.abs() < 0.8, "photo at {s} at {t}");
            let want = depth(t, card(t));
            let got = lens.focus_at(t, &track.cuts).unwrap();
            assert!(
                (got - want).abs() / want < 0.03,
                "photo focus {got} vs {want} at {t}"
            );
        }
        for t in frames(5.25, 5.45, 24.) {
            let want = depth(t, eyes(t));
            let got = lens.focus_at(t, &track.cuts).unwrap();
            assert!(
                (got - want).abs() / want < 0.03,
                "face focus {got} vs {want} at {t}"
            );
        }
        assert!(lens.focus.iter().all(|k| k.distance >= 1.));
        // Determinism through the same MCP path (preview recompiles, never writes).
        let before = std::fs::read(&scene).unwrap();
        let mut preview = args.clone();
        preview["preview"] = json!(true);
        let again = server.direct(&preview).unwrap();
        let meta2: Value =
            serde_json::from_str(again["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(meta2["track"]["keyframes"], meta["track"]["keyframes"]);
        assert_eq!(meta2["track"]["lens"], meta["track"]["lens"]);
        assert_eq!(
            std::fs::read(&scene).unwrap(),
            before,
            "preview never writes"
        );
        // Contradictory or broken controls are refused and leave the scene untouched.
        let mut cams = args.clone();
        cams["cameras"] = json!([{"time":0,"camera_pos":[0,1,3],"camera_target":[0,1,0],"fov_degrees":40},{"time":5.5,"camera_pos":[0,1,3],"camera_target":[0,1,0],"fov_degrees":40}]);
        let mut ghost = args.clone();
        ghost["director"]["focus"]["cues"][0]["target"]["name"] = json!("Ghost");
        let mut both = args.clone();
        both["director"]["cues"] = json!([{"time":1,"speaker":"Mara"}]);
        let mut lensed = args.clone();
        lensed["lens"] = json!({"handheld":0.2});
        for (what, a) in [
            ("cameras", cams),
            ("unknown focus target", ghost),
            ("cues and beats", both),
            ("lens", lensed),
        ] {
            assert!(server.direct(&a).is_err(), "{what} must be refused");
            assert_eq!(
                std::fs::read(&scene).unwrap(),
                before,
                "{what} wrote the scene"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn classic_director_is_untouched_without_film_controls() {
        let a = actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]}]}]));
        let c = bake(json!({"duration":6,"cues":[{"time":2,"speaker":"A"}]}), &a).unwrap();
        assert!(c.3.film.is_none());
        assert_eq!(c.2.handheld, 0.15);
        assert!(serde_json::to_value(&c.3).unwrap().get("film").is_none());
        assert_eq!(c.1, vec![2.]);
    }
}
