//! Opt-in coordinated hand contacts for `luro_direct_3d`.
//!
//! Each request is baked once into ordinary tracks that play without this module:
//! - `two_hand_handle`: one actor holds one rigid horizontal handle with both hands at two
//!   distinct grip points. The handle entity gets actor keys along the explicit world path,
//!   and each arm gets grasp reach keys with a handle contact whose target is its grip point
//!   relative to the handle, so both hands stay on the drawn handle while it moves.
//! - `palms`: two different actors touch palms (a high five, a stopping gesture). Both arms
//!   get palm contact keys on the same explicit world contact path with opposite palm
//!   directions, approaching from and releasing to `separation` metres along the normal.
//!
//! Requests that are missing, conflicting (an arm or a handle already directed), impossible
//! (overlapping grips, parallel directions, keys before 0 s) or cyclic (a handle carried by a
//! bone, or that is itself a contact actor) are refused before anything is merged.
use glam::{Quat, Vec3};
use luro_core::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey};
use luro_core::contact::{ContactKind, HandContact};
use luro_core::{ActorKey, ActorTrack, SceneDocument};
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_COORD: f32 = 10_000.;
/// Smallest distance between two grip points on one handle (about a hand width).
pub(crate) const MIN_GRIP_SPAN: f32 = 0.07;
/// Grip points stay this far inside the handle ends.
const END_MARGIN: f32 = 0.04;

fn bar_radius() -> f32 {
    0.016
}
fn down() -> [f32; 3] {
    [0., -1., 0.]
}
fn forward() -> [f32; 3] {
    [0., 0., 1.]
}
fn up() -> [f32; 3] {
    [0., 1., 0.]
}
fn fade() -> f32 {
    0.4
}
fn approach() -> f32 {
    0.5
}
fn separation() -> f32 {
    0.12
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Contact {
    TwoHandHandle(Handle),
    Palms(Palms),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grips {
    pub left: f32,
    pub right: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Poles {
    pub left: [f32; 3],
    pub right: [f32; 3],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HandleKey {
    pub time: f32,
    pub center: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Handle {
    pub actor: String,
    pub prop: String,
    #[serde(default = "bar_radius")]
    pub radius: f32,
    pub length: f32,
    pub grips: Grips,
    #[serde(default = "down")]
    pub palm: [f32; 3],
    #[serde(default = "forward")]
    pub fingers: [f32; 3],
    pub poles: Option<Poles>,
    #[serde(default = "fade")]
    pub fade: f32,
    pub path: Vec<HandleKey>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PalmHand {
    pub actor: String,
    pub arm: Limb,
    pub pole: Option<[f32; 3]>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PalmKey {
    pub time: f32,
    pub point: [f32; 3],
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Palms {
    pub hands: [PalmHand; 2],
    pub normal: [f32; 3],
    #[serde(default = "up")]
    pub fingers: [f32; 3],
    #[serde(default = "separation")]
    pub separation: f32,
    #[serde(default = "approach")]
    pub approach: f32,
    #[serde(default = "approach")]
    pub release: f32,
    #[serde(default = "fade")]
    pub fade: f32,
    pub path: Vec<PalmKey>,
}

fn finite(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite() && c.abs() <= MAX_COORD)
}

fn increasing(times: impl Iterator<Item = f32>) -> bool {
    let mut last = f32::NEG_INFINITY;
    times.into_iter().all(|t| {
        let ok = t.is_finite() && t > last && t <= 600.;
        last = t;
        ok
    })
}

fn anchor(position: Vec3, relative_to: &str) -> Anchor {
    Anchor {
        position: position.to_array(),
        relative_to: Some(relative_to.into()),
    }
}

fn world(position: Vec3) -> Anchor {
    Anchor {
        position: position.to_array(),
        relative_to: None,
    }
}

/// Default elbow pole in the actor's yaw frame: out to the arm's side, a little above the
/// root and slightly back for a handle, forward for a raised palm.
fn pole(limb: Limb, palm: bool) -> [f32; 3] {
    let side = if limb.is_left() { 1. } else { -1. };
    if palm {
        [0.5 * side, 0.15, 0.1]
    } else {
        [0.45 * side, 0.05, -0.2]
    }
}

fn reach(time: f32, limb: Limb, target: Anchor, pole: Anchor, grasp: Option<Grasp>) -> ReachKey {
    ReachKey {
        time,
        limb,
        target,
        weight: if grasp.is_some() { 1. } else { 0. },
        pole: Some(pole),
        grip: 0.,
        plant: false,
        grasp,
    }
}

fn held(kind: ContactKind, radius: f32, palm: Vec3, fingers: Vec3) -> Option<Grasp> {
    Some(Grasp {
        radius,
        contact: Some(HandContact {
            kind,
            palm: palm.to_array(),
            fingers: fingers.to_array(),
        }),
        ..Grasp::default()
    })
}

fn contact_ok(palm: [f32; 3], fingers: [f32; 3]) -> bool {
    HandContact {
        kind: ContactKind::Handle,
        palm,
        fingers,
    }
    .valid()
}

impl Handle {
    fn bake(&self, actors: &[ActorTrack]) -> Result<(ActorTrack, Vec<(String, ReachKey)>), String> {
        let fail = |w: &str| {
            Err(format!(
                "two_hand_handle {} on {}: {w}",
                self.actor, self.prop
            ))
        };
        if self.prop.is_empty() || self.prop.len() > 256 || self.prop == self.actor {
            return fail("prop must be a separate entity name");
        }
        if !actors.iter().any(|a| a.target == self.actor) {
            return fail("actor must be a directed actor (listed in actors)");
        }
        if actors.iter().any(|a| a.target == self.prop) {
            return fail("the handle path keys the prop; remove it from actors");
        }
        if !(0.004..=0.05).contains(&self.radius) || !(0.1..=3.).contains(&self.length) {
            return fail("radius 0.004 to 0.05 m and length 0.1 to 3 m");
        }
        let (l, r) = (self.grips.left, self.grips.right);
        let half = self.length * 0.5 - END_MARGIN;
        if !(l.is_finite() && r.is_finite() && l.abs() <= half && r.abs() <= half) {
            return fail("grips must lie on the handle, 0.04 m inside its ends");
        }
        if (l - r).abs() < MIN_GRIP_SPAN {
            return fail("left and right grips must be distinct points at least 0.07 m apart");
        }
        if !contact_ok(self.palm, self.fingers) {
            return fail("palm and fingers must be non-zero directions at least 60 degrees apart");
        }
        if !(0.05..=2.).contains(&self.fade) {
            return fail("fade 0.05 to 2 s");
        }
        if self.path.is_empty()
            || self.path.len() > 256
            || !increasing(self.path.iter().map(|k| k.time))
            || self
                .path
                .iter()
                .any(|k| !finite(k.center) || !(-720.0..=720.).contains(&k.yaw))
        {
            return fail("path needs 1 to 256 keys with increasing times, finite centres and yaw within 720 degrees");
        }
        let (first, last) = (self.path[0].time, self.path[self.path.len() - 1].time);
        if first - self.fade < 0. {
            return fail("the first path key must be at least fade seconds after 0");
        }
        let prop = ActorTrack {
            target: self.prop.clone(),
            keys: self
                .path
                .iter()
                .map(|k| ActorKey {
                    time: k.time,
                    position: k.center,
                    yaw: k.yaw,
                    clip: String::new(),
                    speed: 1.,
                    // Eased like the reach keys, so the hands turn with the handle.
                    ease: true,
                })
                .collect(),
        };
        let poles = self.poles.as_ref();
        let mut keys = Vec::new();
        for (limb, offset) in [(Limb::LeftArm, l), (Limb::RightArm, r)] {
            let p = poles.map_or(pole(limb, false), |p| {
                if limb.is_left() {
                    p.left
                } else {
                    p.right
                }
            });
            if !finite(p) {
                return fail("poles must be finite");
            }
            let elbow = anchor(Vec3::from_array(p), &self.actor);
            let grip = anchor(Vec3::X * offset, &self.prop);
            keys.push(reach(
                first - self.fade,
                limb,
                grip.clone(),
                elbow.clone(),
                None,
            ));
            for k in &self.path {
                let turn = Quat::from_rotation_y(k.yaw.to_radians());
                let g = held(
                    ContactKind::Handle,
                    self.radius,
                    turn * Vec3::from_array(self.palm),
                    turn * Vec3::from_array(self.fingers),
                );
                keys.push(reach(k.time, limb, grip.clone(), elbow.clone(), g));
            }
            keys.push(reach(last + self.fade, limb, grip, elbow, None));
        }
        Ok((
            prop,
            keys.into_iter().map(|k| (self.actor.clone(), k)).collect(),
        ))
    }
}

impl Palms {
    fn bake(&self, actors: &[ActorTrack]) -> Result<Vec<(String, ReachKey)>, String> {
        let [a, b] = &self.hands;
        let fail = |w: &str| Err(format!("palms {} and {}: {w}", a.actor, b.actor));
        if a.actor == b.actor {
            return fail("the two hands must belong to different actors");
        }
        for h in [a, b] {
            if !actors.iter().any(|t| t.target == h.actor) {
                return fail("both actors must be directed (listed in actors)");
            }
            if !h.arm.is_arm() || h.pole.is_some_and(|p| !finite(p)) {
                return fail("each hand needs arm left_arm or right_arm and a finite pole");
            }
        }
        if !contact_ok(self.normal, self.fingers) {
            return fail(
                "normal and fingers must be non-zero directions at least 60 degrees apart",
            );
        }
        if !(0.0..=0.5).contains(&self.separation)
            || !(0.0..=3.).contains(&self.approach)
            || !(0.0..=3.).contains(&self.release)
            || !(0.05..=2.).contains(&self.fade)
        {
            return fail("separation 0 to 0.5 m, approach and release 0 to 3 s, fade 0.05 to 2 s");
        }
        if self.path.is_empty()
            || self.path.len() > 256
            || !increasing(self.path.iter().map(|k| k.time))
            || self.path.iter().any(|k| !finite(k.point))
        {
            return fail("path needs 1 to 256 keys with increasing times and finite points");
        }
        let (first, last) = (&self.path[0], &self.path[self.path.len() - 1]);
        let start = first.time - self.approach;
        if start - self.fade < 0. {
            return fail("the first path key must be at least approach + fade seconds after 0");
        }
        let n = Vec3::from_array(self.normal).normalize();
        let fingers = Vec3::from_array(self.fingers);
        let mut keys = Vec::new();
        for (h, side) in [(a, 1.), (b, -1.)] {
            let palm = n * side;
            let elbow = anchor(
                Vec3::from_array(h.pole.unwrap_or(pole(h.arm, true))),
                &h.actor,
            );
            let g = held(
                ContactKind::Palm,
                luro_core::acting::HANDLE_RADIUS,
                palm,
                fingers,
            );
            let back = |p: [f32; 3]| world(Vec3::from_array(p) - palm * self.separation);
            let mut push = |t: f32, target: Anchor, grasp: Option<Grasp>| {
                keys.push((
                    h.actor.clone(),
                    reach(t, h.arm, target, elbow.clone(), grasp),
                ));
            };
            push(start - self.fade, back(first.point), None);
            if self.approach > 0. {
                push(start, back(first.point), g);
            }
            for k in &self.path {
                push(k.time, world(Vec3::from_array(k.point)), g);
            }
            if self.release > 0. {
                push(last.time + self.release, back(last.point), g);
            }
            push(last.time + self.release + self.fade, back(last.point), None);
        }
        Ok(keys)
    }
}

impl Contact {
    fn actors(&self) -> Vec<&str> {
        match self {
            Self::TwoHandHandle(h) => vec![h.actor.as_str()],
            Self::Palms(p) => p.hands.iter().map(|h| h.actor.as_str()).collect(),
        }
    }
}

/// Bakes every request into prop actor tracks (returned) and reach keys (merged into
/// `acting`). Nothing is merged unless every request is valid and free of conflicts.
pub(crate) fn bake(
    contacts: &[Contact],
    actors: &[ActorTrack],
    acting: &mut Vec<ActingTrack>,
) -> Result<Vec<ActorTrack>, String> {
    if contacts.is_empty() || contacts.len() > 32 {
        return Err("contacts needs 1 to 32 requests".into());
    }
    let mut props: Vec<ActorTrack> = Vec::new();
    let mut keys: Vec<(String, ReachKey)> = Vec::new();
    let everyone: Vec<&str> = contacts.iter().flat_map(|c| c.actors()).collect();
    for c in contacts {
        match c {
            Contact::TwoHandHandle(h) => {
                if everyone.contains(&h.prop.as_str()) {
                    return Err(format!(
                        "Cyclic contact: the handle {} is also a contact actor",
                        h.prop
                    ));
                }
                if props.iter().any(|p| p.target == h.prop) {
                    return Err(format!("Handle {} is used by two contacts", h.prop));
                }
                let (prop, k) = h.bake(actors)?;
                props.push(prop);
                keys.extend(k);
            }
            Contact::Palms(p) => keys.extend(p.bake(actors)?),
        }
    }
    // One owner per arm: no arm may be used twice or already carry reach keys.
    let mut arms: Vec<(&str, Limb)> = Vec::new();
    for (actor, k) in &keys {
        if !arms.contains(&(actor.as_str(), k.limb)) {
            arms.push((actor.as_str(), k.limb));
        }
    }
    for (actor, limb) in &arms {
        let mine = keys.iter().filter(|(a, k)| a == actor && k.limb == *limb);
        if !increasing(mine.map(|(_, k)| k.time)) {
            return Err(format!("Conflicting contacts: {actor} {limb:?} is used by more than one contact or keys overlap"));
        }
        let existing = acting
            .iter()
            .find(|a| a.target == *actor)
            .is_some_and(|a| a.reach.iter().any(|k| k.limb == *limb));
        if existing {
            return Err(format!(
                "Conflicting contacts: {actor} {limb:?} already has acting reach keys"
            ));
        }
    }
    for (actor, k) in keys {
        let i = match acting.iter().position(|a| a.target == actor) {
            Some(i) => i,
            None => {
                acting.push(ActingTrack {
                    target: actor.clone(),
                    ..Default::default()
                });
                acting.len() - 1
            }
        };
        acting[i].reach.push(k);
    }
    for a in acting.iter_mut() {
        a.reach.sort_by(|x, y| x.time.total_cmp(&y.time));
    }
    Ok(props)
}

/// Scene checks after loading: each handle is one existing entity that no bone carries.
pub(crate) fn check_scene(contacts: &[Contact], doc: &SceneDocument) -> Result<(), String> {
    for c in contacts {
        if let Contact::TwoHandHandle(h) = c {
            if doc.entities.iter().filter(|e| e.name == h.prop).count() != 1 {
                return Err(format!(
                    "Handle prop {} must exist exactly once in the scene",
                    h.prop
                ));
            }
            if doc.attachments.iter().any(|a| a.entity == h.prop) {
                return Err(format!("Cyclic contact: handle {} is attached to a bone of {} while the hands follow it; remove the attachment", h.prop, doc.attachments.iter().find(|a| a.entity == h.prop).map_or("", |a| a.actor.as_str())));
            }
        }
    }
    Ok(())
}

fn span(path: &[f32]) -> Vec<f32> {
    let (a, b) = (path[0], path[path.len() - 1]);
    let n = (((b - a) * 24.).ceil() as usize).clamp(1, 480);
    (0..=n).map(|i| a + (b - a) * i as f32 / n as f32).collect()
}

fn mm(v: f32) -> f64 {
    ((v * 1e4).round() / 10.) as f64
}
fn deg(v: f32) -> f64 {
    ((v * 100.).round() / 100.) as f64
}

/// Measured contact quality on the final drawn poses, sampled at 24 Hz over each hold.
pub(crate) fn report(contacts: &[Contact], doc: &SceneDocument) -> Result<Value, String> {
    let track = doc.cinematic_track.as_ref().ok_or("Missing track")?;
    let mut out = Vec::new();
    for c in contacts {
        let (times, hands): (Vec<f32>, Vec<(String, Limb)>) = match c {
            Contact::TwoHandHandle(h) => (
                span(&h.path.iter().map(|k| k.time).collect::<Vec<_>>()),
                vec![
                    (h.actor.clone(), Limb::LeftArm),
                    (h.actor.clone(), Limb::RightArm),
                ],
            ),
            Contact::Palms(p) => (
                span(&p.path.iter().map(|k| k.time).collect::<Vec<_>>()),
                p.hands.iter().map(|h| (h.actor.clone(), h.arm)).collect(),
            ),
        };
        let all = luro_render::contact::measure(doc, &times)?;
        let of = |i: usize| -> Vec<&luro_render::contact::HandMeasure> {
            all.iter()
                .filter(|m| m.actor == hands[i].0 && m.limb == hands[i].1)
                .collect()
        };
        let (m0, m1) = (of(0), of(1));
        if m0.len() != times.len() || m1.len() != times.len() {
            return Err("Contact hold could not be measured on the drawn pose".into());
        }
        let max = |v: &mut dyn Iterator<Item = f32>| v.fold(0f32, f32::max);
        let summary = |m: &[&luro_render::contact::HandMeasure], (actor, limb): &(String, Limb)| {
            let skin = m.iter().map(|x| x.skin);
            json!({"actor":actor,"limb":limb,
                "max_miss_mm":mm(max(&mut m.iter().map(|x| x.miss))),
                "max_palm_deg":deg(max(&mut m.iter().map(|x| x.palm_degrees))),
                "max_fingers_deg":deg(max(&mut m.iter().map(|x| x.fingers_degrees))),
                "skin_mm":[mm(skin.clone().fold(f32::MAX, f32::min)), mm(skin.fold(f32::MIN, f32::max))]})
        };
        let hands_json = json!([summary(&m0, &hands[0]), summary(&m1, &hands[1])]);
        let v3 = |a: [f32; 3]| Vec3::from_array(a);
        match c {
            Contact::TwoHandHandle(h) => {
                let prop = track
                    .actors
                    .iter()
                    .find(|a| a.target == h.prop)
                    .ok_or("Missing handle track")?;
                let (mut prop_miss, mut axis_deg, mut span_err) = (0f32, 0f32, 0f32);
                for (i, &t) in times.iter().enumerate() {
                    let model = prop.sample(t, Vec3::ONE).ok_or("Missing handle key")?.model;
                    let (_, rot, pos) = model.to_scale_rotation_translation();
                    let axis = rot * Vec3::X;
                    for (m, offset) in [(m0[i], h.grips.left), (m1[i], h.grips.right)] {
                        prop_miss = prop_miss.max((v3(m.socket) - (pos + axis * offset)).length());
                        let a = v3(m.axes[0]).angle_between(axis);
                        axis_deg = axis_deg.max(a.min(std::f32::consts::PI - a).to_degrees());
                    }
                    let span = (v3(m0[i].socket) - v3(m1[i].socket)).length();
                    span_err = span_err.max((span - (h.grips.left - h.grips.right).abs()).abs());
                }
                out.push(json!({"kind":"two_hand_handle","actor":h.actor,"prop":h.prop,"samples":times.len(),
                    "hold":[times[0], times[times.len() - 1]],"hands":hands_json,
                    "max_prop_grip_error_mm":mm(prop_miss),"max_axis_deg":deg(axis_deg),
                    "max_grip_span_error_mm":mm(span_err)}));
            }
            Contact::Palms(_) => {
                let (mut gap, mut opposed) = (0f32, 0f32);
                for i in 0..times.len() {
                    gap = gap.max((v3(m0[i].socket) - v3(m1[i].socket)).length());
                    opposed = opposed.max(
                        v3(m0[i].axes[2])
                            .angle_between(-v3(m1[i].axes[2]))
                            .to_degrees(),
                    );
                }
                out.push(json!({"kind":"palms","samples":times.len(),"hold":[times[0], times[times.len() - 1]],
                    "hands":hands_json,"max_palm_centre_gap_mm":mm(gap),"max_opposition_deg":deg(opposed)}));
            }
        }
    }
    Ok(json!(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::asset_studio as lib;
    use std::path::PathBuf;

    struct Run {
        root: PathBuf,
        scene: PathBuf,
        direction: Value,
        meta: Value,
        frames: usize,
    }

    fn run(text: &str) -> Run {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value = serde_json::from_str(text).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            let mut m = manifest.clone();
            // Generated GLBs are not in git; a built-in rigid prop exercises the same path.
            if m["kind"] == "environment_set" {
                m["pieces"][0]["mesh"] = json!("builtin://lantern");
            }
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), m.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let (mut direction, mut out) = (Value::Null, Value::Null);
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                args["project_dir"] = json!(root);
                server.assets_3d(&args).unwrap();
            } else {
                assert_eq!(step["tool"], "luro_direct_3d");
                args["scene_path"] = json!(scene);
                out = server.direct(&args).unwrap();
                direction = args;
            }
        }
        let content = out["content"].as_array().unwrap();
        Run {
            meta: serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap(),
            frames: content.iter().filter(|c| c["type"] == "image").count(),
            root,
            scene,
            direction,
        }
    }

    fn num(v: &Value) -> f64 {
        v.as_f64().unwrap_or(f64::NAN)
    }

    /// Every hand of a report holds its point and orientation within the limits.
    fn hands_hold(report: &Value, palm_deg: f64) {
        for h in report["hands"].as_array().unwrap() {
            assert!(num(&h["max_miss_mm"]) < 3., "{h}");
            assert!(num(&h["max_palm_deg"]) < palm_deg, "{h}");
            assert!(num(&h["max_fingers_deg"]) < 25., "{h}");
        }
    }

    /// Refused requests leave the saved scene byte-identical.
    fn refused(r: &Run, cases: Vec<(&str, Value)>) {
        let server = crate::assets::tests::server();
        let before = std::fs::read(&r.scene).unwrap();
        for (what, args) in cases {
            assert!(server.direct(&args).is_err(), "{what} must be refused");
            assert_eq!(std::fs::read(&r.scene).unwrap(), before, "{what} wrote the scene");
        }
    }

    fn with(base: &Value, pointer: &str, value: Value) -> Value {
        let mut v = base.clone();
        *v.pointer_mut(pointer).unwrap_or_else(|| panic!("{pointer}")) = value;
        v
    }

    #[test]
    fn two_hand_handle_recipe_holds_the_moving_bar_and_refuses_bad_requests() {
        let r = run(include_str!("../studio/two-hand-handle.json"));
        assert_eq!(r.frames, 5, "side view storyboard");
        assert_eq!(r.meta["saved"], true);
        let c = &r.meta["contacts"][0];
        assert_eq!(c["kind"], "two_hand_handle");
        assert_eq!(c["samples"], 49);
        hands_hold(c, 20.);
        assert!(num(&c["max_prop_grip_error_mm"]) < 3., "{c}");
        assert!(num(&c["max_axis_deg"]) < 1., "{c}");
        assert!(num(&c["max_grip_span_error_mm"]) < 6., "{c}");
        for h in c["hands"].as_array().unwrap() {
            // Finger skin wraps the bar surface without sinking far into it.
            assert!(num(&h["skin_mm"][0]) > -6., "{h}");
            assert!(num(&h["skin_mm"][0]) < 10., "{h}");
        }

        let saved = SceneDocument::load_from_file(&r.scene).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        let bar = track.actors.iter().find(|a| a.target == "Bar.handle").unwrap();
        assert_eq!(bar.keys.len(), 3);
        let mara = track.acting_for("Mara").unwrap();
        assert_eq!(mara.reach.len(), 10);
        assert_eq!(
            mara.reach.iter().filter(|k| k.grasp.is_some_and(|g| g.contact.is_some())).count(),
            6
        );
        luro_render::movie::validate(&saved).unwrap();
        // Seek stability on the reloaded scene.
        let at = |times: &[f32]| luro_render::contact::measure(&saved, times).unwrap();
        let one = at(&[1.5]);
        let many = at(&[2.7, 1.5, 1.1]);
        assert_eq!(one.len(), 2);
        for m in &one {
            assert!(many.contains(m), "{m:?}");
        }

        let d = &r.direction;
        let mut unknown = d.clone();
        unknown["contacts"][0]["curl"] = json!(1);
        let mut cyclic = d.clone();
        cyclic["contacts"].as_array_mut().unwrap().push(json!({"kind":"palms",
            "hands":[{"actor":"Bar.handle","arm":"left_arm"},{"actor":"Mara","arm":"left_arm"}],
            "normal":[1,0,0],"path":[{"time":2,"point":[0,1.2,0.3]}]}));
        let mut conflict = d.clone();
        conflict["acting"] = json!([{"target":"Mara","reach":[{"time":1,"limb":"right_arm","target":{"position":[0,1,0.3]}}]}]);
        let mut missing = d.clone();
        missing.as_object_mut().unwrap().remove("actors");
        let mut twice = d.clone();
        let again = twice["contacts"][0].clone();
        twice["contacts"].as_array_mut().unwrap().push(again);
        refused(&r, vec![
            ("coincident grips", with(d, "/contacts/0/grips/right", json!(0.18))),
            ("grip off the bar", with(d, "/contacts/0/grips/left", json!(0.34))),
            ("missing prop", with(d, "/contacts/0/prop", json!("Ghost"))),
            ("actor as its own prop", with(d, "/contacts/0/prop", json!("Mara"))),
            ("keys before 0 s", with(d, "/contacts/0/path/0/time", json!(0.2))),
            ("unordered path", with(d, "/contacts/0/path/1/time", json!(0.9))),
            ("parallel palm and fingers", with(d, "/contacts/0/fingers", json!([0, -2, 0]))),
            ("zero palm", with(d, "/contacts/0/palm", json!([0, 0, 0]))),
            ("unreachable bar", with(d, "/contacts/0/path/1/center/2", json!(2.5))),
            ("unknown field", unknown),
            ("cyclic handle", cyclic),
            ("arm already directed", conflict),
            ("undirected actor", missing),
            ("one bar twice", twice),
        ]);
        std::fs::remove_dir_all(&r.root).ok();
    }

    #[test]
    fn palm_contact_recipe_meets_two_actors_and_refuses_bad_requests() {
        let r = run(include_str!("../studio/palm-contact.json"));
        assert_eq!(r.frames, 5);
        let c = &r.meta["contacts"][0];
        assert_eq!(c["kind"], "palms");
        hands_hold(c, 20.);
        assert!(num(&c["max_palm_centre_gap_mm"]) < 6., "{c}");
        assert!(num(&c["max_opposition_deg"]) < 35., "{c}");
        for h in c["hands"].as_array().unwrap() {
            // The most palmar skin of each open hand lies on its contact plane.
            assert!(num(&h["skin_mm"][1]).abs() < 4., "{h}");
        }
        let saved = SceneDocument::load_from_file(&r.scene).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        for actor in ["Mara", "Elias"] {
            assert_eq!(track.acting_for(actor).unwrap().reach.len(), 6, "{actor}");
        }
        luro_render::movie::validate(&saved).unwrap();
        let d = &r.direction;
        let mut preview = d.clone();
        preview["preview"] = json!(true);
        preview["contacts"][0]["path"][0]["point"][1] = json!(1.5);
        refused(&r, vec![
            ("one actor", with(d, "/contacts/0/hands/1/actor", json!("Mara"))),
            ("leg", with(d, "/contacts/0/hands/0/arm", json!("left_leg"))),
            ("approach before 0 s", with(d, "/contacts/0/approach", json!(1.2))),
            ("normal along fingers", with(d, "/contacts/0/normal", json!([0, 1, 0]))),
            ("out of reach", with(d, "/contacts/0/path/1/point/2", json!(-1.5))),
            ("wide separation", with(d, "/contacts/0/separation", json!(0.8))),
        ]);
        // A valid preview edit never writes.
        let before = std::fs::read(&r.scene).unwrap();
        let server = crate::assets::tests::server();
        assert!(server.direct(&preview).is_ok());
        assert_eq!(std::fs::read(&r.scene).unwrap(), before);
        std::fs::remove_dir_all(&r.root).ok();
    }
}

/// JSON schema for the `contacts` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let arm = json!({"enum":["left_arm","right_arm"]});
    json!({"type":"array","minItems":1,"maxItems":32,
        "description":"Optional coordinated hand contacts, baked once into ordinary tracks (handle actor keys and acting reach keys with grasp.contact) and validated on the final drawn pose: a held contact more than 10 mm from its point is refused. Each arm used here must have no other reach keys. The response lists measured errors in contacts.",
        "items":{"oneOf":[
        {"type":"object","additionalProperties":false,"required":["kind","actor","prop","length","grips","path"],"properties":{
            "kind":{"const":"two_hand_handle"},
            "actor":{"type":"string","description":"Directed actor holding the handle with both hands"},
            "prop":{"type":"string","description":"Existing scene entity of the rigid handle, not attached to a bone and not listed in actors. Model origin at the handle centre, +X along the handle axis, +Y up. Its actor keys are generated from path."},
            "radius":{"type":"number","minimum":0.004,"maximum":0.05,"description":"Handle radius in metres, default 0.016"},
            "length":{"type":"number","minimum":0.1,"maximum":3,"description":"Handle length in metres"},
            "grips":{"type":"object","additionalProperties":false,"required":["left","right"],"description":"Grip points as offsets along handle +X from its centre, at least 0.07 m apart and 0.04 m inside the ends. An actor facing +Z with yaw 0 has the left hand toward +X.",
                "properties":{"left":{"type":"number"},"right":{"type":"number"}}},
            "palm":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"Handle-frame direction the palms face (toward the handle axis), default [0,-1,0]: hands on top"},
            "fingers":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"Handle-frame wrist-to-knuckle direction, default [0,0,1] (away from an actor facing the handle)"},
            "poles":{"type":"object","additionalProperties":false,"required":["left","right"],"description":"Elbow hints in the actor's yaw frame, default left [0.45,0.05,-0.2], right [-0.45,0.05,-0.2]","properties":{"left":v.clone(),"right":v.clone()}},
            "fade":{"type":"number","minimum":0.05,"maximum":2,"description":"Seconds to reach the handle before the first path key and to let go after the last, default 0.4"},
            "path":{"type":"array","minItems":1,"maxItems":256,"description":"Explicit world trajectory of the handle centre","items":{"type":"object","additionalProperties":false,"required":["time","center"],"properties":{
                "time":time.clone(),"center":v.clone(),"yaw":{"type":"number","minimum":-720,"maximum":720,"description":"Degrees about world Y of the handle +X axis"}}}}}},
        {"type":"object","additionalProperties":false,"required":["kind","hands","normal","path"],"properties":{
            "kind":{"const":"palms"},
            "hands":{"type":"array","minItems":2,"maxItems":2,"description":"Two directed actors (different), each with one arm","items":{"type":"object","additionalProperties":false,"required":["actor","arm"],"properties":{
                "actor":{"type":"string"},"arm":arm,"pole":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"Elbow hint in the actor's yaw frame, default [±0.5,0.15,0.1] to the arm's side"}}}},
            "normal":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"World direction from the first hand's palm toward the second's; the palms face along +normal and -normal"},
            "fingers":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"World wrist-to-knuckle direction of both hands, default [0,1,0]"},
            "separation":{"type":"number","minimum":0,"maximum":0.5,"description":"Distance each palm starts and ends back along its palm direction, metres, default 0.12"},
            "approach":{"type":"number","minimum":0,"maximum":3,"description":"Seconds from the separated pose to the first path key, default 0.5"},
            "release":{"type":"number","minimum":0,"maximum":3,"description":"Seconds from the last path key back to the separated pose, default 0.5"},
            "fade":{"type":"number","minimum":0.05,"maximum":2,"description":"Seconds blending from and to the animated arm, default 0.4"},
            "path":{"type":"array","minItems":1,"maxItems":256,"description":"Explicit world contact point (where the palm skins meet) over the hold","items":{"type":"object","additionalProperties":false,"required":["time","point"],"properties":{"time":time,"point":v}}}}}]}})
}
