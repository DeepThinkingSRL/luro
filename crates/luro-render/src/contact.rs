//! World-oriented hand contacts for grasp reach keys (see `luro_core::contact`).
//!
//! For each hand the solver builds a contact socket in the bind pose. A handle contact uses
//! the canonical cylinder grasp socket of [`crate::grasp::HandGrasp`] (origin on the handle
//! axis inside the curled fingers, `+X` along the knuckles, `+Y` toward the wrist, `+Z` out
//! of the palm) and its wrapped finger targets. A palm contact uses the same axes, opens the
//! fingers flat (their bind rotations) and puts the origin over the palm centre on the plane
//! of the most palmar skin of that open hand, found from the rig's own skinned vertices of
//! the hand and fingers, so no part of the hand crosses the contact plane.
//!
//! At play time [`apply`] turns the key's palm and finger directions into a wanted socket
//! frame at the contact point, derives the hand rotation and wrist position that put the
//! socket there, and runs two-bone arm IK with the elbow pole, limiting the wrist bend
//! relative to the forearm. The contact point is always met; only the orientation may be
//! limited by the wrist range. The result is blended with the animated arm by weight.
use crate::acting::Pose;
use crate::grasp::HandGrasp;
use crate::SkinnedAsset;
use glam::{Mat4, Quat, Vec3};
use luro_core::acting::HANDLE_RADIUS;
use luro_core::contact::{ContactKind, ContactSample};
use std::cell::RefCell;
use std::collections::HashMap;

/// Largest socket miss accepted by [`check_reach`], in metres.
pub const CONTACT_TOLERANCE: f32 = 0.01;
/// Palm skin depth used when the mesh binds no vertices to the hand bone.
const PALM_PAD: f32 = 0.012;
/// Palm centre between the wrist joint (0) and the knuckle line (1).
const PALM_SPLIT: f32 = 0.55;

/// A contact socket solved for one hand of a rig.
#[derive(Clone)]
pub struct ContactHand {
    pub hand: usize,
    /// Socket in bind (rig) space; columns are the socket axes and the contact point.
    pub socket_bind: Mat4,
    /// Joints and full-contact local rotations of index, middle, ring, little and thumb.
    pub digits: Vec<([usize; 3], [Quat; 3])>,
    /// Bind-space direction from the wrist toward the fingers.
    pub finger: Vec3,
}

pub(crate) fn under(rig: &SkinnedAsset, mut i: usize, root: usize) -> bool {
    loop {
        if i == root {
            return true;
        }
        match rig.bones[i].parent {
            Some(p) if p < i => i = p,
            _ => return false,
        }
    }
}

impl ContactHand {
    /// `None` when the rig lacks a hand with three-joint finger chains or `radius` is
    /// outside 0.004 to 0.05 m (palm contacts ignore the radius).
    pub fn solve(rig: &SkinnedAsset, left: bool, kind: ContactKind, radius: f32) -> Option<Self> {
        let radius = if kind == ContactKind::Palm {
            HANDLE_RADIUS
        } else {
            radius
        };
        let g = HandGrasp::solve(rig, left, radius)?;
        let col = |m: &Mat4, i: usize| m.col(i).truncate();
        let (x, y, z) = (
            col(&g.socket_bind, 0),
            col(&g.socket_bind, 1),
            col(&g.socket_bind, 2),
        );
        let finger = -y;
        if kind == ContactKind::Handle {
            return Some(Self {
                hand: g.hand,
                socket_bind: g.socket_bind,
                digits: g.digits.iter().map(|d| (d.joints, d.targets)).collect(),
                finger,
            });
        }
        let wrist = rig.bones[g.hand]
            .inverse_bind_matrix
            .inverse()
            .w_axis
            .truncate();
        let knuckles = (g.digits[0].points[0] + g.digits[3].points[0]) * 0.5;
        let c = wrist.lerp(knuckles, PALM_SPLIT);
        let mut depth: Option<f32> = None;
        for v in &rig.vertices {
            let Some(k) = (0..4).max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b])) else {
                continue;
            };
            if v.weights[k] <= 0. || !under(rig, v.joints[k] as usize, g.hand) {
                continue;
            }
            let dz = (Vec3::from_array(v.base.position) - c).dot(z);
            depth = Some(depth.map_or(dz, |m| m.max(dz)));
        }
        let o = c + z * depth.unwrap_or(PALM_PAD);
        let socket_bind = Mat4::from_cols(x.extend(0.), y.extend(0.), z.extend(0.), o.extend(1.));
        let digits = g
            .digits
            .iter()
            .map(|d| (d.joints, d.joints.map(|i| rig.bones[i].rest_rotation)))
            .collect();
        socket_bind.is_finite().then_some(Self {
            hand: g.hand,
            socket_bind,
            digits,
            finger,
        })
    }

    /// The socket in the hand bone frame.
    pub fn socket_local(&self, rig: &SkinnedAsset) -> Mat4 {
        rig.bones[self.hand].inverse_bind_matrix * self.socket_bind
    }
}

type SolveKey = (String, usize, usize, u32, bool, ContactKind, u32);

thread_local! {
    static SOLVED: RefCell<HashMap<SolveKey, Option<ContactHand>>> = RefCell::new(HashMap::new());
}

/// [`ContactHand::solve`], memoised per thread for a rig, hand, kind and radius.
pub fn cached(
    rig: &SkinnedAsset,
    left: bool,
    kind: ContactKind,
    radius: f32,
) -> Option<ContactHand> {
    let shape: f32 = rig
        .bones
        .iter()
        .map(|b| b.rest_translation.element_sum())
        .sum();
    let key = (
        rig.name.clone(),
        rig.bones.len(),
        rig.vertices.len(),
        shape.to_bits(),
        left,
        kind,
        radius.to_bits(),
    );
    SOLVED.with(|c| {
        if let Some(h) = c.borrow().get(&key) {
            return h.clone();
        }
        let h = ContactHand::solve(rig, left, kind, radius);
        let mut c = c.borrow_mut();
        if c.len() > 64 {
            c.clear();
        }
        c.insert(key, h.clone());
        h
    })
}

/// Contact point and blending for one arm at one time, in rig space.
pub(crate) struct ContactTarget {
    pub point: Vec3,
    pub pole: Option<Vec3>,
    pub weight: f32,
    pub close: f32,
    pub thumb: f32,
}

/// Wanted socket frame in rig space at `point`: `+Z` along the palm direction, `+Y` against
/// the finger direction made perpendicular to it.
pub(crate) fn frame(s: &ContactSample, point: Vec3, to_rig: Mat4) -> Option<Mat4> {
    let z = to_rig
        .transform_vector3(Vec3::from_array(s.palm))
        .try_normalize()?;
    let f = to_rig.transform_vector3(Vec3::from_array(s.fingers));
    let y = -(f - z * f.dot(z)).try_normalize()?;
    let x = y.cross(z);
    Some(Mat4::from_cols(
        x.extend(0.),
        y.extend(0.),
        z.extend(0.),
        point.extend(1.),
    ))
}

/// Poses one arm so the contact socket lands on `t.point` with the wanted orientation.
pub(crate) fn apply(
    pose: &mut Pose,
    rig: &SkinnedAsset,
    chain: [usize; 3],
    h: &ContactHand,
    s: &ContactSample,
    t: &ContactTarget,
    to_rig: Mat4,
) {
    let w = t.weight.clamp(0., 1.);
    let Some(frame) = frame(s, t.point, to_rig).filter(|_| w > 1e-4) else {
        return;
    };
    let local = h.socket_local(rig);
    let (_, _, offset) = local.to_scale_rotation_translation();
    let want = (frame * local.inverse()).to_scale_rotation_translation().1;
    let mut work = Pose::new(rig, (pose.t.clone(), pose.r.clone(), pose.s.clone()));
    let close = t.close.clamp(0., 1.);
    for (n, (joints, targets)) in h.digits.iter().enumerate() {
        let c = if n == 4 {
            close * t.thumb.clamp(0., 1.)
        } else {
            close
        };
        for (&i, &q) in joints.iter().zip(targets) {
            work.r[i] = work.r[i].slerp(q, c).normalize();
        }
    }
    work.refresh();
    let hand = h.hand;
    let mut rot = want;
    // The wrist position depends on the limited hand rotation and the limit on the forearm
    // the IK produced, so both are refined together; the last pass keeps the point exact.
    for pass in 0..6 {
        let scale = work.global[hand].to_scale_rotation_translation().0;
        work.two_bone(chain, t.point - rot * (scale * offset), t.pole, 1.);
        if pass < 5 {
            rot = crate::pen::clamp_wrist(rig, &work, hand, h.finger, want);
        }
        work.set_rot(hand, rot);
    }
    for i in chain.into_iter().chain(h.digits.iter().flat_map(|d| d.0)) {
        pose.r[i] = pose.r[i].slerp(work.r[i], w).normalize();
    }
    pose.refresh();
}

/// One held hand measured on the final drawn pose at one time.
#[derive(Debug, Clone, PartialEq)]
pub struct HandMeasure {
    pub actor: String,
    pub limb: luro_core::acting::Limb,
    pub time: f32,
    pub kind: ContactKind,
    /// World contact point the keys ask for.
    pub target: [f32; 3],
    /// World socket point of the drawn hand.
    pub socket: [f32; 3],
    /// Distance between the two, metres.
    pub miss: f32,
    /// Angle between the drawn and wanted palm directions, degrees.
    pub palm_degrees: f32,
    /// Angle between the drawn and wanted finger directions (perpendicular to the palm).
    pub fingers_degrees: f32,
    /// Drawn socket axes `[x, y, z]` in the world.
    pub axes: [[f32; 3]; 3],
    /// Skin of the hand and fingers against the contact surface, metres. Handle: smallest
    /// skin distance to the handle surface within 6 cm of the socket along the axis
    /// (negative is inside the handle). Palm: how far the most palmar skin lies beyond the
    /// palm plane through the socket (positive is past it).
    pub skin: f32,
}

/// Whether the contact of `limb` is fully held at `time`: every key that contributes to
/// the sample has a contact and the blended weight is full.
fn held_at(acting: &luro_core::ActingTrack, limb: luro_core::acting::Limb, time: f32) -> bool {
    let Some(s) = acting.reach(limb, time) else {
        return false;
    };
    let has = |k: &luro_core::acting::ReachKey| k.grasp.is_some_and(|x| x.contact.is_some());
    s.grasp.is_some_and(|g| g.contact.is_some() && g.blend >= 0.999)
        && s.weight >= 0.999
        && (has(s.from) || s.u >= 1.)
        && (has(s.to) || s.u <= 0.)
}

/// Measures every arm whose contact is fully held at each of `times` (seconds).
pub fn measure(doc: &luro_core::SceneDocument, times: &[f32]) -> Result<Vec<HandMeasure>, String> {
    let Some(track) = doc.cinematic_track.as_ref() else {
        return Ok(vec![]);
    };
    let world = luro_core::LuroWorld::from_scene(doc);
    let mut cache = crate::attach::RigCache::new();
    let mut clips = crate::attach::MotionClips::new();
    let locate = |n: &str, at: f32| crate::attach::locate(&world, Some(track), n, at);
    let resolve = |a: &luro_core::acting::Anchor, at: f32| -> Option<Vec3> {
        let local = Vec3::from_array(a.position);
        match &a.relative_to {
            Some(n) => {
                let (_, r, p) = locate(n, at)?.to_scale_rotation_translation();
                Some(p + r * local)
            }
            None => Some(local),
        }
    };
    let mut out = Vec::new();
    for acting in &track.acting {
        for limb in [
            luro_core::acting::Limb::LeftArm,
            luro_core::acting::Limb::RightArm,
        ] {
            if !acting
                .reach
                .iter()
                .any(|k| k.limb == limb && k.grasp.is_some_and(|g| g.contact.is_some()))
            {
                continue;
            }
            for &time in times {
                let Some(sample) = acting.reach(limb, time) else {
                    continue;
                };
                if !held_at(acting, limb, time) {
                    continue;
                }
                let (g, c) = (
                    sample.grasp.unwrap(),
                    sample.grasp.unwrap().contact.unwrap(),
                );
                let (Some(a), Some(b)) = (
                    resolve(&sample.from.target, sample.from_time),
                    resolve(&sample.to.target, sample.to_time),
                ) else {
                    return Err(format!(
                        "Contact of {} at {time:.2} s follows a missing actor or entity",
                        acting.target
                    ));
                };
                // A side without a contact holds the other side's point.
                let has = |k: &luro_core::acting::ReachKey| {
                    k.grasp.is_some_and(|x| x.contact.is_some())
                };
                let target = match (has(sample.from), has(sample.to)) {
                    (true, false) => a,
                    (false, true) => b,
                    _ => a.lerp(b, sample.u),
                };
                let Some((uri, model, pose)) =
                    crate::attach::drawn_pose(&world, time, &mut cache, &mut clips, &acting.target)
                else {
                    return Err(format!(
                        "Contact actor {} needs an animated skinned mesh",
                        acting.target
                    ));
                };
                let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()) else {
                    continue;
                };
                let Some(h) = cached(rig, limb.is_left(), c.kind, g.radius) else {
                    return Err(format!(
                        "Contact actor {} needs hand and three-joint finger bones",
                        acting.target
                    ));
                };
                let s = model * pose[h.hand] * h.socket_bind;
                let col = |i: usize| s.col(i).truncate().normalize_or_zero();
                let (x, y, z, o) = (col(0), col(1), col(2), s.w_axis.truncate());
                let palm = Vec3::from_array(c.palm).normalize_or_zero();
                let f = Vec3::from_array(c.fingers);
                let fingers = (f - palm * f.dot(palm)).normalize_or_zero();
                let skin = rig.vertices.iter().filter_map(|v| {
                    let k = (0..4).max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b]))?;
                    if v.weights[k] <= 0. || !under(rig, v.joints[k] as usize, h.hand) {
                        return None;
                    }
                    let base = Vec3::from_array(v.base.position);
                    let local: Vec3 = (0..4)
                        .map(|i| pose[v.joints[i] as usize].transform_point3(base) * v.weights[i])
                        .sum();
                    let d = model.transform_point3(local) - o;
                    match c.kind {
                        ContactKind::Palm => Some(d.dot(z)),
                        ContactKind::Handle => {
                            let along = d.dot(x);
                            (along.abs() <= 0.06).then(|| (d - x * along).length() - g.radius)
                        }
                    }
                });
                let skin = match c.kind {
                    ContactKind::Palm => skin.fold(f32::MIN, f32::max),
                    ContactKind::Handle => skin.fold(f32::MAX, f32::min),
                };
                out.push(HandMeasure {
                    actor: acting.target.clone(),
                    limb,
                    time,
                    kind: c.kind,
                    target: target.to_array(),
                    socket: o.to_array(),
                    miss: (o - target).length(),
                    palm_degrees: z.angle_between(palm).to_degrees(),
                    fingers_degrees: (-y).angle_between(fingers).to_degrees(),
                    axes: [x, y, z].map(|v| v.to_array()),
                    skin,
                });
            }
        }
    }
    Ok(out)
}

/// Refuses held contact keys whose drawn socket misses its point by more than
/// [`CONTACT_TOLERANCE`]. Each fully held contact key is measured at its own time on the
/// final drawn pose. Scenes without contacts are not posed.
pub fn check_reach(doc: &luro_core::SceneDocument) -> Result<(), String> {
    let Some(track) = doc.cinematic_track.as_ref() else {
        return Ok(());
    };
    let mut times: Vec<f32> = track
        .acting
        .iter()
        .flat_map(|a| &a.reach)
        .filter(|k| k.limb.is_arm() && k.grasp.is_some_and(|g| g.contact.is_some()))
        .map(|k| k.time)
        .collect();
    if times.is_empty() {
        return Ok(());
    }
    times.sort_by(f32::total_cmp);
    times.dedup();
    for m in measure(doc, &times)? {
        if !(m.miss <= CONTACT_TOLERANCE) {
            return Err(format!(
                "Contact of {} ({:?}) is unreachable at {:.2} s: {:.0} mm from its point (limit {:.0} mm); move the actor or the contact closer, or move the elbow pole",
                m.actor,
                m.limb,
                m.time,
                m.miss * 1e3,
                CONTACT_TOLERANCE * 1e3
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{LocalPose, Stage};
    use luro_core::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey};
    use luro_core::contact::HandContact;

    fn rest(rig: &SkinnedAsset) -> LocalPose {
        (
            rig.bones.iter().map(|b| b.rest_translation).collect(),
            rig.bones.iter().map(|b| b.rest_rotation).collect(),
            rig.bones.iter().map(|b| b.rest_scale).collect(),
        )
    }
    fn nowhere(_: &str, _: f32) -> Option<Mat4> {
        None
    }
    fn pose(rig: &SkinnedAsset, a: &ActingTrack, time: f32, model: Mat4) -> Vec<Mat4> {
        let stage = Stage {
            model,
            locate: &nowhere,
            motion: &|_| None,
        };
        rig.acted_pose(rest(rig), a, time, &stage)
    }
    fn limb(left: bool) -> Limb {
        if left {
            Limb::LeftArm
        } else {
            Limb::RightArm
        }
    }
    fn anchor(p: Vec3) -> Anchor {
        Anchor {
            position: p.to_array(),
            relative_to: None,
        }
    }
    /// A contact key, or a fade key without grasp when `contact` is `None`.
    fn key(
        left: bool,
        time: f32,
        target: Vec3,
        pole: Vec3,
        contact: Option<HandContact>,
        radius: f32,
    ) -> ReachKey {
        ReachKey {
            time,
            limb: limb(left),
            target: anchor(target),
            weight: if contact.is_some() { 1. } else { 0. },
            pole: Some(anchor(pole)),
            grip: 0.,
            plant: false,
            grasp: contact.map(|c| Grasp {
                radius,
                contact: Some(c),
                ..Grasp::default()
            }),
        }
    }
    fn world_socket(p: &[Mat4], h: &ContactHand, model: Mat4) -> Mat4 {
        model * p[h.hand] * h.socket_bind
    }
    /// The contact point both neighbouring contact keys interpolate to.
    fn expected(a: &ActingTrack, left: bool, t: f32) -> Vec3 {
        let s = a.reach(limb(left), t).unwrap();
        let p = |k: &ReachKey| Vec3::from_array(k.target.position);
        p(s.from).lerp(p(s.to), s.u)
    }
    fn axis(m: &Mat4, i: usize) -> Vec3 {
        m.col(i).truncate().normalize()
    }

    /// Mara stands at the origin (feet at Y = 0) facing +Z.
    fn mara_model() -> Mat4 {
        Mat4::from_translation(Vec3::new(0., 0.85, 0.))
    }
    const BAR_RADIUS: f32 = 0.016;
    /// Grip offsets along the bar axis: her left hand toward +X.
    const GRIPS: [(bool, f32); 2] = [(true, 0.2), (false, -0.2)];
    /// Bar centre and yaw (degrees) at each held key.
    fn bar_path() -> [(f32, Vec3, f32); 3] {
        [
            (0.4, Vec3::new(0., 1.05, 0.34), 0.),
            (1.2, Vec3::new(0.02, 1.12, 0.32), 10.),
            (2.0, Vec3::new(-0.03, 1.0, 0.36), -8.),
        ]
    }
    fn bar_track() -> ActingTrack {
        let mut reach = Vec::new();
        for (left, offset) in GRIPS {
            let sx = if left { 1. } else { -1. };
            let pole = Vec3::new(0.45 * sx, 0.9, -0.2);
            reach.push(key(left, 0., Vec3::ZERO, pole, None, BAR_RADIUS));
            for (t, c, yaw) in bar_path() {
                let r = Quat::from_rotation_y(yaw.to_radians());
                let contact = HandContact {
                    kind: ContactKind::Handle,
                    palm: (r * -Vec3::Y).to_array(),
                    fingers: (r * Vec3::Z).to_array(),
                };
                reach.push(key(
                    left,
                    t,
                    c + r * Vec3::X * offset,
                    pole,
                    Some(contact),
                    BAR_RADIUS,
                ));
            }
            reach.push(key(left, 2.4, Vec3::ZERO, pole, None, BAR_RADIUS));
        }
        ActingTrack {
            target: "Mara".into(),
            reach,
            ..Default::default()
        }
    }

    #[test]
    fn two_hands_hold_one_rigid_handle_at_distinct_grips_while_it_moves() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let a = bar_track();
        a.validate(3., &|_| false).unwrap();
        let hands = [true, false]
            .map(|left| cached(&rig, left, ContactKind::Handle, BAR_RADIUS).expect("hand chains"));
        let model = mara_model();
        let mut last: Option<[Mat4; 2]> = None;
        let (mut peak_step, mut peak_turn) = (0f32, 0f32);
        for n in 0..=(1.6 * 48.) as usize {
            let t = 0.4 + n as f32 / 48.;
            let p = pose(&rig, &a, t, model);
            let s = [0, 1].map(|i| world_socket(&p, &hands[i], model));
            let yaw = {
                let k = a.reach(Limb::LeftArm, t).unwrap();
                let d = Vec3::from_array(k.from.target.position)
                    .lerp(Vec3::from_array(k.to.target.position), k.u)
                    - expected(&a, false, t);
                d.normalize()
            };
            for (i, (left, _)) in GRIPS.iter().enumerate() {
                let want = expected(&a, *left, t);
                let c = s[i].w_axis.truncate();
                let miss = (c - want).length();
                assert!(
                    miss < 0.003,
                    "t={t} left={left}: socket {miss} m from its grip"
                );
                let along = axis(&s[i], 0).dot(yaw).abs();
                assert!(
                    along > 15f32.to_radians().cos(),
                    "t={t} left={left}: socket X off the bar axis ({along})"
                );
                let g = a
                    .reach(limb(*left), t)
                    .unwrap()
                    .grasp
                    .unwrap()
                    .contact
                    .unwrap();
                let palm = axis(&s[i], 2).dot(Vec3::from_array(g.palm));
                assert!(
                    palm > 20f32.to_radians().cos(),
                    "t={t} left={left}: palm facing {palm}"
                );
            }
            let span = (s[0].w_axis - s[1].w_axis).truncate().length();
            assert!((span - 0.4).abs() < 0.008, "t={t}: grips {span} m apart");
            if let Some(prev) = last {
                for i in 0..2 {
                    peak_step = peak_step.max((s[i].w_axis - prev[i].w_axis).truncate().length());
                    let q = |m: &Mat4| Quat::from_mat3(&glam::Mat3::from_mat4(*m));
                    peak_turn = peak_turn.max(q(&s[i]).angle_between(q(&prev[i])));
                }
            }
            last = Some(s);
        }
        assert!(
            peak_step < 0.012,
            "peak socket step {peak_step} m per 1/48 s"
        );
        assert!(
            peak_turn < 4f32.to_radians(),
            "peak socket turn {} deg per 1/48 s",
            peak_turn.to_degrees()
        );
        // Seek stability: the same time gives the same pose whatever was evaluated before.
        let fresh = pose(&rig, &a, 1.5, model);
        let _ = pose(&rig, &a, 2.0, model);
        assert_eq!(pose(&rig, &a, 1.5, model), fresh);
    }

    /// World positions of the skinned vertices carried by `hand` and its fingers.
    fn hand_skin(rig: &SkinnedAsset, p: &[Mat4], model: Mat4, hand: usize) -> Vec<Vec3> {
        rig.vertices
            .iter()
            .filter_map(|v| {
                let k = (0..4).max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b]))?;
                if v.weights[k] <= 0. || !under(rig, v.joints[k] as usize, hand) {
                    return None;
                }
                let base = Vec3::from_array(v.base.position);
                let local: Vec3 = (0..4)
                    .map(|i| p[v.joints[i] as usize].transform_point3(base) * v.weights[i])
                    .sum();
                Some(model.transform_point3(local))
            })
            .collect()
    }

    /// Elias faces Mara 0.9 m in front of her.
    fn elias_model() -> Mat4 {
        Mat4::from_rotation_translation(
            Quat::from_rotation_y(std::f32::consts::PI),
            Vec3::new(0., 0.85, 0.9),
        )
    }
    const TOUCH: Vec3 = Vec3::new(-0.15, 1.45, 0.45);
    /// Mara's right palm toward Elias's left palm.
    const NORMAL: Vec3 = Vec3::Z;
    fn palm_track(target: &str, left: bool, side: f32, pole: Vec3) -> ActingTrack {
        let contact = HandContact {
            kind: ContactKind::Palm,
            palm: (NORMAL * side).to_array(),
            fingers: [0., 1., 0.],
        };
        let back = TOUCH - NORMAL * side * 0.12;
        let reach = vec![
            key(left, 0., back, pole, None, HANDLE_RADIUS),
            key(left, 0.5, back, pole, Some(contact), HANDLE_RADIUS),
            key(left, 1.0, TOUCH, pole, Some(contact), HANDLE_RADIUS),
            key(left, 1.6, TOUCH, pole, Some(contact), HANDLE_RADIUS),
            key(left, 2.1, back, pole, Some(contact), HANDLE_RADIUS),
            key(left, 2.5, back, pole, None, HANDLE_RADIUS),
        ];
        ActingTrack {
            target: target.into(),
            reach,
            ..Default::default()
        }
    }

    #[test]
    fn two_actors_meet_palm_to_palm_and_release() {
        let mara = SkinnedAsset::load_character("builtin://mara").unwrap();
        let elias = SkinnedAsset::load_character("builtin://elias").unwrap();
        let a = palm_track("Mara", false, 1., Vec3::new(-0.5, 1.0, 0.1));
        let b = palm_track("Elias", true, -1., Vec3::new(-0.5, 1.0, 0.8));
        for t in [&a, &b] {
            t.validate(3., &|_| false).unwrap();
        }
        let (ma, mb) = (mara_model(), elias_model());
        let ha = cached(&mara, false, ContactKind::Palm, HANDLE_RADIUS).unwrap();
        let hb = cached(&elias, true, ContactKind::Palm, HANDLE_RADIUS).unwrap();
        for t in [1.0, 1.3, 1.6] {
            let (pa, pb) = (pose(&mara, &a, t, ma), pose(&elias, &b, t, mb));
            let (sa, sb) = (world_socket(&pa, &ha, ma), world_socket(&pb, &hb, mb));
            for (who, s, side) in [("Mara", sa, 1.), ("Elias", sb, -1.)] {
                let miss = (s.w_axis.truncate() - TOUCH).length();
                assert!(
                    miss < 0.003,
                    "t={t} {who}: palm centre {miss} m from the contact"
                );
                let facing = axis(&s, 2).dot(NORMAL * side);
                assert!(
                    facing > 20f32.to_radians().cos(),
                    "t={t} {who}: palm facing {facing}"
                );
                let up = (-axis(&s, 1)).dot(Vec3::Y);
                assert!(
                    up > 30f32.to_radians().cos(),
                    "t={t} {who}: fingers up {up}"
                );
            }
            // Skinned palms and fingers meet at the contact plane without crossing it.
            let along = |v: &Vec3| (*v - TOUCH).dot(NORMAL);
            let front_a = hand_skin(&mara, &pa, ma, ha.hand)
                .iter()
                .map(along)
                .fold(f32::MIN, f32::max);
            let front_b = hand_skin(&elias, &pb, mb, hb.hand)
                .iter()
                .map(along)
                .fold(f32::MAX, f32::min);
            assert!(
                (-0.005..=0.004).contains(&front_a),
                "t={t}: Mara's hand skin at {front_a} m"
            );
            assert!(
                (-0.004..=0.005).contains(&front_b),
                "t={t}: Elias's hand skin at {front_b} m"
            );
            assert!(
                (front_b - front_a) > -0.006 && (front_b - front_a) < 0.008,
                "t={t}: gap {}",
                front_b - front_a
            );
        }
        // Approach and release: apart before and after the hold, never at the same point.
        for t in [0.5, 2.1] {
            let pa = pose(&mara, &a, t, ma);
            let c = world_socket(&pa, &ha, ma).w_axis.truncate();
            assert!(
                (c - (TOUCH - NORMAL * 0.12)).length() < 0.003,
                "t={t}: Mara apart at {c}"
            );
        }
        let fresh = pose(&mara, &a, 1.3, ma);
        let _ = pose(&mara, &a, 2.2, ma);
        assert_eq!(pose(&mara, &a, 1.3, ma), fresh);
    }
}
