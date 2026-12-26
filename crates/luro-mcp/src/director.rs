//! Opt-in automatic director for `luro_direct_3d`. It turns timed speaker, action,
//! emotion and narrator cues over moving actor tracks into ordinary camera keys, cuts,
//! subtitles and focus keys, so game cutscenes, the editor, previews and exports play
//! them like hand-made shots. It keeps the camera on one side of the line of action
//! (180-degree rule), enforces a minimum shot length, avoids explicit blockers and other
//! actors when choosing angles, and reports framing failures it could not avoid.
use glam::{Mat4, Quat, Vec3};
use crate::film::{FocusTarget, Frame, Point};
use luro_core::{
    film_direction::{self as fd, CameraMove, CameraStyle},
    film_lens::{FilmLens, FocusKey},
    ActorTrack, CinematicKeyframe,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Fight,
    Run,
    Enter,
    Exit,
    Gesture,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Emotion {
    Calm,
    Tense,
    Joy,
    Sad,
    Fear,
    Anger,
    Shock,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cue {
    pub time: f32,
    /// An actor target, or `Narrator` for voice-over that holds a wide shot.
    #[serde(default)]
    pub speaker: Option<String>,
    /// Actor for action or reaction cues; defaults to the speaker.
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub action: Option<Action>,
    #[serde(default)]
    pub emotion: Option<Emotion>,
    /// Optional subtitle shown from `time` for `duration` (or until the next line).
    #[serde(default)]
    pub text: String,
    /// Line length in seconds. Narration with a duration is never cut.
    #[serde(default)]
    pub duration: Option<f32>,
}

/// A vertical capsule (or a sphere when `height` is 0) the camera must not see through.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocker {
    pub center: [f32; 3],
    pub radius: f32,
    #[serde(default)]
    pub height: f32,
    #[serde(default)]
    pub name: String,
}

fn min_shot() -> f32 {
    1.5
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Director {
    pub duration: f32,
    /// Timed cues; required unless `beats` are given.
    #[serde(default)]
    pub cues: Option<Vec<Cue>>,
    /// Shortest shot in seconds (0.5 to 10).
    #[serde(default = "min_shot")]
    pub min_shot: f32,
    /// The two actors that define the line of action; defaults to the first two actors.
    #[serde(default)]
    pub axis: Option<[String; 2]>,
    #[serde(default)]
    pub blockers: Vec<Blocker>,
    /// Opt-in scene-aware placement and aspect composition. `None` keeps the classic
    /// director, byte for byte.
    #[serde(default)]
    pub visibility: Option<Visibility>,
    /// Opt-in narrative beats (Cinema 36, 37); replaces `cues`.
    #[serde(default)]
    pub beats: Vec<crate::film::Beat>,
    /// Opt-in dynamic focus baked from the final camera (Cinema 38).
    #[serde(default)]
    pub focus: Option<crate::film::FocusPlan>,
    /// Opt-in editorial planner (Cinema 40); expanded into `beats` before baking.
    #[serde(default)]
    pub editorial: Option<crate::editorial::Editorial>,
}

/// Screen the keys are composed for; vertical keys are meant for `framing: native`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Aspect {
    #[default]
    Horizontal,
    Vertical,
}

fn clearance() -> f32 {
    0.3
}

fn yes() -> bool {
    true
}

/// Settings of the intelligent director.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visibility {
    #[serde(default)]
    pub aspect: Aspect,
    /// Minimum distance in metres between the camera and any scene surface (0.05 to 2).
    #[serde(default = "clearance")]
    pub clearance: f32,
    /// Use the static meshes of the scene as occluders (blockers are always used).
    #[serde(default = "yes")]
    pub scene_geometry: bool,
}

/// A time range of a shot in which a key point was hidden or badly framed.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Span {
    pub from: f32,
    pub to: f32,
    pub reason: String,
}

/// Measured visibility of one shot over sampled frames.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ShotCheck {
    pub start: f32,
    pub end: f32,
    pub kind: &'static str,
    pub subject: Option<String>,
    pub samples: usize,
    /// Fraction of samples with every key point visible, outside walls and in the safe area.
    pub clear: f32,
    pub blocked: Vec<Span>,
    /// Normalised screen position (x right, y up, -1 to 1) of each key point at the cut.
    pub key_points: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FaceHeight {
    pub actor: String,
    /// Measured eye height above the actor origin at the first sample, if a rig was drawn.
    pub above_origin: Option<f32>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VisibilityReport {
    pub aspect: Aspect,
    pub occluders: Vec<String>,
    pub ignored: Vec<String>,
    pub faces: Vec<FaceHeight>,
    pub shots: Vec<ShotCheck>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shot {
    pub start: f32,
    pub kind: &'static str,
    pub subject: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Note {
    pub time: f32,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Report {
    pub shots: Vec<Shot>,
    pub skipped: Vec<Note>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visibility: Option<VisibilityReport>,
    /// Present only with beats or focus.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub film: Option<crate::film::FilmReport>,
    /// Present only with `editorial`: planned cuts, shot choices and explanations.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editorial: Option<serde_json::Value>,
}

pub type Coverage = (Vec<CinematicKeyframe>, Vec<f32>, FilmLens, Report);

/// JSON schemas for the `director`, `secondary` and `lighting` inputs of `luro_direct_3d`.
pub(crate) fn schemas() -> (serde_json::Value, serde_json::Value, serde_json::Value) {
    use serde_json::json;
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let rgb = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":0,"maximum":4}});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let name = json!({"type":"string","maxLength":128});
    let director = json!({"type":"object","additionalProperties":false,"required":["duration"],
        "description":"Opt-in automatic director over moving actor tracks. Give cues, or beats (Cinema 36 to 38; then optional focus), never both. Replaces cameras, camera_move, cuts, camera_rail, lens and dialogue. Keeps the 180-degree rule on the line between axis actors, never cuts sooner than min_shot, holds narration with a duration, tries alternative angles around blockers and other actors, and returns a report with shots, skipped cues and framing warnings. Subtitles come from cue text. No audio is generated.",
        "properties":{"duration":{"type":"number","minimum":0.1,"maximum":600},
        "min_shot":{"type":"number","minimum":0.5,"maximum":10,"default":1.5},
        "beats":crate::film::beats_schema(),"focus":crate::film::focus_schema(),"editorial":crate::editorial::schema(),
        "axis":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"string"},"description":"Two actor targets defining the line of action; defaults to the first two actors."},
        "blockers":{"type":"array","maxItems":64,"items":{"type":"object","additionalProperties":false,"required":["center","radius"],"properties":{
            "center":v,"radius":{"type":"number","minimum":0.05,"maximum":20},"height":{"type":"number","minimum":0,"maximum":50},"name":name}}},
        "visibility":{"type":"object","additionalProperties":false,"description":"Opt-in intelligent director. Uses the scene's static meshes (builtin://cube as exact transformed boxes, other built-in static meshes as their drawn triangles; project GLBs, terrain and skinned non-actors are listed as ignored), blockers and other actors to keep the camera out of walls and every key face or action point visible on sampled frames of each whole shot, re-aiming or going wide when moving action would be hidden. Faces are measured from the drawn head of each actor. Composes faces with headroom inside the safe area of the chosen aspect (vertical means 9:16 with framing native). Plays on the camera rail. Refuses the take with diagnostics when no shot has a clear view. Omit to keep the classic director.","properties":{
            "aspect":{"enum":["horizontal","vertical"],"default":"horizontal"},"clearance":{"type":"number","minimum":0.05,"maximum":2,"default":0.3},"scene_geometry":{"type":"boolean","default":true}}},
        "cues":{"type":"array","maxItems":1024,"items":{"type":"object","additionalProperties":false,"required":["time"],"properties":{
            "time":{"type":"number","minimum":0},"speaker":{"type":"string","description":"Actor target or Narrator"},"actor":{"type":"string"},
            "action":{"enum":["fight","run","enter","exit","gesture"]},
            "emotion":{"enum":["calm","tense","joy","sad","fear","anger","shock"]},
            "text":{"type":"string","maxLength":500},"duration":{"type":"number","minimum":0,"maximum":60}}}}}});
    let secondary = json!({"type":"array","maxItems":64,
        "description":"Optional deterministic secondary motion per actor (seek-stable): damped bone chains for hair, coats and accessories, body capsule collision, breathing and idle sway. Bone names must exist in the rig; chains list bones parent to child.",
        "items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
        "target":{"type":"string"},
        "chains":{"type":"array","maxItems":16,"items":{"type":"object","additionalProperties":false,"required":["bones"],"properties":{
            "bones":{"type":"array","minItems":1,"maxItems":8,"items":name},
            "frequency":{"type":"number","minimum":0.3,"maximum":8,"default":2.2},"damping":{"type":"number","minimum":0.05,"maximum":2,"default":0.35},
            "inertia":{"type":"number","minimum":0,"maximum":4,"default":1},"max_angle":{"type":"number","minimum":1,"maximum":90,"default":35}}}},
        "colliders":{"type":"array","maxItems":16,"items":{"type":"object","additionalProperties":false,"required":["from","to","radius"],"properties":{
            "from":name,"to":name,"radius":{"type":"number","minimum":0.01,"maximum":1}}}},
        "breathing":{"type":"object","additionalProperties":false,"properties":{"rate":{"type":"number","minimum":4,"maximum":40,"default":14},"depth":{"type":"number","minimum":0,"maximum":2}}},
        "idle":{"type":"object","additionalProperties":false,"properties":{"amount":{"type":"number","minimum":0,"maximum":2},"seed":{"type":"integer","minimum":0}}}}}});
    let lighting = json!({"type":"object","additionalProperties":false,
        "description":"Optional cinematic lighting during cutscene playback, editor preview, storyboards and export: genre look graded through a 3D LUT, a key/fill/rim rig following a subject, depth fog with light shafts and shadow softness. Omit to keep the legacy image.",
        "properties":{"look":{"enum":["neutral","horror","suspense","action","drama"]},
        "rig":{"type":"object","additionalProperties":false,"required":["subject"],"properties":{"subject":{"type":"string"},
            "key":{"type":"number","minimum":0,"maximum":20},"fill":unit,"rim":{"type":"number","minimum":0,"maximum":20},
            "key_angle":{"type":"number","minimum":-90,"maximum":90},"distance":{"type":"number","minimum":0.5,"maximum":20},
            "height":{"type":"number","minimum":0,"maximum":3},"key_color":rgb,"fill_color":rgb,"rim_color":rgb}},
        "fog":{"type":"object","additionalProperties":false,"properties":{"density":unit,"color":rgb,"shafts":{"type":"number","minimum":0,"maximum":2}}},
        "shadow_softness":unit,"grade_strength":unit,
        "grade":{"type":"object","additionalProperties":false,"description":"Replaces the look's grade.","properties":{
            "lift":v,"gamma":v,"gain":v,"saturation":{"type":"number","minimum":0,"maximum":2},"temperature":{"type":"number","minimum":-1,"maximum":1},
            "shadow_tint":v,"highlight_tint":v}}}});
    (director, secondary, lighting)
}

/// JSON schema for the `strands` input of `luro_direct_3d`.
pub(crate) fn strands_schema() -> serde_json::Value {
    use serde_json::json;
    let name = json!({"type":"string","maxLength":128});
    let num = |lo: f64, hi: f64| json!({"type":"number","minimum":lo,"maximum":hi});
    json!({"type":"array","maxItems":64,
        "description":"Optional constrained strand dynamics per actor for scarves, garment panels, hair and hanging accessories: point masses on named bone chains integrated at a fixed 240 Hz with exact bone lengths, a bend limit from the animated shape, damped inertia, gravity, wind with deterministic gusts, lateral links between strands and body capsules with a margin. Seek-stable from a bounded history window (no cache). Not cloth: no triangles, self collision or twist. Bones must exist in the rig, be listed parent to child, belong to one strand, not hang from another strand and not be driven by secondary chains.",
        "items":{"type":"object","additionalProperties":false,"required":["target","strands"],"properties":{
        "target":{"type":"string"},
        "strands":{"type":"array","minItems":1,"maxItems":16,"items":{"type":"object","additionalProperties":false,"required":["bones"],"properties":{
            "bones":{"type":"array","minItems":1,"maxItems":8,"items":name,"description":"Root to tip; the root joint stays on the body."},
            "preset":{"enum":["scarf","hair","pendant","panel"],"default":"scarf"},
            "mass":num(0.001, 5.),"masses":{"type":"array","maxItems":8,"items":num(0.001, 5.),"description":"One kilogram value per bone, e.g. a heavy charm at the tip."},
            "stiffness":num(0., 6.),"damping":num(0.5, 40.),"drag":num(0., 5.),"gravity":num(0., 3.),
            "max_bend":num(1., 175.),"margin":num(0., 0.1)}}},
        "links":{"type":"array","maxItems":32,"description":"Soft spacing between points of equal index of two strands (garment panel or braid).","items":{"type":"object","additionalProperties":false,"required":["a","b"],"properties":{
            "a":{"type":"integer","minimum":0},"b":{"type":"integer","minimum":0},"stiffness":num(0., 1.)}}},
        "colliders":{"type":"array","maxItems":16,"items":{"type":"object","additionalProperties":false,"required":["from","to","radius"],"properties":{
            "from":name,"to":name,"radius":num(0.01, 1.)}}},
        "wind":{"type":"object","additionalProperties":false,"required":["velocity"],"properties":{
            "velocity":{"type":"array","minItems":3,"maxItems":3,"items":num(-40., 40.)},"gust":num(0., 1.),"frequency":num(0.02, 5.)}},
        "iterations":{"type":"integer","minimum":1,"maximum":8,"default":4}}}})
}

/// Head height above an actor key position, as in two-person dialogue coverage.
pub(crate) const HEAD: f32 = 0.22;
/// Seconds between follow keys while a subject moves.
const FOLLOW: f32 = 0.5;
const MAX_WARNINGS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Master,
    Single,
    OverShoulder,
    Action,
    Narration,
    /// Close shot of a small moving prop at its origin plus offset.
    Insert,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Master => "master",
            Self::Single => "single",
            Self::OverShoulder => "over_shoulder",
            Self::Action => "action",
            Self::Narration => "narration",
            Self::Insert => "insert",
        }
    }
    fn wide(self) -> bool {
        matches!(self, Self::Master | Self::Narration)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Spec {
    kind: Kind,
    subject: Option<usize>,
    partner: Option<usize>,
    fov: f32,
}

struct Planned {
    start: f32,
    spec: Spec,
    eye: Vec3,
    target: Vec3,
    anchor: Vec3,
    /// Baked camera move (beats only); `None` keeps the classic follow keys.
    style: Option<CameraMove>,
    intent: Option<crate::film::Intent>,
    focus: Option<FocusTarget>,
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}

/// Shortest distance between segments `p1 q1` and `p2 q2`.
fn segment_distance(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> f32 {
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t) = if a <= 1e-8 && e <= 1e-8 {
        (0., 0.)
    } else if a <= 1e-8 {
        (0., (f / e).clamp(0., 1.))
    } else {
        let c = d1.dot(r);
        if e <= 1e-8 {
            ((-c / a).clamp(0., 1.), 0.)
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let s = if denom > 1e-8 {
                ((b * f - c * e) / denom).clamp(0., 1.)
            } else {
                0.
            };
            let t = (b * s + f) / e;
            if t < 0. {
                ((-c / a).clamp(0., 1.), 0.)
            } else if t > 1. {
                (((b - c) / a).clamp(0., 1.), 1.)
            } else {
                (s, t)
            }
        }
    };
    ((p1 + d1 * s) - (p2 + d2 * t)).length()
}

fn in_frame(eye: Vec3, target: Vec3, fov: f32, p: Vec3) -> bool {
    let view = Mat4::look_at_rh(eye, target, Vec3::Y);
    let clip = Mat4::perspective_rh(fov.to_radians(), 16. / 9., 0.05, 1000.) * view * p.extend(1.);
    clip.w > 0. && (clip.x / clip.w).abs() <= 0.95 && (clip.y / clip.w).abs() <= 0.95
}

/// Seconds between follow keys of the intelligent director (uniform, for the camera rail).
const FOLLOW_SMART: f32 = 0.25;
/// Seconds between visibility samples of a shot, and the cap per check.
const PROBE: f32 = 0.05;
const MAX_PROBES: usize = 400;
/// Sightlines stop this far before a key point so the subject's own body never counts.
const SHORT: f32 = 0.1;

struct Smart<'a> {
    geo: &'a crate::visibility::Geometry,
    aspect: f32,
    clearance: f32,
}

struct Stage<'a> {
    actors: &'a [ActorTrack],
    blockers: &'a [Blocker],
    axis: Option<(usize, usize)>,
    smart: Option<Smart<'a>>,
    /// Insert framing offset in each track's own space (zero unless an insert sets it).
    offsets: Vec<Vec3>,
}

impl Stage<'_> {
    fn root(&self, i: usize, t: f32) -> Vec3 {
        self.actors[i]
            .sample(t, Vec3::ONE)
            .map_or(Vec3::ZERO, |s| s.model.w_axis.truncate())
    }
    fn head(&self, i: usize, t: f32) -> Vec3 {
        if let Some(p) = self.smart.as_ref().and_then(|s| s.geo.face(i, t)) {
            return p;
        }
        self.actors[i]
            .sample(t, Vec3::ONE)
            .map_or(Vec3::ZERO, |s| s.model.w_axis.truncate())
            + Vec3::Y * HEAD
    }
    /// Point the camera travels with inside a shot. The intelligent director follows actor
    /// roots, so idle head motion never shakes the camera.
    fn follow(&self, spec: &Spec, t: f32) -> Vec3 {
        if self.smart.is_none() {
            return self.anchor(spec, t);
        }
        match spec.subject {
            Some(s) => self.root(s, t),
            None => {
                let g = self.group();
                g.iter().map(|&i| self.root(i, t)).sum::<Vec3>() / g.len() as f32
            }
        }
    }
    /// Key points of a shot: `(actor, point, is_face)`.
    fn points(&self, spec: &Spec, t: f32) -> Vec<(usize, Vec3, bool)> {
        match (spec.kind, spec.subject) {
            (Kind::Master | Kind::Narration, _) | (_, None) => self
                .group()
                .into_iter()
                .map(|i| (i, self.head(i, t), true))
                .collect(),
            (Kind::Insert, Some(s)) => vec![(s, self.prop(s, t), false)],
            (Kind::Action, Some(s)) => vec![(s, self.head(s, t), true), (s, self.root(s, t), false)],
            (_, Some(s)) => vec![(s, self.head(s, t), true)],
        }
    }
    /// Camera target: the classic anchor, or a composed aim that puts faces on the headroom line.
    fn compose(&self, eye: Vec3, spec: &Spec, t: f32) -> Vec3 {
        let anchor = self.anchor(spec, t);
        if self.smart.is_none() {
            return anchor;
        }
        let line = match spec.kind {
            Kind::Master | Kind::Narration => 0.12,
            Kind::Single => 0.33,
            Kind::OverShoulder => 0.28,
            Kind::Action => 0.1,
            Kind::Insert => 0.,
        };
        let tan = (spec.fov.to_radians() * 0.5).tan();
        anchor - Vec3::Y * (anchor - eye).length() * tan * line
    }
    fn focus(&self, spec: &Spec, eye: Vec3, target: Vec3, t: f32) -> f32 {
        match self.smart {
            None => eye.distance(target),
            Some(_) => (self.anchor(spec, t) - eye).dot((target - eye).normalize_or_zero()),
        }
    }
    fn screen(&self, eye: Vec3, target: Vec3, fov: f32, p: Vec3) -> Option<Vec3> {
        let aspect = self.smart.as_ref().map_or(16. / 9., |s| s.aspect);
        let vp = Mat4::perspective_rh(fov.to_radians(), aspect, 0.05, 1000.)
            * Mat4::look_at_rh(eye, target, Vec3::Y);
        let c = vp * p.extend(1.);
        (c.w > 0.05).then(|| c.truncate() / c.w)
    }
    /// What hides a key point from `eye`, or puts the camera inside a surface.
    fn obstructed(&self, eye: Vec3, spec: &Spec, t: f32) -> Option<String> {
        let s = self.smart.as_ref()?;
        if let Some(n) = s.geo.enclosing(eye, s.clearance) {
            return Some(format!("camera inside the clearance of {n}"));
        }
        for (k, b) in self.blockers.iter().enumerate() {
            let c = Vec3::from_array(b.center);
            let h = Vec3::Y * b.height * 0.5;
            if segment_distance(eye, eye, c - h, c + h) < b.radius + s.clearance {
                let n = if b.name.is_empty() { format!("blocker {k}") } else { b.name.clone() };
                return Some(format!("camera inside the clearance of {n}"));
            }
        }
        let cast = self.cast(spec);
        for (i, p, _) in self.points(spec, t) {
            let who = &self.actors[i].target;
            let full = p - eye;
            let len = full.length();
            if len < 0.3 {
                return Some(format!("camera inside {who}"));
            }
            let end = eye + full * ((len - SHORT) / len);
            if let Some(n) = s.geo.obstruction(eye, end) {
                return Some(format!("view of {who} blocked by {n}"));
            }
            if let Some(n) = self.blocked(eye, p, t, &cast) {
                return Some(format!("view of {who} blocked by {n}"));
            }
        }
        None
    }
    /// Why the faces of a shot leave the safe area of the target aspect, if they do.
    fn framed(&self, eye: Vec3, target: Vec3, spec: &Spec, t: f32) -> Option<String> {
        let s = self.smart.as_ref()?;
        let name = if s.aspect < 1. { "9:16" } else { "16:9" };
        for (i, p, face) in self.points(spec, t) {
            if !face {
                if spec.kind == Kind::Insert {
                    let who = &self.actors[i].target;
                    match self.screen(eye, target, spec.fov, p) {
                        Some(c) if c.x.abs() <= 0.78 && c.y.abs() <= 0.8 => {}
                        _ => return Some(format!("{who} outside the {name} safe area")),
                    }
                }
                continue;
            }
            let who = &self.actors[i].target;
            let (Some(c), Some(top)) = (
                self.screen(eye, target, spec.fov, p),
                self.screen(eye, target, spec.fov, p + Vec3::Y * 0.12),
            ) else {
                return Some(format!("{who} behind the camera"));
            };
            if c.x.abs() > 0.78 || c.y < -0.8 {
                return Some(format!("{who} outside the {name} safe area"));
            }
            if top.y > 0.9 {
                return Some(format!("no headroom for {who} in {name}"));
            }
        }
        None
    }
    fn fault(&self, eye: Vec3, target: Vec3, spec: &Spec, t: f32) -> Option<String> {
        self.obstructed(eye, spec, t)
            .or_else(|| self.framed(eye, target, spec, t))
    }
    /// Sample times of `[start, end)`, at least one.
    fn samples(start: f32, end: f32) -> Vec<f32> {
        if end <= start + 1e-3 {
            return vec![start];
        }
        let n = (((end - start) / PROBE).ceil() as usize).clamp(1, MAX_PROBES);
        (0..n).map(|k| start + (end - start) * k as f32 / n as f32).collect()
    }
    /// First fault of a camera that travels with the shot's follow point from `start`.
    fn check_span(&self, spec: &Spec, start: f32, end: f32, eye: Vec3, target: Vec3) -> Option<String> {
        let base = self.follow(spec, start);
        Self::samples(start, end).into_iter().find_map(|t| {
            let off = self.follow(spec, t) - base;
            self.fault(eye + off, target + off, spec, t)
                .map(|w| format!("{w} at {t:.2} s"))
        })
    }
    /// First candidate whose composed view stays clear over `[t, end)`.
    fn place_smart(
        &self,
        spec: &Spec,
        t: f32,
        n: Vec3,
        end: Option<f32>,
    ) -> Result<(Vec3, Vec3, bool), String> {
        let mid = self.middle(t);
        let mut why = None;
        for (k, eye) in self.candidates(spec, t, n).into_iter().enumerate() {
            if self.axis.is_some() && (eye - mid).dot(n) <= 0.2 {
                continue;
            }
            let target = self.compose(eye, spec, t);
            match self.check_span(spec, t, end.unwrap_or(t), eye, target) {
                None => return Ok((eye, target, k > 0)),
                Some(w) => {
                    why.get_or_insert(w);
                }
            }
        }
        Err(why.unwrap_or_else(|| "the line of action".into()))
    }
    fn measure(&self, shot: &Planned, end: f32, info: &Shot) -> ShotCheck {
        let times = Self::samples(shot.start, end);
        let base = self.follow(&shot.spec, shot.start);
        let dt = (end - shot.start).max(0.) / times.len() as f32;
        let (mut clear, mut blocked) = (0usize, Vec::<Span>::new());
        for &t in &times {
            let off = self.follow(&shot.spec, t) - base;
            match self.fault(shot.eye + off, shot.target + off, &shot.spec, t) {
                None => clear += 1,
                Some(reason) => {
                    let len = blocked.len();
                    match blocked.last_mut() {
                        Some(s) if s.reason == reason && t - s.to <= dt * 1.5 + 1e-4 => s.to = t,
                        _ if len < 16 => blocked.push(Span { from: t, to: t, reason }),
                        _ => {}
                    }
                }
            }
        }
        let key_points = self
            .points(&shot.spec, shot.start)
            .into_iter()
            .filter_map(|(_, p, _)| self.screen(shot.eye, shot.target, shot.spec.fov, p))
            .map(|c| [(c.x * 1000.).round() / 1000., (c.y * 1000.).round() / 1000.])
            .collect();
        ShotCheck {
            start: shot.start,
            end,
            kind: info.kind,
            subject: info.subject.clone(),
            samples: times.len(),
            clear: clear as f32 / times.len() as f32,
            blocked,
            key_points,
        }
    }
    /// Candidate cameras of the intelligent director, in order of preference.
    fn smart_candidates(&self, spec: &Spec, t: f32, n: Vec3, aspect: f32) -> Vec<Vec3> {
        let target = self.anchor(spec, t);
        let along = Vec3::new(n.z, 0., -n.x);
        let tan_h = (spec.fov.to_radians() * 0.5).tan() * aspect;
        let mut out = Vec::new();
        match spec.kind {
            Kind::Master | Kind::Narration => {
                let g = self.group();
                let span = g
                    .iter()
                    .flat_map(|&a| g.iter().map(move |&b| (a, b)))
                    .map(|(a, b)| self.head(a, t).distance(self.head(b, t)))
                    .fold(0., f32::max);
                let need = (span * 0.5 + 0.35) / (tan_h * 0.72);
                let reach = 4.2f32.max(span * 1.35).max(need)
                    * if spec.kind == Kind::Narration { 1.25 } else { 1. };
                for mul in [1., 1.3] {
                    for lat in [0., 0.6, -0.6, 1.2, -1.2, 2.5, -2.5] {
                        for h in [0.32, 1.2] {
                            out.push(target + (n + along * lat).normalize() * reach * mul + Vec3::Y * h);
                        }
                    }
                }
            }
            Kind::OverShoulder => {
                let partner = spec.partner.map_or(target, |p| self.head(p, t));
                let back = flat(partner - target).try_normalize().unwrap_or(-n);
                for (b, l) in [(1., 1.), (1.3, 1.4), (0.6, 1.8), (1.6, 0.8), (2., 0.6), (0.8, 2.4), (1.2, 0.5), (2.4, 1.2)] {
                    out.push(partner + back * 0.85 * b + n * 1.18 * l + Vec3::Y * 0.1);
                }
            }
            Kind::Single => {
                let face = spec.subject.map_or(n, |s| self.facing(s, t));
                let base = (n * 0.8 + face * 0.6).try_normalize().unwrap_or(n);
                for dist in [2.0, 2.6, 1.6, 3.2] {
                    for deg in [0f32, 25., -25., 45., -45., 70., -70.] {
                        out.push(target + Quat::from_rotation_y(deg.to_radians()) * base * dist + Vec3::Y * 0.05);
                    }
                }
            }
            Kind::Insert => {
                for dist in [1.2, 1.5, 1.0, 1.9] {
                    for deg in [0f32, 30., -30., 55., -55.] {
                        for h in [0.3, 0.12, 0.55] {
                            out.push(target + Quat::from_rotation_y(deg.to_radians()) * n * dist + Vec3::Y * h);
                        }
                    }
                }
            }
            Kind::Action => {
                for k in [1., 1.3, 0.7] {
                    for lat in [0., 1.5, -1.5, 3., -3.] {
                        out.push(target + n * 5. * k + along * lat + Vec3::Y * 1.2);
                    }
                }
            }
        }
        out
    }
    fn facing(&self, i: usize, t: f32) -> Vec3 {
        self.actors[i]
            .sample(t, Vec3::ONE)
            .and_then(|s| flat(s.model.z_axis.truncate()).try_normalize())
            .unwrap_or(Vec3::Z)
    }
    fn group(&self) -> Vec<usize> {
        match self.axis {
            Some((a, b)) => vec![a, b],
            None => (0..self.actors.len()).collect(),
        }
    }
    fn middle(&self, t: f32) -> Vec3 {
        let g = self.group();
        g.iter().map(|&i| self.head(i, t)).sum::<Vec3>() / g.len() as f32
    }
    /// Camera side of the line of action, kept continuous with `prev` so moving actors
    /// never flip the side (180-degree rule). Without an axis the actor's front is used.
    fn normal(&self, t: f32, prev: Option<Vec3>) -> Vec3 {
        let n = self
            .axis
            .and_then(|(a, b)| flat(self.head(b, t) - self.head(a, t)).try_normalize())
            .map(|d| Vec3::new(-d.z, 0., d.x))
            .unwrap_or_else(|| self.facing(0, t));
        match prev {
            Some(p) if n.dot(p) < 0. => -n,
            Some(_) => n,
            None if n.z < 0. => -n,
            None => n,
        }
    }
    fn anchor(&self, spec: &Spec, t: f32) -> Vec3 {
        match (spec.kind, spec.subject) {
            (Kind::Insert, Some(s)) => self.prop(s, t),
            (_, Some(s)) => self.head(s, t),
            (_, None) => self.middle(t),
        }
    }
    /// Actors that belong in the frame and therefore do not count as occluders.
    fn cast(&self, spec: &Spec) -> Vec<usize> {
        if spec.kind.wide() {
            self.group()
        } else if spec.kind == Kind::Insert {
            // The hands holding a prop are part of its insert.
            let mut g = self.group();
            g.extend(spec.subject);
            g
        } else {
            spec.subject.into_iter().chain(spec.partner).collect()
        }
    }
    /// Names what hides `target` from `eye`, if anything.
    fn blocked(&self, eye: Vec3, target: Vec3, t: f32, cast: &[usize]) -> Option<String> {
        let full = target - eye;
        let len = full.length();
        if len < 1e-3 {
            return Some("the camera position".into());
        }
        // Stop short of the subject so its own body never counts.
        let end = eye + full * ((len - 0.3).max(0.) / len);
        for (k, b) in self.blockers.iter().enumerate() {
            let c = Vec3::from_array(b.center);
            let h = Vec3::Y * b.height * 0.5;
            if segment_distance(eye, end, c - h, c + h) < b.radius + 0.1 {
                return Some(if b.name.is_empty() {
                    format!("blocker {k}")
                } else {
                    b.name.clone()
                });
            }
        }
        (0..self.actors.len())
            .filter(|i| !cast.contains(i))
            .find(|&i| {
                let p = self.head(i, t);
                segment_distance(eye, end, p - Vec3::Y, p + Vec3::Y * 0.15) < 0.25
            })
            .map(|i| self.actors[i].target.clone())
    }
    /// Camera positions in order of preference.
    fn candidates(&self, spec: &Spec, t: f32, n: Vec3) -> Vec<Vec3> {
        if let Some(s) = &self.smart {
            return self.smart_candidates(spec, t, n, s.aspect);
        }
        let target = self.anchor(spec, t);
        let along = Vec3::new(n.z, 0., -n.x);
        match spec.kind {
            Kind::Master | Kind::Narration => {
                let g = self.group();
                let span = g
                    .iter()
                    .flat_map(|&a| g.iter().map(move |&b| (a, b)))
                    .map(|(a, b)| self.head(a, t).distance(self.head(b, t)))
                    .fold(0., f32::max);
                let reach = 4.2f32.max(span * 1.35)
                    * if spec.kind == Kind::Narration {
                        1.25
                    } else {
                        1.
                    };
                [(0., 1.), (0.6, 1.), (-0.6, 1.), (0., 1.5)]
                    .iter()
                    .map(|&(lat, mul)| {
                        target + (n + along * lat).normalize() * reach * mul + Vec3::Y * 0.32
                    })
                    .collect()
            }
            Kind::OverShoulder => {
                let partner = spec.partner.map_or(target, |p| self.head(p, t));
                let back = flat(partner - target).try_normalize().unwrap_or(-n);
                [(1., 1.), (1.3, 1.4), (0.6, 1.8), (1.6, 0.8)]
                    .iter()
                    .map(|&(b, l)| partner + back * 0.85 * b + n * 1.18 * l + Vec3::Y * 0.23)
                    .collect()
            }
            Kind::Single => {
                let face = spec.subject.map_or(n, |s| self.facing(s, t));
                let base = (n * 0.8 + face * 0.6).try_normalize().unwrap_or(n);
                let mut out = Vec::new();
                for dist in [2.0, 2.6, 1.6] {
                    for deg in [0f32, 25., -25.] {
                        let dir = Quat::from_rotation_y(deg.to_radians()) * base;
                        out.push(target + dir * dist + Vec3::Y * 0.1);
                    }
                }
                out
            }
            Kind::Insert => self.smart_candidates(spec, t, n, 16. / 9.),
            Kind::Action => [(1., 0.), (1., 1.5), (1., -1.5), (1.3, 0.)]
                .iter()
                .map(|&(k, lat)| target + n * 5. * k + along * lat + Vec3::Y * 1.2)
                .collect(),
        }
    }
    /// First clear candidate on the camera side; `Err` names what blocked the view.
    fn place(&self, spec: &Spec, t: f32, n: Vec3) -> Result<(Vec3, Vec3, bool), String> {
        if self.smart.is_some() {
            return self.place_smart(spec, t, n, None);
        }
        let (mid, target, cast) = (self.middle(t), self.anchor(spec, t), self.cast(spec));
        let mut why = None;
        for (k, eye) in self.candidates(spec, t, n).into_iter().enumerate() {
            if self.axis.is_some() && (eye - mid).dot(n) <= 0.2 {
                continue;
            }
            match self.blocked(eye, target, t, &cast) {
                None => return Ok((eye, target, k > 0)),
                Some(w) => {
                    why.get_or_insert(w);
                }
            }
        }
        Err(why.unwrap_or_else(|| "the line of action".into()))
    }
}

/// Film direction helpers (Cinema 36 to 38).
impl Stage<'_> {
    /// Insert point of track `i`: its origin plus the insert offset in its own space.
    fn prop(&self, i: usize, t: f32) -> Vec3 {
        let off = self.offsets.get(i).copied().unwrap_or(Vec3::ZERO);
        self.actors[i]
            .sample(t, Vec3::ONE)
            .map_or(off, |s| s.model.transform_point3(off))
    }

    /// Camera of a beat shot at `t` with its baked move. Pure in `t`, so seeks agree.
    fn styled(&self, shot: &Planned, end: f32, mv: &CameraMove, index: usize, t: f32) -> (Vec3, Vec3) {
        let off = self.follow(&shot.spec, t) - shot.anchor;
        let (eye, target) = (shot.eye + off, shot.target + off);
        match mv.style {
            CameraStyle::Locked => (shot.eye, shot.target),
            CameraStyle::Follow => (eye, target),
            CameraStyle::Handheld => {
                let fwd = (target - eye).normalize_or_zero();
                let right = fwd.cross(Vec3::Y).normalize_or_zero();
                if right == Vec3::ZERO {
                    return (eye, target);
                }
                let up = right.cross(fwd);
                let seed = mv.seed.wrapping_add(index as u32 * 7919);
                let (s, a) = fd::handheld_drift(mv.strength, seed, t);
                let e = eye + right * s.x + up * s.y + fwd * s.z;
                let aim = Quat::from_axis_angle(up, a.x) * Quat::from_axis_angle(right, a.y) * (target - eye);
                (e, e + aim)
            }
            CameraStyle::Steadicam => {
                // The path is clamped to the shot so the rig never anticipates across a cut.
                let p = fd::steadicam_point(|x| self.follow(&shot.spec, x.clamp(shot.start, end)), t, mv.lead, 0.6);
                let float = Vec3::Y * 0.004 * mv.strength * (std::f32::consts::TAU * 0.17 * t + mv.seed as f32).sin();
                let o = p - shot.anchor + float;
                (shot.eye + o, shot.target + o)
            }
            CameraStyle::PushIn => {
                let u = (t - shot.start) / (end - shot.start).max(1e-3);
                let f = fd::push_fraction(mv.push, u);
                let subject = self.anchor(&shot.spec, t);
                (eye + (subject - eye) * f, target)
            }
        }
    }

    /// Measured diagnostics of a shot on the final sampled camera.
    fn film_shot(&self, shot: &Planned, end: f32, info: &Shot, track: &luro_core::CinematicTrack) -> crate::film::FilmShot {
        let cam = |t: f32| {
            track.sample(t).map(|s| (Vec3::from_array(s.camera_pos), Vec3::from_array(s.camera_target), s.fov_degrees))
        };
        let last = (end - 1e-3).max(shot.start);
        let span = last - shot.start;
        let n = ((span * 60.).ceil() as usize).clamp(1, 36_000);
        let mut max_step = 0f32;
        let mut prev = cam(shot.start).map(|c| c.0);
        for k in 1..=n {
            let e = cam(shot.start + span * k as f32 / n as f32).map(|c| c.0);
            if let (Some(a), Some(b)) = (prev, e) {
                max_step = max_step.max(a.distance(b));
            }
            prev = e;
        }
        let point = |t: f32| self.points(&shot.spec, t).first().map(|x| (x.1, x.2));
        let m = ((span * 24.).ceil() as usize).clamp(1, 14_400);
        let (mut inside, mut room) = (0usize, 0usize);
        for k in 0..=m {
            let t = shot.start + span * k as f32 / m as f32;
            let (Some((e, tg, fov)), Some((p, face))) = (cam(t), point(t)) else { continue };
            if self.screen(e, tg, fov, p).is_some_and(|c| c.x.abs() <= 0.95 && c.y.abs() <= 0.95) {
                inside += 1;
            }
            if !face || self.screen(e, tg, fov, p + Vec3::Y * 0.12).is_some_and(|c| (-0.95..=0.9).contains(&c.y)) {
                room += 1;
            }
        }
        let r = |v: f32| (v * 1000.).round() / 1000.;
        let screen = [shot.start, shot.start + span * 0.5, last]
            .iter()
            .map(|&t| match (cam(t), point(t)) {
                (Some((e, tg, fov)), Some((p, _))) => self.screen(e, tg, fov, p).map_or([99., 99.], |c| [r(c.x), r(c.y)]),
                _ => [99., 99.],
            })
            .collect();
        let eyes = |s: usize| FocusTarget { name: self.actors[s].target.clone(), point: Point::Eyes, offset: [0.; 3] };
        let auto = shot.focus.clone().unwrap_or_else(|| match (shot.spec.kind, shot.spec.subject) {
            (Kind::Insert, Some(s)) => FocusTarget {
                name: self.actors[s].target.clone(),
                point: Point::Origin,
                offset: self.offsets[s].to_array(),
            },
            (_, Some(s)) => eyes(s),
            _ => eyes(self.group()[0]),
        });
        crate::film::FilmShot {
            start: shot.start,
            end,
            intent: shot.intent,
            kind: info.kind,
            subject: info.subject.clone(),
            style: shot.style.map_or(CameraStyle::Follow, |s| s.style),
            reason: info.note.clone(),
            max_step_m: r(max_step),
            in_frame: r(inside as f32 / (m + 1) as f32),
            headroom: r(room as f32 / (m + 1) as f32),
            screen,
            auto_focus: auto,
        }
    }
}

impl Director {
    fn validate(&self, actors: &[ActorTrack]) -> Result<(), String> {
        match (&self.cues, self.beats.is_empty()) {
            (None, true) => return Err("Director needs cues or beats".into()),
            (Some(c), false) if !c.is_empty() => {
                return Err("Use either cues or beats, not both".into());
            }
            _ => {}
        }
        let d = self.duration;
        if !(0.1..=600.).contains(&d)
            || self.cues.as_ref().map_or(0, Vec::len) > 1024
            || !(0.5..=10.).contains(&self.min_shot)
            || self.blockers.len() > 64
        {
            return Err("Director needs duration 0.1 to 600 s, up to 1024 cues, min_shot 0.5 to 10 and up to 64 blockers".into());
        }
        if actors.is_empty()
            || actors
                .iter()
                .any(|a| a.keys.is_empty() || a.target == "Narrator")
        {
            return Err("Director needs actors with keys; Narrator is reserved".into());
        }
        if self
            .visibility
            .as_ref()
            .is_some_and(|v| !(0.05..=2.).contains(&v.clearance))
        {
            return Err("visibility clearance must be 0.05 to 2 m".into());
        }
        if self.blockers.iter().any(|b| {
            !Vec3::from_array(b.center).is_finite()
                || !(0.05..=20.).contains(&b.radius)
                || !(0.0..=50.).contains(&b.height)
                || b.name.len() > 128
        }) {
            return Err(
                "Blockers need a finite center, radius 0.05 to 20 and height 0 to 50".into(),
            );
        }
        let known = |n: &str| actors.iter().any(|a| a.target == n);
        for c in self.cues.iter().flatten() {
            if !c.time.is_finite() || !(0.0..d).contains(&c.time) {
                return Err(format!("Cue at {} s is outside the take", c.time));
            }
            if c.duration.is_some_and(|l| !(l > 0. && l <= 60.)) || c.text.chars().count() > 500 {
                return Err("Cue duration must be 0 to 60 s and text up to 500 characters".into());
            }
            let narrator = c.speaker.as_deref() == Some("Narrator");
            if c.speaker.is_none() && c.actor.is_none() {
                return Err(format!("Cue at {} s needs a speaker or an actor", c.time));
            }
            for name in c.speaker.iter().filter(|_| !narrator).chain(&c.actor) {
                if !known(name) {
                    return Err(format!("Unknown cue actor {name}"));
                }
            }
        }
        Ok(())
    }

    /// True when beats or focus are set (compiled after choreography by `luro_direct_3d`).
    pub fn film(&self) -> bool {
        !self.beats.is_empty() || self.focus.is_some() || self.editorial.is_some()
    }

    pub fn bake(self, actors: &[ActorTrack]) -> Result<Coverage, String> {
        self.bake_with(actors, &crate::visibility::Geometry::default())
    }

    /// Bake with scene geometry; geometry is only used when `visibility` is set.
    pub fn bake_with(
        self,
        actors: &[ActorTrack],
        geometry: &crate::visibility::Geometry,
    ) -> Result<Coverage, String> {
        self.validate(actors)?;
        let beats_mode = !self.beats.is_empty();
        let film_mode = beats_mode || self.focus.is_some();
        // Beats always use the intelligent director, with defaults when visibility is omitted.
        let vis = self.visibility.clone().or_else(|| {
            beats_mode.then_some(Visibility { aspect: Aspect::Horizontal, clearance: clearance(), scene_geometry: true })
        });
        let d = self.duration;
        let index = |n: &str| actors.iter().position(|a| a.target == n);
        let paired = self
            .beats
            .iter()
            .find_map(|b| Some((index(&b.primary)?, index(b.secondary.as_deref()?)?)));
        let axis = match &self.axis {
            Some([a, b]) => match (index(a), index(b)) {
                (Some(i), Some(j)) if i != j => Some((i, j)),
                _ => return Err("axis needs two different actor targets".into()),
            },
            None if beats_mode => match paired {
                Some(p) if p.0 != p.1 => Some(p),
                _ if actors.len() == 2 => Some((0, 1)),
                _ if actors.len() < 2 => None,
                _ => return Err("beats need axis or a beat with a secondary to define the screen axis".into()),
            },
            None if actors.len() >= 2 => Some((0, 1)),
            None => None,
        };
        let mut offsets = vec![Vec3::ZERO; actors.len()];
        for ins in self.beats.iter().filter_map(|b| b.insert.as_ref()) {
            if let Some(q) = index(&ins.prop) {
                let o = Vec3::from_array(ins.offset);
                if offsets[q] != Vec3::ZERO && offsets[q] != o {
                    return Err(format!("Inserts of {} use different offsets", ins.prop));
                }
                offsets[q] = o;
            }
        }
        let stage = Stage {
            actors,
            blockers: &self.blockers,
            axis,
            offsets,
            smart: vis.as_ref().map(|v| Smart {
                geo: geometry,
                aspect: if v.aspect == Aspect::Vertical { 9. / 16. } else { 16. / 9. },
                clearance: v.clearance,
            }),
        };
        let mut cues = self.cues.unwrap_or_default();
        cues.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mut report = Report::default();
        let master = Spec {
            kind: Kind::Master,
            subject: None,
            partner: None,
            fov: 38.,
        };
        let mut normal = stage.normal(0., None);
        let (eye, target) = match stage.place(&master, 0., normal) {
            Ok((e, t, _)) => (e, t),
            Err(why) => {
                report
                    .warnings
                    .push(format!("0.00 s: master shot blocked by {why}"));
                let e = stage.candidates(&master, 0., normal)[0];
                (e, stage.compose(e, &master, 0.))
            }
        };
        let mut shots = vec![Planned {
            start: 0.,
            spec: master,
            eye,
            target,
            anchor: stage.follow(&master, 0.),
            style: None,
            intent: None,
            focus: None,
        }];
        report.shots.push(Shot {
            start: 0.,
            kind: Kind::Master.name(),
            subject: None,
            note: "establishing".into(),
        });
        let mut locks: Vec<(f32, f32)> = Vec::new();
        for cue in &cues {
            let t = cue.time;
            let narrator = cue.speaker.as_deref() == Some("Narrator");
            let mut skip = |reason: String| report.skipped.push(Note { time: t, reason });
            if locks.iter().any(|&(a, b)| t > a && t < b) {
                skip("narration in progress".into());
                continue;
            }
            if let Some(len) = cue.duration.filter(|_| narrator) {
                locks.push((t, t + len));
            }
            let (spec, base) = if narrator {
                (
                    Spec {
                        kind: Kind::Narration,
                        subject: None,
                        partner: None,
                        fov: 34.,
                    },
                    "narration".to_string(),
                )
            } else {
                let who = cue
                    .actor
                    .as_deref()
                    .or(cue.speaker.as_deref())
                    .unwrap_or_default();
                let s = index(who).ok_or_else(|| format!("Unknown cue actor {who}"))?;
                if let Some(action) = cue.action {
                    (
                        Spec {
                            kind: Kind::Action,
                            subject: Some(s),
                            partner: None,
                            fov: 45.,
                        },
                        format!("{action:?} by {who}").to_lowercase(),
                    )
                } else {
                    let strong = matches!(
                        cue.emotion,
                        Some(Emotion::Fear | Emotion::Anger | Emotion::Shock)
                    );
                    let partner = axis.and_then(|(a, b)| match s {
                        _ if s == a => Some(b),
                        _ if s == b => Some(a),
                        _ => None,
                    });
                    let feeling = cue
                        .emotion
                        .map_or(String::new(), |e| format!(" ({e:?})").to_lowercase());
                    let spec = match partner {
                        Some(p) if !strong => Spec {
                            kind: Kind::OverShoulder,
                            subject: Some(s),
                            partner: Some(p),
                            fov: if cue.emotion.is_some_and(|e| e != Emotion::Calm) {
                                26.
                            } else {
                                30.
                            },
                        },
                        _ => Spec {
                            kind: Kind::Single,
                            subject: Some(s),
                            partner: None,
                            fov: if strong { 20. } else { 28. },
                        },
                    };
                    (spec, format!("{who}{feeling}"))
                }
            };
            let (start, current) = {
                let last = shots.last().expect("master shot");
                (last.start, last.spec)
            };
            if t < start + self.min_shot {
                skip("shorter than min_shot after the previous cut".into());
                continue;
            }
            if t > d - self.min_shot {
                skip("too close to the end for min_shot".into());
                continue;
            }
            if current.kind == spec.kind && current.subject == spec.subject {
                skip("same framing; a cut would be a jump cut".into());
                continue;
            }
            normal = stage.normal(t, Some(normal));
            let who = spec
                .subject
                .map_or("the group".to_string(), |s| actors[s].target.clone());
            let (spec, eye, target, note) = match stage.place(&spec, t, normal) {
                Ok((e, tg, alt)) => {
                    let note = if alt {
                        format!("{base}; alternative angle around a blocker")
                    } else {
                        base
                    };
                    (spec, e, tg, note)
                }
                Err(why) if current.kind != Kind::Master => match stage.place(&master, t, normal) {
                    Ok((e, tg, _)) => (
                        master,
                        e,
                        tg,
                        format!("fallback wide: view of {who} blocked by {why}"),
                    ),
                    Err(_) => {
                        report.warnings.push(format!(
                            "{t:.2} s: view of {who} blocked by {why}; kept the current shot"
                        ));
                        report.skipped.push(Note {
                            time: t,
                            reason: format!("blocked by {why}"),
                        });
                        continue;
                    }
                },
                Err(why) => {
                    report.warnings.push(format!(
                        "{t:.2} s: view of {who} blocked by {why}; kept the current shot"
                    ));
                    report.skipped.push(Note {
                        time: t,
                        reason: format!("blocked by {why}"),
                    });
                    continue;
                }
            };
            report.shots.push(Shot {
                start: t,
                kind: spec.kind.name(),
                subject: spec.subject.map(|s| actors[s].target.clone()),
                note,
            });
            shots.push(Planned {
                start: t,
                spec,
                eye,
                target,
                anchor: stage.follow(&spec, t),
                style: None,
                intent: None,
                focus: None,
            });
        }

        // Beats (Cinema 36): motivated coverage in beat order. A part whose framing equals
        // the running shot continues without a cut; a blocked part falls back to a wide shot.
        if beats_mode {
            let parts = crate::film::parts(&self.beats, d, self.min_shot, &index)?;
            if parts.first().is_some_and(|p| p.start <= 1e-4) {
                shots.clear();
                report.shots.clear();
            } else {
                report.shots[0].note = "establishing before the first beat".into();
            }
            for part in parts {
                let t = part.start;
                let kind = match part.frame {
                    Frame::Master => Kind::Master,
                    Frame::Single => Kind::Single,
                    Frame::OverShoulder => Kind::OverShoulder,
                    Frame::Action => Kind::Action,
                    Frame::Insert => Kind::Insert,
                };
                let spec = Spec { kind, subject: part.subject, partner: part.partner, fov: part.fov };
                let same = |s: &[Planned], sp: &Spec| s.last().is_some_and(|l| l.spec.kind == sp.kind && l.spec.subject == sp.subject);
                if same(&shots, &spec) {
                    report.skipped.push(Note { time: t, reason: format!("continued without a cut (same framing): {}", part.reason) });
                    continue;
                }
                normal = stage.normal(t, Some(normal));
                let wide = Spec { fov: 40., ..master };
                let placed = stage
                    .place(&spec, t, normal)
                    .map(|(e, tg, alt)| {
                        let note = if alt { format!("{}; alternative angle", part.reason) } else { part.reason.clone() };
                        (spec, e, tg, note)
                    })
                    .or_else(|why| {
                        stage
                            .place(&wide, t, normal)
                            .map(|(e, tg, _)| (wide, e, tg, format!("fallback wide: {} blocked by {why}", part.reason)))
                    });
                let (sp, eye, target, note) = match placed {
                    Ok(p) => p,
                    Err(why) if !shots.is_empty() => {
                        report.warnings.push(format!("{t:.2} s: {} blocked by {why}; kept the current shot", part.reason));
                        report.skipped.push(Note { time: t, reason: format!("blocked by {why}") });
                        continue;
                    }
                    Err(why) => {
                        report.warnings.push(format!("{t:.2} s: {} blocked by {why}", part.reason));
                        let e = stage.candidates(&spec, t, normal)[0];
                        (spec, e, stage.compose(e, &spec, t), part.reason.clone())
                    }
                };
                if same(&shots, &sp) {
                    report.skipped.push(Note { time: t, reason: format!("continued without a cut (same fallback framing): {note}") });
                    continue;
                }
                report.shots.push(Shot { start: t, kind: sp.kind.name(), subject: sp.subject.map(|s| actors[s].target.clone()), note });
                shots.push(Planned {
                    start: t,
                    spec: sp,
                    eye,
                    target,
                    anchor: stage.follow(&sp, t),
                    style: Some(part.style),
                    intent: Some(part.intent),
                    focus: Some(part.focus),
                });
            }
            for b in self.beats.iter().filter(|b| !b.text.is_empty()) {
                cues.push(Cue {
                    time: b.start,
                    speaker: None,
                    actor: None,
                    action: None,
                    emotion: None,
                    text: b.text.clone(),
                    duration: Some(b.duration),
                });
            }
            cues.sort_by(|a, b| a.time.total_cmp(&b.time));
        }

        // Intelligent director: check every shot over its whole duration, re-aim or go wide
        // when the moving action becomes hidden, and refuse a take with no clear view at all.
        let mut checks = Vec::new();
        if stage.smart.is_some() {
            let mut side = stage.normal(0., None);
            for i in 0..shots.len() {
                let start = shots[i].start;
                let end = shots.get(i + 1).map_or(d, |s| s.start);
                side = stage.normal(start, Some(side));
                let spec = shots[i].spec;
                if stage
                    .check_span(&spec, start, end, shots[i].eye, shots[i].target)
                    .is_some()
                {
                    let retry = stage
                        .place_smart(&spec, start, side, Some(end))
                        .map(|r| (spec, r, false))
                        .or_else(|e| {
                            if spec.kind.wide() {
                                Err(e)
                            } else {
                                stage
                                    .place_smart(&master, start, side, Some(end))
                                    .map(|r| (master, r, true))
                            }
                        });
                    if let Ok((sp, (eye, target, _), wide)) = retry {
                        let info = &mut report.shots[i];
                        info.note = if wide {
                            format!(
                                "fallback wide: no clear view of {} for the whole shot",
                                info.subject.as_deref().unwrap_or("the group")
                            )
                        } else {
                            format!("{}; alternative angle clear for the whole shot", info.note)
                        };
                        info.kind = sp.kind.name();
                        info.subject = sp.subject.map(|s| actors[s].target.clone());
                        shots[i] = Planned {
                            start,
                            spec: sp,
                            eye,
                            target,
                            anchor: stage.follow(&sp, start),
                            style: shots[i].style,
                            intent: shots[i].intent,
                            focus: shots[i].focus.clone(),
                        };
                    }
                }
                checks.push(stage.measure(&shots[i], end, &report.shots[i]));
            }
            if checks.iter().all(|c| c.clear == 0.) {
                let why: Vec<String> = checks
                    .iter()
                    .filter_map(|c| c.blocked.first())
                    .map(|s| format!("{:.2}-{:.2} s {}", s.from, s.to, s.reason))
                    .collect();
                return Err(format!(
                    "No camera angle sees the key points in any shot ({}). Move the occluder or the actors so a gap opens on the camera side of the line of action, lower clearance, or remove visibility to keep the classic director.",
                    why.join("; ")
                ));
            }
            for c in &checks {
                for s in &c.blocked {
                    if report.warnings.len() < MAX_WARNINGS {
                        report.warnings.push(format!(
                            "{:.2}-{:.2} s: {}; no clear alternative for this shot",
                            s.from, s.to, s.reason
                        ));
                    }
                }
            }
        }

        let texts: Vec<&Cue> = cues.iter().filter(|c| !c.text.is_empty()).collect();
        let captions: Vec<(f32, f32, &str)> = texts
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let next = texts.get(i + 1).map_or(d, |n| n.time);
                let end = c
                    .duration
                    .map_or((c.time + 3.5).min(next), |l| c.time + l)
                    .min(d);
                (c.time, end, c.text.as_str())
            })
            .collect();
        let caption = |t: f32| {
            captions
                .iter()
                .rev()
                .find(|(a, b, _)| t >= *a && t < *b)
                .map_or(String::new(), |c| c.2.to_string())
        };

        let (mut keys, mut focus, mut cuts) = (Vec::new(), Vec::new(), Vec::new());
        let mut side = stage.normal(0., None);
        for (i, shot) in shots.iter().enumerate() {
            let end = shots.get(i + 1).map_or(d, |s| s.start);
            if i > 0 {
                cuts.push(shot.start);
            }
            // Follow keys keep the framing on a moving subject without cutting.
            let mut times = vec![shot.start];
            let mut last = shot.anchor;
            if stage.smart.is_some() {
                // Uniform keys on the follow path for the camera rail; no thresholds. Moving
                // camera styles get 24 keys per second (fewer only for very long takes).
                let dense = shot.style.is_some_and(|s| {
                    matches!(s.style, CameraStyle::Handheld | CameraStyle::Steadicam | CameraStyle::PushIn)
                });
                let step = if dense { (1f32 / 24.).max(d / 800.) } else { FOLLOW_SMART.max(d / 800.) };
                for k in 1.. {
                    let t = shot.start + k as f32 * step;
                    if t >= end - 0.05 {
                        break;
                    }
                    times.push(t);
                }
                last = Vec3::splat(f32::INFINITY);
            }
            for k in 1.. {
                if stage.smart.is_some() {
                    break;
                }
                let t = shot.start + k as f32 * FOLLOW;
                if t >= end - 0.05 {
                    break;
                }
                let a = stage.anchor(&shot.spec, t);
                if a.distance(last) > 0.05 {
                    times.push(t);
                    last = a;
                }
            }
            if i + 1 < shots.len() {
                let t = end - 0.02;
                if t > shot.start + 0.01 && stage.anchor(&shot.spec, t).distance(last) > 0.01 {
                    times.push(t);
                }
            } else {
                times.push(d);
            }
            for &(a, b, _) in &captions {
                times.extend([a, b].into_iter().filter(|&c| c > shot.start && c < end));
            }
            times.sort_by(f32::total_cmp);
            times.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
            for t in times {
                let offset = stage.follow(&shot.spec, t) - shot.anchor;
                let (eye, target) = match &shot.style {
                    Some(mv) => stage.styled(shot, end, mv, i, t),
                    None => (shot.eye + offset, shot.target + offset),
                };
                side = stage.normal(t, Some(side));
                let who = shot
                    .spec
                    .subject
                    .map_or("the group".to_string(), |s| actors[s].target.clone());
                let mut warn = |w: String| {
                    if report.warnings.len() < MAX_WARNINGS {
                        report.warnings.push(format!("{t:.2} s: {w}"));
                    }
                };
                if stage.axis.is_some() && (eye - stage.middle(t)).dot(side) <= 0. {
                    warn("camera crossed the line of action".into());
                }
                if eye.distance(target) < 0.6 {
                    warn(format!("camera too close to {who}"));
                }
                // The intelligent director reports occlusion per shot from dense samples.
                let smart = stage.smart.is_some();
                if let Some(why) = (!smart)
                    .then(|| stage.blocked(eye, target, t, &stage.cast(&shot.spec)))
                    .flatten()
                {
                    warn(format!("view of {who} blocked by {why}"));
                }
                if shot.spec.kind.wide() && !smart {
                    for g in stage.group() {
                        if !in_frame(eye, target, shot.spec.fov, stage.head(g, t)) {
                            warn(format!("{} out of frame", actors[g].target));
                        }
                    }
                }
                keys.push(CinematicKeyframe {
                    time: t,
                    camera_pos: eye.to_array(),
                    camera_target: target.to_array(),
                    fov_degrees: shot.spec.fov,
                    weather: None,
                    subtitle: caption(t),
                });
                focus.push(FocusKey {
                    time: t,
                    distance: stage.focus(&shot.spec, eye, target, t).clamp(1., 500.),
                });
            }
        }
        let mut lens = FilmLens {
            focus,
            strength: 0.95,
            range: 1.25,
            // Beat camera moves are baked into the keys; no runtime drift on top.
            handheld: if beats_mode { 0. } else { 0.15 },
        };
        lens.validate(d)?;
        if film_mode {
            // Diagnostics and focus are measured on the camera the player samples.
            let mut track = luro_core::CinematicTrack::preset_boss_reveal();
            track.keyframes = keys.clone();
            track.cuts = cuts.clone();
            track.actors = actors.to_vec();
            track.camera_rail = stage.smart.is_some();
            track.lens = None;
            let film_shots: Vec<crate::film::FilmShot> = shots
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let end = shots.get(i + 1).map_or(d, |n| n.start);
                    stage.film_shot(s, end, &report.shots[i], &track)
                })
                .collect();
            let plan = self.focus.clone().unwrap_or(crate::film::FocusPlan { cues: vec![], strength: 0.95, range: 1.25 });
            crate::film::validate_focus(&plan, d, &|n| index(n).is_some())?;
            let camera = |t: f32| {
                track.sample(t).map(|s| {
                    let e = Vec3::from_array(s.camera_pos);
                    (e, Vec3::from_array(s.camera_target) - e)
                })
            };
            let point = |g: &FocusTarget, t: f32| crate::film::target_point(actors, geometry, g, t);
            let (mut planned, rep) = crate::film::plan_focus(&plan, &film_shots, &cuts, d, &[], &camera, &point)?;
            planned.handheld = lens.handheld;
            lens = planned;
            report.film = Some(crate::film::FilmReport {
                shots: film_shots,
                focus: Some(rep),
                partial: crate::film::LIMITS.iter().map(|s| s.to_string()).collect(),
            });
        }
        if let Some(v) = &vis {
            report.visibility = Some(VisibilityReport {
                aspect: v.aspect,
                occluders: geometry.occluders.iter().map(|o| o.name.clone()).collect(),
                ignored: geometry.ignored.clone(),
                faces: actors
                    .iter()
                    .enumerate()
                    .map(|(i, a)| FaceHeight {
                        actor: a.target.clone(),
                        above_origin: geometry
                            .faces
                            .get(i)
                            .and_then(|f| f.first())
                            .map(|(t, p)| ((p.y - stage.root(i, *t).y) * 1000.).round() / 1000.),
                    })
                    .collect(),
                shots: checks,
            });
        }
        Ok((keys, cuts, lens, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Two actors walking side by side along +Z for 12 seconds.
    fn walkers() -> Vec<ActorTrack> {
        serde_json::from_value(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]},{"time":12,"position":[-1,0.85,3]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]},{"time":12,"position":[1,0.85,3]}]}
        ]))
        .unwrap()
    }
    fn still() -> Vec<ActorTrack> {
        serde_json::from_value(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]}]}
        ]))
        .unwrap()
    }
    fn director(v: serde_json::Value) -> Director {
        serde_json::from_value(v).unwrap()
    }
    fn script() -> Director {
        director(json!({"duration":12,"cues":[
            {"time":2,"speaker":"A","text":"Hola"},
            {"time":2.5,"speaker":"B"},
            {"time":4,"speaker":"B","emotion":"fear"},
            {"time":6,"speaker":"Narrator","duration":2,"text":"Years later"},
            {"time":7,"speaker":"A"},
            {"time":9,"actor":"A","action":"run"}]}))
    }

    #[test]
    fn coverage_respects_axis_minimum_shot_and_narration() {
        let (keys, cuts, lens, report) = script().bake(&walkers()).unwrap();
        assert_eq!(cuts, vec![2., 4., 6., 9.]);
        assert!(cuts.windows(2).all(|w| w[1] - w[0] >= 1.5));
        assert!(keys.windows(2).all(|w| w[1].time > w[0].time));
        assert_eq!(keys.last().unwrap().time, 12.);
        assert!(cuts.iter().all(|c| keys.iter().any(|k| k.time == *c)));
        // The actors walk toward +Z; every camera stays on the +Z side of their line.
        for k in &keys {
            assert!(
                k.camera_pos[2] > k.time * 0.25 + 0.2,
                "crossed the line at {}",
                k.time
            );
        }
        assert!(keys.len() > 8, "moving subjects get follow keys");
        let kinds: Vec<_> = report.shots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            ["master", "over_shoulder", "single", "narration", "action"]
        );
        let skipped: Vec<f32> = report.skipped.iter().map(|n| n.time).collect();
        assert_eq!(skipped, vec![2.5, 7.]);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let at = |t: f32| keys.iter().find(|k| k.time == t).unwrap();
        assert_eq!(at(2.).subtitle, "Hola");
        assert_eq!(at(6.).subtitle, "Years later");
        assert_eq!(at(9.).subtitle, "");
        assert!(
            at(4.).fov_degrees < at(2.).fov_degrees,
            "fear tightens the shot"
        );
        lens.validate(12.).unwrap();
        assert_eq!(lens.focus.len(), keys.len());
    }

    #[test]
    fn blockers_change_the_angle_and_unavoidable_ones_are_reported() {
        let open = director(json!({"duration":6,"cues":[{"time":2,"speaker":"A"}]}));
        let (keys, ..) = open.bake(&still()).unwrap();
        let preferred = Vec3::from_array(keys.iter().find(|k| k.time == 2.).unwrap().camera_pos);
        let head = Vec3::new(-1., 1.07, 0.);
        let middle = (preferred + head) * 0.5;
        let fenced = director(json!({"duration":6,"cues":[{"time":2,"speaker":"A"}],
            "blockers":[{"center":middle.to_array(),"radius":0.3,"name":"pillar"}]}));
        let (keys, cuts, _, report) = fenced.bake(&still()).unwrap();
        assert_eq!(cuts, vec![2.]);
        let eye = Vec3::from_array(keys.iter().find(|k| k.time == 2.).unwrap().camera_pos);
        assert!(eye.distance(preferred) > 0.1);
        let toward = (head - eye).normalize();
        let closest = eye + toward * (middle - eye).dot(toward);
        assert!(
            closest.distance(middle) > 0.3,
            "line of sight clears the pillar"
        );
        assert!(
            report.shots[1].note.contains("alternative"),
            "{:?}",
            report.shots
        );

        let walled = director(json!({"duration":6,"cues":[{"time":2,"speaker":"A"}],
            "blockers":[{"center":[-1,1.07,0],"radius":0.6}]}));
        let (_, cuts, _, report) = walled.bake(&still()).unwrap();
        assert!(cuts.is_empty());
        assert!(
            report.warnings.iter().any(|w| w.contains("blocked")),
            "{:?}",
            report
        );
    }

    #[test]
    fn rejects_unknown_names_and_bad_timing() {
        let bad = [
            json!({"duration":6,"cues":[{"time":2,"speaker":"Ghost"}]}),
            json!({"duration":6,"cues":[{"time":6,"speaker":"A"}]}),
            json!({"duration":6,"cues":[{"time":2}]}),
            json!({"duration":6,"min_shot":0.1,"cues":[]}),
            json!({"duration":6,"cues":[],"blockers":[{"center":[0,0,0],"radius":0}]}),
            json!({"duration":6,"cues":[],"axis":["A","A"]}),
        ];
        for v in bad {
            assert!(director(v.clone()).bake(&still()).is_err(), "{v}");
        }
        assert!(director(json!({"duration":6,"cues":[]})).bake(&[]).is_err());
    }
}

/// Behavioural tests of the opt-in intelligent director, measured on sampled frames of the
/// baked track (the camera the renderer samples) against real occluder geometry.
#[cfg(test)]
mod visibility_tests {
    use super::*;
    use crate::visibility::{Geometry, Occluder};
    use luro_core::CinematicTrack;
    use serde_json::json;

    const CLEAR: f32 = 0.3;

    fn actors(v: serde_json::Value) -> Vec<ActorTrack> {
        serde_json::from_value(v).unwrap()
    }
    fn still() -> Vec<ActorTrack> {
        actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]}]}]))
    }
    /// Both actors walk 6 m along +Z in 6 s.
    fn striders() -> Vec<ActorTrack> {
        actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]},{"time":6,"position":[-1,0.85,6]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]},{"time":6,"position":[1,0.85,6]}]}]))
    }
    fn walkers() -> Vec<ActorTrack> {
        actors(json!([
            {"target":"A","keys":[{"time":0,"position":[-1,0.85,0]},{"time":12,"position":[-1,0.85,3]}]},
            {"target":"B","keys":[{"time":0,"position":[1,0.85,0]},{"time":12,"position":[1,0.85,3]}]}]))
    }
    fn script(vis: serde_json::Value) -> Director {
        let mut v = json!({"duration":12,"cues":[
            {"time":2,"speaker":"A","text":"Hola"},
            {"time":2.5,"speaker":"B"},
            {"time":4,"speaker":"B","emotion":"fear"},
            {"time":6,"speaker":"Narrator","duration":2,"text":"Years later"},
            {"time":7,"speaker":"A"},
            {"time":9,"actor":"A","action":"run"}]});
        if !vis.is_null() {
            v["visibility"] = vis;
        }
        serde_json::from_value(v).unwrap()
    }
    fn one_line(duration: f32, vis: serde_json::Value) -> Director {
        serde_json::from_value(json!({"duration":duration,"cues":[{"time":2,"speaker":"A"}],"visibility":vis})).unwrap()
    }
    fn face(a: &[ActorTrack], name: &str, t: f32) -> Vec3 {
        let i = a.iter().position(|x| x.target == name).unwrap();
        a[i].sample(t, Vec3::ONE).unwrap().model.w_axis.truncate() + Vec3::Y * HEAD
    }
    fn pillar(name: &str, at: Vec3) -> Occluder {
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(0.35, 3., 0.35),
            Quat::IDENTITY,
            Vec3::new(at.x, 1.5, at.z),
        );
        Occluder::cube(name, world).unwrap()
    }
    fn geo(occluders: Vec<Occluder>) -> Geometry {
        Geometry { occluders, ..Default::default() }
    }
    /// The track the renderer samples (classic easing, no rail).
    /// The track the renderer samples: the intelligent director's keys play on the rail.
    fn film(keys: &[CinematicKeyframe], cuts: &[f32], a: &[ActorTrack]) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = keys.to_vec();
        t.cuts = cuts.to_vec();
        t.actors = a.to_vec();
        t.camera_rail = true;
        t
    }
    fn camera(track: &CinematicTrack, t: f32) -> (Vec3, Vec3, f32) {
        let s = track.sample(t).unwrap();
        (Vec3::from_array(s.camera_pos), Vec3::from_array(s.camera_target), s.fov_degrees)
    }
    fn frames(d: f32) -> Vec<f32> {
        (0..(d * 24.) as usize).map(|i| i as f32 / 24.).collect()
    }
    fn shot_at(report: &Report, t: f32) -> &Shot {
        report.shots.iter().rev().find(|s| s.start <= t).unwrap()
    }
    /// Faces that must be visible in the shot running at `t`.
    fn subjects(report: &Report, t: f32) -> Vec<String> {
        match &shot_at(report, t).subject {
            Some(s) => vec![s.clone()],
            None => vec!["A".into(), "B".into()],
        }
    }
    fn sightline_blocker(g: &Geometry, eye: Vec3, p: Vec3) -> Option<String> {
        let d = p - eye;
        let end = eye + d * ((d.length() - 0.12).max(0.) / d.length());
        g.obstruction(eye, end).map(str::to_string)
    }
    /// Every rendered frame sees every subject face and keeps the camera out of walls.
    fn assert_clear(c: &Coverage, a: &[ActorTrack], g: &Geometry, d: f32) {
        let track = film(&c.0, &c.1, a);
        for t in frames(d) {
            let (eye, _, _) = camera(&track, t);
            assert!(g.enclosing(eye, CLEAR - 0.01).is_none(), "camera inside a wall at {t}");
            for s in subjects(&c.3, t) {
                let b = sightline_blocker(g, eye, face(a, &s, t));
                assert!(b.is_none(), "{s} hidden by {b:?} at {t}");
            }
        }
    }
    fn ndc(eye: Vec3, target: Vec3, fov: f32, aspect: f32, p: Vec3) -> Vec3 {
        let view = Mat4::look_at_rh(eye, target, Vec3::Y);
        let c = Mat4::perspective_rh(fov.to_radians(), aspect, 0.05, 1000.) * view * p.extend(1.);
        assert!(c.w > 0., "behind the camera");
        c.truncate() / c.w
    }
    /// Count frames whose subject faces leave the safe area or lose their headroom.
    fn framing_faults(c: &Coverage, a: &[ActorTrack], aspect: f32, d: f32) -> Vec<String> {
        let track = film(&c.0, &c.1, a);
        let mut out = Vec::new();
        for t in frames(d) {
            let (eye, target, fov) = camera(&track, t);
            let single = matches!(shot_at(&c.3, t).kind, "single" | "over_shoulder");
            for s in subjects(&c.3, t) {
                let f = face(a, &s, t);
                let p = ndc(eye, target, fov, aspect, f);
                let top = ndc(eye, target, fov, aspect, f + Vec3::Y * 0.12);
                if p.x.abs() > 0.8 || p.y < -0.85 || top.y > 0.92 || (single && p.y < 0.05) {
                    out.push(format!("{t:.2} {s} at {:.2},{:.2} top {:.2}", p.x, p.y, top.y));
                }
            }
        }
        out
    }

    #[test]
    fn without_visibility_scene_geometry_is_ignored() {
        let g = geo(vec![pillar("Pillar", Vec3::new(-1., 0., 2.))]);
        let classic = script(serde_json::Value::Null).bake(&walkers()).unwrap();
        let with = script(serde_json::Value::Null).bake_with(&walkers(), &g).unwrap();
        assert_eq!(classic, with);
        assert!(with.3.visibility.is_none());
    }

    #[test]
    fn actor_behind_pillar_is_seen_on_every_frame() {
        let a = still();
        let vis = json!({"aspect":"vertical"});
        let open = one_line(6., vis.clone()).bake_with(&a, &geo(vec![])).unwrap();
        let (eye, ..) = camera(&film(&open.0, &open.1, &a), 2.5);
        let mid = (eye + face(&a, "A", 2.5)) * 0.5;
        let g = geo(vec![pillar("Pillar", mid)]);
        assert!(sightline_blocker(&g, eye, face(&a, "A", 2.5)).is_some(), "fixture blocks the open angle");
        let c = one_line(6., vis).bake_with(&a, &g).unwrap();
        assert_eq!(c.1, vec![2.], "the cut is kept");
        assert_clear(&c, &a, &g, 6.);
        let v = c.3.visibility.as_ref().unwrap();
        assert!(v.shots.iter().all(|s| s.clear == 1.), "{v:?}");
        assert_eq!(v.occluders, vec!["Pillar".to_string()]);
        assert!(c.3.shots[1].note.contains("alternative"), "{:?}", c.3.shots);
    }

    #[test]
    fn moving_actor_is_reframed_before_passing_behind_a_pillar() {
        let a = striders();
        let vis = json!({"aspect":"vertical"});
        let open = one_line(6., vis.clone()).bake_with(&a, &geo(vec![])).unwrap();
        let track = film(&open.0, &open.1, &a);
        let (late, ..) = camera(&track, 4.);
        let g = geo(vec![pillar("Pillar", (late + face(&a, "A", 4.)) * 0.5)]);
        let (early, ..) = camera(&track, 2.);
        assert!(sightline_blocker(&g, early, face(&a, "A", 2.)).is_none(), "clear at the cut");
        assert!(sightline_blocker(&g, late, face(&a, "A", 4.)).is_some(), "blocked mid-shot");
        let c = one_line(6., vis).bake_with(&a, &g).unwrap();
        assert_clear(&c, &a, &g, 6.);
        assert!(c.3.visibility.as_ref().unwrap().shots.iter().all(|s| s.clear == 1.));
    }

    #[test]
    fn camera_never_stands_inside_a_wall() {
        let a = still();
        let vis = json!({"aspect":"horizontal"});
        let open = one_line(6., vis.clone()).bake_with(&a, &geo(vec![])).unwrap();
        let (eye, ..) = camera(&film(&open.0, &open.1, &a), 2.5);
        let wall = Mat4::from_scale_rotation_translation(Vec3::new(3., 3., 0.4), Quat::IDENTITY, eye);
        let g = geo(vec![Occluder::cube("Wall", wall).unwrap()]);
        assert!(g.enclosing(eye, 0.).is_some());
        let c = one_line(6., vis).bake_with(&a, &g).unwrap();
        assert_clear(&c, &a, &g, 6.);
    }

    #[test]
    fn fully_blocked_scene_is_refused_with_actionable_diagnostics() {
        let a = still();
        let hood = |n: &str, p: Vec3| {
            Occluder::cube(n, Mat4::from_scale_rotation_translation(Vec3::splat(1.2), Quat::IDENTITY, p)).unwrap()
        };
        let g = geo(vec![hood("HoodA", face(&a, "A", 0.)), hood("HoodB", face(&a, "B", 0.))]);
        let err = one_line(6., json!({})).bake_with(&a, &g).unwrap_err();
        assert!(err.contains("HoodA") && err.contains("No camera"), "{err}");
        assert!(err.contains("Move") || err.contains("move"), "actionable: {err}");
        // The classic director keeps its behaviour and ignores scene geometry.
        assert!(one_line(6., json!({})).visibility.is_some());
        let classic: Director = serde_json::from_value(json!({"duration":6,"cues":[{"time":2,"speaker":"A"}]})).unwrap();
        assert!(classic.bake_with(&a, &g).is_ok());
    }

    #[test]
    fn vertical_and_horizontal_compositions_keep_faces_safe_with_headroom() {
        let a = walkers();
        let classic = script(serde_json::Value::Null).bake(&a).unwrap();
        assert!(!framing_faults(&classic, &a, 9. / 16., 12.).is_empty(), "classic keys do not fit 9:16 native");
        for (aspect, ratio) in [("vertical", 9. / 16.), ("horizontal", 16. / 9.)] {
            let c = script(json!({"aspect":aspect})).bake_with(&a, &geo(vec![])).unwrap();
            let faults = framing_faults(&c, &a, ratio, 12.);
            assert!(faults.is_empty(), "{aspect}: {faults:?}");
            assert_eq!(c.3.visibility.as_ref().unwrap().aspect, serde_json::from_value(json!(aspect)).unwrap());
        }
    }

    #[test]
    fn axis_cut_timing_follow_smoothness_and_determinism() {
        let a = walkers();
        let vis = json!({"aspect":"vertical"});
        let c = script(vis.clone()).bake_with(&a, &geo(vec![])).unwrap();
        assert_eq!(c, script(vis).bake_with(&a, &geo(vec![])).unwrap(), "deterministic");
        let cues = [2., 2.5, 4., 6., 7., 9.];
        assert!(c.1.iter().all(|t| cues.contains(t)), "cuts only on cues: {:?}", c.1);
        assert!(c.1.windows(2).all(|w| w[1] - w[0] >= 1.5));
        for k in &c.0 {
            assert!(k.camera_pos[2] > k.time * 0.25 + 0.2, "crossed the line at {}", k.time);
        }
        // Inside a shot the camera only travels with the walkers (0.25 m/s): no jitter.
        for w in c.0.windows(2) {
            if c.1.iter().any(|&t| t > w[0].time && t <= w[1].time) {
                continue;
            }
            let step = Vec3::from_array(w[1].camera_pos).distance(Vec3::from_array(w[0].camera_pos));
            assert!(step <= 0.25 * (w[1].time - w[0].time) + 1e-3, "jitter {step} at {}", w[1].time);
        }
    }

    #[test]
    fn visibility_settings_are_validated() {
        for vis in [json!({"clearance":0}), json!({"clearance":5})] {
            assert!(one_line(6., vis.clone()).bake_with(&still(), &geo(vec![])).is_err(), "{vis}");
        }
        let bad: Result<Director, _> = serde_json::from_value(
            json!({"duration":6,"cues":[],"visibility":{"aspect":"square"}}));
        assert!(bad.is_err());
        let bad: Result<Director, _> = serde_json::from_value(
            json!({"duration":6,"cues":[],"visibility":{"ghost":1}}));
        assert!(bad.is_err());
    }
}
