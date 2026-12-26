//! Terrain adaptation of the foot lock for directed actors (`luro_core::terrain`).
//!
//! Runs inside the footing lock of the shared body pose when the cinematic track lists the
//! actor in its terrain, so the renderer, attachments, storyboards and exports agree.
//!
//! Per frame, for an actor listed in `CinematicTrack::terrain`:
//! 1. each active plant holds the animated anchor ankle X/Z (as the flat lock does) and its
//!    height is the lowest that keeps every cached sole point on or above the highest support
//!    under it, with the sole tilted by [`slope_rotation`] (heading kept) times `tilt`;
//! 2. the pelvis (common parent of the thighs) drops just enough, eased, for a locked foot
//!    to stay within 96 % of the leg length or the clip's own extension if larger, scaled by
//!    `lower`; it also shifts sideways toward the single stance foot by [`stance_share`];
//! 3. every foot keeps a soft clearance above the supports whose margin fades to zero as its
//!    plant weight reaches one, so swinging feet do not clip risers or treads;
//! 4. the leg is solved with the same soft reach limit and knee pole as the flat lock, and
//!    the planted foot is tilted onto the slope.
use crate::acting::Pose;
use crate::footing::{sole_points, Footing, LayerFn, MAX_REACH, SOFT_REACH};
use crate::SkinnedAsset;
use glam::{Mat4, Quat, Vec3};
use luro_core::acting::Limb;
use luro_core::terrain::{
    pelvis_drop, slope_rotation, soft_lift, stance_share, Terrain, TerrainActor,
};
use luro_core::stride::{Plan, Stride};
use luro_core::CinematicTrack;

/// The pelvis lowers when a locked foot is beyond this fraction of the leg length.
const PELVIS_REACH: f32 = 0.96;
/// Pelvis lowering eases in over this many metres.
const KNEE: f32 = 0.02;
/// Stride pelvis drop: half window (seconds) and taps per side of its tapered maximum.
const DROP_WINDOW: f32 = 0.25;
const DROP_TAPS: usize = 6;

/// Support surfaces and one actor's adaptation settings.
pub(crate) struct Ground<'a> {
    pub terrain: &'a Terrain,
    pub settings: &'a TerrainActor,
}

impl<'a> Ground<'a> {
    /// Adaptation for `actor`, when the track's terrain lists it.
    pub(crate) fn of(track: &'a CinematicTrack, actor: &str) -> Option<Self> {
        let terrain = track.terrain.as_ref()?;
        Some(Self {
            terrain,
            settings: terrain.actor(actor)?,
        })
    }
}

impl Footing<'_> {
    /// Foot lock on support surfaces with pelvis lowering and weight transfer (see the
    /// module docs). Costs at most one extra anchor pose per active plant, two pelvis and
    /// leg solves, and one support query per sole point and surface.
    pub(crate) fn adapt(
        &self,
        rig: &SkinnedAsset,
        pose: &mut Pose<'_>,
        time: f32,
        model: Mat4,
        layers: &LayerFn<'_>,
        ground: &Ground<'_>,
    ) {
        struct Leg {
            chain: [usize; 3],
            sole: Vec<Vec3>,
            weight: f32,
            locked: Option<(Vec3, Quat)>,
        }
        let g = ground.settings;
        let flat = self.track.ground;
        let support = |p: Vec3| ground.terrain.support(p.x, p.z, flat);
        let to_rig = model.inverse();
        let model_rot = model.to_scale_rotation_translation().1;
        let forward = model.transform_vector3(Vec3::Z);
        let heading = Vec3::new(forward.x, 0., forward.z);
        let world = |pose: &Pose<'_>, i: usize| model.transform_point3(pose.pos(i));
        // Opt-in grounded locomotion: the lower sole rests on its support (Cinema 47a).
        let grounded_w = g
            .grounded
            .as_ref()
            .map_or(0., |gr| gr.weight(&self.actor.keys, time));
        // With stride the pelvis height follows the planned feet instead (see `stride`).
        let striding = g.stride.is_some() && grounded_w > 0.;
        if let Some(grounded) = g.grounded.as_ref().filter(|_| !striding) {
            let w = grounded_w;
            let height = |x: f32, z: f32| ground.terrain.support(x, z, flat).height;
            if w > 0. {
                if let Some((h, offset)) =
                    crate::grounding::pelvis_offset(rig, pose, model, grounded, &height)
                {
                    let delta = Vec3::Y * (offset * w);
                    if delta.length_squared() > 0. && delta.is_finite() {
                        pose.translate(h, to_rig.transform_vector3(delta));
                    }
                }
            }
        }
        // Opt-in phase-aware walking: feet follow the route-timed step plan.
        if let Some((s, gr)) = g
            .stride
            .as_ref()
            .zip(g.grounded.as_ref())
            .filter(|_| grounded_w > 0.)
        {
            if let Some(width) = crate::stride_walk::hip_width(rig, self.scale) {
                let plan = crate::stride_walk::walk_plan(self.actor, gr, s, self.scale, width);
                self.stride(rig, pose, time, model, ground, (s, &plan), grounded_w);
                return;
            }
        }
        let mut legs = Vec::new();
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            let Some(chain) = rig.chain(limb) else {
                continue;
            };
            let sole = sole_points(rig, chain[2]);
            if sole.is_empty() {
                continue;
            }
            let mut leg = Leg {
                chain,
                sole,
                weight: 0.,
                locked: None,
            };
            let held = self
                .track
                .plant(limb, time)
                .filter(|p| p.weight > 1e-4)
                .and_then(|p| {
                    Some((
                        p.weight.min(1.),
                        self.ankle_at(rig, chain[2], p.anchor, layers)?,
                    ))
                });
            if let Some((w, held)) = held {
                let foot = model * pose.global[chain[2]];
                let full = slope_rotation(support(held).normal, heading);
                let tilt = Quat::IDENTITY.slerp(full, g.tilt);
                // Lowest ankle height keeping every tilted sole point on its support.
                let y = leg
                    .sole
                    .iter()
                    .map(|&p| {
                        let q = tilt * foot.transform_vector3(p);
                        support(held + q).height - q.y
                    })
                    .fold(f32::MIN, f32::max);
                if y.is_finite() {
                    leg.weight = w;
                    leg.locked = Some((Vec3::new(held.x, y, held.z), tilt));
                }
            }
            legs.push(leg);
        }
        // Pelvis: lower for reach, shift toward the stance foot.
        let hips = legs
            .first()
            .and_then(|l| rig.bones[l.chain[0]].parent)
            .filter(|&h| legs.iter().all(|l| rig.bones[l.chain[0]].parent == Some(h)));
        if let Some(h) = hips {
            let mut drop = 0f32;
            for leg in &legs {
                let Some((locked, _)) = leg.locked else {
                    continue;
                };
                let [a, b, c] = leg.chain.map(|i| world(pose, i));
                let length = (b - a).length() + (c - b).length();
                let reach = (PELVIS_REACH * length)
                    .max((c - a).length())
                    .min(MAX_REACH * length);
                drop = drop.max(pelvis_drop(a, c.lerp(locked, leg.weight), reach, KNEE));
            }
            let mut delta = Vec3::NEG_Y * (drop * g.lower);
            if let [left, right] = &legs[..] {
                let across = world(pose, left.chain[0]) - world(pose, right.chain[0]);
                let across = Vec3::new(across.x, 0., across.z);
                let share = stance_share(self.track, time, g.transfer_blend);
                delta += across * (0.5 * g.transfer * share);
            }
            if delta.length_squared() > 0. && delta.is_finite() {
                pose.translate(h, to_rig.transform_vector3(delta));
            }
        }
        let weights: Vec<f32> = legs.iter().map(|l| l.weight).collect();
        for (i, leg) in legs.iter().enumerate() {
            // Support of the other foot: a step arc never leaves both feet off the ground.
            let other = weights
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, &w)| w)
                .fold(0f32, f32::max);
            let c = leg.chain[2];
            let ankle = world(pose, c);
            let (mut target, tilt) = match leg.locked {
                Some((locked, q)) => (
                    ankle.lerp(locked, leg.weight),
                    Quat::IDENTITY.slerp(q, leg.weight),
                ),
                None => (ankle, Quat::IDENTITY),
            };
            // Grounded: the pelvis already rests the lower sole on its support, so plants
            // hold only X and Z and never pull an easing foot down onto the ground, where it
            // would slide; the clearance below still lifts any sole out of the support.
            if grounded_w > 0. {
                target.y += (ankle.y - target.y) * grounded_w;
                // An easing foot that must travel lifts on an arc (a short step) instead of
                // sliding on the support: 4 w (1 - w) times a quarter of the distance between
                // the hold and the animated foot, at most 10 cm. A foot already that high
                // (mid swing) is unchanged.
                if let Some((locked, _)) = leg.locked.filter(|_| leg.weight < 1.) {
                    let w = leg.weight;
                    let d = Vec3::new(locked.x - ankle.x, 0., locked.z - ankle.z).length();
                    let floor = locked.y
                        + 4. * w * (1. - w) * (0.25 * d).min(0.1) * grounded_w * other;
                    target.y = target.y.max(floor);
                }
            }
            // Soft clearance whose margin vanishes as the plant completes.
            let foot = model * pose.global[c];
            let clear = leg
                .sole
                .iter()
                .map(|&p| {
                    let q = tilt * foot.transform_vector3(p);
                    target.y + q.y - support(target + q).height
                })
                .fold(f32::MAX, f32::min);
            let lift = soft_lift(clear, g.clearance * (1. - leg.weight));
            target.y += lift;
            if leg.weight <= 1e-4 && lift <= 1e-6 {
                continue;
            }
            reach_leg(pose, leg.chain, to_rig.transform_point3(target));
            if leg.weight > 1e-4 {
                let delta = model_rot.inverse() * tilt * model_rot;
                let now = pose.rot(c);
                pose.set_rot(c, (delta * now).normalize());
            }
        }
    }
}

impl Footing<'_> {
    /// Feet on the step plan (see [`crate::stride_walk`]): held feet rest on the support at
    /// their planned X/Z, swinging feet follow the planned arc, every foot stays within
    /// `stride.reach` leg lengths of its hip joint horizontally (sliding toward the body
    /// rather than bending the knee down), and the pelvis lowers at most `stride.max_drop`
    /// for reach and shifts toward the single stance foot. `w` blends from the animated feet.
    #[allow(clippy::too_many_arguments)]
    fn stride(
        &self,
        rig: &SkinnedAsset,
        pose: &mut Pose<'_>,
        time: f32,
        model: Mat4,
        ground: &Ground<'_>,
        (stride, plan): (&Stride, &Plan),
        w: f32,
    ) {
        struct Target {
            chain: [usize; 3],
            sole: Vec<Vec3>,
            at: Vec3,
            tilt: Quat,
            held: f32,
            flat: f32,
            yaw: f32,
            side: usize,
            rot: Quat,
            lift: f32,
        }
        let g = ground.settings;
        let flat = self.track.ground;
        let support = |p: Vec3| ground.terrain.support(p.x, p.z, flat);
        let to_rig = model.inverse();
        let model_rot = model.to_scale_rotation_translation().1;
        let forward = model.transform_vector3(Vec3::Z);
        let heading = Vec3::new(forward.x, 0., forward.z);
        let world = |pose: &Pose<'_>, i: usize| model.transform_point3(pose.pos(i));
        let Some((hips, chains)) = crate::grounding::legs(rig) else {
            return;
        };
        let model_yaw = forward.x.atan2(forward.z);
        let bind = |i: usize| rig.bones[i].inverse_bind_matrix.inverse();
        // Pelvis base: the rig's standing hip height (bind pose) above the support under the
        // hips with the legs at the soft reach limit. It replaces the authored height and the
        // clip's vertical hip motion, so the height never follows animated sole switching.
        let scale_y = model.transform_vector3(Vec3::Y).length();
        let sole_bind = chains
            .iter()
            .flat_map(|ch| {
                let m = bind(ch[2]);
                sole_points(rig, ch[2])
                    .into_iter()
                    .map(move |p| m.transform_point3(p).y)
            })
            .fold(f32::MAX, f32::min);
        let rest_len = {
            let [a, b, c] = chains[0].map(|i| bind(i).w_axis.truncate());
            (b - a).length() + (c - b).length()
        };
        let standing =
            (bind(hips).w_axis.y - sole_bind - (1. - PELVIS_REACH) * rest_len) * scale_y;
        let hip_now = world(pose, hips);
        let base = support(hip_now).height + standing - hip_now.y;
        if base.is_finite() && sole_bind < f32::MAX {
            pose.translate(hips, to_rig.transform_vector3(Vec3::Y * (base * w)));
        }
        let mut targets = Vec::new();
        for (side, &chain) in chains.iter().enumerate() {
            let sole = sole_points(rig, chain[2]);
            let Some(state) = plan.foot(side, time).filter(|_| !sole.is_empty()) else {
                continue;
            };
            let [a, b, c] = chain.map(|i| world(pose, i));
            let length = (b - a).length() + (c - b).length();
            let mut xz = Vec3::new(state.pos[0], 0., state.pos[1]);
            let off = Vec3::new(xz.x - a.x, 0., xz.z - a.z);
            let max = stride.reach * length;
            if off.length() > max && max > 0. {
                xz = Vec3::new(a.x, 0., a.z) + off * (max / off.length());
            }
            let full = slope_rotation(support(xz).normal, heading);
            let tilt = Quat::IDENTITY.slerp(full, g.tilt * state.held);
            let rest = bind(chain[2]).to_scale_rotation_translation().1;
            let level = Quat::from_rotation_y(state.yaw - model_yaw) * rest;
            let slope = model_rot.inverse() * tilt * model_rot;
            let rot = pose
                .rot(chain[2])
                .slerp(slope * level, (state.flat * w).min(1.));
            let foot = model * Mat4::from_quat(rot);
            let y = sole
                .iter()
                .map(|&p| {
                    let q = foot.transform_vector3(p);
                    support(xz + q).height - q.y
                })
                .fold(f32::MIN, f32::max);
            if !y.is_finite() {
                continue;
            }
            let planned = Vec3::new(xz.x, y + state.lift, xz.z);
            targets.push(Target {
                chain,
                sole,
                at: c.lerp(planned, w),
                tilt: Quat::IDENTITY.slerp(tilt, w),
                held: state.held * w,
                flat: state.flat * w,
                yaw: state.yaw,
                side,
                rot,
                lift: state.lift,
            });
        }
        // Pelvis: bounded lowering for reach, shift toward the single stance foot.
        let root_at = |at: f32| {
            self.actor
                .sample(at, self.scale)
                .map(|s| s.model.w_axis.truncate())
        };
        let now = root_at(time);
        let mut drop = 0f32;
        for k in -(DROP_TAPS as i32 - 1)..=(DROP_TAPS as i32 - 1) {
            let dt = DROP_WINDOW * k as f32 / DROP_TAPS as f32;
            let taper = 1. - dt.abs() / DROP_WINDOW;
            let shift = match (root_at(time + dt), now) {
                (Some(a), Some(b)) => Vec3::new(a.x - b.x, 0., a.z - b.z),
                _ => Vec3::ZERO,
            };
            for t in &targets {
                let at = if k == 0 {
                    t.at
                } else {
                    let Some(s) = plan.foot(t.side, time + dt) else {
                        continue;
                    };
                    Vec3::new(s.pos[0], t.at.y - t.lift + s.lift, s.pos[1])
                };
                let [a, b, c] = t.chain.map(|i| world(pose, i));
                let length = (b - a).length() + (c - b).length();
                let reach = SOFT_REACH * length;
                drop = drop.max(taper * pelvis_drop(a + shift, at, reach, KNEE));
            }
        }
        // Linear up to half of max_drop, then saturating smoothly (C1) toward it.
        let k = 0.5 * stride.max_drop;
        let drop = if drop <= k {
            drop
        } else {
            k + k * ((drop - k) / k.max(1e-6)).tanh()
        };
        let mut delta = Vec3::NEG_Y * (drop * g.lower * w);
        let across = world(pose, chains[0][0]) - world(pose, chains[1][0]);
        let across = Vec3::new(across.x, 0., across.z);
        delta += across * (0.5 * g.transfer * stance_share(self.track, time, g.transfer_blend) * w);
        if delta.length_squared() > 0. && delta.is_finite() {
            pose.translate(hips, to_rig.transform_vector3(delta));
        }
        for t in &targets {
            let c = t.chain[2];
            let foot = model * Mat4::from_quat(t.rot);
            let clear = t
                .sole
                .iter()
                .map(|&p| {
                    let q = foot.transform_vector3(p);
                    t.at.y + q.y - support(t.at + q).height
                })
                .fold(f32::MAX, f32::min);
            let lift = soft_lift(clear, g.clearance * (1. - t.held));
            // Knee forward along the planned foot heading and slightly outward, so knees
            // never cross in turns whatever the clip's bend.
            let out = if t.side == 0 { 1. } else { -1. };
            // Rig space: actors face +Z and their left is +X.
            let pole = Vec3::new(0.3 * out, 0., 1.);
            let target = to_rig.transform_point3(t.at + Vec3::Y * lift);
            let animated = pose.pos(t.chain[1]) - pose.pos(t.chain[0]);
            let dir = pole.lerp(animated.normalize_or_zero(), 1. - w).normalize_or_zero();
            reach_leg_pole(pose, t.chain, target, dir);
            if t.flat > 1e-4 {
                // Level bind-pose sole turned to the planned heading, then onto the slope.
                let rest = bind(c).to_scale_rotation_translation().1;
                let level = Quat::from_rotation_y(t.yaw - model_yaw) * rest;
                let slope = model_rot.inverse() * t.tilt * model_rot;
                let now = pose.rot(c);
                pose.set_rot(c, now.slerp(slope * level, t.flat.min(1.)).normalize());
            }
        }
    }
}

/// [`reach_leg`] with an explicit knee direction `dir` (rig space) instead of the animated
/// bend; falls back to it when `dir` is zero.
fn reach_leg_pole(pose: &mut Pose<'_>, chain: [usize; 3], mut target: Vec3, dir: Vec3) {
    if dir.length_squared() < 1e-8 {
        return reach_leg(pose, chain, target);
    }
    let [a, b, c] = chain;
    let (pa, pb, pc) = (pose.pos(a), pose.pos(b), pose.pos(c));
    let length = (pb - pa).length() + (pc - pb).length();
    if !(target.is_finite() && length > 1e-4) {
        return;
    }
    let hard = (MAX_REACH * length).max((pc - pa).length().min(length * 0.9999));
    let soft = SOFT_REACH * length;
    let offset = target - pa;
    let dist = offset.length();
    if dist > soft && hard > soft {
        let span = hard - soft;
        let limited = soft + span * (1. - (-(dist - soft) / span).exp());
        target = pa + offset * (limited / dist);
    }
    let mid = 0.5 * (pa + target);
    pose.two_bone(chain, target, Some(mid + dir * length * 0.5), 1.);
}

/// Two-bone leg solve with the flat lock's soft reach limit and animated knee pole.
fn reach_leg(pose: &mut Pose<'_>, chain: [usize; 3], mut target: Vec3) {
    let [a, b, c] = chain;
    let (pa, pb, pc) = (pose.pos(a), pose.pos(b), pose.pos(c));
    let length = (pb - pa).length() + (pc - pb).length();
    if !(target.is_finite() && length > 1e-4) {
        return;
    }
    let hard = (MAX_REACH * length).max((pc - pa).length().min(length * 0.9999));
    let soft = SOFT_REACH * length;
    let offset = target - pa;
    let dist = offset.length();
    if dist > soft && hard > soft {
        let span = hard - soft;
        let limited = soft + span * (1. - (-(dist - soft) / span).exp());
        target = pa + offset * (limited / dist);
    }
    let axis = (pc - pa).normalize_or_zero();
    let bend = (pb - pa) - axis * (pb - pa).dot(axis);
    let dir = bend.try_normalize().unwrap_or(Vec3::Z);
    pose.two_bone(chain, target, Some(pb + dir * length * 0.5), 1.);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use crate::footing::{bound_vertices, detect_footing, joint_world, skin_vertex};
    use glam::Vec3;
    use luro_core::acting::Limb;
    use luro_core::footing::{AutoFooting, Detection};
    use luro_core::terrain::SupportBox;
    use luro_core::{ActingTrack, ActorKey, ActorTrack, LuroWorld, PlayerMotion, SceneMode};

    const FPS: f32 = 24.;
    const FRAMES: usize = 72;

    /// The studio guide geometry: a ramp rising 0.2 m along +X from x = -8.4 to -7.0, then
    /// two 0.1 m steps down (treads at 0.2 and 0.1 m) back to the ground at x = -6.07.
    fn surfaces() -> Vec<SupportBox> {
        let angle = (0.2f32 / 1.4).atan();
        let n = Vec3::new(-angle.sin(), angle.cos(), 0.);
        let c = Vec3::new(-7.7, 0.1, 0.) - n * 0.1;
        let tread = |name: &str, x: [f32; 2], top: f32| SupportBox {
            name: name.into(),
            center: [0.5 * (x[0] + x[1]), 0.5 * top, 0.],
            size: [x[1] - x[0], top, 1.2],
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        };
        vec![
            SupportBox {
                name: "ramp".into(),
                center: c.to_array(),
                size: [2f32.sqrt(), 0.2, 1.2],
                yaw: 0.,
                pitch: 0.,
                roll: angle.to_degrees(),
            },
            tread("upper", [-7.0, -6.53], 0.2),
            tread("lower", [-6.53, -6.07], 0.1),
        ]
    }

    fn terrain(settings: TerrainActor) -> Terrain {
        Terrain {
            surfaces: surfaces(),
            actors: vec![settings],
        }
    }

    fn keys(xs: [f32; 4], ys: [f32; 4], yaw: f32) -> ActorTrack {
        ActorTrack {
            target: "Mara".into(),
            keys: (0..4)
                .map(|i| ActorKey {
                    time: i as f32,
                    position: [xs[i], ys[i], 0.],
                    yaw,
                    clip: ["Walk", "Walk", "Idle", "Idle"][i].into(),
                    speed: 1.,
                    ease: false,
                })
                .collect(),
        }
    }
    /// Recipe path: up the ramp, then down the two steps into Idle.
    fn ascent() -> ActorTrack {
        keys([-8.4, -7., -5.6, -5.6], [0.85, 1.05, 0.85, 0.85], 90.)
    }
    /// Reverse path: up the two steps, then down the ramp into Idle.
    fn descent() -> ActorTrack {
        keys([-5.6, -7., -8.4, -8.4], [0.85, 1.05, 0.85, 0.85], -90.)
    }
    fn flat() -> ActorTrack {
        keys([-8.4, -7., -5.6, -5.6], [0.85; 4], 90.)
    }

    fn film(actor: ActorTrack, terrain: Option<Terrain>) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[1].time = 3.;
        t.cuts.clear();
        t.actors = vec![actor];
        t.acting = vec![ActingTrack {
            target: "Mara".into(),
            crossfade: Some(0.24),
            ..Default::default()
        }];
        t.terrain = terrain;
        t
    }

    fn rig() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }

    fn frame(rig: &SkinnedAsset, track: &CinematicTrack, t: f32) -> (Vec<Mat4>, Mat4) {
        let world = LuroWorld::new("Ground", SceneMode::D3);
        let sample = track.actors[0]
            .sample_with_crossfade(t, Vec3::ONE, 0.24)
            .unwrap();
        let locate = |_: &str, _: f32| -> Option<Mat4> { None };
        let ctx = ActingContext {
            model: sample.model,
            locate: &locate,
            world: &world,
        };
        let (pose, _) = body_pose(
            rig,
            "builtin://mara",
            &mut MotionClips::new(),
            PlayerMotion::default(),
            Some(&sample),
            ("Mara", t, Some(track)),
            Some(&ctx),
            None,
        );
        (pose, sample.model)
    }

    /// Detects plants (on the terrain when the track has one) and stores them.
    fn detected(rig: &SkinnedAsset, track: &CinematicTrack) -> (CinematicTrack, Detection) {
        let world = LuroWorld::new("Ground", SceneMode::D3);
        let auto = AutoFooting::new("Mara");
        let d = detect_footing(rig, "builtin://mara", &world, track, &auto).unwrap();
        let mut t = track.clone();
        t.footing = vec![d.track.clone()];
        (t, d)
    }

    /// Per-frame measurements of a take, world space.
    struct Take {
        ankle: Vec<[Vec3; 2]>,
        /// Lowest foot vertex height above the support under it (negative: penetration).
        clearance: Vec<[f32; 2]>,
        /// Sole heel-to-toe pitch minus surface pitch along the heading, degrees.
        pitch: Vec<[f32; 2]>,
        hips: Vec<Vec3>,
        extension: [f32; 2],
    }

    fn take(rig: &SkinnedAsset, track: &CinematicTrack) -> Take {
        let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap();
        let legs = [
            ["Thigh.L", "Shin.L", "Foot.L"],
            ["Thigh.R", "Shin.R", "Foot.R"],
        ]
        .map(|l| l.map(idx));
        let hips = rig.bones[legs[0][0]].parent.unwrap();
        let verts = legs.map(|l| bound_vertices(rig, l[2]));
        let y = |v: usize| rig.vertices[v].base.position[1];
        let soles = verts.clone().map(|vs| {
            let low = vs.iter().map(|&v| y(v)).fold(f32::MAX, f32::min);
            vs.into_iter()
                .filter(|&v| y(v) <= low + 0.01)
                .collect::<Vec<_>>()
        });
        let bind = |i: usize| rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate();
        let length =
            legs.map(|[a, b, c]| (bind(b) - bind(a)).length() + (bind(c) - bind(b)).length());
        let sup = |p: Vec3| match &track.terrain {
            Some(t) => t.support(p.x, p.z, 0.),
            None => luro_core::terrain::Terrain::default().support(p.x, p.z, 0.),
        };
        let mut out = Take {
            ankle: vec![],
            clearance: vec![],
            pitch: vec![],
            hips: vec![],
            extension: [0.; 2],
        };
        for f in 0..=FRAMES {
            let (pose, model) = frame(rig, track, f as f32 / FPS);
            let fw = model.transform_vector3(Vec3::Z);
            let heading = Vec3::new(fw.x, 0., fw.z).normalize();
            let (mut ankle, mut clear, mut pitch) = ([Vec3::ZERO; 2], [0f32; 2], [0f32; 2]);
            for k in 0..2 {
                let [a, _, c] = legs[k].map(|i| joint_world(rig, &pose, model, i));
                ankle[k] = c;
                out.extension[k] = out.extension[k].max((c - a).length() / length[k]);
                clear[k] = verts[k]
                    .iter()
                    .map(|&v| {
                        let p = skin_vertex(rig, &pose, model, v);
                        p.y - sup(p).height
                    })
                    .fold(f32::MAX, f32::min);
                let pts: Vec<Vec3> = soles[k]
                    .iter()
                    .map(|&v| skin_vertex(rig, &pose, model, v))
                    .collect();
                let along = |p: &Vec3| p.dot(heading);
                let back = pts
                    .iter()
                    .copied()
                    .reduce(|m, p| if along(&p) < along(&m) { p } else { m })
                    .unwrap();
                let front = pts
                    .iter()
                    .copied()
                    .reduce(|m, p| if along(&p) > along(&m) { p } else { m })
                    .unwrap();
                let foot = (front.y - back.y).atan2(along(&front) - along(&back));
                let n = sup(c).normal;
                let surface = (-n.dot(heading) / n.y).atan();
                pitch[k] = (foot - surface).to_degrees();
            }
            out.ankle.push(ankle);
            out.clearance.push(clear);
            out.pitch.push(pitch);
            out.hips.push(joint_world(rig, &pose, model, hips));
        }
        out
    }

    fn pop(series: impl Iterator<Item = Vec3>) -> f32 {
        let v: Vec<Vec3> = series.collect();
        v.windows(3)
            .map(|w| (w[2] - 2. * w[1] + w[0]).length())
            .fold(0., f32::max)
    }

    /// Fully locked frames of each detected contact: (foot, first, last).
    fn contacts(d: &Detection) -> Vec<(usize, usize, usize)> {
        d.contacts
            .iter()
            .map(|c| {
                (
                    usize::from(!c.limb.is_left()),
                    c.first_frame,
                    c.last_frame.min(FRAMES),
                )
            })
            .collect()
    }

    /// Contact metrics: worst clearance range, pitch error and horizontal ankle drift.
    fn contact_report(t: &Take, list: &[(usize, usize, usize)]) -> (String, [f32; 4]) {
        let mut s = String::new();
        let mut worst = [f32::MAX, f32::MIN, 0f32, 0f32];
        for &(k, a, b) in list {
            let mut m = [f32::MAX, f32::MIN, 0f32, 0f32];
            for f in a..=b {
                m[0] = m[0].min(t.clearance[f][k]);
                m[1] = m[1].max(t.clearance[f][k]);
                m[2] = m[2].max(t.pitch[f][k].abs());
                let d = t.ankle[f][k] - t.ankle[a][k];
                m[3] = m[3].max(Vec3::new(d.x, 0., d.z).length());
            }
            s += &format!(
                "{} {a}-{b}: clearance {:+.4}..{:+.4} m, pitch err {:.2} deg, drift {:.4} m\n",
                ["L", "R"][k],
                m[0],
                m[1],
                m[2],
                m[3]
            );
            worst = [
                worst[0].min(m[0]),
                worst[1].max(m[1]),
                worst[2].max(m[2]),
                worst[3].max(m[3]),
            ];
        }
        (s, worst)
    }

    fn summary(name: &str, t: &Take, d: &Detection) -> String {
        let (s, _) = contact_report(t, &contacts(d));
        let swing = t
            .clearance
            .iter()
            .flat_map(|c| c.iter().copied())
            .fold(f32::MAX, f32::min);
        format!(
            "{name}: contacts {:?}\n{s}min clearance all frames {swing:+.4} m, ankle pop {:.4}/{:.4}, hips pop {:.4} m/frame^2, extension {:?}\n",
            contacts(d),
            pop(t.ankle.iter().map(|a| a[0])),
            pop(t.ankle.iter().map(|a| a[1])),
            pop(t.hips.iter().copied()),
            t.extension
        )
    }

    #[test]
    fn ramp_and_steps_fit_soles_without_clipping_or_pops() {
        let rig = rig();
        let (flat_track, flat_d) = detected(&rig, &film(flat(), None));
        let flat_take = take(&rig, &flat_track);
        let mut text = summary("FLAT", &flat_take, &flat_d);
        let flat_pop = [0, 1].map(|k| pop(flat_take.ankle.iter().map(|a| a[k])));
        let flat_hips = pop(flat_take.hips.iter().copied());
        let flat_pitch = contact_report(&flat_take, &contacts(&flat_d)).1[2];
        for (name, path) in [("ASCENT", ascent()), ("DESCENT", descent())] {
            let plain = film(path.clone(), Some(terrain(TerrainActor::new("Mara"))));
            let (track, d) = detected(&rig, &plain);
            let t = take(&rig, &track);
            // Same plants without terrain adaptation, for the pelvis comparison.
            let mut unadapted = track.clone();
            unadapted.terrain = None;
            let u = take(&rig, &unadapted);
            let shift = t
                .hips
                .iter()
                .zip(&u.hips)
                .map(|(a, b)| *a - *b)
                .fold([0f32; 2], |m, d| [m[0].max(-d.y), m[1].max(d.z.abs())]);
            text += &summary(name, &t, &d);
            text += &format!(
                "{name} pelvis vs unadapted: lowest {:.4} m, lateral {:.4} m\n",
                shift[0], shift[1]
            );
            let list = contacts(&d);
            let (_, w) = contact_report(&t, &list);
            assert!(list.len() >= 4, "{text}");
            for limb in [Limb::LeftLeg, Limb::RightLeg] {
                assert!(d.contacts.iter().any(|c| c.limb == limb), "{text}");
            }
            assert!(
                w[0] >= -0.004 && w[1] <= 0.02,
                "sole on the support\n{text}"
            );
            assert!(w[2] <= flat_pitch + 1.5, "sole follows the slope\n{text}");
            assert!(w[3] <= 0.01, "ankle drift\n{text}");
            let swing = t
                .clearance
                .iter()
                .flat_map(|c| c.iter().copied())
                .fold(f32::MAX, f32::min);
            assert!(swing >= -0.006, "no swing clipping\n{text}");
            for k in 0..2 {
                let p = pop(t.ankle.iter().map(|a| a[k]));
                assert!(p <= 1.5 * flat_pop[k] + 2e-3, "no snapping\n{text}");
                assert!(t.extension[k] <= 0.9995, "no overextension\n{text}");
            }
            assert!(
                pop(t.hips.iter().copied()) <= 1.5 * flat_hips + 2e-3,
                "smooth pelvis\n{text}"
            );
            assert!(
                shift[1] > 0.005,
                "load moves toward the stance foot\n{text}"
            );
        }
    }

    #[test]
    fn terrain_is_opt_in_and_seek_stable() {
        let rig = rig();
        let (plain, _) = detected(&rig, &film(ascent(), None));
        let times = [0., 0.3, 0.55, 1.2, 1.47, 2.1, 2.9];
        let poses = |t: &CinematicTrack| times.map(|s| frame(&rig, t, s).0);
        let want = poses(&plain);
        let mut none = plain.clone();
        none.terrain = Some(Terrain {
            surfaces: surfaces(),
            actors: vec![],
        });
        assert!(poses(&none) == want, "no terrain actor");
        none.terrain = Some(terrain(TerrainActor::new("Elias")));
        assert!(poses(&none) == want, "another actor");
        let on = Some(terrain(TerrainActor::new("Mara")));
        let (adapted, _) = detected(&rig, &film(ascent(), on));
        let order = [61, 3, 47, 12, 0, 72, 25, 36, 49, 12];
        let at = |f: &usize| frame(&rig, &adapted, *f as f32 / FPS).0;
        let first: Vec<_> = order.iter().map(at).collect();
        let again: Vec<_> = order.iter().rev().map(at).collect();
        assert!(first.iter().eq(again.iter().rev()), "pure function of time");
        assert!(poses(&adapted) != want);
    }

    #[test]
    fn manual_reach_overrides_the_adapted_lock() {
        let rig = rig();
        let on = Some(terrain(TerrainActor::new("Mara")));
        let (mut track, _) = detected(&rig, &film(ascent(), on));
        let t = 24. / FPS;
        let foot = rig.bones.iter().position(|b| b.name == "Foot.R").unwrap();
        let (pose, model) = frame(&rig, &track, t);
        let target = joint_world(&rig, &pose, model, foot) + Vec3::new(0.12, 0.2, 0.05);
        track.acting[0].reach.push(luro_core::acting::ReachKey {
            time: 0.,
            limb: Limb::RightLeg,
            target: luro_core::acting::Anchor {
                position: target.to_array(),
                relative_to: None,
            },
            weight: 1.,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: None,
        });
        let (pose, model) = frame(&rig, &track, t);
        assert!((joint_world(&rig, &pose, model, foot) - target).length() < 2e-3);
    }

    fn ramp_pitch(rig: &SkinnedAsset, tilt: f32) -> f32 {
        let mut s = TerrainActor::new("Mara");
        s.tilt = tilt;
        let (track, d) = detected(rig, &film(ascent(), Some(terrain(s))));
        let t = take(rig, &track);
        let ramp: Vec<_> = contacts(&d)
            .into_iter()
            .filter(|c| c.0 == 0 && c.1 < 20)
            .collect();
        contact_report(&t, &ramp).1[2]
    }

    #[test]
    fn sole_tilt_aligns_with_the_ramp() {
        let rig = rig();
        let (aligned, level) = (ramp_pitch(&rig, 1.), ramp_pitch(&rig, 0.));
        assert!(aligned + 3. < level, "aligned {aligned} level {level}");
    }
}
