//! Handle grasp for acting reach keys (see `luro_core::acting::Grasp`).
//!
//! A deterministic power grasp around a horizontal cylinder held in the palm. For each hand
//! the solver builds a canonical socket from the bind pose: origin on the handle axis inside
//! the curled fingers, `+X` along the knuckles, `+Y` toward the wrist (up when the arm
//! hangs) and `+Z` out of the palm. Each finger then curls joint by joint until its phalanx
//! touches the cylinder, so index, middle, ring and little get their own angles from their
//! own lengths. The thumb curls and swings over the front of the fingers, opposing the
//! knuckles. The results are target local rotations; the acting pass blends them with the
//! animated fingers and never moves the wrist joint.
use crate::acting::{norm, DIGITS};
use crate::SkinnedAsset;
use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};

/// Finger centreline above the handle surface (about half a finger's thickness).
const FINGER_PAD: f32 = 0.0095;
/// Hand centreline to the handle surface on the palm side.
const PALM_PAD: f32 = 0.015;
/// Handle axis below the knuckle line, toward the fingertips.
const BELOW_KNUCKLES: f32 = 0.012;
/// Distal phalanx length relative to the middle one when the rig has no tip bone.
const TIP_RATIO: f32 = 0.77;
/// Curl limits for the knuckle, middle and distal joints, in radians.
const CURL_LIMIT: [f32; 3] = [1.6, 1.9, 1.4];
/// Thumb curl at its middle and distal joints before it swings over the fingers.
const THUMB_CURL: [f32; 2] = [0.3, 0.5];
const THUMB_SWING_LIMIT: f32 = 1.3;
/// Largest wrist deviation (80 degrees) from the rest hand-to-forearm rotation that the
/// grasp adds; a wrist already bent further by the animation is not bent more.
pub const WRIST_LIMIT: f32 = 1.396_263_4;
/// Socket of the default handle (radius 0.011 m) in the `Hand.R` frame of the bundled Mara
/// as `(offset, rotation_degrees)` for a `BoneAttachment` with scale 1.
pub const MARA_HAND_R_SOCKET: ([f32; 3], [f32; 3]) =
    ([0.0268, 0.0861, 0.0062], [76.10, 8.39, 177.93]);

/// One digit of a solved grasp.
pub struct Digit {
    pub joints: [usize; 3],
    /// Bind-space positions of the three joints and the estimated tip.
    pub points: [Vec3; 4],
    /// Local rotations of the three joints for a full grasp.
    pub targets: [Quat; 3],
}

/// A grasp solved for one hand of a rig and one handle radius.
pub struct HandGrasp {
    pub hand: usize,
    /// Handle socket in bind (rig) space; columns are the socket axes and the handle centre.
    pub socket_bind: Mat4,
    /// Index, middle, ring, little and thumb.
    pub digits: Vec<Digit>,
}

fn bind_globals(rig: &SkinnedAsset) -> Vec<Mat4> {
    let mut out: Vec<Mat4> = Vec::with_capacity(rig.bones.len());
    for (i, b) in rig.bones.iter().enumerate() {
        let local = Mat4::from_scale_rotation_translation(
            b.rest_scale,
            b.rest_rotation,
            b.rest_translation,
        );
        out.push(match b.parent.filter(|&p| p < i) {
            Some(p) => out[p] * local,
            None => local,
        });
    }
    out
}

fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

/// Smallest curl, toward `+y` of the flat frame, that brings a segment of `length` starting
/// at `start` with direction `heading` into contact with a circle of radius `ring` centred at
/// the origin. Contact is a tangent when the segment is long enough, otherwise its end lands
/// on the circle; a segment too short to reach points at the centre.
fn contact_flex(start: Vec2, heading: f32, length: f32, ring: f32) -> f32 {
    let to_center = -start;
    let d = to_center.length();
    if d <= ring || length <= 1e-6 {
        return 0.;
    }
    let tangent = (d * d - ring * ring).sqrt();
    let half = if length >= tangent {
        (ring / d).asin()
    } else if length >= d - ring {
        ((d * d + length * length - ring * ring) / (2. * d * length))
            .clamp(-1., 1.)
            .acos()
    } else {
        0.
    };
    wrap(to_center.y.atan2(to_center.x) - half - heading).max(0.)
}

fn limit(q: Quat, max: f32) -> Quat {
    let (axis, angle) = q.to_axis_angle();
    if angle > max && axis.is_finite() {
        Quat::from_axis_angle(axis, max)
    } else {
        q
    }
}

impl HandGrasp {
    /// Solves the grasp for the left or right hand. `None` when the rig lacks a hand with
    /// three-joint index, middle, ring, little and thumb chains, or the radius is outside
    /// 0.004 to 0.05 m.
    pub fn solve(rig: &SkinnedAsset, left: bool, radius: f32) -> Option<Self> {
        if !(0.004..=0.05).contains(&radius) {
            return None;
        }
        let (s, side) = if left {
            (".l", "left")
        } else {
            (".r", "right")
        };
        let find = |n: &str| rig.bones.iter().position(|b| norm(&b.name) == n);
        let hand = find(&format!("hand{s}")).or_else(|| find(&format!("{side}hand")))?;
        let digit = |d: (&str, &str), k: u32| {
            find(&format!("{}{k}{s}", d.0)).or_else(|| find(&format!("{side}hand{}{k}", d.1)))
        };
        let g = bind_globals(rig);
        let pos = |i: usize| g[i].w_axis.truncate();
        let rot = |i: usize| g[i].to_scale_rotation_translation().1;
        let mut chains = Vec::with_capacity(5);
        for d in DIGITS {
            let j = [digit(d, 1)?, digit(d, 2)?, digit(d, 3)?];
            if rig.bones[j[1]].parent != Some(j[0]) || rig.bones[j[2]].parent != Some(j[1]) {
                return None;
            }
            let p = j.map(pos);
            chains.push((j, [p[0], p[1], p[2], p[2] + (p[2] - p[1]) * TIP_RATIO]));
        }
        let (index, middle, little, thumb) = (chains[0].1, chains[1].1, chains[3].1, chains[4].1);
        let down = chains[..4].iter().map(|(_, p)| p[3] - p[0]).sum::<Vec3>();
        let across = (index[0] - little[0]).try_normalize()?;
        // Mirrored hands flip handedness, so the palm normal changes sign per side.
        let palm =
            (middle[1] - middle[0]).cross(thumb[0] - little[0]) * if left { 1. } else { -1. };
        let y = -(down - across * down.dot(across)).try_normalize()?;
        let z = (palm - y * palm.dot(y)).try_normalize()?;
        let x = y.cross(z);
        let c = (index[0] + little[0]) * 0.5 - y * BELOW_KNUCKLES + z * (radius + PALM_PAD);
        let socket_bind = Mat4::from_cols(x.extend(0.), y.extend(0.), z.extend(0.), c.extend(1.));

        // Fingers: rope wrap in the plane across the handle (down, palm).
        let ring = radius + FINGER_PAD;
        let axis = (-y).cross(z);
        let flat = |p: Vec3| Vec2::new((p - c).dot(-y), (p - c).dot(z));
        let mut digits = Vec::with_capacity(5);
        for (joints, points) in &chains[..4] {
            let q = points.map(flat);
            let rest_angle = |k: usize| {
                let v = q[k + 1] - q[k];
                v.y.atan2(v.x)
            };
            let (mut start, mut heading) = (q[0], rest_angle(0));
            let mut targets = [Quat::IDENTITY; 3];
            for k in 0..3 {
                if k > 0 {
                    heading += wrap(rest_angle(k) - rest_angle(k - 1));
                }
                let length = (q[k + 1] - q[k]).length();
                let flex = contact_flex(start, heading, length, ring).min(CURL_LIMIT[k]);
                heading += flex;
                start += Vec2::from_angle(heading) * length;
                let bone = joints[k];
                let r = rot(bone);
                targets[k] = (rig.bones[bone].rest_rotation
                    * (r.inverse() * Quat::from_axis_angle(axis, flex) * r))
                    .normalize();
            }
            digits.push(Digit {
                joints: *joints,
                points: *points,
                targets,
            });
        }

        // Thumb: curl toward a point over the front of the fingers, then swing there.
        let (joints, points) = chains[4];
        let target = c + z * (radius + 3. * FINGER_PAD) + x * ((index[0] - c).dot(x) * 0.5);
        let mut p = points;
        let mut global = joints.map(rot);
        for (k, angle) in [(1usize, THUMB_CURL[0]), (2, THUMB_CURL[1])] {
            let Some(a) = (p[k + 1] - p[k]).cross(target - p[k]).try_normalize() else {
                continue;
            };
            let q = Quat::from_axis_angle(a, angle);
            for m in k + 1..4 {
                p[m] = p[k] + q * (p[m] - p[k]);
            }
            for gm in &mut global[k..] {
                *gm = q * *gm;
            }
        }
        if let (Some(a), Some(b)) = (
            (p[3] - p[0]).try_normalize(),
            (target - p[0]).try_normalize(),
        ) {
            let swing = limit(Quat::from_rotation_arc(a, b), THUMB_SWING_LIMIT);
            for gm in &mut global {
                *gm = swing * *gm;
            }
        }
        let parent = rig.bones[joints[0]].parent.map_or(Quat::IDENTITY, rot);
        let targets = [
            (parent.inverse() * global[0]).normalize(),
            (global[0].inverse() * global[1]).normalize(),
            (global[1].inverse() * global[2]).normalize(),
        ];
        digits.push(Digit {
            joints,
            points,
            targets,
        });
        Some(Self {
            hand,
            socket_bind,
            digits,
        })
    }

    /// The socket in the hand bone frame, as a `BoneAttachment` local transform.
    pub fn socket_local(&self, rig: &SkinnedAsset) -> Mat4 {
        rig.bones[self.hand].inverse_bind_matrix * self.socket_bind
    }
}

/// `(offset, rotation_degrees)` that place a model with its origin at the handle centre,
/// `+X` along the handle and `+Y` up, in the grasp socket of `bone` (`Hand.L`, `Hand.R`,
/// `LeftHand` or `RightHand`). Use with scale 1 for a model built in metres.
pub fn socket_attachment(
    rig: &SkinnedAsset,
    bone: &str,
    radius: f32,
) -> Option<([f32; 3], [f32; 3])> {
    let left = match norm(bone).as_str() {
        "hand.l" | "lefthand" => true,
        "hand.r" | "righthand" => false,
        _ => return None,
    };
    let g = HandGrasp::solve(rig, left, radius)?;
    if rig.bones[g.hand].name != bone {
        return None;
    }
    let (_, r, t) = g.socket_local(rig).to_scale_rotation_translation();
    let (yaw, pitch, roll) = r.to_euler(EulerRot::YXZ);
    Some((t.to_array(), [yaw, pitch, roll].map(f32::to_degrees)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{LocalPose, Stage};
    use crate::SkinnedAsset;
    use glam::{Mat4, Quat, Vec3};
    use luro_core::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey, HANDLE_RADIUS};
    use luro_core::BoneAttachment;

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
    fn key(limb: Limb, time: f32, target: Option<Vec3>, grasp: Option<Grasp>) -> ReachKey {
        ReachKey {
            time,
            limb,
            target: Anchor {
                position: target.unwrap_or_default().to_array(),
                relative_to: None,
            },
            weight: if target.is_some() { 1. } else { 0. },
            pole: None,
            grip: 0.,
            plant: false,
            grasp,
        }
    }
    fn track(reach: Vec<ReachKey>) -> ActingTrack {
        ActingTrack {
            target: "Mara".into(),
            reach,
            ..Default::default()
        }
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
    fn bind_pos(rig: &SkinnedAsset, i: usize) -> Vec3 {
        rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate()
    }
    /// Posed joints of a digit: three joints and the estimated tip.
    fn digit_points(p: &[Mat4], d: &Digit) -> [Vec3; 4] {
        [0, 1, 2, 3].map(|k| p[d.joints[k.min(2)]].transform_point3(d.points[k]))
    }
    fn mara() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }

    #[test]
    fn bundled_hands_wrap_the_handle_with_an_opposing_thumb() {
        for uri in ["builtin://mara", "builtin://elias", "builtin://hollow"] {
            let rig = SkinnedAsset::load_character(uri).unwrap();
            for left in [false, true] {
                let g = HandGrasp::solve(&rig, left, HANDLE_RADIUS).expect("hand bones");
                assert_eq!(g.digits.len(), 5);
                let open = pose(&rig, &track(vec![]), 0., Mat4::IDENTITY);
                let held = track(vec![key(limb(left), 0., None, Some(Grasp::default()))]);
                let p = pose(&rig, &held, 0., Mat4::IDENTITY);
                assert_eq!(
                    p[g.hand], open[g.hand],
                    "{uri}: closing the hand does not move the wrist"
                );
                let socket = p[g.hand] * g.socket_bind;
                let c = socket.w_axis.truncate();
                let (x, z) = (
                    socket.x_axis.truncate().normalize(),
                    socket.z_axis.truncate().normalize(),
                );
                let radial = |q: Vec3| {
                    let d = q - c;
                    d - x * d.dot(x)
                };
                for d in &g.digits[..4] {
                    let pts = digit_points(&p, d);
                    assert!(
                        radial(pts[0]).dot(z) < 0.,
                        "{uri} {left}: knuckle behind the handle"
                    );
                    for (k, q) in pts.iter().enumerate().skip(1) {
                        let r = radial(*q).length();
                        assert!(
                            r > HANDLE_RADIUS + 0.006 && r < HANDLE_RADIUS + 0.035,
                            "{uri} left={left} joint {k}: {r} from the handle axis"
                        );
                        assert!((*q - c).dot(x).abs() < 0.07, "inside the grip length");
                    }
                    for w in pts.windows(2) {
                        let r = radial((w[0] + w[1]) * 0.5).length();
                        assert!(r > HANDLE_RADIUS + 0.005, "{uri} left={left}: segment {r}");
                    }
                    assert!(
                        radial(pts[3]).dot(z) > 0.,
                        "{uri} left={left}: tip wraps the handle"
                    );
                }
                let thumb = digit_points(&p, &g.digits[4])[3];
                let thumb_open = digit_points(&open, &g.digits[4])[3];
                let gap = |q: &[Mat4]| {
                    g.digits[..2]
                        .iter()
                        .flat_map(|d| digit_points(q, d)[1..].to_vec())
                        .map(|f| (f - thumb).length())
                        .fold(f32::MAX, f32::min)
                };
                let r = radial(thumb);
                assert!(
                    r.dot(z) > HANDLE_RADIUS && r.length() < HANDLE_RADIUS + 0.05,
                    "{uri} left={left}: thumb opposes the knuckles {r}"
                );
                assert!(
                    gap(&p) < HANDLE_RADIUS + 0.03,
                    "{uri} left={left}: thumb closes onto the wrapped fingers ({} m)",
                    gap(&p)
                );
                assert!(
                    (thumb - thumb_open).length() > 0.01,
                    "{uri} left={left}: thumb moved"
                );
                // Per-digit curls differ.
                let curl =
                    |d: &Digit| d.targets[1].angle_between(rig.bones[d.joints[1]].rest_rotation);
                let curls: Vec<f32> = g.digits[..4].iter().map(curl).collect();
                assert!(
                    curls.windows(2).any(|w| (w[0] - w[1]).abs() > 0.02),
                    "{curls:?}"
                );
            }
        }
    }

    #[test]
    fn mara_right_hand_socket_matches_the_documented_attachment() {
        let rig = mara();
        let (offset, rotation) = socket_attachment(&rig, "Hand.R", HANDLE_RADIUS).unwrap();
        let (want_offset, want_rotation) = MARA_HAND_R_SOCKET;
        let near =
            |a: [f32; 3], b: [f32; 3], e: f32| a.iter().zip(b).all(|(x, y)| (x - y).abs() < e);
        assert!(
            near(offset, want_offset, 5e-4) && near(rotation, want_rotation, 0.05),
            "offset {offset:?} rotation_degrees {rotation:?}"
        );
        let att = BoneAttachment {
            entity: "Mara.lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset,
            rotation_degrees: rotation,
            scale: 1.,
        };
        att.validate().unwrap();
        let g = HandGrasp::solve(&rig, false, HANDLE_RADIUS).unwrap();
        let bind_hand = rig.bones[g.hand].inverse_bind_matrix.inverse();
        assert!((bind_hand * att.local()).abs_diff_eq(g.socket_bind, 1e-4));
        assert!(
            g.socket_bind.y_axis.truncate().dot(Vec3::Y) > 0.9,
            "up with the arm down"
        );
        assert!(socket_attachment(&rig, "Head", HANDLE_RADIUS).is_none());
        assert!(socket_attachment(&rig, "Hand.L", HANDLE_RADIUS).is_some());
        assert!(HandGrasp::solve(&rig, false, f32::NAN).is_none());
        assert!(HandGrasp::solve(&rig, false, 0.5).is_none());
        assert!(HandGrasp::solve(&SkinnedAsset::procedural_rigged_hero(), false, 0.011).is_none());
    }

    #[test]
    fn upright_wrist_keeps_ik_position_and_follows_world_up() {
        let rig = mara();
        let g = HandGrasp::solve(&rig, false, HANDLE_RADIUS).unwrap();
        let base = pose(&rig, &track(vec![]), 0., Mat4::IDENTITY);
        let joint = |p: &[Mat4], name: &str| {
            let i = rig.bones.iter().position(|b| b.name == name).unwrap();
            p[i].transform_point3(bind_pos(&rig, i))
        };
        let shoulder = joint(&base, "UpperArm.R");
        let reach = (joint(&base, "Forearm.R") - shoulder).length()
            + (joint(&base, "Hand.R") - joint(&base, "Forearm.R")).length();
        let target = shoulder + Vec3::new(-0.2, -0.2, 0.8).normalize() * reach * 0.75;
        // A leaning actor: rig up differs from world up.
        let model = Mat4::from_rotation_translation(
            Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.5),
            Vec3::new(1., 0.85, -2.),
        );
        let world = model.transform_point3(target);
        let up_of = |p: &[Mat4]| {
            (model * p[g.hand] * g.socket_bind)
                .y_axis
                .truncate()
                .normalize()
        };
        let grasp = |upright: bool, wrist: [f32; 3]| {
            let a = track(vec![key(
                Limb::RightArm,
                0.,
                Some(world),
                Some(Grasp {
                    upright,
                    wrist,
                    ..Grasp::default()
                }),
            )]);
            pose(&rig, &a, 0., model)
        };
        let free = grasp(false, [0.; 3]);
        let upright = grasp(true, [0.; 3]);
        for p in [&free, &upright] {
            assert!(
                (joint(p, "Hand.R") - target).length() < 1e-3,
                "IK wrist position kept"
            );
        }
        assert!(up_of(&free).dot(Vec3::Y) < 0.95);
        assert!(up_of(&upright).dot(Vec3::Y) > 0.995, "{}", up_of(&upright));
        let rel = |p: &[Mat4], a: &str, b: &str| {
            let r = |n: &str| {
                let i = rig.bones.iter().position(|x| x.name == n).unwrap();
                (p[i] * rig.bones[i].inverse_bind_matrix.inverse())
                    .to_scale_rotation_translation()
                    .1
            };
            r(a).inverse() * r(b)
        };
        let turned =
            rel(&upright, "Forearm.R", "Hand.R").angle_between(rel(&free, "Forearm.R", "Hand.R"));
        assert!(
            turned > 0.2,
            "the wrist bends instead of welding the hand to the forearm"
        );
        let rolled = grasp(true, [0., 0., 20.]);
        let tilt = up_of(&rolled).angle_between(Vec3::Y).to_degrees();
        assert!((tilt - 20.).abs() < 1.5, "wrist roll {tilt}");
        let capped = up_of(&grasp(true, [0., 0., 40.]))
            .angle_between(Vec3::Y)
            .to_degrees();
        assert!(
            capped > tilt && capped < 40.,
            "roll limited by the wrist range: {capped}"
        );
        // Upside-down actor: the wrist stays within its natural range.
        let flipped = Mat4::from_rotation_x(2.6);
        let a = track(vec![key(
            Limb::RightArm,
            0.,
            None,
            Some(Grasp {
                upright: true,
                ..Grasp::default()
            }),
        )]);
        let p = pose(&rig, &a, 0., flipped);
        let axis = g.socket_local(&rig).y_axis.truncate().normalize();
        let bend = (rel(&p, "Forearm.R", "Hand.R") * axis)
            .angle_between(rel(&base, "Forearm.R", "Hand.R") * axis);
        assert!(bend <= WRIST_LIMIT + 1e-3, "{bend}");
        assert!(bend > 0.5, "the wrist still bends toward up: {bend}");
        assert!(p.iter().all(|m| m.is_finite()));
    }

    #[test]
    fn grasp_blends_with_legacy_grip_continuously_on_both_hands() {
        let rig = mara();
        for left in [false, true] {
            let g = HandGrasp::solve(&rig, left, HANDLE_RADIUS).unwrap();
            let mut legacy = key(limb(left), 0., None, None);
            legacy.grip = 0.5;
            let only_legacy = track(vec![legacy.clone()]);
            let held = Grasp {
                upright: true,
                ..Grasp::default()
            };
            let tilted = Grasp {
                wrist: [0., 30., 0.],
                ..held
            };
            let a = track(vec![
                legacy,
                key(limb(left), 1., None, Some(held)),
                key(limb(left), 2., None, Some(tilted)),
            ]);
            assert!(
                pose(&rig, &a, 0., Mat4::IDENTITY) == pose(&rig, &only_legacy, 0., Mat4::IDENTITY),
                "before the grasp starts the legacy grip is unchanged"
            );
            let sample = |t: f32| {
                let p = pose(&rig, &a, t, Mat4::IDENTITY);
                (digit_points(&p, &g.digits[1])[3], p[g.hand] * g.socket_bind)
            };
            let mut last = sample(0.);
            for i in 1..=125 {
                let t = i as f32 * 0.02;
                let now = sample(t);
                assert!((now.0 - last.0).length() < 0.006, "finger jump at {t}");
                let turn = Quat::from_mat4(&now.1).angle_between(Quat::from_mat4(&last.1));
                assert!(
                    turn < 0.05 && (now.1.w_axis - last.1.w_axis).length() < 0.006,
                    "socket jump at {t}"
                );
                last = now;
            }
            assert_eq!(sample(1.37).1, sample(1.37).1, "seek-stable");
            let end = sample(2.5).1.y_axis.truncate().normalize();
            let tilt = end.angle_between(Vec3::Y).to_degrees();
            assert!((tilt - 30.).abs() < 1.5, "left={left} pitch {tilt}");
        }
    }

    #[test]
    fn socket_attached_lantern_hangs_upright_and_moves_continuously() {
        use crate::attach::{evaluate, RigCache};
        use luro_core::{
            ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, LuroWorld, MeshComponent,
            SceneDocument, SceneMode,
        };
        let rig = mara();
        let (offset, rotation_degrees) = MARA_HAND_R_SOCKET;
        let mut doc = SceneDocument::new("Lantern", SceneMode::D3);
        let mut actor = EntityBlueprint::new("Mara");
        actor.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        let mut lantern = EntityBlueprint::new("Mara.lantern");
        lantern.mesh = Some(MeshComponent::primitive("builtin://lantern", [1.; 4]));
        doc.entities.extend([actor, lantern]);
        doc.attachments.push(BoneAttachment {
            entity: "Mara.lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset,
            rotation_degrees,
            scale: 1.,
        });
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: [0., 4.]
                .map(|time| ActorKey {
                    time,
                    position: [0.5, 0.85, -1.],
                    yaw: 30.,
                    clip: "Idle".into(),
                    speed: 1.,
                    ease: false,
                })
                .to_vec(),
        }];
        let model = track.actors[0].sample(0., Vec3::ONE).unwrap().model;
        let base = pose(&rig, &track_of(vec![]), 0., Mat4::IDENTITY);
        let at = |name: &str| {
            let i = rig.bones.iter().position(|b| b.name == name).unwrap();
            base[i].transform_point3(bind_pos(&rig, i))
        };
        let shoulder = at("UpperArm.R");
        let reach =
            (at("Forearm.R") - shoulder).length() + (at("Hand.R") - at("Forearm.R")).length();
        // A natural low carry in front of the hip.
        let hold = model
            .transform_point3(shoulder + Vec3::new(-0.1, -0.8, 0.5).normalize() * reach * 0.85);
        let mut start = key(Limb::RightArm, 0., Some(hold), None);
        start.weight = 0.;
        start.grip = 0.4;
        let upright = Grasp {
            upright: true,
            ..Grasp::default()
        };
        track.acting = vec![track_of(vec![
            start,
            key(Limb::RightArm, 1., Some(hold), Some(upright)),
            key(
                Limb::RightArm,
                3.,
                Some(hold),
                Some(Grasp {
                    wrist: [25., 0., 0.],
                    ..upright
                }),
            ),
        ])];
        doc.cinematic_track = Some(track);
        crate::movie::validate(&doc).unwrap();
        let world = LuroWorld::from_scene(&doc);
        let mut cache = RigCache::new();
        let mut last: Option<Mat4> = None;
        for i in 0..=70 {
            let t = i as f32 * 0.05;
            let m = evaluate(&world, Some(t), 0., &mut cache)["Mara.lantern"];
            let up = m.y_axis.truncate().normalize();
            if t >= 1. {
                let tr = doc.cinematic_track.as_ref().unwrap();
                let s = tr.actors[0]
                    .sample_with_crossfade(t, Vec3::ONE, 0.1)
                    .unwrap();
                let stage = Stage {
                    model: s.model,
                    locate: &nowhere,
                    motion: &|_| None,
                };
                let p = rig.acted_pose(rig.directed_local(&s), &tr.acting[0], t, &stage);
                let g = HandGrasp::solve(&rig, false, HANDLE_RADIUS).unwrap();
                let direct = (s.model * p[g.hand] * g.socket_bind)
                    .y_axis
                    .truncate()
                    .normalize();
                let sample = tr.acting[0].reach(Limb::RightArm, t).unwrap().grasp;
                assert!(
                    (up - direct).length() < 1e-3,
                    "attachment follows the drawn pose"
                );
                assert!(
                    up.dot(Vec3::Y) > 0.995,
                    "upright at {t}: {up} sample {sample:?}"
                );
                assert!(
                    (m.w_axis.truncate() - hold).length() < 0.15,
                    "in the hand at {t}"
                );
            }
            if let Some(prev) = last {
                let turn = Quat::from_mat4(&m).angle_between(Quat::from_mat4(&prev));
                assert!(
                    turn < 0.12 && (m.w_axis - prev.w_axis).length() < 0.06,
                    "continuous at {t}"
                );
            }
            last = Some(m);
        }
        let a = evaluate(&world, Some(2.2), 0., &mut cache)["Mara.lantern"];
        assert_eq!(
            a,
            evaluate(&world, Some(2.2), 9., &mut cache)["Mara.lantern"],
            "seek-stable"
        );
    }

    fn track_of(reach: Vec<ReachKey>) -> ActingTrack {
        track(reach)
    }

    #[test]
    fn rigs_without_fingers_report_grasp() {
        let a = track(vec![key(Limb::RightArm, 0., None, Some(Grasp::default()))]);
        assert!(mara().check_acting(&a).is_ok());
        let err = SkinnedAsset::procedural_rigged_hero()
            .check_acting(&a)
            .unwrap_err();
        assert!(err.contains("grasp") || err.contains("RightArm"), "{err}");
    }
}
