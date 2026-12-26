//! Precision tripod pen grasp for acting reach keys (see `luro_core::pen::PenGrip`).
//!
//! The pen frame has its origin at the tip and `+Y` along the shaft away from the tip. For
//! each hand the solver works once in the bind pose, against the rig's own skinned vertices
//! where the mesh weights the finger bones (finger capsules otherwise):
//! 1. the index curls to a fixed precision posture and the shaft is laid against its distal
//!    pad, running from the pinch back over the web between thumb and index;
//! 2. the middle finger abducts toward the index and curls until its distal segments touch
//!    the shaft (support);
//! 3. the thumb curls and swings until its pad touches the shaft on the thumb side,
//!    opposing the index;
//! 4. ring and little fingers curl into the palm.
//!
//! At play time [`apply`] builds the wanted pen frame from the paper normal, incline, heading
//! and roll, derives the hand orientation and wrist position that put the solved pen tip on
//! the world target, and runs two-bone arm IK with the elbow pole, limiting the wrist bend
//! relative to the forearm. The result is blended with the animated arm by weight. Bones are
//! found by name, as for the cylinder grasp; no rig is hard-coded.
use crate::acting::{norm, Pose, Stage, DIGITS};
use crate::grasp::WRIST_LIMIT;
use crate::SkinnedAsset;
use glam::{EulerRot, Mat4, Quat, Vec3};
use luro_core::acting::{Anchor, ReachKey};
use luro_core::pen::PenSample;
use std::cell::RefCell;
use std::collections::HashMap;

/// Finger half thickness used when the mesh binds no vertices to a digit.
const PAD: f32 = 0.0085;
/// Wanted clearance between a touching pad and the shaft surface, in metres.
const TOUCH: f32 = 0.0004;
/// Distal phalanx length relative to the middle one when the rig has no tip bone.
const TIP_RATIO: f32 = 0.77;
/// Shaft length used for contact tests (a 14 cm pen).
const SHAFT: f32 = 0.14;
/// Index knuckle, middle and distal curl of the precision posture, radians.
const INDEX_CURL: [f32; 3] = [0.5, 0.75, 0.35];
const MIDDLE_LIMIT: [f32; 3] = [1.2, 1.5, 1.0];
/// Ring and little curl into the palm, radians.
const TUCK: [f32; 3] = [1.1, 1.4, 0.9];
const THUMB_CURL: [f32; 2] = [0.3, 0.4];
const THUMB_SWING_LIMIT: f32 = 1.4;
const ABDUCT_MAX_DEGREES: u32 = 30;
/// Shaft offsets from the index pad toward the middle finger that are tried, in degrees
/// about the distal segment.
const ULNAR_DEGREES: [f32; 5] = [10., 20., 30., 40., 50.];
/// Largest pen tip miss accepted by [`check_reach`], in metres.
pub const REACH_TOLERANCE: f32 = 0.01;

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

fn under(rig: &SkinnedAsset, mut i: usize, root: usize) -> bool {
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

/// Rotation `q` about point `p`.
fn about(p: Vec3, q: Quat) -> Mat4 {
    Mat4::from_translation(p) * Mat4::from_quat(q) * Mat4::from_translation(-p)
}

fn limit(q: Quat, max: f32) -> Quat {
    let (axis, angle) = q.to_axis_angle();
    if angle > max && axis.is_finite() {
        Quat::from_axis_angle(axis, max)
    } else {
        q
    }
}

/// Bisection between `lo` and `hi`, where `f - want` changes sign; returns the `hi` side.
fn root(mut lo: f32, mut hi: f32, f: &dyn Fn(f32) -> f32, want: f32) -> f32 {
    let below = f(lo) < want;
    for _ in 0..26 {
        let mid = (lo + hi) * 0.5;
        if (f(mid) < want) == below {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// A digit in bind space with the skinned vertices it carries.
struct Chain {
    joints: [usize; 3],
    /// Three joints and the estimated tip.
    p: [Vec3; 4],
    /// Bind global rotations of the joints.
    rot: [Quat; 3],
    /// `(segment, bind position)` of vertices whose dominant bone is in this digit.
    verts: Vec<(usize, Vec3)>,
}

impl Chain {
    /// Bind-space delta of each segment for rest-frame joint rotations `q`.
    fn deltas(&self, q: [Quat; 3]) -> [Mat4; 3] {
        let d0 = about(self.p[0], q[0]);
        let d1 = d0 * about(self.p[1], q[1]);
        [d0, d1, d1 * about(self.p[2], q[2])]
    }
    /// Surface samples of segments `from..=to` as `(point, extra radius)`.
    fn points(&self, d: &[Mat4; 3], from: usize, to: usize) -> Vec<(Vec3, f32)> {
        if self.verts.is_empty() {
            (from..=to)
                .flat_map(|k| {
                    (0..=4).map(move |s| {
                        let q = self.p[k].lerp(self.p[k + 1], s as f32 / 4.);
                        (d[k].transform_point3(q), PAD)
                    })
                })
                .collect()
        } else {
            self.verts
                .iter()
                .filter(|(k, _)| (from..=to).contains(k))
                .map(|(k, v)| (d[*k].transform_point3(*v), 0.))
                .collect()
        }
    }
    /// Flexion axis that curls the digit toward `+palm`.
    fn flex(&self, palm: Vec3) -> Option<Vec3> {
        let seg = self.p[1] - self.p[0];
        let a = seg.cross(palm).try_normalize()?;
        Some(
            if (Quat::from_axis_angle(a, 0.1) * seg).dot(palm) >= seg.dot(palm) {
                a
            } else {
                -a
            },
        )
    }
    /// Local joint rotations for rest-frame rotations `q`.
    fn targets(&self, rig: &SkinnedAsset, q: [Quat; 3]) -> [Quat; 3] {
        [0, 1, 2].map(|k| {
            let r = self.rot[k];
            (rig.bones[self.joints[k]].rest_rotation * (r.inverse() * q[k] * r)).normalize()
        })
    }
}

#[derive(Clone, Copy)]
struct Axis {
    /// Tip.
    o: Vec3,
    /// Unit shaft direction away from the tip.
    up: Vec3,
    r: f32,
}

impl Axis {
    /// Smallest clearance of `pts` from the shaft surface (negative inside).
    fn gap(&self, pts: &[(Vec3, f32)]) -> f32 {
        pts.iter()
            .map(|&(q, pad)| {
                let a = (q - self.o).dot(self.up).clamp(0., SHAFT);
                (q - (self.o + self.up * a)).length() - self.r - pad
            })
            .fold(f32::MAX, f32::min)
    }
}

/// One digit of a solved pen grasp.
#[derive(Clone)]
pub struct PenDigit {
    pub joints: [usize; 3],
    /// Local rotations of the three joints for the full grasp.
    pub targets: [Quat; 3],
}

/// A tripod pen grasp solved for one hand of a rig.
#[derive(Clone)]
pub struct HandPen {
    pub hand: usize,
    /// Pen frame in bind (rig) space: origin at the tip, `+Y` along the shaft.
    pub pen_bind: Mat4,
    /// Index, middle, ring, little and thumb.
    pub digits: Vec<PenDigit>,
    /// Bind-space direction from the wrist toward the fingers.
    pub finger: Vec3,
}

impl HandPen {
    /// Solves the grasp for a shaft `radius` (0.003 to 0.01 m) whose tip lies `tip` metres
    /// (0.01 to 0.04) beyond the index pad. `None` when the rig lacks a hand with three-joint
    /// index, middle, ring, little and thumb chains, or the values are out of range.
    pub fn solve(rig: &SkinnedAsset, left: bool, radius: f32, tip: f32) -> Option<Self> {
        if !(0.003..=0.01).contains(&radius) || !(0.01..=0.04).contains(&tip) {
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
        let mut chains = Vec::with_capacity(5);
        for d in DIGITS {
            let j = [digit(d, 1)?, digit(d, 2)?, digit(d, 3)?];
            if rig.bones[j[1]].parent != Some(j[0]) || rig.bones[j[2]].parent != Some(j[1]) {
                return None;
            }
            let p = j.map(|i| g[i].w_axis.truncate());
            chains.push(Chain {
                joints: j,
                p: [p[0], p[1], p[2], p[2] + (p[2] - p[1]) * TIP_RATIO],
                rot: j.map(|i| g[i].to_scale_rotation_translation().1),
                verts: Vec::new(),
            });
        }
        let mut palm = Vec::new();
        for v in &rig.vertices {
            let k = (0..4).max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b]))?;
            let d = v.joints[k] as usize;
            if v.weights[k] <= 0. || d >= rig.bones.len() || !under(rig, d, hand) {
                continue;
            }
            let pos = Vec3::from_array(v.base.position);
            let owner = chains.iter_mut().find_map(|c| {
                let m = (0..3).rev().find(|&m| under(rig, d, c.joints[m]))?;
                Some((c, m))
            });
            match owner {
                Some((c, m)) => c.verts.push((m, pos)),
                None => palm.push((pos, 0.)),
            }
        }
        // Hand frame: +x across the knuckles toward the index, +y toward the wrist, +z out
        // of the palm (mirrored hands flip the palm normal).
        let (index, middle, little, thumb) = (chains[0].p, chains[1].p, chains[3].p, chains[4].p);
        let down = chains[..4].iter().map(|c| c.p[3] - c.p[0]).sum::<Vec3>();
        let across = (index[0] - little[0]).try_normalize()?;
        let normal =
            (middle[1] - middle[0]).cross(thumb[0] - little[0]) * if left { 1. } else { -1. };
        let y = -(down - across * down.dot(across)).try_normalize()?;
        let z = (normal - y * normal.dot(y)).try_normalize()?;
        let x = y.cross(z);

        // 1. Index posture and the shaft laid against its distal pad.
        let ic = &chains[0];
        let iq = INDEX_CURL.map(|a| Quat::from_axis_angle(ic.flex(z).unwrap_or(x), a));
        let id = ic.deltas(iq);
        let (p2, p3) = (
            id[1].transform_point3(ic.p[2]),
            id[2].transform_point3(ic.p[3]),
        );
        let pinch = (p2 + p3) * 0.5;
        let e = (p3 - p2).try_normalize()?;
        let r2 = Quat::from_mat4(&id[2]);
        let zp = r2 * z;
        let nrm = (zp - e * zp.dot(e)).try_normalize()?;
        let xp = r2 * x;
        let xr = (xp - e * xp.dot(e) - nrm * xp.dot(nrm)).try_normalize()?;
        let u_at = |deg: f32| {
            let (sn, cs) = deg.to_radians().sin_cos();
            (nrm * cs - xr * sn).try_normalize()
        };
        let pad = ic.points(&id, 1, 2);
        let knuckle = ic.points(&id, 0, 0);
        let axis_at = |u: Vec3, off: f32, web: Vec3| {
            let l = pinch + u * off;
            let up = (web - l).try_normalize().unwrap_or(y);
            Axis {
                o: l - up * tip,
                up,
                r: radius,
            }
        };
        // 2. Middle finger: abduction toward the index and curl that reach the shaft.
        let mc = &chains[1];
        let ma = mc.flex(z)?;
        let seg = mc.p[1] - mc.p[0];
        let zs = if (Quat::from_axis_angle(z, 0.1) * seg).dot(x) >= seg.dot(x) {
            z
        } else {
            -z
        };
        let mid_q = |ab: f32, s: f32| {
            let c = [0, 1, 2].map(|k| Quat::from_axis_angle(ma, s * MIDDLE_LIMIT[k]));
            [Quat::from_axis_angle(zs, ab) * c[0], c[1], c[2]]
        };
        // For one ulnar offset: shaft against the index pad (moving its upper end over the web
        // until the palm is clear), then the grid over middle abduction and curl that gives the
        // closest touch of its distal segments without going deeper than its rest pose.
        // Returns (shaft, middle rotations, middle gap, deepest hand point).
        let place = |deg: f32| -> Option<(Axis, [Quat; 3], f32, f32)> {
            let u = u_at(deg)?;
            let mut web = (index[0] + thumb[1]) * 0.5 - z * 0.012 + x * 0.004;
            let mut axis = axis_at(u, 0., web);
            for _ in 0..16 {
                let f = |o: f32| axis_at(u, o, web).gap(&pad);
                let off = if f(0.) >= TOUCH {
                    0.
                } else if f(0.06) < TOUCH {
                    return None;
                } else {
                    root(0., 0.06, &f, TOUCH)
                };
                axis = axis_at(u, off, web);
                if axis.gap(&palm).min(axis.gap(&knuckle)) >= -0.0005 {
                    break;
                }
                web += x * 0.003;
            }
            let mgap = |q: [Quat; 3], from: usize, to: usize| {
                axis.gap(&mc.points(&mc.deltas(q), from, to))
            };
            let floor = mgap(mid_q(0., 0.), 0, 2).min(-0.001);
            let start = mid_q(0., 0.6);
            let mut best = (f32::MAX, start, mgap(start, 1, 2));
            for ab in (0..=ABDUCT_MAX_DEGREES).step_by(2) {
                let ab = (ab as f32).to_radians();
                for i in 0..=40 {
                    let q = mid_q(ab, i as f32 / 40.);
                    let d = mgap(q, 1, 2);
                    let miss = (d - TOUCH).abs();
                    if d >= -0.0005 && mgap(q, 0, 0) >= floor - 0.001 && miss + 1e-4 < best.0 {
                        best = (miss, q, d);
                    }
                }
            }
            let worst = axis
                .gap(&palm)
                .min(axis.gap(&knuckle))
                .min(mgap(best.1, 0, 2));
            Some((axis, best.1, best.2, worst))
        };
        let score =
            |c: &(Axis, [Quat; 3], f32, f32)| (c.2 - TOUCH).abs() + 4. * (-0.001 - c.3).max(0.);
        let mut chosen: Option<(Axis, [Quat; 3], f32, f32)> = None;
        for deg in ULNAR_DEGREES {
            if let Some(c) = place(deg) {
                if chosen.as_ref().is_none_or(|b| score(&c) + 1e-5 < score(b)) {
                    chosen = Some(c);
                }
            }
        }
        let (axis, mq, _, _) = chosen?;

        // 3. Thumb pad onto the shaft, opposite the index across the shaft.
        let tc = &chains[4];
        let at_pinch = axis.o + axis.up * (pinch - axis.o).dot(axis.up);
        let xa = (x - axis.up * x.dot(axis.up)).try_normalize()?;
        let za = (z - axis.up * z.dot(axis.up)).try_normalize()?;
        let (sn, cs) = 35f32.to_radians().sin_cos();
        let v = (xa * cs + za * sn).try_normalize()?;
        let thumb_q = |dd: f32| {
            let goal = at_pinch + v * (radius + dd);
            let p = tc.p;
            let curl = |k: usize, angle: f32| {
                (p[k + 1] - p[k])
                    .cross(goal - p[k])
                    .try_normalize()
                    .map_or(Quat::IDENTITY, |a| Quat::from_axis_angle(a, angle))
            };
            let (q1, q2) = (curl(1, THUMB_CURL[0]), curl(2, THUMB_CURL[1]));
            let d = tc.deltas([Quat::IDENTITY, q1, q2]);
            let pad = d[2].transform_point3(p[2].lerp(p[3], 0.6));
            let swing = match ((pad - p[0]).try_normalize(), (goal - p[0]).try_normalize()) {
                (Some(a), Some(b)) => limit(Quat::from_rotation_arc(a, b), THUMB_SWING_LIMIT),
                _ => Quat::IDENTITY,
            };
            [swing, q1, q2]
        };
        let tgap = |dd: f32| axis.gap(&tc.points(&tc.deltas(thumb_q(dd)), 1, 2));
        let dd = if tgap(-0.01) >= TOUCH {
            -0.01
        } else if tgap(0.04) < TOUCH {
            0.04
        } else {
            root(-0.01, 0.04, &tgap, TOUCH)
        };

        // 4. Ring and little curl into the palm.
        let tuck = |c: &Chain| {
            let a = c.flex(z).unwrap_or(x);
            TUCK.map(|t| Quat::from_axis_angle(a, t))
        };
        let qs = [iq, mq, tuck(&chains[2]), tuck(&chains[3]), thumb_q(dd)];
        let digits = chains
            .iter()
            .zip(qs)
            .map(|(c, q)| PenDigit {
                joints: c.joints,
                targets: c.targets(rig, q),
            })
            .collect();
        let px = (-z).cross(axis.up).try_normalize()?;
        let pz = px.cross(axis.up);
        let pen_bind = Mat4::from_cols(
            px.extend(0.),
            axis.up.extend(0.),
            pz.extend(0.),
            axis.o.extend(1.),
        );
        pen_bind.is_finite().then_some(Self {
            hand,
            pen_bind,
            digits,
            finger: -y,
        })
    }

    /// The pen frame in the hand bone frame.
    pub fn pen_local(&self, rig: &SkinnedAsset) -> Mat4 {
        rig.bones[self.hand].inverse_bind_matrix * self.pen_bind
    }
}

/// `(offset, rotation_degrees)` of the pen socket for a `BoneAttachment` on `bone`.
pub fn pen_socket_attachment(
    rig: &SkinnedAsset,
    bone: &str,
    radius: f32,
    tip: f32,
) -> Option<([f32; 3], [f32; 3])> {
    let left = match norm(bone).as_str() {
        "hand.l" | "lefthand" => true,
        "hand.r" | "righthand" => false,
        _ => return None,
    };
    let h = cached(rig, left, radius, tip)?;
    if rig.bones[h.hand].name != bone {
        return None;
    }
    let (_, r, t) = h.pen_local(rig).to_scale_rotation_translation();
    let (yaw, pitch, roll) = r.to_euler(EulerRot::YXZ);
    Some((t.to_array(), [yaw, pitch, roll].map(f32::to_degrees)))
}

type SolveKey = (String, usize, usize, u32, bool, u32, u32);

thread_local! {
    static SOLVED: RefCell<HashMap<SolveKey, Option<HandPen>>> = RefCell::new(HashMap::new());
}

/// [`HandPen::solve`], memoised per thread for a rig, hand and pen size (the solve is pure).
pub fn cached(rig: &SkinnedAsset, left: bool, radius: f32, tip: f32) -> Option<HandPen> {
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
        radius.to_bits(),
        tip.to_bits(),
    );
    SOLVED.with(|c| {
        if let Some(h) = c.borrow().get(&key) {
            return h.clone();
        }
        let h = HandPen::solve(rig, left, radius, tip);
        let mut c = c.borrow_mut();
        if c.len() > 64 {
            c.clear();
        }
        c.insert(key, h.clone());
        h
    })
}

/// Pen tip target and blending for one arm at one time, in rig space.
pub(crate) struct PenTarget {
    pub tip: Vec3,
    pub pole: Option<Vec3>,
    pub weight: f32,
    pub close: f32,
    pub thumb: f32,
}

/// Wanted pen frame in rig space: tip at `tip`, shaft from the paper normal, incline,
/// heading (toward the side of the shoulder at `shoulder`) and roll.
fn pen_frame(shoulder: Vec3, s: &PenSample, tip: Vec3, to_rig: Mat4) -> Option<Mat4> {
    let n = to_rig
        .transform_vector3(Vec3::from_array(s.paper))
        .try_normalize()?;
    let reject = |v: Vec3| (v - n * v.dot(n)).try_normalize();
    // Upper end back toward the writer; for a paper facing the writer, downward.
    let back = reject(-Vec3::Z).or_else(|| reject(-Vec3::Y))?;
    let sign = if shoulder.x < 0. { -1. } else { 1. };
    let side = reject(Vec3::X * sign).unwrap_or_else(|| back.cross(n));
    let turn = |a: f32| Quat::from_axis_angle(n, a);
    let toward = if (turn(0.1) * back).dot(side) >= back.dot(side) {
        1.
    } else {
        -1.
    };
    let heading = turn(toward * s.heading.to_radians()) * back;
    let (si, co) = s.incline.to_radians().sin_cos();
    let shaft = (n * si + heading * co).try_normalize()?;
    let x0 = n.cross(shaft).try_normalize()?;
    let inward = if shaft.cross(-n).dot(-side) >= 0. {
        1.
    } else {
        -1.
    };
    let x = Quat::from_axis_angle(shaft, inward * s.roll.to_radians()) * x0;
    let z = x.cross(shaft);
    Some(Mat4::from_cols(
        x.extend(0.),
        shaft.extend(0.),
        z.extend(0.),
        tip.extend(1.),
    ))
}

fn bind_rot(rig: &SkinnedAsset, i: usize) -> Quat {
    rig.bones[i]
        .inverse_bind_matrix
        .inverse()
        .to_scale_rotation_translation()
        .1
}

/// `want` limited to [`WRIST_LIMIT`] of finger-axis bend from the straight wrist of the
/// current forearm (forearm twist is free).
pub(crate) fn clamp_wrist(
    rig: &SkinnedAsset,
    pose: &Pose,
    hand: usize,
    finger: Vec3,
    want: Quat,
) -> Quat {
    let Some(fore) = rig.bones[hand].parent.filter(|&p| p < hand) else {
        return want;
    };
    let f = bind_rot(rig, hand).inverse() * finger;
    let base = pose.rot(fore) * bind_rot(rig, fore).inverse() * bind_rot(rig, hand);
    let (a, b) = ((base * f).normalize(), (want * f).normalize());
    let angle = a.angle_between(b);
    if !(angle > WRIST_LIMIT) {
        return want;
    }
    let arc = Quat::from_rotation_arc(a, b);
    (Quat::IDENTITY.slerp(arc, WRIST_LIMIT / angle) * arc.inverse() * want).normalize()
}

/// Poses one arm so the solved pen tip lands on `t.tip` with the wanted shaft orientation,
/// then blends the arm, wrist and fingers with the incoming pose by `t.weight`.
pub(crate) fn apply(
    pose: &mut Pose,
    rig: &SkinnedAsset,
    chain: [usize; 3],
    h: &HandPen,
    s: &PenSample,
    t: &PenTarget,
    to_rig: Mat4,
) {
    let w = t.weight.clamp(0., 1.);
    let Some(frame) = pen_frame(pose.pos(chain[0]), s, t.tip, to_rig).filter(|_| w > 1e-4) else {
        return;
    };
    let local = h.pen_local(rig);
    let (_, _, offset) = local.to_scale_rotation_translation();
    let want = (frame * local.inverse()).to_scale_rotation_translation().1;
    let mut work = Pose::new(rig, (pose.t.clone(), pose.r.clone(), pose.s.clone()));
    let close = t.close.clamp(0., 1.);
    for (n, d) in h.digits.iter().enumerate() {
        let c = if n == 4 {
            close * t.thumb.clamp(0., 1.)
        } else {
            close
        };
        for (&i, &q) in d.joints.iter().zip(&d.targets) {
            work.r[i] = work.r[i].slerp(q, c).normalize();
        }
    }
    work.refresh();
    let hand = h.hand;
    let mut rot = want;
    for pass in 0..6 {
        let scale = work.global[hand].to_scale_rotation_translation().0;
        work.two_bone(chain, t.tip - rot * (scale * offset), t.pole, 1.);
        if pass < 5 {
            rot = clamp_wrist(rig, &work, hand, h.finger, want);
        }
        work.set_rot(hand, rot);
    }
    for i in chain
        .into_iter()
        .chain(h.digits.iter().flat_map(|d| d.joints))
    {
        pose.r[i] = pose.r[i].slerp(work.r[i], w).normalize();
    }
    pose.refresh();
}

fn resolve(a: &Anchor, at: f32, locate: &dyn Fn(&str, f32) -> Option<Mat4>) -> Option<Vec3> {
    let local = Vec3::from_array(a.position);
    match &a.relative_to {
        Some(n) => {
            let (_, r, p) = locate(n, at)?.to_scale_rotation_translation();
            Some(p + r * local)
        }
        None => Some(local),
    }
}

/// Refuses pen keys whose tip the arm cannot bring within [`REACH_TOLERANCE`] of its target.
/// Each pen key is posed at its own time from the directed clip and acting reach (motion
/// layers, footing and terrain are not included in this check).
pub fn check_reach(doc: &luro_core::SceneDocument) -> Result<(), String> {
    let Some(track) = doc.cinematic_track.as_ref() else {
        return Ok(());
    };
    let pen_key = |k: &ReachKey| k.limb.is_arm() && k.grasp.is_some_and(|g| g.pen.is_some());
    if !track.acting.iter().any(|a| a.reach.iter().any(pen_key)) {
        return Ok(());
    }
    let world = luro_core::LuroWorld::from_scene(doc);
    let locate = |n: &str, at: f32| crate::attach::locate(&world, Some(track), n, at);
    for acting in &track.acting {
        if !acting.reach.iter().any(pen_key) {
            continue;
        }
        let entity = doc.entities.iter().find(|e| e.name == acting.target);
        let actor = track.actors.iter().find(|a| a.target == acting.target);
        let (Some(entity), Some(actor)) = (entity, actor) else {
            continue;
        };
        let Some(mesh) = entity.mesh.as_ref() else {
            continue;
        };
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        let crossfade = acting.crossfade.unwrap_or(0.10);
        for k in acting.reach.iter().filter(|k| pen_key(k)) {
            let Some(pen) = k.grasp.and_then(|g| g.pen) else {
                continue;
            };
            let Some(h) = cached(&rig, k.limb.is_left(), pen.radius, pen.tip) else {
                continue;
            };
            let Some(s) = actor.sample_with_crossfade(k.time, entity.transform.scale, crossfade)
            else {
                continue;
            };
            let local = if s.clip.is_empty() {
                let idle = rig.action_clip(luro_core::Action::Idle).unwrap_or(0);
                rig.sample_local_pose(idle, k.time)
            } else {
                rig.directed_local(&s)
            };
            let stage = Stage {
                model: s.model,
                locate: &locate,
                motion: &|_| None,
            };
            let p = rig.acted_pose(local, acting, k.time, &stage);
            let Some(want) = resolve(&k.target, k.time, &locate) else {
                continue;
            };
            let tip = (s.model * p[h.hand] * h.pen_bind).w_axis.truncate();
            let miss = (tip - want).length();
            if !(miss <= REACH_TOLERANCE) {
                return Err(format!(
                    "Pen tip of {} is unreachable at {:.2} s: {:.0} mm from its target (limit {:.0} mm); bring the path or the paper closer, change the incline or move the elbow pole",
                    acting.target,
                    k.time,
                    miss * 1e3,
                    REACH_TOLERANCE * 1e3
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{LocalPose, Stage};
    use crate::skeleton::SkinnedVertex;
    use glam::Vec3;
    use luro_core::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey};
    use luro_core::pen::{PenGrip, PEN_RADIUS, PEN_TIP};

    /// World height of the paper on a standing desk, metres.
    const PAPER: f32 = 1.05;
    /// Actor root (Mara stands with her feet at Y = 0).
    const ROOT: [f32; 3] = [0., 0.85, 0.];

    fn mara() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }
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
    fn model() -> Mat4 {
        Mat4::from_translation(Vec3::from_array(ROOT))
    }
    fn pose(rig: &SkinnedAsset, a: &ActingTrack, time: f32) -> Vec<Mat4> {
        let stage = Stage {
            model: model(),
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
    /// Approach above the paper, contact, three strokes, lift; keys outside fade the pen.
    fn path(left: bool) -> Vec<(f32, Vec3, bool)> {
        let sx = if left { 1. } else { -1. };
        [
            (0.0, [0.14, PAPER + 0.04, 0.30], false),
            (0.6, [0.14, PAPER + 0.04, 0.30], true),
            (1.0, [0.14, PAPER, 0.30], true),
            (1.4, [0.10, PAPER, 0.32], true),
            (1.8, [0.08, PAPER, 0.27], true),
            (2.2, [0.04, PAPER, 0.32], true),
            (2.6, [0.04, PAPER + 0.05, 0.32], true),
            (3.2, [0.04, PAPER + 0.05, 0.32], false),
        ]
        .map(|(t, p, pen)| (t, Vec3::new(sx * p[0], p[1], p[2]), pen))
        .to_vec()
    }
    fn writing(left: bool) -> ActingTrack {
        let sx = if left { 1. } else { -1. };
        let pole = Anchor {
            position: [sx * 0.45, 1.0, -0.15],
            relative_to: None,
        };
        ActingTrack {
            target: "Mara".into(),
            reach: path(left)
                .into_iter()
                .map(|(time, p, pen)| ReachKey {
                    time,
                    limb: limb(left),
                    target: Anchor {
                        position: p.to_array(),
                        relative_to: None,
                    },
                    weight: if pen { 1. } else { 0. },
                    pole: Some(pole.clone()),
                    grip: 0.,
                    plant: false,
                    grasp: pen.then(|| Grasp {
                        pen: Some(PenGrip::default()),
                        ..Grasp::default()
                    }),
                })
                .collect(),
            ..Default::default()
        }
    }
    /// The eased tip target while both neighbouring keys hold the pen.
    fn expected(a: &ActingTrack, left: bool, t: f32) -> Option<Vec3> {
        let s = a.reach(limb(left), t)?;
        let (f, g) = (s.from.grasp?.pen?, s.to.grasp?.pen?);
        let _ = (f, g);
        Some(
            Vec3::from_array(s.from.target.position)
                .lerp(Vec3::from_array(s.to.target.position), s.u),
        )
    }
    fn pen_world(p: &[Mat4], h: &HandPen) -> Mat4 {
        model() * p[h.hand] * h.pen_bind
    }
    fn skinned(p: &[Mat4], v: &SkinnedVertex) -> Vec3 {
        let b = Vec3::from_array(v.base.position);
        let (mut out, mut sum) = (Vec3::ZERO, 0.);
        for k in 0..4 {
            let w = v.weights[k];
            if w > 0. {
                out += p[v.joints[k] as usize].transform_point3(b) * w;
                sum += w;
            }
        }
        if sum > 0. {
            out / sum
        } else {
            b
        }
    }
    fn dominant(v: &SkinnedVertex) -> usize {
        let k = (0..4)
            .max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b]))
            .unwrap();
        v.joints[k] as usize
    }
    fn under(rig: &SkinnedAsset, mut i: usize, root: usize) -> bool {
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
    /// Signed distance from `q` to the shaft surface (positive outside).
    fn shaft_gap(pen: Mat4, radius: f32, q: Vec3) -> f32 {
        let o = pen.w_axis.truncate();
        let y = pen.y_axis.truncate().normalize();
        let along = (q - o).dot(y).clamp(0., 0.14);
        (q - (o + y * along)).length() - radius
    }

    #[test]
    fn mara_writes_strokes_with_the_pen_tip_on_the_paper_both_hands() {
        let rig = mara();
        let mut report = Vec::new();
        for left in [false, true] {
            let h = HandPen::solve(&rig, left, PEN_RADIUS, PEN_TIP).expect("tripod solve");
            let a = writing(left);
            let (mut path_err, mut paper_err, mut incline_err) = (0f32, 0f32, 0f32);
            let (mut turn_max, mut step_max) = (0f32, 0f32);
            let (mut turn_jerk, mut step_jerk) = (0f32, 0f32);
            let mut last: Option<Mat4> = None;
            let mut velocity: Option<(f32, Vec3)> = None;
            let mut jerk_at = 0.;
            for i in 0..=170 {
                let t = i as f32 * 0.02;
                let p = pose(&rig, &a, t);
                let pen = pen_world(&p, &h);
                let tip = pen.w_axis.truncate();
                if let Some(want) = expected(&a, left, t) {
                    path_err = path_err.max((tip - want).length());
                    let shaft = pen.y_axis.truncate().normalize();
                    let incline = shaft.dot(Vec3::Y).clamp(-1., 1.).asin().to_degrees();
                    incline_err = incline_err.max((incline - 55.).abs());
                    if (1.0..=2.2).contains(&t) {
                        paper_err = paper_err.max((tip.y - PAPER).abs());
                    }
                }
                let hand = model() * p[h.hand];
                if let Some(prev) = last {
                    let turn = Quat::from_mat4(&hand).angle_between(Quat::from_mat4(&prev));
                    turn_max = turn_max.max(turn);
                    let step = (hand.w_axis - prev.w_axis).truncate();
                    step_max = step_max.max(step.length());
                    // Pops are judged while the pen is held at full weight; the 0.6 s approach
                    // and release accelerate the whole arm by design.
                    if let Some((t0, s0)) = velocity.filter(|_| (0.64..=2.58).contains(&t)) {
                        turn_jerk = turn_jerk.max((turn - t0).abs());
                        if (step - s0).length() > step_jerk {
                            step_jerk = (step - s0).length();
                            jerk_at = t;
                        }
                    }
                    velocity = Some((turn, step));
                }
                last = Some(hand);
            }
            assert!(
                p_eq(&pose(&rig, &a, 1.37), &pose(&rig, &a, 1.37)),
                "seek-stable"
            );
            let free = ActingTrack {
                target: "Mara".into(),
                ..Default::default()
            };
            assert!(
                p_eq(&pose(&rig, &a, 3.3), &pose(&rig, &free, 3.3)),
                "after the release key the pose is the plain animation"
            );
            report.push(format!(
                "left={left}: tip path {:.2} mm, paper {:.2} mm, incline {:.2} deg, peak hand turn {:.3} rad and move {:.1} mm per 20 ms, largest step change {:.3} rad and {:.2} mm at {:.2} s",
                path_err * 1e3,
                paper_err * 1e3,
                incline_err,
                turn_max,
                step_max * 1e3,
                turn_jerk,
                step_jerk * 1e3,
                jerk_at
            ));
            assert!(
                path_err < 0.002 && paper_err < 0.002 && incline_err < 3.,
                "{report:?}"
            );
            assert!(
                turn_max < 0.2 && turn_jerk < 0.04 && step_jerk < 0.006,
                "no wrist pops: {report:?}"
            );
        }
    }

    fn p_eq(a: &[Mat4], b: &[Mat4]) -> bool {
        a == b
    }

    #[test]
    fn tripod_fingers_touch_the_shaft_without_penetration_from_skinned_vertices() {
        let rig = mara();
        for left in [false, true] {
            let h = HandPen::solve(&rig, left, PEN_RADIUS, PEN_TIP).expect("tripod solve");
            let a = writing(left);
            let p = pose(&rig, &a, 1.4);
            let pen = p[h.hand] * h.pen_bind;
            let owner = |v: &SkinnedVertex| {
                let d = dominant(v);
                h.digits.iter().position(|g| under(&rig, d, g.joints[1]))
            };
            let mut contact = [f32::MAX; 5];
            let mut closest = [Vec3::ZERO; 5];
            let mut worst = f32::MAX;
            for v in &rig.vertices {
                if !under(&rig, dominant(v), h.hand) {
                    continue;
                }
                let q = skinned(&p, v);
                let gap = shaft_gap(pen, PEN_RADIUS, q);
                worst = worst.min(gap);
                if let Some(d) = owner(v) {
                    if gap < contact[d] {
                        contact[d] = gap;
                        closest[d] = q;
                    }
                }
            }
            let mm = contact.map(|g| (g * 1e4).round() / 10.);
            for (d, name, max) in [
                (0, "index", 0.003),
                (1, "middle", 0.0045),
                (4, "thumb", 0.003),
            ] {
                assert!(
                    (-0.0015..max).contains(&contact[d]),
                    "left={left} {name} pad gap {} mm (index, middle, ring, little, thumb: {mm:?}), deepest hand vertex {} mm",
                    contact[d] * 1e3,
                    worst * 1e3
                );
            }
            assert!(
                worst > -0.0025,
                "left={left}: deepest hand vertex {} mm inside the shaft {mm:?}",
                worst * 1e3
            );
            let o = pen.w_axis.truncate();
            let y = pen.y_axis.truncate().normalize();
            let side = |q: Vec3| {
                let r = q - o;
                (r - y * r.dot(y)).normalize()
            };
            assert!(
                side(closest[0]).dot(side(closest[4])) < 0.3,
                "left={left}: thumb opposes the index"
            );
        }
    }

    #[test]
    fn pen_socket_attachment_follows_the_final_drawn_hand() {
        use crate::attach::{evaluate, RigCache};
        use luro_core::{
            ActorKey, ActorTrack, BoneAttachment, CinematicTrack, EntityBlueprint, LuroWorld,
            MeshComponent, SceneDocument, SceneMode,
        };
        let rig = mara();
        let h = HandPen::solve(&rig, false, PEN_RADIUS, PEN_TIP).unwrap();
        let (offset, rotation_degrees) =
            pen_socket_attachment(&rig, "Hand.R", PEN_RADIUS, PEN_TIP).unwrap();
        let att = BoneAttachment {
            entity: "Mara.pen".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset,
            rotation_degrees,
            scale: 1.,
        };
        assert!(att.local().abs_diff_eq(h.pen_local(&rig), 1e-4));
        assert!(pen_socket_attachment(&rig, "Head", PEN_RADIUS, PEN_TIP).is_none());
        assert!(pen_socket_attachment(&rig, "Hand.L", PEN_RADIUS, PEN_TIP).is_some());
        assert!(pen_socket_attachment(&rig, "Hand.R", 0.05, PEN_TIP).is_none());
        let mut doc = SceneDocument::new("Desk", SceneMode::D3);
        let mut actor = EntityBlueprint::new("Mara");
        actor.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        let mut pen = EntityBlueprint::new("Mara.pen");
        pen.mesh = Some(MeshComponent::primitive("builtin://lantern", [1.; 4]));
        doc.entities.extend([actor, pen]);
        doc.attachments.push(att);
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: [0., 4.]
                .map(|time| ActorKey {
                    time,
                    position: ROOT,
                    yaw: 0.,
                    clip: "Idle".into(),
                    speed: 1.,
                    ease: false,
                })
                .to_vec(),
        }];
        track.acting = vec![writing(false)];
        doc.cinematic_track = Some(track);
        crate::movie::validate(&doc).unwrap();
        let world = LuroWorld::from_scene(&doc);
        let mut cache = RigCache::new();
        for t in [1.0, 1.4, 1.9, 2.2] {
            let m = evaluate(&world, Some(t), 0., &mut cache)["Mara.pen"];
            let tip = m.w_axis.truncate();
            let want =
                expected(&doc.cinematic_track.as_ref().unwrap().acting[0], false, t).unwrap();
            assert!(
                (tip - want).length() < 0.003 && (tip.y - PAPER).abs() < 0.003,
                "attached pen tip at {t}: {tip} vs {want}"
            );
        }
        let a = evaluate(&world, Some(1.7), 0., &mut cache)["Mara.pen"];
        assert_eq!(
            a,
            evaluate(&world, Some(1.7), 5., &mut cache)["Mara.pen"],
            "seek-stable"
        );

        // A path far out of reach is refused before playback.
        let mut far = doc.clone();
        for k in &mut far.cinematic_track.as_mut().unwrap().acting[0].reach {
            k.target.position[2] += 1.5;
        }
        let err = crate::movie::validate(&far).unwrap_err();
        assert!(err.contains("unreachable"), "{err}");
    }

    #[test]
    fn rigs_without_finger_chains_report_the_pen() {
        let a = writing(false);
        assert!(mara().check_acting(&a).is_ok());
        let err = SkinnedAsset::procedural_rigged_hero()
            .check_acting(&a)
            .unwrap_err();
        assert!(err.contains("pen") || err.contains("RightArm"), "{err}");
        assert!(HandPen::solve(&mara(), false, f32::NAN, PEN_TIP).is_none());
        assert!(HandPen::solve(&mara(), false, PEN_RADIUS, 0.2).is_none());
    }
}
