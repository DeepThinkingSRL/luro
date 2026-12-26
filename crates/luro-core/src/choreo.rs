//! Reusable cinematic choreography compiled to ordinary editable tracks (Cinema 34 and 35).
//!
//! - Two-actor interactions ([`Interaction`]): hug, push with recoil, holding hands and the
//!   handoff of one real prop. Each has coordinated anticipation, approach, touch, sustain
//!   and release phases on both participants and becomes ordinary acting reach keys
//!   (two-bone IK with an elbow pole), prop actor keys and, for a push, recoil root keys.
//! - Humanoid locomotion ([`Locomotion`]): run with smooth acceleration, controlled braking,
//!   backpedalling while facing forward, sitting onto a seat and standing up. It becomes
//!   root keys with stride-matched clip rates and planted leg reach keys.
//!
//! Everything here is pure: body landmarks and clip stride speeds are measured once by
//! `luro-render` (`choreo`) and passed in. Playback never runs this module; the result is
//! evaluated from timeline time like any other key, so seeking is exact. Requests that
//! conflict with authored keys, reach out of range or are staged impossibly are refused
//! with nothing compiled. Authored keys are never edited: interactions only claim free
//! limb windows, a push recoil inserts root keys only where the recipient has none, and
//! locomotion only appends root keys after the actor's last key.
use crate::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey};
use crate::contact::{ContactKind, HandContact};
use crate::{ActorKey, ActorTrack};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Upper bound for generated keys of one request.
pub const MAX_GENERATED: usize = 900;
const MAX_TIME: f32 = 600.;
/// Height of the hip joints above the seat surface when seated, metres.
pub const HIP_ABOVE_SEAT: f32 = 0.08;
/// Seconds a hand or leg takes to blend into a choreographed key from its animation.
pub const FADE: f32 = 0.3;
/// Distance of the stand point in front of the seat centre, as a fraction of the thigh.
pub const SEAT_FRONT: f32 = 0.85;
/// Longest backward or recoil step, metres.
pub const STRIDE: f32 = 0.3;
/// Swing height of a procedural step, metres.
pub const LIFT: f32 = 0.05;
/// Largest braking deceleration, m/s^2.
pub const MAX_DECEL: f32 = 7.;

/// Body landmarks of one actor in its own yaw frame (metres; +Z forward, +X left, Y up
/// from the root), measured from the rig by `luro-render`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Body {
    /// Hip (thigh) joint height.
    pub hips: f32,
    pub chest: f32,
    /// Upper arm joint height.
    pub shoulder: f32,
    /// Lateral offset of each upper arm joint.
    pub shoulder_x: f32,
    /// Upper arm plus forearm length.
    pub arm: f32,
    pub thigh: f32,
    pub shin: f32,
    /// Lateral offset of each thigh joint.
    pub hip_x: f32,
    /// Ankle joint height at rest.
    pub ankle: f32,
    /// Height of the lowest sole point at rest (the floor under the actor; negative when
    /// the rig origin is at the pelvis, as for the bundled humanoids).
    pub floor: f32,
}

impl Body {
    pub fn leg(&self) -> f32 {
        self.thigh + self.shin
    }
    fn valid(&self) -> bool {
        [
            self.hips,
            self.chest,
            self.shoulder,
            self.shoulder_x,
            self.arm,
            self.thigh,
            self.shin,
            self.hip_x,
            self.ankle,
            self.floor,
        ]
        .iter()
        .all(|v| v.is_finite())
            && self.shoulder_x > 0.
            && self.hip_x > 0.
            && self.arm > 0.1
            && self.leg() > 0.2
            && self.shoulder > self.hips
            && self.hips > self.ankle
            && self.ankle >= self.floor
    }
}

/// Ground speed of a clip's stance foot at clip speed 1, m/s, measured by `luro-render`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Gait {
    pub walk: f32,
    pub run: f32,
}

/// Yaw frame of an actor at one time: root position and yaw in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub position: Vec3,
    pub yaw: f32,
}

impl Frame {
    pub fn rotation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw.to_radians())
    }
    pub fn to_world(&self, local: Vec3) -> Vec3 {
        self.position + self.rotation() * local
    }
    pub fn to_local(&self, world: Vec3) -> Vec3 {
        self.rotation().inverse() * (world - self.position)
    }
    pub fn forward(&self) -> Vec3 {
        self.rotation() * Vec3::Z
    }
}

/// Frame of the actor or prop track called `name` at `t`, as reach anchors resolve it.
pub fn frame(actors: &[ActorTrack], name: &str, t: f32) -> Option<Frame> {
    let s = actors
        .iter()
        .find(|a| a.target == name)?
        .sample(t, Vec3::ONE)?;
    let (_, r, p) = s.model.to_scale_rotation_translation();
    let f = r * Vec3::Z;
    Some(Frame {
        position: p,
        yaw: f.x.atan2(f.z).to_degrees(),
    })
}

fn d_ant() -> f32 {
    0.3
}
fn d_app() -> f32 {
    0.6
}
fn d_sus() -> f32 {
    1.
}
fn d_rel() -> f32 {
    0.5
}

/// Timing around a touch: anticipation, approach, touch (sustain start), sustain, release.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phases {
    #[serde(default = "d_ant")]
    pub anticipation: f32,
    #[serde(default = "d_app")]
    pub approach: f32,
    #[serde(default = "d_sus")]
    pub sustain: f32,
    #[serde(default = "d_rel")]
    pub release: f32,
}

impl Default for Phases {
    fn default() -> Self {
        Self {
            anticipation: d_ant(),
            approach: d_app(),
            sustain: d_sus(),
            release: d_rel(),
        }
    }
}

impl Phases {
    pub fn check(&self) -> Result<(), String> {
        if (0.05..=2.).contains(&self.anticipation)
            && (0.1..=3.).contains(&self.approach)
            && (0.05..=30.).contains(&self.sustain)
            && (0.1..=3.).contains(&self.release)
        {
            Ok(())
        } else {
            Err("phases need anticipation 0.05 to 2 s, approach 0.1 to 3 s, sustain 0.05 to 30 s and release 0.1 to 3 s".into())
        }
    }
    /// Anticipation start, approach start, touch, let go and end around `touch`.
    pub fn times(&self, touch: f32) -> [f32; 5] {
        let a = touch - self.approach;
        let off = touch + self.sustain;
        [a - self.anticipation, a, touch, off, off + self.release]
    }
}

fn grip_hug() -> f32 {
    0.4
}
fn grip_hold() -> f32 {
    0.6
}
fn push_phases() -> Phases {
    Phases {
        anticipation: 0.25,
        approach: 0.35,
        sustain: 0.2,
        release: 0.4,
    }
}
fn handoff_phases() -> Phases {
    Phases {
        anticipation: 0.3,
        approach: 0.8,
        sustain: 0.6,
        release: 0.5,
    }
}
fn recoil_distance() -> f32 {
    0.35
}
fn recoil_duration() -> f32 {
    0.6
}
fn card_radius() -> f32 {
    0.005
}
fn frames() -> f32 {
    20.
}

/// Two actors embrace. The first actor's arms go over the partner's shoulders, the
/// second's around the partner's waist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hug {
    pub actors: [String; 2],
    pub touch: f32,
    #[serde(default)]
    pub phases: Phases,
    #[serde(default = "grip_hug")]
    pub grip: f32,
}

/// How the recipient of a push is displaced.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recoil {
    /// Metres moved away from the pusher, 0.05 to 1.5.
    #[serde(default = "recoil_distance")]
    pub distance: f32,
    /// Seconds of the recoil from the touch, 0.1 to 3.
    #[serde(default = "recoil_duration")]
    pub duration: f32,
    /// Optional seconds to walk back onto the authored path after the recoil (0.2 to 5).
    /// Without it the recipient stays displaced and may have no later root keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recover: Option<f32>,
}

impl Default for Recoil {
    fn default() -> Self {
        Self {
            distance: recoil_distance(),
            duration: recoil_duration(),
            recover: None,
        }
    }
}

/// Both palms of the pusher on the recipient's chest; the recipient recoils.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Push {
    pub pusher: String,
    pub recipient: String,
    pub touch: f32,
    #[serde(default = "push_phases")]
    pub phases: Phases,
    #[serde(default)]
    pub recoil: Recoil,
}

/// One arm of one actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hand {
    pub actor: String,
    pub arm: Limb,
    /// Elbow hint in the actor's yaw frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<[f32; 3]>,
}

/// Two actors hold hands between them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoldHands {
    pub hands: [Hand; 2],
    pub touch: f32,
    #[serde(default)]
    pub phases: Phases,
    #[serde(default = "grip_hold")]
    pub grip: f32,
}

/// The giver or receiver of a handoff.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Participant {
    pub actor: String,
    /// Arm that holds the prop; defaults to the side of the meeting point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arm: Option<Limb>,
    /// Elbow hint in the actor's yaw frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<[f32; 3]>,
    /// Grip point along the prop +X axis from its origin (giver -0.05, receiver 0.05).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grip: Option<f32>,
    /// Prop origin while this actor carries it, in the actor's yaw frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carry: Option<[f32; 3]>,
    /// Prop-frame palm direction (toward the grip axis); default a thumb-up side grip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palm: Option<[f32; 3]>,
    /// Prop-frame wrist-to-knuckle direction; default the actor's forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingers: Option<[f32; 3]>,
}

/// One prop passes from the giver's hand to the receiver's: one prop track, both hands on
/// the same prop during the sustain, no second entity and no teleport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub prop: String,
    pub giver: Participant,
    pub receiver: Participant,
    /// The giver holds the prop from here (its hand blends in over [`FADE`] before); with
    /// [`Options::already_held`] it holds it from time 0 and the scripted carry starts here.
    pub start: f32,
    /// Middle of the sustain, when both hands hold the prop.
    pub transfer: f32,
    #[serde(default = "handoff_phases")]
    pub phases: Phases,
    /// World prop origin while both hold it; default between the actors at chest height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meet: Option<[f32; 3]>,
    /// Grip cylinder radius of the prop edge, 0.004 to 0.05 m.
    #[serde(default = "card_radius")]
    pub radius: f32,
    /// Prop and hand keys per second, 5 to 60.
    #[serde(default = "frames")]
    pub fps: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Interaction {
    Hug(Hug),
    Push(Push),
    Hold(HoldHands),
    Handoff(Handoff),
}

fn run_speed() -> f32 {
    3.5
}
fn run_accel() -> f32 {
    0.8
}
fn back_speed() -> f32 {
    0.8
}
fn sit_duration() -> f32 {
    1.4
}
fn sit_hold() -> f32 {
    1.
}
fn key_rate() -> f32 {
    20.
}
fn idle() -> String {
    "Idle".into()
}
fn walk() -> String {
    "Walk".into()
}
fn run() -> String {
    "Run".into()
}

/// Run toward a ground point `[x, z]`, accelerating smoothly; must end with a brake.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunTo {
    pub to: [f32; 2],
    #[serde(default = "run_speed")]
    pub speed: f32,
    /// Seconds from rest to full speed.
    #[serde(default = "run_accel")]
    pub accel: f32,
}

/// Smooth deceleration to rest over `distance` metres along the current heading.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brake {
    pub distance: f32,
}

/// Step backward to `[x, z]` while facing forward.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backpedal {
    pub to: [f32; 2],
    #[serde(default = "back_speed")]
    pub speed: f32,
}

/// A seat: centre of its top surface (y is the seat height) and the seated facing yaw.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seat {
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
}

/// Lower onto a seat with feet planted; the actor must stand at the seat's stand point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sit {
    pub seat: Seat,
    #[serde(default = "sit_duration")]
    pub duration: f32,
    #[serde(default = "sit_hold")]
    pub hold: f32,
}

/// Rise from the seat back to the stand point with feet planted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stand {
    #[serde(default = "sit_duration")]
    pub duration: f32,
    #[serde(default)]
    pub hold: f32,
}

/// Stay where the previous move ended.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wait {
    pub duration: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Move {
    Run(RunTo),
    Brake(Brake),
    Backpedal(Backpedal),
    Sit(Sit),
    Stand(Stand),
    Wait(Wait),
}

/// Clip names played by locomotion (they must exist on the rig).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clips {
    #[serde(default = "idle")]
    pub idle: String,
    #[serde(default = "walk")]
    pub walk: String,
    #[serde(default = "run")]
    pub run: String,
}

impl Default for Clips {
    fn default() -> Self {
        Self {
            idle: idle(),
            walk: walk(),
            run: run(),
        }
    }
}

/// A sequence of moves appended to an actor's root keys from `start`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Locomotion {
    pub actor: String,
    pub start: f32,
    pub moves: Vec<Move>,
    #[serde(default)]
    pub clips: Clips,
    /// Root keys per second, 2 to 30.
    #[serde(default = "key_rate")]
    pub rate: f32,
    /// Ask the caller to detect foot plants on the clip-driven stretches (MCP
    /// `footing_auto`); the core compilation ignores it.
    #[serde(default)]
    pub plant_feet: bool,
}

/// What compiled choreography needs from the scene.
pub struct Stage<'a> {
    pub actors: &'a [ActorTrack],
    pub acting: &'a [ActingTrack],
    pub body: &'a dyn Fn(&str) -> Option<Body>,
    pub gait: &'a dyn Fn(&str) -> Option<Gait>,
}

/// A limb owned by compiled choreography between two times.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Window {
    pub actor: String,
    pub limb: Limb,
    pub from: f32,
    pub to: f32,
}

/// Phase times of one compiled request.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PhaseReport {
    pub kind: String,
    pub actors: Vec<String>,
    pub times: BTreeMap<String, f32>,
}

/// Ordinary tracks produced by [`compile`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compiled {
    /// Complete actor tracks that changed (recoil, locomotion) or are new (props).
    pub actors: Vec<ActorTrack>,
    /// Reach keys per actor to merge into acting tracks.
    pub reach: Vec<(String, ReachKey)>,
    pub windows: Vec<Window>,
    pub phases: Vec<PhaseReport>,
    /// Staging notes, for example limbs left to their animation because they were busy.
    pub notes: Vec<String>,
}

/// Request options of [`compile_with`] that are not fields of an interaction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Options {
    /// Indices into the interactions of handoffs whose giver already holds the prop when
    /// the shot starts: the giver's hand grips it fully from timeline time 0 (no blend-in,
    /// the prop keyed in its carry from 0) until the release, and its arm is claimed over
    /// that whole window. `start` may then be 0. Empty by default.
    pub already_held: Vec<usize>,
}

/// Compiles locomotion first (later interactions see the moved actors), then interactions.
/// Nothing is returned unless every request is valid and free of conflicts.
pub fn compile(
    interactions: &[Interaction],
    locomotion: &[Locomotion],
    stage: &Stage,
) -> Result<Compiled, String> {
    compile_with(interactions, locomotion, stage, &Options::default())
}

/// [`compile`] with request [`Options`]; with default options the result is identical.
pub fn compile_with(
    interactions: &[Interaction],
    locomotion: &[Locomotion],
    stage: &Stage,
    options: &Options,
) -> Result<Compiled, String> {
    let n = interactions.len() + locomotion.len();
    if n == 0 || n > 32 {
        return Err("choreography needs 1 to 32 requests".into());
    }
    for (k, &i) in options.already_held.iter().enumerate() {
        if !matches!(interactions.get(i), Some(Interaction::Handoff(_))) {
            return Err(format!("already_held applies to handoffs only; interaction {i} is not one"));
        }
        if options.already_held[..k].contains(&i) {
            return Err(format!("already_held lists interaction {i} twice"));
        }
    }
    for (i, l) in locomotion.iter().enumerate() {
        if locomotion[..i].iter().any(|o| o.actor == l.actor) {
            return Err(format!(
                "Locomotion of {} must be listed once; put every move in one sequence",
                l.actor
            ));
        }
    }
    let mut w = Work {
        actors: stage.actors.to_vec(),
        stage,
        out: Compiled::default(),
        changed: Vec::new(),
    };
    for l in locomotion {
        w.locomotion(l)?;
    }
    for (k, i) in interactions.iter().enumerate() {
        match i {
            Interaction::Hug(h) => w.hug(h)?,
            Interaction::Push(p) => w.push(p)?,
            Interaction::Hold(h) => w.hold(h)?,
            Interaction::Handoff(h) => w.handoff(h, options.already_held.contains(&k))?,
        }
    }
    let Work {
        actors,
        out: mut c,
        changed,
        ..
    } = w;
    c.actors = actors
        .into_iter()
        .filter(|a| changed.contains(&a.target))
        .collect();
    Ok(c)
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// Distance covered after `tau` seconds while speeding up from rest to `v` with a smoothstep
/// speed profile lasting `a` seconds (`v * a / 2` at the end).
fn ramp(v: f32, a: f32, tau: f32) -> f32 {
    let u = (tau / a).clamp(0., 1.);
    v * a * (u * u * u - u * u * u * u * 0.5)
}

fn side(l: Limb) -> f32 {
    if l.is_left() {
        1.
    } else {
        -1.
    }
}

fn v3(a: [f32; 3]) -> Vec3 {
    Vec3::from_array(a)
}

fn finite3(a: [f32; 3]) -> bool {
    a.iter().all(|c| c.is_finite() && c.abs() <= 10_000.)
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0., v.z)
}

fn wrap(d: f32) -> f32 {
    (d + 180.).rem_euclid(360.) - 180.
}

fn rel(p: Vec3, name: &str) -> Anchor {
    Anchor {
        position: p.to_array(),
        relative_to: Some(name.into()),
    }
}

fn world(p: Vec3) -> Anchor {
    Anchor {
        position: p.to_array(),
        relative_to: None,
    }
}

fn rk(
    time: f32,
    limb: Limb,
    target: Anchor,
    weight: f32,
    pole: Anchor,
    grip: f32,
    grasp: Option<Grasp>,
) -> ReachKey {
    ReachKey {
        time,
        limb,
        target,
        weight,
        pole: Some(pole),
        grip,
        plant: false,
        grasp,
    }
}

fn foot(b: &Body, l: Limb) -> Vec3 {
    Vec3::new(side(l) * b.hip_x, b.ankle, 0.)
}

/// Knee hint ahead of the leg, in the actor's yaw frame.
fn knee(actor: &str, b: &Body, l: Limb) -> Anchor {
    rel(Vec3::new(side(l) * b.hip_x, b.hips * 0.6, 0.8), actor)
}

const LEGS: [Limb; 2] = [Limb::LeftLeg, Limb::RightLeg];
const ARMS: [Limb; 2] = [Limb::LeftArm, Limb::RightArm];

fn named(t: [f32; 5]) -> Vec<(String, f32)> {
    ["anticipation", "approach", "touch", "release", "end"]
        .iter()
        .zip(t)
        .map(|(k, v)| (k.to_string(), v))
        .collect()
}

/// Two actors stand `range` metres apart (ground plane) and, with `facing`, face each other
/// within 50 degrees.
fn staging(
    a: &str,
    fa: Frame,
    b: &str,
    fb: Frame,
    at: f32,
    range: (f32, f32),
    facing: bool,
) -> Result<(), String> {
    let d = flat(fb.position - fa.position);
    let dist = d.length();
    if !(range.0..=range.1).contains(&dist) {
        return Err(format!(
            "{a} and {b} are {dist:.2} m apart at {at:.2} s; stage them {:.2} to {:.2} m apart",
            range.0, range.1
        ));
    }
    if facing {
        for (f, dir, n) in [(fa, d, a), (fb, -d, b)] {
            let angle = f.forward().angle_between(dir).to_degrees();
            if angle > 50. {
                return Err(format!("{n} faces {angle:.0} degrees away from the partner at {at:.2} s; face each other within 50 degrees"));
            }
        }
    }
    Ok(())
}

/// The arm of `who` can reach `target` from its shoulder (98 % of the arm length).
fn reachable(
    who: &str,
    limb: Limb,
    f: Frame,
    b: &Body,
    target: Vec3,
    at: f32,
) -> Result<(), String> {
    let shoulder = f.to_world(Vec3::new(side(limb) * b.shoulder_x, b.shoulder, 0.));
    let need = (target - shoulder).length();
    let max = b.arm * 0.98;
    if need.is_finite() && need <= max {
        Ok(())
    } else {
        Err(format!("Unreachable: {who} {limb:?} needs {need:.2} m from the shoulder at {at:.2} s and reaches {max:.2} m; stage the actors closer or move the point"))
    }
}

/// Procedural steps of both feet while the root follows `root` from `t0` to `t1`: each foot
/// stays planted (fixed world target) while the other swings in a low arc to its rest place
/// under the moving root, one step of at most [`STRIDE`] at a time, with a final step that
/// squares the feet. With `keep` the legs stay planted at the end.
fn steps(
    actor: &str,
    b: &Body,
    t0: f32,
    t1: f32,
    root: &dyn Fn(f32) -> Frame,
    keep: bool,
) -> Vec<ReachKey> {
    let mut length = 0.;
    let mut prev = root(t0).position;
    for i in 1..=32 {
        let p = root(t0 + (t1 - t0) * i as f32 / 32.).position;
        length += flat(p - prev).length();
        prev = p;
    }
    let total = ((length / STRIDE).ceil() as usize).max(1) + 1;
    let ds = (t1 - t0) / total as f32;
    let mut keys = Vec::new();
    for (j, limb) in LEGS.into_iter().enumerate() {
        let pole = knee(actor, b, limb);
        let key = |t: f32, p: Vec3, w: f32| rk(t, limb, world(p), w, pole.clone(), 0., None);
        let mut at = root(t0).to_world(foot(b, limb));
        keys.push(key(t0 - FADE, at, 0.));
        keys.push(key(t0, at, 1.));
        for i in (j..total).step_by(2) {
            let (s, e) = (t0 + i as f32 * ds, t0 + (i + 1) as f32 * ds);
            // Land where the root will be at mid stance, so the planted foot spans the
            // stride evenly in front of and behind the hip.
            let land = if i + 2 >= total {
                t1
            } else {
                (e + ds * 0.5).min(t1)
            };
            let next = root(land).to_world(foot(b, limb));
            if s > t0 + 1e-4 {
                keys.push(key(s, at, 1.));
            }
            keys.push(key((s + e) * 0.5, (at + next) * 0.5 + Vec3::Y * LIFT, 1.));
            keys.push(key(e, next, 1.));
            at = next;
        }
        if keys.last().is_some_and(|k| k.time < t1 - 1e-4) {
            keys.push(key(t1, at, 1.));
        }
        if !keep {
            keys.push(key(t1 + FADE, at, 0.));
        }
    }
    keys
}

fn clip_for(v: f32, gait: Option<Gait>, clips: &Clips) -> (String, f32) {
    match gait {
        Some(g) if v >= 2. && g.run > 0.1 => (clips.run.clone(), (v / g.run).clamp(0.2, 3.)),
        Some(g) if v >= 0.25 && g.walk > 0.1 => (clips.walk.clone(), (v / g.walk).clamp(0.2, 3.)),
        _ => (clips.idle.clone(), 1.),
    }
}

/// Running state of one locomotion sequence.
struct Loco {
    t: f32,
    pos: Vec3,
    yaw: f32,
    v: f32,
    /// Stand point and yaw while seated.
    seated: Option<(Vec3, f32)>,
    planted: bool,
    feet: [Vec3; 2],
    keys: Vec<ActorKey>,
    legs: Vec<ReachKey>,
    last: f32,
}

impl Loco {
    fn emit(&mut self, t: f32, pos: Vec3, yaw: f32, clip: &str, speed: f32, ease: bool) {
        if t > self.last + 1e-4 {
            self.keys.push(ActorKey {
                time: t,
                position: pos.to_array(),
                yaw,
                clip: clip.into(),
                speed,
                ease,
            });
            self.last = t;
        }
    }

    fn turn(&mut self, yaw: f32, idle: &str) {
        let d = wrap(yaw - self.yaw);
        if d.abs() > 5. {
            self.emit(self.t, self.pos, self.yaw, idle, 1., false);
            self.t += (d.abs() / 180.).max(0.3);
        }
        self.yaw += d;
    }

    /// Root keys at `rate` along `dir` for `dur` seconds with distance `s` and speed `v`.
    fn travel(
        &mut self,
        dur: f32,
        dir: Vec3,
        rate: f32,
        s: &dyn Fn(f32) -> f32,
        v: &dyn Fn(f32) -> f32,
        clip: &dyn Fn(f32) -> (String, f32),
    ) {
        let n = ((dur * rate).ceil() as usize).max(1);
        let (p0, t0, yaw) = (self.pos, self.t, self.yaw);
        for i in 0..n {
            let tau = dur * i as f32 / n as f32;
            let (c, sp) = clip(v(tau));
            self.emit(t0 + tau, p0 + dir * s(tau), yaw, &c, sp, false);
        }
        self.pos = p0 + dir * s(dur);
        self.t = t0 + dur;
    }
}

struct Work<'a, 'b> {
    actors: Vec<ActorTrack>,
    stage: &'a Stage<'b>,
    out: Compiled,
    changed: Vec<String>,
}

impl Work<'_, '_> {
    fn frame(&self, name: &str, t: f32) -> Result<Frame, String> {
        frame(&self.actors, name, t)
            .ok_or_else(|| format!("{name} must be a directed actor with keys (listed in actors)"))
    }

    fn body(&self, name: &str) -> Result<Body, String> {
        match (self.stage.body)(name) {
            Some(b) if b.valid() => Ok(b),
            measured => Err(format!("{name} has no supported humanoid rig: choreography needs Hips, Chest, UpperArm, Forearm, Hand, Thigh, Shin and Foot bones on both sides (measured {measured:?})")),
        }
    }

    fn changed(&mut self, name: &str) {
        if !self.changed.iter().any(|c| c == name) {
            self.changed.push(name.into());
        }
    }

    /// Why `limb` of `actor` is not free between `from` and `to`, if it is not.
    fn busy(&self, actor: &str, limb: Limb, from: f32, to: f32) -> Option<String> {
        if let Some(w) = self
            .out
            .windows
            .iter()
            .find(|w| w.actor == actor && w.limb == limb && from < w.to && w.from < to)
        {
            return Some(format!(
                "Conflicting choreography: {actor} {limb:?} is used twice between {:.2} and {:.2} s",
                from.max(w.from),
                to.min(w.to)
            ));
        }
        self.stage
            .acting
            .iter()
            .filter(|a| a.target == actor)
            .flat_map(|a| &a.reach)
            .find(|k| k.limb == limb && k.time >= from - 0.05 && k.time <= to + 0.05)
            .map(|k| format!("Conflicting choreography: {actor} {limb:?} already has an authored reach key at {:.2} s inside {from:.2} to {to:.2} s; move or remove it (nothing is overwritten)", k.time))
    }

    fn claim(&mut self, actor: &str, limb: Limb, from: f32, to: f32) -> Result<(), String> {
        if !(from >= 0. && to <= MAX_TIME) {
            return Err(format!(
                "{actor} {limb:?}: choreography keys must lie within 0 to 600 s (from {from:.2} s)"
            ));
        }
        if let Some(e) = self.busy(actor, limb, from, to) {
            return Err(e);
        }
        self.out.windows.push(Window {
            actor: actor.into(),
            limb,
            from,
            to,
        });
        Ok(())
    }

    fn report(&mut self, kind: &str, actors: &[&str], times: Vec<(String, f32)>) {
        self.out.phases.push(PhaseReport {
            kind: kind.into(),
            actors: actors.iter().map(|s| s.to_string()).collect(),
            times: times.into_iter().collect(),
        });
    }

    /// Claims an arm and adds its five phase keys: rest at the ready point, partly raised
    /// toward it, on the target for the sustain, then back to the animation.
    #[allow(clippy::too_many_arguments)]
    fn phased(
        &mut self,
        actor: &str,
        limb: Limb,
        ready: Anchor,
        target: Anchor,
        pole: Anchor,
        grip: f32,
        ready_weight: f32,
        t: [f32; 5],
    ) -> Result<(), String> {
        self.claim(actor, limb, t[0], t[4])?;
        let keys = [
            (t[0], &ready, 0., 0.),
            (t[1], &ready, ready_weight, 0.),
            (t[2], &target, 1., grip),
            (t[3], &target, 1., grip),
            (t[4], &ready, 0., 0.),
        ];
        for (time, a, w, g) in keys {
            self.out.reach.push((
                actor.into(),
                rk(time, limb, a.clone(), w, pole.clone(), g, None),
            ));
        }
        Ok(())
    }

    fn hug(&mut self, h: &Hug) -> Result<(), String> {
        let [a, b] = &h.actors;
        let fail = |e: String| format!("hug of {a} and {b}: {e}");
        if a == b {
            return Err(fail("two different actors are needed".into()));
        }
        h.phases.check().map_err(fail)?;
        if !(0.0..=1.).contains(&h.grip) {
            return Err(fail("grip 0 to 1".into()));
        }
        let t = h.phases.times(h.touch);
        let (fa, fb) = (self.frame(a, h.touch)?, self.frame(b, h.touch)?);
        staging(a, fa, b, fb, h.touch, (0.25, 0.75), true).map_err(fail)?;
        let (ba, bb) = (self.body(a)?, self.body(b)?);
        let mut plan = Vec::new();
        for (me, fm, bm, other, fo, bo, high) in
            [(a, fa, ba, b, fb, bb, true), (b, fb, bb, a, fa, ba, false)]
        {
            for limb in ARMS {
                let s = side(limb);
                // Over the partner's shoulder blades, or around the waist, on its back.
                let local = if high {
                    Vec3::new(-s * 0.12, bo.shoulder - 0.12, -0.06)
                } else {
                    Vec3::new(-s * 0.12, bo.hips + 0.18, -0.04)
                };
                reachable(me, limb, fm, &bm, fo.to_world(local), h.touch).map_err(fail)?;
                let ready = rel(
                    Vec3::new(s * (bm.shoulder_x + 0.12), bm.shoulder - 0.2, 0.3),
                    me,
                );
                let pole = rel(Vec3::new(s * 0.6, bm.shoulder, 0.), me);
                plan.push((me.clone(), limb, ready, rel(local, other), pole));
            }
        }
        for (me, limb, ready, target, pole) in plan {
            self.phased(&me, limb, ready, target, pole, h.grip, 0.4, t)?;
        }
        self.report("hug", &[a.as_str(), b.as_str()], named(t));
        Ok(())
    }

    fn push(&mut self, p: &Push) -> Result<(), String> {
        let (a, b) = (&p.pusher, &p.recipient);
        let fail = |e: String| format!("push of {b} by {a}: {e}");
        if a == b {
            return Err(fail("two different actors are needed".into()));
        }
        p.phases.check().map_err(fail)?;
        let r = p.recoil;
        if !(0.05..=1.5).contains(&r.distance)
            || !(0.1..=3.).contains(&r.duration)
            || r.recover.is_some_and(|x| !(0.2..=5.).contains(&x))
        {
            return Err(fail(
                "recoil distance 0.05 to 1.5 m, duration 0.1 to 3 s and recover 0.2 to 5 s".into(),
            ));
        }
        let t = p.phases.times(p.touch);
        let (fp, fr) = (self.frame(a, p.touch)?, self.frame(b, p.touch)?);
        staging(a, fp, b, fr, p.touch, (0.35, 1.1), true).map_err(fail)?;
        let (bp, br) = (self.body(a)?, self.body(b)?);
        let mut plan = Vec::new();
        for limb in ARMS {
            let s = side(limb);
            let local = Vec3::new(-s * 0.1, br.chest, 0.13);
            reachable(a, limb, fp, &bp, fr.to_world(local), p.touch).map_err(fail)?;
            plan.push((
                limb,
                rel(Vec3::new(s * 0.2, bp.shoulder - 0.15, 0.12), a),
                rel(local, b),
                rel(Vec3::new(s * 0.35, bp.shoulder - 0.3, -0.25), a),
            ));
        }
        // Recoil root keys, inserted only where the recipient has no authored key.
        let (t0, t1) = (p.touch, p.touch + r.duration);
        let t2 = r.recover.map(|x| t1 + x);
        let idx = self
            .actors
            .iter()
            .position(|x| &x.target == b)
            .ok_or_else(|| fail("the recipient must be a directed actor".into()))?;
        let new = {
            let track = &self.actors[idx];
            if let Some(k) = track
                .keys
                .iter()
                .find(|k| k.time > t0 - 1e-3 && t2.map_or(true, |e| k.time < e + 1e-3))
            {
                return Err(fail(match t2 {
                    None => format!("{b} has a root key at {:.2} s after the push; set recoil.recover so the recoil returns to the authored path before it, or move it", k.time),
                    Some(e) => format!("{b} has a root key at {:.2} s inside the recoil {t0:.2} to {e:.2} s; move it or shorten the recoil", k.time),
                }));
            }
            let active = |t: f32| {
                track.keys[track
                    .keys
                    .partition_point(|k| k.time <= t)
                    .saturating_sub(1)]
                .clone()
            };
            let base = |t: f32| frame(&self.actors, b, t).unwrap_or(fr);
            let key = |t: f32, f: Frame, ease: bool| ActorKey {
                time: t,
                position: f.position.to_array(),
                yaw: f.yaw,
                ease,
                ..active(t)
            };
            let dir = flat(fr.position - fp.position).normalize_or_zero();
            let f1 = base(t1);
            let mut new = vec![
                key(t0, base(t0), true),
                key(
                    t1,
                    Frame {
                        position: f1.position + dir * r.distance,
                        ..f1
                    },
                    true,
                ),
            ];
            if let Some(e) = t2 {
                new.push(key(e, base(e), active(e).ease));
            }
            new
        };
        let track = &mut self.actors[idx];
        track.keys.extend(new);
        track.keys.sort_by(|x, y| x.time.total_cmp(&y.time));
        self.changed(b);
        for (limb, ready, target, pole) in plan {
            self.phased(a, limb, ready, target, pole, 0.05, 0.6, t)?;
        }
        // The recipient steps back with the recoil and throws its arms out for balance,
        // when those limbs are free.
        let end = t2.unwrap_or(t1);
        if LEGS
            .iter()
            .all(|&l| self.busy(b, l, t0 - FADE, end + FADE).is_none())
        {
            let keys = {
                let actors = &self.actors;
                steps(
                    b,
                    &br,
                    t0,
                    end,
                    &|t| frame(actors, b, t).unwrap_or(fr),
                    false,
                )
            };
            for l in LEGS {
                self.claim(b, l, t0 - FADE, end + FADE)?;
            }
            self.out
                .reach
                .extend(keys.into_iter().map(|k| (b.clone(), k)));
        } else {
            self.out.notes.push(format!(
                "{b}: legs are busy, the recoil moves the root without steps"
            ));
        }
        if ARMS
            .iter()
            .all(|&l| self.busy(b, l, t0, t1 + 0.4).is_none())
        {
            for l in ARMS {
                self.claim(b, l, t0, t1 + 0.4)?;
                let s = side(l);
                let out = rel(Vec3::new(s * 0.3, br.shoulder - 0.25, 0.25), b);
                let pole = rel(Vec3::new(s * 0.4, br.shoulder - 0.3, -0.2), b);
                for (time, w) in [(t0, 0.), (t0 + 0.4 * r.duration, 0.5), (t1 + 0.4, 0.)] {
                    self.out.reach.push((
                        b.clone(),
                        rk(time, l, out.clone(), w, pole.clone(), 0., None),
                    ));
                }
            }
        } else {
            self.out
                .notes
                .push(format!("{b}: arms are busy, no balance reaction"));
        }
        let mut times = named(t);
        times.push(("recoil_end".into(), t1));
        if let Some(e) = t2 {
            times.push(("recovered".into(), e));
        }
        self.report("push", &[a.as_str(), b.as_str()], times);
        Ok(())
    }

    fn hold(&mut self, h: &HoldHands) -> Result<(), String> {
        let [x, y] = &h.hands;
        let fail = |e: String| format!("hold of {} and {}: {e}", x.actor, y.actor);
        if x.actor == y.actor || !x.arm.is_arm() || !y.arm.is_arm() {
            return Err(fail(
                "two different actors, each with left_arm or right_arm".into(),
            ));
        }
        if [x, y].iter().any(|hd| hd.pole.is_some_and(|p| !finite3(p))) {
            return Err(fail("poles must be finite".into()));
        }
        h.phases.check().map_err(fail)?;
        if !(0.0..=1.).contains(&h.grip) {
            return Err(fail("grip 0 to 1".into()));
        }
        let t = h.phases.times(h.touch);
        let (fx, fy) = (
            self.frame(&x.actor, h.touch)?,
            self.frame(&y.actor, h.touch)?,
        );
        staging(&x.actor, fx, &y.actor, fy, h.touch, (0.25, 1.), false).map_err(fail)?;
        let (bx, by) = (self.body(&x.actor)?, self.body(&y.actor)?);
        let d = flat(fy.position - fx.position).normalize();
        let mid = (fx.position + fy.position) * 0.5;
        let meet = mid + Vec3::Y * ((bx.hips + by.hips) * 0.5 + 0.05);
        let mut plan = Vec::new();
        for (hand, f, b, point) in [(x, fx, bx, meet - d * 0.03), (y, fy, by, meet + d * 0.03)] {
            reachable(&hand.actor, hand.arm, f, &b, point, h.touch).map_err(fail)?;
            let s = side(hand.arm);
            let pole = hand
                .pole
                .map(v3)
                .unwrap_or(Vec3::new(s * 0.4, b.shoulder - 0.3, -0.25));
            plan.push((
                hand.actor.clone(),
                hand.arm,
                rel(Vec3::new(s * 0.22, b.hips - 0.05, 0.12), &hand.actor),
                // Both hands follow the first actor, so they stay together while walking.
                rel(fx.to_local(point), &x.actor),
                rel(pole, &hand.actor),
            ));
        }
        for (me, limb, ready, target, pole) in plan {
            self.phased(&me, limb, ready, target, pole, h.grip, 0.4, t)?;
        }
        self.report("hold", &[x.actor.as_str(), y.actor.as_str()], named(t));
        Ok(())
    }

    /// With `held`, the giver already holds the prop at time 0 (see [`Options`]).
    fn handoff(&mut self, h: &Handoff, held: bool) -> Result<(), String> {
        let (g, r) = (&h.giver, &h.receiver);
        // The giver's full grip starts here; earliest valid `start`.
        let (hold_from, min_start) = if held { (0., 0.) } else { (h.start, FADE) };
        let fail = |e: &str| format!("handoff of {} from {} to {}: {e}", h.prop, g.actor, r.actor);
        if h.prop.trim().is_empty() || h.prop.len() > 256 || h.prop == g.actor || h.prop == r.actor
        {
            return Err(fail("prop must be a separate scene entity"));
        }
        if g.actor == r.actor {
            return Err(fail("giver and receiver must be different actors"));
        }
        if self.actors.iter().any(|a| a.target == h.prop) {
            return Err(fail("the handoff keys the prop itself; remove it from actors so it is not animated twice"));
        }
        let ph = h.phases;
        ph.check().map_err(|e| fail(&e))?;
        if !(0.004..=0.05).contains(&h.radius) || !(5.0..=60.).contains(&h.fps) {
            return Err(fail("radius 0.004 to 0.05 m and fps 5 to 60"));
        }
        for p in [g, r] {
            if [p.pole, p.carry, p.palm, p.fingers]
                .iter()
                .flatten()
                .any(|v| !finite3(*v))
                || p.grip.is_some_and(|x| !x.is_finite())
            {
                return Err(fail("pole, carry, palm, fingers and grip must be finite"));
            }
        }
        let tm = h.transfer - ph.sustain * 0.5;
        let tr = h.transfer + ph.sustain * 0.5;
        let ta = tm - ph.approach;
        let tant = ta - ph.anticipation;
        let tback = tr + ph.approach;
        if !(h.start.is_finite() && h.transfer.is_finite())
            || h.start < min_start
            || tant < h.start - 1e-4
            || tback > MAX_TIME
        {
            return Err(fail(&format!("start must be at least {min_start} s and no later than transfer minus anticipation, approach and half the sustain ({tant:.2} s)")));
        }
        let gt = self.frame(&g.actor, h.transfer)?;
        let rt = self.frame(&r.actor, h.transfer)?;
        staging(&g.actor, gt, &r.actor, rt, h.transfer, (0.45, 1.6), true).map_err(|e| fail(&e))?;
        let (bg, br) = (self.body(&g.actor)?, self.body(&r.actor)?);
        let d = flat(rt.position - gt.position).normalize();
        let meet = match h.meet {
            Some(m) => v3(m),
            None => {
                (gt.position + rt.position) * 0.5 + Vec3::Y * (bg.shoulder.min(br.shoulder) - 0.2)
            }
        };
        // The prop +X axis points from the giver to the receiver while both hold it.
        let meet_yaw = (-d.z).atan2(d.x).to_degrees();
        let arm_of = |p: &Participant, f: Frame| {
            p.arm.unwrap_or(if f.to_local(meet).x >= 0. {
                Limb::LeftArm
            } else {
                Limb::RightArm
            })
        };
        let (ga, ra) = (arm_of(g, gt), arm_of(r, rt));
        if !ga.is_arm() || !ra.is_arm() {
            return Err(fail("arm must be left_arm or right_arm"));
        }
        let (gg, rg) = (g.grip.unwrap_or(-0.05), r.grip.unwrap_or(0.05));
        if gg.abs() > 0.3 || rg.abs() > 0.3 || (gg - rg).abs() < 0.06 {
            return Err(fail("grips must lie within 0.3 m of the prop origin and at least 0.06 m apart, so both hands fit on the prop"));
        }
        // Prop yaw relative to each carrier keeps the meeting orientation: +X along the
        // giver's forward and along the receiver's backward.
        const GIVER: f32 = -90.;
        const RECEIVER: f32 = 90.;
        let dirs = |p: &Participant, limb: Limb, rel_yaw: f32| {
            let to_prop = Quat::from_rotation_y((-rel_yaw).to_radians());
            let palm = p
                .palm
                .map(v3)
                .unwrap_or(to_prop * Vec3::new(-side(limb), 0., 0.));
            let fingers = p.fingers.map(v3).unwrap_or(to_prop * Vec3::Z);
            let c = HandContact {
                kind: ContactKind::Handle,
                palm: palm.to_array(),
                fingers: fingers.to_array(),
            };
            c.valid().then_some((palm, fingers))
        };
        let (Some((gpalm, gfing)), Some((rpalm, rfing))) =
            (dirs(g, ga, GIVER), dirs(r, ra, RECEIVER))
        else {
            return Err(fail(
                "palm and fingers must be non-zero directions at least 60 degrees apart",
            ));
        };
        let carry = |p: &Participant, limb: Limb, b: &Body, grip: f32, rel_yaw: f32| {
            let axis = Quat::from_rotation_y(rel_yaw.to_radians()) * Vec3::X;
            p.carry
                .map(v3)
                .unwrap_or(Vec3::new(side(limb) * 0.16, b.hips + 0.08, 0.3) - axis * grip)
        };
        let (cg, cr) = (
            carry(g, ga, &bg, gg, GIVER),
            carry(r, ra, &br, rg, RECEIVER),
        );
        // The prop follows the receiver's authored keys after the handoff, up to 30 s.
        let r_last = self
            .actors
            .iter()
            .find(|a| a.target == r.actor)
            .and_then(|a| a.keys.last())
            .map_or(0., |k| k.time);
        let end = tback.max(r_last.min(tback + 30.));
        let (prop, gkeys, rkeys) = {
            let actors = &self.actors;
            let at = |n: &str, t: f32| frame(actors, n, t).unwrap_or(gt);
            let pose = |t: f32| -> (Vec3, f32) {
                let giver = || {
                    let f = at(&g.actor, t);
                    (f.to_world(cg), f.yaw + GIVER)
                };
                let receiver = || {
                    let f = at(&r.actor, t);
                    (f.to_world(cr), f.yaw + RECEIVER)
                };
                let blend = |a: (Vec3, f32), b: (Vec3, f32), u: f32| {
                    (a.0.lerp(b.0, u), a.1 + wrap(b.1 - a.1) * u)
                };
                if t <= tant {
                    giver()
                } else if t <= ta {
                    // Anticipation: a small pull toward the giver before offering it.
                    let (p, y) = giver();
                    let u = (t - tant) / ph.anticipation;
                    let back =
                        at(&g.actor, t).forward() * (0.03 * (std::f32::consts::PI * u).sin());
                    (p - back, y)
                } else if t <= tm {
                    blend(giver(), (meet, meet_yaw), smooth((t - ta) / ph.approach))
                } else if t <= tr {
                    (meet, meet_yaw)
                } else if t <= tback {
                    blend((meet, meet_yaw), receiver(), smooth((t - tr) / ph.approach))
                } else {
                    receiver()
                }
            };
            let phase = [tant, ta, tm, tr, tback, end];
            let n = ((end - hold_from) * h.fps).ceil() as usize;
            if n + phase.len() > MAX_GENERATED / 2 {
                return Err(fail(
                    "the handoff spans too many keys; lower fps or end it sooner",
                ));
            }
            let mut grid: Vec<f32> = (0..=n)
                .map(|i| (hold_from + i as f32 / h.fps).min(end))
                .filter(|t| phase.iter().all(|p| (t - p).abs() > 2e-3))
                .collect();
            grid.extend(phase);
            grid.sort_by(f32::total_cmp);
            grid.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
            let grip_world = |t: f32, o: f32| {
                let (p, y) = pose(t);
                p + Quat::from_rotation_y(y.to_radians()) * Vec3::X * o
            };
            let checks = [
                (&g.actor, ga, &bg, hold_from, gg),
                (&g.actor, ga, &bg, h.start, gg),
                (&g.actor, ga, &bg, h.transfer, gg),
                (&r.actor, ra, &br, h.transfer, rg),
                (&r.actor, ra, &br, tback, rg),
            ];
            for (who, limb, b, t, o) in checks {
                reachable(who, limb, at(who, t), b, grip_world(t, o), t).map_err(|e| fail(&e))?;
            }
            let prop = ActorTrack {
                target: h.prop.clone(),
                keys: grid
                    .iter()
                    .map(|&t| {
                        let (p, y) = pose(t);
                        ActorKey {
                            time: t,
                            position: p.to_array(),
                            yaw: y,
                            clip: String::new(),
                            speed: 1.,
                            ease: false,
                        }
                    })
                    .collect(),
            };
            let contact = |t: f32, palm: Vec3, fingers: Vec3| {
                let q = Quat::from_rotation_y(pose(t).1.to_radians());
                Some(Grasp {
                    radius: h.radius,
                    contact: Some(HandContact {
                        kind: ContactKind::Handle,
                        palm: (q * palm).to_array(),
                        fingers: (q * fingers).to_array(),
                    }),
                    ..Grasp::default()
                })
            };
            let pole = |p: &Participant, limb: Limb, b: &Body| {
                rel(
                    p.pole
                        .map(v3)
                        .unwrap_or(Vec3::new(side(limb) * 0.4, b.shoulder - 0.4, -0.2)),
                    &p.actor,
                )
            };
            let (pg, pr) = (pole(g, ga, &bg), pole(r, ra, &br));
            let grip = |o: f32| rel(Vec3::X * o, &h.prop);
            // Default: the hand blends onto the prop over FADE. Already held: the grid's first
            // key at 0 is already a full contact grip, so there is no blend-in key.
            let mut gk = if held {
                Vec::new()
            } else {
                vec![rk(h.start - FADE, ga, grip(gg), 0., pg.clone(), 0., None)]
            };
            for &t in grid.iter().filter(|&&t| t <= tr + 1e-4) {
                gk.push(rk(
                    t,
                    ga,
                    grip(gg),
                    1.,
                    pg.clone(),
                    0.,
                    contact(t, gpalm, gfing),
                ));
            }
            let away = rel(Vec3::new(gg - 0.1, 0.03, 0.), &h.prop);
            gk.push(rk(tr + ph.release, ga, away, 0., pg, 0., None));
            let ready = rel(Vec3::new(side(ra) * 0.2, br.hips + 0.15, 0.25), &r.actor);
            let mut rkeys = vec![
                rk(tant, ra, ready.clone(), 0., pr.clone(), 0., None),
                rk(ta, ra, ready, 0.5, pr.clone(), 0., None),
            ];
            for &t in grid.iter().filter(|&&t| t >= tm - 1e-4) {
                rkeys.push(rk(
                    t,
                    ra,
                    grip(rg),
                    1.,
                    pr.clone(),
                    0.,
                    contact(t, rpalm, rfing),
                ));
            }
            (prop, gk, rkeys)
        };
        let claim_from = if held { 0. } else { h.start - FADE };
        self.claim(&g.actor, ga, claim_from, tr + ph.release)?;
        self.claim(&r.actor, ra, tant, end)?;
        self.out
            .reach
            .extend(gkeys.into_iter().map(|k| (g.actor.clone(), k)));
        self.out
            .reach
            .extend(rkeys.into_iter().map(|k| (r.actor.clone(), k)));
        self.actors.push(prop);
        self.changed(&h.prop);
        let times = [
            ("giver_holds", hold_from),
            ("anticipation", tant),
            ("approach", ta),
            ("receiver_holds", tm),
            ("transfer", h.transfer),
            ("giver_releases", tr),
            ("giver_free", tr + ph.release),
            ("receiver_carries", tback),
            ("prop_end", end),
        ];
        self.report(
            "handoff",
            &[g.actor.as_str(), r.actor.as_str(), h.prop.as_str()],
            times.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        );
        Ok(())
    }

    fn locomotion(&mut self, l: &Locomotion) -> Result<(), String> {
        let name = &l.actor;
        let fail = |e: String| format!("locomotion of {name}: {e}");
        if l.moves.is_empty() || l.moves.len() > 64 {
            return Err(fail("1 to 64 moves".into()));
        }
        if !(2.0..=30.).contains(&l.rate) || !(0.0..=MAX_TIME).contains(&l.start) {
            return Err(fail(
                "rate 2 to 30 keys per second and start 0 to 600 s".into(),
            ));
        }
        if [&l.clips.idle, &l.clips.walk, &l.clips.run]
            .iter()
            .any(|c| c.trim().is_empty() || c.len() > 128)
        {
            return Err(fail("clip names must be 1 to 128 characters".into()));
        }
        let idx = self
            .actors
            .iter()
            .position(|a| &a.target == name)
            .ok_or_else(|| fail("the actor must be directed (listed in actors)".into()))?;
        if let Some(k) = self.actors[idx]
            .keys
            .iter()
            .find(|k| k.time > l.start + 1e-4)
        {
            return Err(fail(format!("it already has a root key at {:.2} s after start {:.2} s; locomotion only appends after the last authored key", k.time, l.start)));
        }
        let body = self.body(name)?;
        let gait = (self.stage.gait)(name);
        let f = self.frame(name, l.start)?;
        let mut st = Loco {
            t: l.start,
            pos: f.position,
            yaw: f.yaw,
            v: 0.,
            seated: None,
            planted: false,
            feet: [f.position; 2],
            keys: Vec::new(),
            legs: Vec::new(),
            last: self.actors[idx]
                .keys
                .last()
                .map_or(f32::NEG_INFINITY, |k| k.time),
        };
        let idle = l.clips.idle.as_str();
        let clip = |v: f32| clip_for(v, gait, &l.clips);
        let mut times = Vec::new();
        for (i, m) in l.moves.iter().enumerate() {
            let next_sit = matches!(l.moves.get(i + 1), Some(Move::Sit(_)));
            let standing = st.seated.is_none() && st.v <= 0.;
            match *m {
                Move::Run(r) => {
                    times.push((format!("{i:02}_run"), st.t));
                    if !standing {
                        return Err(fail(
                            "run starts standing still; stand up or brake first".into(),
                        ));
                    }
                    if gait.is_none() {
                        return Err(fail("the rig has no measurable walk and run clips".into()));
                    }
                    if !(1.0..=9.).contains(&r.speed) || !(0.2..=4.).contains(&r.accel) {
                        return Err(fail("run speed 1 to 9 m/s and accel 0.2 to 4 s".into()));
                    }
                    let to = Vec3::new(r.to[0], st.pos.y, r.to[1]);
                    let d = flat(to - st.pos);
                    let dist = d.length();
                    let need = r.speed * r.accel * 0.5 + 0.05;
                    if !(dist.is_finite() && dist >= need) {
                        return Err(fail(format!("run to [{:.2}, {:.2}] is {dist:.2} m; reaching {} m/s needs at least {need:.2} m", r.to[0], r.to[1], r.speed)));
                    }
                    let dir = d / dist;
                    st.turn(dir.x.atan2(dir.z).to_degrees(), idle);
                    let (v, a) = (r.speed, r.accel);
                    let cruise = (dist - v * a * 0.5) / v;
                    let s = move |tau: f32| {
                        if tau < a {
                            ramp(v, a, tau)
                        } else {
                            v * a * 0.5 + v * (tau - a)
                        }
                    };
                    st.travel(
                        a + cruise,
                        dir,
                        l.rate,
                        &s,
                        &|tau| v * smooth(tau / a),
                        &clip,
                    );
                    st.v = v;
                }
                Move::Brake(b) => {
                    times.push((format!("{i:02}_brake"), st.t));
                    if st.v <= 0. {
                        return Err(fail("brake follows a run".into()));
                    }
                    if !(0.1..=20.).contains(&b.distance) {
                        return Err(fail("brake distance 0.1 to 20 m".into()));
                    }
                    let v = st.v;
                    let dur = 2. * b.distance / v;
                    if 1.5 * v / dur > MAX_DECEL {
                        return Err(fail(format!("a brake from {v:.1} m/s needs at least {:.2} m (deceleration up to {MAX_DECEL} m/s^2)", 1.5 * v * v / (2. * MAX_DECEL))));
                    }
                    let dir = Frame {
                        position: st.pos,
                        yaw: st.yaw,
                    }
                    .forward();
                    st.travel(
                        dur,
                        dir,
                        l.rate,
                        &|tau| v * tau - ramp(v, dur, tau),
                        &|tau| v * (1. - smooth(tau / dur)),
                        &clip,
                    );
                    st.v = 0.;
                }
                Move::Backpedal(b) => {
                    times.push((format!("{i:02}_backpedal"), st.t));
                    if !standing {
                        return Err(fail("backpedal starts standing still".into()));
                    }
                    if !(0.3..=2.5).contains(&b.speed) {
                        return Err(fail("backpedal speed 0.3 to 2.5 m/s".into()));
                    }
                    let to = Vec3::new(b.to[0], st.pos.y, b.to[1]);
                    let d = flat(to - st.pos);
                    let dist = d.length();
                    if !(dist.is_finite() && (0.05..=30.).contains(&dist)) {
                        return Err(fail("backpedal 0.05 to 30 m".into()));
                    }
                    let dir = d / dist;
                    let fwd = Frame {
                        position: st.pos,
                        yaw: st.yaw,
                    }
                    .forward();
                    let angle = dir.angle_between(-fwd).to_degrees();
                    if angle > 60. {
                        return Err(fail(format!("the backpedal target is {angle:.0} degrees from straight behind; keep it within 60 degrees behind the actor")));
                    }
                    let v = b.speed;
                    let r = (dist / v * 0.5).min(0.4);
                    let dur = 2. * r + (dist - v * r) / v;
                    let s = move |tau: f32| {
                        if tau < r {
                            ramp(v, r, tau)
                        } else if tau < dur - r {
                            v * r * 0.5 + v * (tau - r)
                        } else {
                            dist - ramp(v, r, dur - tau)
                        }
                    };
                    let (t0, p0, yaw) = (st.t, st.pos, st.yaw);
                    let first = st.keys.len();
                    st.travel(dur, dir, l.rate, &s, &|_| 0., &|_| (idle.to_string(), 1.));
                    // Lower the root while stepping so the stance leg reaches half a
                    // stride without locking the knee; the feet stay on the floor.
                    let leg = body.leg();
                    let dip = (leg
                        - ((0.97 * leg).powi(2) - (STRIDE * 0.5).powi(2))
                            .max(0.)
                            .sqrt())
                    .max(0.)
                        + 0.01;
                    let share = |tau: f32| {
                        if tau < r {
                            smooth(tau / r)
                        } else if tau < dur - r {
                            1.
                        } else {
                            smooth((dur - tau) / r)
                        }
                    };
                    for k in &mut st.keys[first..] {
                        k.position[1] -= dip * share(k.time - t0);
                    }
                    let root = move |t: f32| Frame {
                        position: p0 + dir * s((t - t0).clamp(0., dur)),
                        yaw,
                    };
                    st.legs
                        .extend(steps(name, &body, t0, t0 + dur, &root, next_sit));
                    let end = Frame {
                        position: st.pos,
                        yaw,
                    };
                    st.feet = LEGS.map(|leg| end.to_world(foot(&body, leg)));
                    st.planted = next_sit;
                }
                Move::Sit(sit) => {
                    times.push((format!("{i:02}_sit"), st.t));
                    if !standing {
                        return Err(fail("sit starts standing still".into()));
                    }
                    if !(0.6..=4.).contains(&sit.duration)
                        || !(0.0..=60.).contains(&sit.hold)
                        || !finite3(sit.seat.position)
                        || !sit.seat.yaw.is_finite()
                    {
                        return Err(fail(
                            "sit duration 0.6 to 4 s, hold 0 to 60 s and a finite seat".into(),
                        ));
                    }
                    let seat = v3(sit.seat.position);
                    let sf = Frame {
                        position: seat,
                        yaw: sit.seat.yaw,
                    };
                    let front = seat + sf.forward() * (body.thigh * SEAT_FRONT);
                    let stand = Vec3::new(front.x, st.pos.y, front.z);
                    if flat(st.pos - stand).length() > 0.15
                        || wrap(st.yaw - sit.seat.yaw).abs() > 25.
                    {
                        return Err(fail(format!("to sit on the seat at [{:.2}, {:.2}, {:.2}] stand at [{:.2}, {:.2}, {:.2}] facing {:.0} degrees (within 0.15 m and 25 degrees); at {:.2} s the actor is at [{:.2}, {:.2}, {:.2}] facing {:.0} degrees",
                            seat.x, seat.y, seat.z, stand.x, stand.y, stand.z, sit.seat.yaw, st.t, st.pos.x, st.pos.y, st.pos.z, st.yaw)));
                    }
                    let seated = Vec3::new(seat.x, seat.y + HIP_ABOVE_SEAT - body.hips, seat.z)
                        - sf.forward() * 0.02;
                    let floor = st.pos.y + body.floor;
                    if seat.y < floor + 0.15 || seated.y > st.pos.y - 0.1 {
                        return Err(fail(format!("seat height {:.2} m above the floor is outside 0.15 m to {:.2} m for this rig", seat.y - floor, st.pos.y - 0.1 + body.hips - HIP_ABOVE_SEAT - floor)));
                    }
                    let here = Frame {
                        position: st.pos,
                        yaw: st.yaw,
                    };
                    let feet = LEGS.map(|leg| here.to_world(foot(&body, leg)));
                    let down = Frame {
                        position: seated,
                        yaw: sit.seat.yaw,
                    };
                    for (leg, p) in LEGS.into_iter().zip(feet) {
                        let hip = down.to_world(Vec3::new(side(leg) * body.hip_x, body.hips, 0.));
                        let need = (hip - p).length();
                        if need > body.leg() * 0.99 {
                            return Err(fail(format!("the seat is out of leg reach: hip to ankle {need:.2} m, leg {:.2} m; bring the seat closer to the stand point", body.leg())));
                        }
                    }
                    let (t0, dur) = (st.t, sit.duration);
                    let delta = seated - st.pos;
                    let mid_yaw = st.yaw + wrap(sit.seat.yaw - st.yaw) * 0.5;
                    st.emit(t0, st.pos, st.yaw, idle, 1., true);
                    // The hips travel back over the seat first, then lower onto it.
                    let mid = st.pos + Vec3::new(delta.x * 0.6, delta.y * 0.3, delta.z * 0.6);
                    st.emit(t0 + 0.45 * dur, mid, mid_yaw, idle, 1., true);
                    st.emit(t0 + dur, seated, sit.seat.yaw, idle, 1., true);
                    if !st.planted {
                        for (leg, p) in LEGS.into_iter().zip(feet) {
                            let pole = knee(name, &body, leg);
                            st.legs
                                .push(rk(t0 - FADE, leg, world(p), 0., pole.clone(), 0., None));
                            st.legs.push(rk(t0, leg, world(p), 1., pole, 0., None));
                        }
                    }
                    st.seated = Some((st.pos, st.yaw));
                    st.feet = feet;
                    st.planted = true;
                    st.pos = seated;
                    st.yaw = sit.seat.yaw;
                    st.t = t0 + dur + sit.hold;
                }
                Move::Stand(sd) => {
                    times.push((format!("{i:02}_stand"), st.t));
                    let Some((pos0, _)) = st.seated else {
                        return Err(fail("stand needs the actor seated (sit first)".into()));
                    };
                    if !(0.6..=4.).contains(&sd.duration) || !(0.0..=60.).contains(&sd.hold) {
                        return Err(fail("stand duration 0.6 to 4 s and hold 0 to 60 s".into()));
                    }
                    let (t0, dur) = (st.t, sd.duration);
                    let delta = pos0 - st.pos;
                    st.emit(t0, st.pos, st.yaw, idle, 1., true);
                    // Weight forward over the feet first, then rise.
                    let mid = st.pos + Vec3::new(delta.x * 0.4, delta.y * 0.7, delta.z * 0.4);
                    st.emit(t0 + 0.55 * dur, mid, st.yaw, idle, 1., true);
                    st.emit(t0 + dur, pos0, st.yaw, idle, 1., false);
                    for (leg, p) in LEGS.into_iter().zip(st.feet) {
                        let pole = knee(name, &body, leg);
                        st.legs
                            .push(rk(t0 + dur, leg, world(p), 1., pole.clone(), 0., None));
                        st.legs
                            .push(rk(t0 + dur + FADE, leg, world(p), 0., pole, 0., None));
                    }
                    st.pos = pos0;
                    st.seated = None;
                    st.planted = false;
                    st.t = t0 + dur + sd.hold;
                }
                Move::Wait(w) => {
                    times.push((format!("{i:02}_wait"), st.t));
                    if st.v > 0. {
                        return Err(fail("brake before waiting".into()));
                    }
                    if !(0.0..=60.).contains(&w.duration) {
                        return Err(fail("wait 0 to 60 s".into()));
                    }
                    st.emit(st.t, st.pos, st.yaw, idle, 1., false);
                    st.t += w.duration;
                }
            }
        }
        if st.v > 0. {
            return Err(fail("end every run with a brake".into()));
        }
        st.emit(st.t, st.pos, st.yaw, idle, 1., false);
        times.push(("end".into(), st.t));
        if st.t > MAX_TIME || st.keys.len() > MAX_GENERATED {
            return Err(fail(
                "the sequence must end by 600 s with at most 900 root keys".into(),
            ));
        }
        for leg in LEGS {
            let mut mine = st.legs.iter().filter(|k| k.limb == leg).map(|k| k.time);
            if let Some(first) = mine.next() {
                let last = mine.fold(first, f32::max);
                self.claim(name, leg, first, last)?;
            }
        }
        self.out
            .reach
            .extend(st.legs.into_iter().map(|k| (name.clone(), k)));
        self.actors[idx].keys.extend(st.keys);
        self.changed(name);
        self.report("locomotion", &[name.as_str()], times);
        Ok(())
    }
}

/// Merges a compilation: changed actor tracks replace theirs, new ones are added and reach
/// keys join the actors' acting tracks (created when missing).
pub fn merge(c: &Compiled, actors: &mut Vec<ActorTrack>, acting: &mut Vec<ActingTrack>) {
    for t in &c.actors {
        match actors.iter_mut().find(|a| a.target == t.target) {
            Some(a) => *a = t.clone(),
            None => actors.push(t.clone()),
        }
    }
    let mut touched: Vec<&str> = Vec::new();
    for (actor, k) in &c.reach {
        let i = match acting.iter().position(|a| &a.target == actor) {
            Some(i) => i,
            None => {
                acting.push(ActingTrack {
                    target: actor.clone(),
                    ..Default::default()
                });
                acting.len() - 1
            }
        };
        acting[i].reach.push(k.clone());
        if !touched.contains(&actor.as_str()) {
            touched.push(actor);
        }
    }
    for a in acting
        .iter_mut()
        .filter(|a| touched.contains(&a.target.as_str()))
    {
        a.reach.sort_by(|x, y| x.time.total_cmp(&y.time));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> Body {
        Body {
            hips: 0.95,
            chest: 1.25,
            shoulder: 1.42,
            shoulder_x: 0.18,
            arm: 0.6,
            thigh: 0.45,
            shin: 0.43,
            hip_x: 0.09,
            ankle: 0.08,
            floor: 0.,
        }
    }

    fn actor(name: &str, x: f32, z: f32, yaw: f32) -> ActorTrack {
        ActorTrack {
            target: name.into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [x, 0., z],
                yaw,
                clip: "Idle".into(),
                speed: 1.,
                ease: false,
            }],
        }
    }

    fn facing(d: f32) -> Vec<ActorTrack> {
        vec![actor("Mara", 0., 0., 0.), actor("Elias", 0., d, 180.)]
    }

    fn run(
        i: &[Interaction],
        l: &[Locomotion],
        actors: &[ActorTrack],
        acting: &[ActingTrack],
    ) -> Result<Compiled, String> {
        let b = |_: &str| Some(body());
        let g = |_: &str| Some(Gait { walk: 1.3, run: 4. });
        compile(
            i,
            l,
            &Stage {
                actors,
                acting,
                body: &b,
                gait: &g,
            },
        )
    }

    fn participant(actor: &str) -> Participant {
        Participant {
            actor: actor.into(),
            arm: None,
            pole: None,
            grip: None,
            carry: None,
            palm: None,
            fingers: None,
        }
    }

    fn handoff() -> Handoff {
        Handoff {
            prop: "Photo".into(),
            giver: participant("Mara"),
            receiver: participant("Elias"),
            start: 0.5,
            transfer: 3.,
            phases: handoff_phases(),
            meet: None,
            radius: card_radius(),
            fps: frames(),
        }
    }

    fn wrap(d: f32) -> f32 {
        (d + 180.).rem_euclid(360.) - 180.
    }

    /// First and last time of the contact grasp keys of an actor.
    fn held(c: &Compiled, actor: &str) -> (f32, f32, Vec<ReachKey>) {
        let keys: Vec<ReachKey> = c
            .reach
            .iter()
            .filter(|(a, k)| a == actor && k.grasp.is_some_and(|g| g.contact.is_some()))
            .map(|(_, k)| k.clone())
            .collect();
        (keys[0].time, keys[keys.len() - 1].time, keys)
    }

    #[test]
    fn handoff_moves_one_prop_continuously_between_two_hands() {
        let h = handoff();
        let c = run(&[Interaction::Handoff(h.clone())], &[], &facing(0.9), &[]).unwrap();
        assert_eq!(c.actors.iter().filter(|a| a.target == "Photo").count(), 1);
        assert_eq!(
            c.actors.len(),
            1,
            "only the prop track is new; actors unchanged"
        );
        let ph = h.phases;
        let (tm, tr) = (h.transfer - ph.sustain / 2., h.transfer + ph.sustain / 2.);
        let at = |t: f32| frame(&c.actors, "Photo", t).unwrap();
        // Continuous transform: no jump over any millisecond, including the transfer.
        let mut last = at(h.start);
        let mut t = h.start;
        while t < tr + ph.approach + 0.5 {
            t += 0.001;
            let p = at(t);
            assert!((p.position - last.position).length() < 0.003, "jump at {t}");
            assert!(wrap(p.yaw - last.yaw).abs() < 0.5, "spin at {t}");
            last = p;
        }
        let meet = at(h.transfer);
        assert!(
            (meet.position - Vec3::new(0., 1.22, 0.45)).length() < 1e-4,
            "{meet:?}"
        );
        assert!(
            (meet.rotation() * Vec3::X - Vec3::Z).length() < 1e-4,
            "+X giver to receiver"
        );
        let (g0, g1, gk) = held(&c, "Mara");
        let (r0, _, rk) = held(&c, "Elias");
        assert!(
            g0 <= h.start + 1e-4 && (g1 - tr).abs() < 1e-4,
            "giver holds until {g1}"
        );
        assert!((r0 - tm).abs() < 1e-4, "receiver holds from {r0}");
        for (keys, x) in [(&gk, -0.05), (&rk, 0.05)] {
            for k in keys.iter() {
                assert_eq!(k.target.relative_to.as_deref(), Some("Photo"));
                assert_eq!(k.target.position, [x, 0., 0.]);
                assert_eq!(k.weight, 1.);
            }
        }
        // Sensible arms: the side of the meeting point, elbow poles on the arm's side.
        for (actor, keys) in [("Mara", &gk), ("Elias", &rk)] {
            let limb = keys[0].limb;
            assert!(limb.is_arm(), "{actor}");
            let pole = keys[0].pole.as_ref().unwrap();
            assert_eq!(pole.relative_to.as_deref(), Some(actor));
            assert!(pole.position[0] * if limb.is_left() { 1. } else { -1. } > 0.);
        }
        // Grip contact directions follow the prop yaw and stay valid.
        assert!(gk.iter().all(|k| k.grasp.unwrap().contact.unwrap().valid()));
    }

    fn run_held(
        i: &[Interaction],
        actors: &[ActorTrack],
        acting: &[ActingTrack],
        already_held: Vec<usize>,
    ) -> Result<Compiled, String> {
        let b = |_: &str| Some(body());
        let g = |_: &str| Some(Gait { walk: 1.3, run: 4. });
        compile_with(
            i,
            &[],
            &Stage {
                actors,
                acting,
                body: &b,
                gait: &g,
            },
            &Options { already_held },
        )
    }

    #[test]
    fn already_held_handoff_grips_from_frame_zero_until_release() {
        let h = handoff();
        let ph = h.phases;
        let tr = h.transfer + ph.sustain / 2.;
        let c = run_held(&[Interaction::Handoff(h.clone())], &facing(0.9), &[], vec![0]).unwrap();
        assert_eq!(c.actors.len(), 1, "only the prop track is new");
        let (g0, g1, _) = held(&c, "Mara");
        assert_eq!(g0, 0., "full grip from frame zero");
        assert!((g1 - tr).abs() < 1e-4, "giver holds until release at {g1}");
        let giver: Vec<&ReachKey> = c
            .reach
            .iter()
            .filter(|(a, _)| a == "Mara")
            .map(|(_, k)| k)
            .collect();
        assert_eq!(giver[0].time, 0.);
        let holding: Vec<&&ReachKey> = giver.iter().filter(|k| k.time <= tr + 1e-4).collect();
        for k in &holding {
            assert_eq!(k.weight, 1., "no blend-in at {}", k.time);
            assert!(k.grasp.is_some_and(|g| g.contact.is_some()));
            assert_eq!(k.target.relative_to.as_deref(), Some("Photo"));
            assert_eq!(k.target.position, [-0.05, 0., 0.]);
        }
        for w in holding.windows(2) {
            assert!(w[1].time - w[0].time <= 1. / h.fps + 1e-4, "gap after {}", w[0].time);
        }
        // The prop is keyed from frame zero, rests in the giver's carry until the
        // anticipation and never jumps.
        let at = |t: f32| frame(&c.actors, "Photo", t).unwrap();
        assert_eq!(c.actors[0].keys[0].time, 0.);
        assert!((at(0.).position - at(h.start).position).length() < 1e-5);
        let mut last = at(0.);
        let mut t = 0.;
        while t < tr + ph.approach + 0.5 {
            t += 0.001;
            let p = at(t);
            assert!((p.position - last.position).length() < 0.003, "jump at {t}");
            last = p;
        }
        assert!(c
            .windows
            .iter()
            .any(|w| w.actor == "Mara" && w.from == 0. && (w.to - (tr + ph.release)).abs() < 1e-4));
        assert_eq!(c.phases[0].times["giver_holds"], 0.);
        // Defaults are unchanged: the giver still blends in over FADE before start.
        let d = run(&[Interaction::Handoff(h.clone())], &[], &facing(0.9), &[]).unwrap();
        let first = d.reach.iter().find(|(a, _)| a == "Mara").unwrap();
        assert!((first.1.time - (h.start - FADE)).abs() < 1e-4 && first.1.weight == 0.);
        assert_eq!(d.phases[0].times["giver_holds"], h.start);
        // A start before FADE is only valid when the prop is already held.
        let mut zero = h.clone();
        zero.start = 0.;
        assert!(run(&[Interaction::Handoff(zero.clone())], &[], &facing(0.9), &[]).is_err());
        run_held(&[Interaction::Handoff(zero)], &facing(0.9), &[], vec![0]).unwrap();
    }

    #[test]
    fn already_held_handoff_guards_the_whole_window_and_validates_the_option() {
        let h = handoff();
        let early = ActingTrack {
            target: "Mara".into(),
            reach: vec![ReachKey {
                time: 0.1,
                limb: Limb::LeftArm,
                target: Anchor {
                    position: [0.; 3],
                    relative_to: None,
                },
                weight: 1.,
                pole: None,
                grip: 0.,
                plant: false,
                grasp: None,
            }],
            ..Default::default()
        };
        let i = [Interaction::Handoff(h.clone())];
        assert!(run(&i, &[], &facing(0.9), &[early.clone()]).is_ok(), "default window starts later");
        let e = run_held(&i, &facing(0.9), &[early], vec![0]).unwrap_err();
        assert!(e.contains("Conflicting"), "{e}");
        let hug = Interaction::Hug(Hug {
            actors: ["Mara".into(), "Elias".into()],
            touch: 2.,
            phases: Phases::default(),
            grip: 0.4,
        });
        for bad in [vec![1], vec![0, 0], vec![5]] {
            let e = run_held(&[i[0].clone(), hug.clone()], &facing(0.9), &[], bad.clone())
                .unwrap_err();
            assert!(e.contains("already_held"), "{bad:?}: {e}");
        }
    }

    #[test]
    fn handoff_refuses_conflicts_and_impossible_staging() {
        let h = handoff();
        let ok = |actors: &[ActorTrack], acting: &[ActingTrack], h: &Handoff| {
            run(&[Interaction::Handoff(h.clone())], &[], actors, acting)
        };
        let busy = ActingTrack {
            target: "Mara".into(),
            reach: vec![ReachKey {
                time: 2.,
                limb: Limb::LeftArm,
                target: Anchor {
                    position: [0.; 3],
                    relative_to: None,
                },
                weight: 1.,
                pole: None,
                grip: 0.,
                plant: false,
                grasp: None,
            }],
            ..Default::default()
        };
        let e = ok(&facing(0.9), &[busy.clone()], &h).unwrap_err();
        assert!(e.contains("Conflicting"), "{e}");
        let mut right = h.clone();
        right.giver.arm = Some(Limb::RightArm);
        assert!(
            ok(&facing(0.9), &[busy], &right).is_ok(),
            "other arm is free"
        );
        let e = ok(&facing(3.), &[], &h).unwrap_err();
        assert!(e.contains("apart"), "{e}");
        let mut far = facing(1.5);
        assert!(ok(&far, &[], &h).unwrap_err().contains("Unreachable"));
        far.push(actor("Photo", 0., 0.5, 0.));
        assert!(ok(&far, &[], &h)
            .unwrap_err()
            .contains("remove it from actors"));
        let mut same = h.clone();
        same.receiver.actor = "Mara".into();
        assert!(ok(&facing(0.9), &[], &same).is_err());
        let mut early = h.clone();
        early.start = 2.5;
        assert!(
            ok(&facing(0.9), &[], &early).is_err(),
            "no time to approach"
        );
        let mut close = h.clone();
        close.giver.grip = Some(0.03);
        assert!(ok(&facing(0.9), &[], &close).is_err(), "hands overlap");
        let away = vec![actor("Mara", 0., 0., 180.), actor("Elias", 0., 0.9, 180.)];
        assert!(ok(&away, &[], &h).unwrap_err().contains("degrees"));
    }

    #[test]
    fn hug_push_and_hold_coordinate_both_participants() {
        let hug = Interaction::Hug(Hug {
            actors: ["Mara".into(), "Elias".into()],
            touch: 2.,
            phases: Phases::default(),
            grip: 0.4,
        });
        let c = run(&[hug.clone()], &[], &facing(0.35), &[]).unwrap();
        assert_eq!(c.reach.len(), 20, "five phase keys on four arms");
        for actor in ["Mara", "Elias"] {
            for limb in [Limb::LeftArm, Limb::RightArm] {
                let w: Vec<f32> = c
                    .reach
                    .iter()
                    .filter(|(a, k)| a == actor && k.limb == limb)
                    .map(|(_, k)| k.weight)
                    .collect();
                assert_eq!(w, vec![0., 0.4, 1., 1., 0.], "{actor} {limb:?}");
                let touch = c
                    .reach
                    .iter()
                    .find(|(a, k)| a == actor && k.limb == limb && k.time == 2.)
                    .unwrap();
                let partner = if actor == "Mara" { "Elias" } else { "Mara" };
                assert_eq!(touch.1.target.relative_to.as_deref(), Some(partner));
                assert!(
                    touch.1.target.position[2] < 0.,
                    "hands on the partner's back"
                );
            }
        }
        assert!(run(&[hug], &[], &facing(1.2), &[])
            .unwrap_err()
            .contains("apart"));

        let push = |recover: Option<f32>| {
            Interaction::Push(Push {
                pusher: "Mara".into(),
                recipient: "Elias".into(),
                touch: 2.,
                phases: push_phases(),
                recoil: Recoil {
                    recover,
                    ..Recoil::default()
                },
            })
        };
        let c = run(&[push(None)], &[], &facing(0.6), &[]).unwrap();
        let elias = |c: &Compiled, t: f32| frame(&c.actors, "Elias", t).unwrap().position;
        assert!((elias(&c, 1.9).z - 0.6).abs() < 1e-4);
        assert!(
            (elias(&c, 3.).z - 0.95).abs() < 1e-3,
            "recoils away from the pusher"
        );
        assert_eq!(
            c.reach
                .iter()
                .filter(|(a, k)| a == "Mara" && k.limb.is_arm())
                .count(),
            10
        );
        assert!(
            c.reach
                .iter()
                .any(|(a, k)| a == "Elias" && !k.limb.is_arm()),
            "recoil steps"
        );
        let mut later = facing(0.6);
        let key = ActorKey {
            time: 5.,
            ..later[1].keys[0].clone()
        };
        later[1].keys.push(key);
        let e = run(&[push(None)], &[], &later, &[]).unwrap_err();
        assert!(e.contains("recover"), "{e}");
        let c = run(&[push(Some(1.))], &[], &later, &[]).unwrap();
        assert!(
            (elias(&c, 4.).z - 0.6).abs() < 1e-3,
            "back on the authored path"
        );
        assert_eq!(
            c.actors[0].keys.last(),
            later[1].keys.last(),
            "authored key kept"
        );

        let side = vec![actor("Mara", 0., 0., 0.), actor("Elias", 0.5, 0., 0.)];
        let hold = Interaction::Hold(HoldHands {
            hands: [
                Hand {
                    actor: "Mara".into(),
                    arm: Limb::LeftArm,
                    pole: None,
                },
                Hand {
                    actor: "Elias".into(),
                    arm: Limb::RightArm,
                    pole: None,
                },
            ],
            touch: 1.5,
            phases: Phases::default(),
            grip: 0.6,
        });
        let c = run(&[hold], &[], &side, &[]).unwrap();
        let at = |actor: &str| {
            let k = &c
                .reach
                .iter()
                .find(|(a, k)| a == actor && k.time == 1.5)
                .unwrap()
                .1;
            assert_eq!(k.grip, 0.6);
            frame(&side, k.target.relative_to.as_deref().unwrap(), 1.5)
                .unwrap()
                .to_world(Vec3::from_array(k.target.position))
        };
        assert!(((at("Mara") - at("Elias")).length() - 0.06).abs() < 1e-4);
    }

    fn moves() -> Vec<Move> {
        vec![
            Move::Run(RunTo {
                to: [0., 8.],
                speed: 4.,
                accel: 0.8,
            }),
            Move::Brake(Brake { distance: 2. }),
            Move::Backpedal(Backpedal {
                to: [0., 7.1 + 0.45 * SEAT_FRONT],
                speed: 0.9,
            }),
            Move::Sit(Sit {
                seat: Seat {
                    position: [0., 0.45, 7.1],
                    yaw: 0.,
                },
                duration: 1.4,
                hold: 1.,
            }),
            Move::Stand(Stand {
                duration: 1.4,
                hold: 0.5,
            }),
        ]
    }

    fn loco(moves: Vec<Move>) -> Locomotion {
        Locomotion {
            actor: "Mara".into(),
            start: 1.,
            moves,
            clips: Clips::default(),
            rate: 20.,
            plant_feet: false,
        }
    }

    #[test]
    fn locomotion_runs_brakes_backpedals_sits_and_stands() {
        let actors = vec![actor("Mara", 0., 0., 0.)];
        let c = run(&[], &[loco(moves())], &actors, &[]).unwrap();
        let track = c.actors.iter().find(|a| a.target == "Mara").unwrap();
        assert_eq!(track.keys[0], actors[0].keys[0], "authored key kept");
        let keys = &track.keys;
        let speed: Vec<f32> = keys
            .windows(2)
            .map(|w| {
                let d = Vec3::from_array(w[1].position) - Vec3::from_array(w[0].position);
                Vec3::new(d.x, 0., d.z).length() / (w[1].time - w[0].time)
            })
            .collect();
        let top = speed.iter().cloned().fold(0., f32::max);
        assert!((3.9..=4.01).contains(&top), "top speed {top}");
        for w in speed.windows(2).skip(1) {
            assert!((w[1] - w[0]).abs() < 0.6, "speed jump {w:?}");
        }
        for k in keys.iter().filter(|k| k.clip == "Run") {
            assert!(
                k.speed > 0.4 && k.speed <= 1.01,
                "stride-matched rate {}",
                k.speed
            );
        }
        // Braking only slows down.
        let peak = speed.iter().position(|&s| s == top).unwrap();
        let stop = speed[peak..].iter().position(|&s| s < 0.05).unwrap() + peak;
        let cruise_end = speed[..stop].iter().rposition(|&s| s >= 3.99).unwrap();
        for w in speed[cruise_end..stop].windows(2) {
            assert!(w[1] <= w[0] + 1e-3, "brake {w:?}");
        }
        let at = |t: f32| frame(&c.actors, "Mara", t).unwrap();
        let legs: Vec<&ReachKey> = c
            .reach
            .iter()
            .filter(|(a, k)| a == "Mara" && k.limb == Limb::LeftLeg)
            .map(|(_, k)| k)
            .collect();
        assert!(legs.len() > 8, "procedural backward steps");
        let back0 = legs[1].time;
        let sit0 = keys.iter().find(|k| k.position[1] < -0.1).unwrap().time;
        // Backpedal: still facing forward while moving backward.
        let (a, b) = (at(back0 + 0.3), at(back0 + 1.3));
        assert!(a.yaw.abs() < 1e-3 && b.yaw.abs() < 1e-3 && b.position.z < a.position.z - 0.5);
        // Every planted or swinging foot stays close under its hip.
        for k in legs.iter().filter(|k| k.weight == 1. && k.time < sit0) {
            let f = at(k.time);
            let local = f.to_local(Vec3::from_array(k.target.position));
            assert!(local.z.abs() <= STRIDE + 0.01, "{local}");
        }
        // Seated: hips on the seat, feet unchanged from sitting down to standing up.
        let seated = keys
            .iter()
            .find(|k| (k.position[1] + 0.42).abs() < 1e-4)
            .unwrap();
        assert!((seated.position[2] - 7.08).abs() < 1e-3);
        assert!(keys.iter().all(|k| k.position[1] > -0.4201));
        let planted: Vec<&&ReachKey> = legs.iter().filter(|k| k.time >= sit0 - 0.05).collect();
        assert!(planted.len() >= 2);
        assert!(planted.windows(2).all(|w| w[0].target == w[1].target));
        let end = keys.last().unwrap();
        assert!(
            end.position[1].abs() < 1e-4 && end.clip == "Idle",
            "standing at the end"
        );
        assert!(
            legs.last().unwrap().weight == 0.,
            "legs given back to the clip"
        );
    }

    #[test]
    fn locomotion_refuses_conflicts_and_bad_staging() {
        let actors = vec![actor("Mara", 0., 0., 0.)];
        let err = |m: Vec<Move>| run(&[], &[loco(m)], &actors, &[]).unwrap_err();
        let mut far = moves();
        far[3] = Move::Sit(Sit {
            seat: Seat {
                position: [0., 0.45, 5.],
                yaw: 0.,
            },
            duration: 1.4,
            hold: 1.,
        });
        assert!(err(far).contains("stand at"));
        assert!(err(moves()[..1].to_vec()).contains("brake"));
        let mut short = moves();
        short[1] = Move::Brake(Brake { distance: 0.5 });
        assert!(err(short).contains("brake"));
        assert!(err(vec![Move::Stand(Stand {
            duration: 1.,
            hold: 0.
        })])
        .contains("seated"));
        let mut later = actors.clone();
        let key = ActorKey {
            time: 4.,
            ..later[0].keys[0].clone()
        };
        later[0].keys.push(key);
        let e = run(&[], &[loco(moves())], &later, &[]).unwrap_err();
        assert!(e.contains("after"), "{e}");
        let twice = run(&[], &[loco(moves()), loco(moves())], &actors, &[]).unwrap_err();
        assert!(twice.contains("once"), "{twice}");
    }
}
