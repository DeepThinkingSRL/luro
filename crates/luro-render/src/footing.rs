//! Ground foot lock for directed actors (`luro_core::footing`).
//!
//! While a plant is active, the ankle is held at the world position it has in the animated
//! pose at the plant's anchor time, the sole is fitted to the ground height, and the lock is
//! eased in and out. It runs in the shared body pose (after motion layers, before manual
//! reach IK), so the renderer, attachments, storyboards and exports agree.
use crate::acting::Pose;
use crate::SkinnedAsset;
use glam::{Mat4, Quat, Vec3};
use luro_core::acting::Limb;
use luro_core::footing::{
    detect_plants_on, AutoFooting, Detection, FootFrame, LegSamples, MAX_DETECT_FRAMES,
};
use luro_core::{
    ActorSample, ActorTrack, CinematicTrack, FootingTrack, GlobalTransform, LuroWorld, Name,
    PlayerMotion, SceneDocument,
};

/// Most sole points sampled per foot.
const MAX_SOLE_POINTS: usize = 64;
/// The soft reach limit starts at this fraction of the leg length.
pub(crate) const SOFT_REACH: f32 = 0.985;
/// Hard reach limit as a fraction of the leg length (unless the clip itself is straighter).
pub(crate) const MAX_REACH: f32 = 0.995;

/// A footing track with what is needed to re-sample the actor at an anchor time.
pub(crate) struct Footing<'a> {
    pub track: &'a FootingTrack,
    pub actor: &'a ActorTrack,
    /// Clip crossfade used for this actor, in seconds.
    pub crossfade: f32,
    /// Model scale of the actor.
    pub scale: Vec3,
}

/// Adds the acting motion layers sampled at a given time to a local pose.
pub(crate) type LayerFn<'a> = dyn Fn(&mut Vec<Vec3>, &mut Vec<Quat>, f32) + 'a;

impl Footing<'_> {
    /// Applies active plants to `pose` (rig space). `layers` adds the acting motion layers of
    /// another time to a local pose, so the held position matches what is drawn at the anchor.
    ///
    /// Per active plant this costs one extra local pose sample (two during a crossfade) and
    /// one pass over the mesh vertices; at most one plant per leg is active.
    pub(crate) fn apply(
        &self,
        rig: &SkinnedAsset,
        pose: &mut Pose<'_>,
        time: f32,
        model: Mat4,
        layers: &LayerFn<'_>,
    ) {
        let to_rig = model.inverse();
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            let Some(plant) = self.track.plant(limb, time) else {
                continue;
            };
            let w = plant.weight.min(1.);
            let Some(chain) = rig.chain(limb).filter(|_| w > 1e-4) else {
                continue;
            };
            let [a, b, c] = chain;
            let sole = sole_points(rig, c);
            let Some(held) = self.ankle_at(rig, c, plant.anchor, layers) else {
                continue;
            };
            if sole.is_empty() {
                continue;
            }
            // Lowest sole point under the ankle for the animated foot orientation, which the
            // IK keeps, so the fitted sole touches the ground exactly.
            let foot = model * pose.global[c];
            let drop = sole
                .iter()
                .map(|&p| foot.transform_vector3(p).y)
                .fold(f32::MAX, f32::min);
            let ankle = model.transform_point3(pose.pos(c));
            let locked = Vec3::new(held.x, self.track.ground - drop, held.z);
            let mut target = to_rig.transform_point3(ankle.lerp(locked, w));
            let (pa, pb, pc) = (pose.pos(a), pose.pos(b), pose.pos(c));
            let length = (pb - pa).length() + (pc - pb).length();
            if !(target.is_finite() && length > 1e-4) {
                continue;
            }
            // Soft reach limit: never straighten the leg further than the clip already does
            // (or 99.5 % of its length), approaching it smoothly instead of snapping the knee.
            let hard = (MAX_REACH * length).max((pc - pa).length().min(length * 0.9999));
            let soft = SOFT_REACH * length;
            let offset = target - pa;
            let dist = offset.length();
            if dist > soft && hard > soft {
                let span = hard - soft;
                let limited = soft + span * (1. - (-(dist - soft) / span).exp());
                target = pa + offset * (limited / dist);
            }
            // Knee pole from the animated bend, so the knee keeps its side and never flips.
            let axis = (pc - pa).normalize_or_zero();
            let bend = (pb - pa) - axis * (pb - pa).dot(axis);
            let dir = bend.try_normalize().unwrap_or(Vec3::Z);
            pose.two_bone(chain, target, Some(pb + dir * length * 0.5), 1.);
        }
    }

    /// Animated world ankle position at `at`, before any footing.
    pub(crate) fn ankle_at(
        &self,
        rig: &SkinnedAsset,
        ankle: usize,
        at: f32,
        layers: &LayerFn<'_>,
    ) -> Option<Vec3> {
        let s = self
            .actor
            .sample_with_crossfade(at, self.scale, self.crossfade)
            .filter(|s| !s.clip.is_empty())?;
        let (mut t, mut r, sc) = rig.directed_local(&s);
        layers(&mut t, &mut r, at);
        let p = Pose::new(rig, (t, r, sc));
        Some(s.model.transform_point3(p.pos(ankle))).filter(|p| p.is_finite())
    }
}

/// Bind-pose (rig space) positions of the vertices bound to `foot` within 1 cm of its
/// lowest one, at most [`MAX_SOLE_POINTS`] of them.
fn sole_bind(rig: &SkinnedAsset, foot: usize) -> Vec<Vec3> {
    let verts = bound_vertices(rig, foot);
    let y = |v: usize| rig.vertices[v].base.position[1];
    let low = verts.iter().map(|&v| y(v)).fold(f32::MAX, f32::min);
    let bottom: Vec<usize> = verts.into_iter().filter(|&v| y(v) <= low + 0.01).collect();
    let step = bottom.len().div_ceil(MAX_SOLE_POINTS).max(1);
    bottom
        .iter()
        .step_by(step)
        .map(|&v| Vec3::from_array(rig.vertices[v].base.position))
        .collect()
}

/// Bottom of the foot in the foot bone's frame (see [`sole_bind`]).
pub(crate) fn sole_points(rig: &SkinnedAsset, foot: usize) -> Vec<Vec3> {
    let inverse = rig.bones[foot].inverse_bind_matrix;
    sole_bind(rig, foot)
        .into_iter()
        .map(|p| inverse.transform_point3(p))
        .collect()
}

/// Derives foot plants for `auto.target` from its posed animation.
///
/// Each sample at `auto.fps` evaluates the shared body pose once (clip crossfade, speed,
/// orientation, motion layers and acting, exactly as drawn) without this actor's foot lock,
/// and reads the ankle joint and the lowest of the cached sole vertices skinned rigidly to
/// the foot bone. The pure [`detect_plants`] then finds the contacts. Cost is bounded by
/// [`MAX_DETECT_FRAMES`] poses; it runs when a direction is previewed or saved, never per
/// drawn frame. Fails when the actor has manual plants (choose one mode), no leg chains or
/// no mesh bound to a foot.
pub fn detect_footing(
    rig: &SkinnedAsset,
    uri: &str,
    world: &LuroWorld,
    track: &CinematicTrack,
    auto: &AutoFooting,
) -> Result<Detection, String> {
    auto.validate()?;
    let name = auto.target.as_str();
    let actor = track
        .actors
        .iter()
        .find(|a| a.target == name)
        .ok_or_else(|| format!("Automatic footing target {name} must be an actor of the track"))?;
    if track.footing_for(name).is_some() {
        return Err(format!(
            "{name} already has manual footing plants; send footing or footing_auto for an actor, not both"
        ));
    }
    let duration = track.duration();
    let n = auto.frame_count(duration);
    if n > MAX_DETECT_FRAMES {
        return Err(format!(
            "Automatic footing for {name}: {n} samples exceed {MAX_DETECT_FRAMES}; lower fps"
        ));
    }
    let mut legs = Vec::new();
    for limb in [Limb::LeftLeg, Limb::RightLeg] {
        let chain = rig.chain(limb).ok_or_else(|| {
            format!(
                "{} has no connected {limb:?} bones for automatic footing of {name}",
                rig.name
            )
        })?;
        let sole = sole_bind(rig, chain[2]);
        if sole.is_empty() {
            return Err(format!(
                "{} has no mesh bound to the {limb:?} foot for footing",
                rig.name
            ));
        }
        legs.push((limb, chain, sole));
    }
    let scale = {
        let mut query = world.ecs.query::<(&Name, &GlobalTransform)>();
        let found = query
            .iter()
            .find(|(_, (n, _))| n.0 == name)
            .map(|(_, (_, g))| g.0.to_scale_rotation_translation().0);
        found.unwrap_or(Vec3::ONE)
    };
    let crossfade = track
        .acting_for(name)
        .and_then(|a| a.crossfade)
        .unwrap_or(0.10);
    // Opt-in phase-aware walking: plants are the route-timed step plan, never inferred
    // from sole heights (after grounding both soles stay near the ground).
    let stride = track
        .terrain
        .as_ref()
        .and_then(|t| t.actor(name))
        .and_then(|a| Some((a.grounded.as_ref()?, a.stride.as_ref()?)));
    if let Some((g, stride)) = stride {
        let width = crate::stride_walk::hip_width(rig, scale)
            .ok_or_else(|| format!("{} has no common pelvis for stride of {name}", rig.name))?;
        let plan = crate::stride_walk::walk_plan(actor, g, stride, scale, width);
        let footing = FootingTrack {
            target: name.into(),
            ground: auto.ground,
            plants: plan.plants(duration),
        };
        footing.validate(duration)?;
        let steps: usize = plan.holds.iter().map(|h| h.len().saturating_sub(1)).sum();
        return Ok(Detection {
            target: name.into(),
            fps: auto.fps,
            frames: n,
            height_tolerance: [0.; 2],
            speed_tolerance: [0.; 2],
            peak_acceleration: [0.; 2],
            contacts: vec![],
            warnings: vec![format!(
                "stride: {steps} steps timed from the route ({} holds, foot spacing {:.3} m); sole heights are not used for timing",
                footing.plants.len(),
                plan.width
            )],
            track: footing,
        });
    }
    // The pose is read without this actor's foot lock; manual reach keys stay in it.
    let mut bare = track.clone();
    bare.footing.retain(|f| f.target != name);
    let bare = &bare;
    let anchor = |n: &str, at: f32| crate::attach::locate(world, Some(bare), n, at);
    let grounded_support = |x: f32, z: f32| {
        track
            .terrain
            .as_ref()
            .map_or(auto.ground, |t| t.support(x, z, auto.ground).height)
    };
    let grounded = track
        .terrain
        .as_ref()
        .and_then(|t| t.actor(name))
        .and_then(|a| a.grounded.as_ref())
        .map(|g| (g, &grounded_support as &dyn Fn(f32, f32) -> f32));
    let mut clips = crate::attach::MotionClips::new();
    let mut frames: [Vec<Option<FootFrame>>; 2] = [Vec::with_capacity(n), Vec::with_capacity(n)];
    for i in 0..n {
        let t = (i as f32 / auto.fps).min(duration);
        let Some(s) = actor
            .sample_with_crossfade(t, scale, crossfade)
            .filter(|s| !s.clip.is_empty())
        else {
            frames.iter_mut().for_each(|f| f.push(None));
            continue;
        };
        let ctx = bare
            .acting_for(name)
            .map(|_| crate::attach::ActingContext {
                model: s.model,
                locate: &anchor,
                world,
            });
        let (pose, _) = crate::attach::body_pose(
            rig,
            uri,
            &mut clips,
            PlayerMotion::default(),
            Some(&s),
            (name, t, Some(bare)),
            ctx.as_ref(),
            None,
        );
        if pose.len() != rig.bones.len() {
            return Err(format!("{} could not be posed for automatic footing", rig.name));
        }
        let root = s.model.w_axis.truncate().to_array();
        // Grounded actors are measured with the same pelvis correction that is drawn.
        let lift = grounded.map_or(0., |(g, height)| {
            let w = g.weight(&actor.keys, t);
            let gap = |k: usize| {
                let (_, [_, _, c], sole) = &legs[k];
                crate::grounding::sole_gap(sole, s.model * pose[*c], height)
            };
            match (w > 0., gap(0), gap(1)) {
                (true, Some(a), Some(b)) => w * g.offset([a, b]),
                _ => 0.,
            }
        });
        for (k, (_, [_, _, c], sole)) in legs.iter().enumerate() {
            let skin = s.model * pose[*c];
            let low = sole
                .iter()
                .map(|&p| skin.transform_point3(p).y)
                .fold(f32::MAX, f32::min);
            frames[k].push(Some(FootFrame {
                ankle: (joint_world(rig, &pose, s.model, *c) + Vec3::Y * lift).to_array(),
                sole: low + lift,
                root,
            }));
        }
    }
    let bind = |i: usize| rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate();
    let samples: Vec<LegSamples> = legs
        .iter()
        .zip(frames)
        .map(|((limb, [a, b, c], _), frames)| LegSamples {
            limb: *limb,
            length: ((bind(*b) - bind(*a)).length() + (bind(*c) - bind(*b)).length())
                * scale.y.abs(),
            frames,
        })
        .collect();
    // Actors adapting to terrain are judged against the support under each ankle.
    let terrain = track
        .terrain
        .as_ref()
        .filter(|t| t.actor(name).is_some());
    let support = terrain.map(|t| move |x: f32, z: f32| t.support(x, z, auto.ground).height);
    let support = support.as_ref().map(|s| s as &dyn Fn(f32, f32) -> f32);
    match grounded {
        // A stance foot may absorb at most this share of the leg length of travel.
        Some(_) => {
            let leg = samples.iter().map(|l| l.length).fold(f32::MAX, f32::min);
            luro_core::footing::detect_grounded_plants(
                auto,
                &samples,
                duration,
                support,
                GROUNDED_REACH * leg,
            )
        }
        None => detect_plants_on(auto, &samples, duration, support),
    }
}

/// Largest horizontal distance between the actor root and a held grounded ankle, in leg
/// lengths: about the reach of the two-bone solve around a standing leg with the pelvis
/// lowered. Beyond it the body walks away from the foot and the contact is split.
const GROUNDED_REACH: f32 = 0.9;

/// [`detect_footing`] for each request against the actors of a scene's cinematic track.
pub fn detect_in_scene(
    doc: &SceneDocument,
    requests: &[AutoFooting],
) -> Result<Vec<Detection>, String> {
    if requests.len() > 64 {
        return Err("Use up to 64 automatic footing requests".into());
    }
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("Automatic footing needs a cinematic track")?;
    let world = LuroWorld::from_scene(doc);
    let mut out = Vec::with_capacity(requests.len());
    for (i, r) in requests.iter().enumerate() {
        if requests[..i].iter().any(|o| o.target == r.target) {
            return Err(format!("Automatic footing target {} is repeated", r.target));
        }
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == r.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Footing actor {} requires a skinned mesh", r.target))?;
        let uri = crate::model_uri(&world, &mesh.mesh_uri);
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(&uri)?
        };
        out.push(detect_footing(&rig, &uri, &world, track, r)?);
    }
    Ok(out)
}

impl SkinnedAsset {
    /// Fails when a planted leg has no connected thigh, shin and foot bones, or no mesh
    /// vertices bound to the foot (the sole is measured from them).
    pub fn check_footing(&self, footing: &FootingTrack) -> Result<(), String> {
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            if !footing.plants.iter().any(|p| p.limb == limb) {
                continue;
            }
            let chain = self.chain(limb).ok_or_else(|| {
                format!(
                    "{} has no connected {limb:?} bones for footing of {}",
                    self.name, footing.target
                )
            })?;
            if sole_points(self, chain[2]).is_empty() {
                return Err(format!(
                    "{} has no mesh bound to the {limb:?} foot for footing",
                    self.name
                ));
            }
        }
        Ok(())
    }

    /// Directed pose with a foot lock, for actors without an acting track.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn footed_pose(
        &self,
        sample: &ActorSample<'_>,
        footing: &Footing<'_>,
        time: f32,
    ) -> Vec<Mat4> {
        self.footed_pose_on(sample, footing, None, time)
    }

    /// [`Self::footed_pose`] with optional terrain adaptation.
    pub(crate) fn footed_pose_on(
        &self,
        sample: &ActorSample<'_>,
        footing: &Footing<'_>,
        ground: Option<&crate::ground::Ground<'_>>,
        time: f32,
    ) -> Vec<Mat4> {
        if self.bones.is_empty() {
            return Vec::new();
        }
        let mut pose = Pose::new(self, self.directed_local(sample));
        match ground {
            Some(g) => footing.adapt(self, &mut pose, time, sample.model, &|_, _, _| {}, g),
            None => footing.apply(self, &mut pose, time, sample.model, &|_, _, _| {}),
        }
        self.build_skin_matrices(&pose.t, &pose.r, &pose.s)
    }
}

/// World position of a skinned vertex for a skin pose and model matrix (measurement).
#[cfg(test)]
pub(crate) fn skin_vertex(rig: &SkinnedAsset, pose: &[Mat4], model: Mat4, v: usize) -> Vec3 {
    let sv = &rig.vertices[v];
    let mut m = Mat4::ZERO;
    let mut total = 0.;
    for k in 0..4 {
        let (w, j) = (sv.weights[k], sv.joints[k] as usize);
        if w > 0. && j < pose.len() {
            m += pose[j] * w;
            total += w;
        }
    }
    if total < 1e-4 {
        m = Mat4::IDENTITY;
    }
    model.transform_point3(m.transform_point3(Vec3::from_array(sv.base.position)))
}

/// Vertices whose strongest influence is `bone`.
pub(crate) fn bound_vertices(rig: &SkinnedAsset, bone: usize) -> Vec<usize> {
    (0..rig.vertices.len())
        .filter(|&v| {
            let sv = &rig.vertices[v];
            let mut best = 0;
            for k in 1..4 {
                if sv.weights[k] > sv.weights[best] {
                    best = k;
                }
            }
            sv.weights[best] > 0. && sv.joints[best] as usize == bone
        })
        .collect()
}

/// World position of the joint (bone origin) of `bone` for a skin pose.
pub(crate) fn joint_world(rig: &SkinnedAsset, pose: &[Mat4], model: Mat4, bone: usize) -> Vec3 {
    let bind = rig.bones[bone].inverse_bind_matrix.inverse();
    model.transform_point3((pose[bone] * bind).transform_point3(Vec3::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use luro_core::acting::Limb;
    use luro_core::footing::FootPlant;
    use luro_core::{ActingTrack, ActorKey, CinematicTrack, LuroWorld, PlayerMotion, SceneMode};

    const FPS: f32 = 24.;
    /// Contact frames of the bundled mara Walk in this repro, measured from the rendered
    /// soles before any lock: (foot 0 left / 1 right, first frame, last frame).
    const STANCES: [(usize, usize, usize); 5] = [
        (0, 10, 14),
        (0, 34, 38),
        (1, 0, 2),
        (1, 22, 26),
        (1, 46, 50),
    ];

    /// The reported repro: Walk into Idle, yaw 90, root keys 0..3 s.
    fn repro() -> ActorTrack {
        let key = |time: f32, x: f32, clip: &str| ActorKey {
            time,
            position: [x, 0.85, 0.],
            yaw: 90.,
            clip: clip.into(),
            speed: 1.,
            ease: false,
        };
        ActorTrack {
            target: "Mara".into(),
            keys: vec![
                key(0., -8.4, "Walk"),
                key(1., -7., "Walk"),
                key(2., -5.6, "Idle"),
                key(3., -5.6, "Idle"),
            ],
        }
    }

    /// Same plants as the studio guide recipe.
    fn recipe() -> FootingTrack {
        let plant = |limb, start, end| FootPlant {
            limb,
            start,
            end,
            blend: 0.06,
            anchor: None,
            weight: 1.,
        };
        FootingTrack {
            target: "Mara".into(),
            ground: 0.,
            plants: vec![
                plant(Limb::LeftLeg, 0.4166, 0.5834),
                plant(Limb::LeftLeg, 1.4166, 1.5834),
                plant(Limb::RightLeg, 0., 0.0834),
                plant(Limb::RightLeg, 0.9166, 1.0834),
                plant(Limb::RightLeg, 1.9166, 3.),
            ],
        }
    }

    fn film(footing: Option<FootingTrack>) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[1].time = 3.;
        t.cuts.clear();
        t.actors = vec![repro()];
        t.acting = vec![ActingTrack {
            target: "Mara".into(),
            crossfade: Some(0.24),
            ..Default::default()
        }];
        t.footing = footing.into_iter().collect();
        t
    }

    fn rig() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }

    /// Final drawn pose through the shared body pose, as the renderer evaluates it.
    fn frame(rig: &SkinnedAsset, track: &CinematicTrack, t: f32) -> (Vec<Mat4>, Mat4) {
        let world = LuroWorld::new("Footing", SceneMode::D3);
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

    struct Gait {
        /// Per frame and foot: ankle joint and lowest skinned sole vertex, world space.
        ankle: Vec<[Vec3; 2]>,
        sole: Vec<[Vec3; 2]>,
        /// Largest hip-to-ankle distance over the rest leg length, per foot.
        extension: [f32; 2],
        /// Smallest forward offset of the knee from the hip-ankle line, metres.
        knee_forward: [f32; 2],
    }

    fn gait(rig: &SkinnedAsset, track: &CinematicTrack) -> Gait {
        let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap();
        let legs = [
            ["Thigh.L", "Shin.L", "Foot.L"],
            ["Thigh.R", "Shin.R", "Foot.R"],
        ]
        .map(|l| l.map(idx));
        let verts = legs.map(|l| bound_vertices(rig, l[2]));
        let rest = rig.build_skin_matrices(
            &rig.bones
                .iter()
                .map(|b| b.rest_translation)
                .collect::<Vec<_>>(),
            &rig.bones
                .iter()
                .map(|b| b.rest_rotation)
                .collect::<Vec<_>>(),
            &rig.bones.iter().map(|b| b.rest_scale).collect::<Vec<_>>(),
        );
        let length = legs.map(|[a, b, c]| {
            let j = |i| joint_world(rig, &rest, Mat4::IDENTITY, i);
            (j(b) - j(a)).length() + (j(c) - j(b)).length()
        });
        let mut g = Gait {
            ankle: vec![],
            sole: vec![],
            extension: [0.; 2],
            knee_forward: [f32::MAX; 2],
        };
        for f in 0..=72 {
            let (pose, model) = frame(rig, track, f as f32 / FPS);
            let forward = model.transform_vector3(Vec3::Z).normalize();
            let mut ankle = [Vec3::ZERO; 2];
            let mut sole = [Vec3::ZERO; 2];
            for k in 0..2 {
                let [a, b, c] = legs[k].map(|i| joint_world(rig, &pose, model, i));
                ankle[k] = c;
                sole[k] = verts[k]
                    .iter()
                    .map(|&v| skin_vertex(rig, &pose, model, v))
                    .fold(Vec3::splat(f32::MAX), |m, p| if p.y < m.y { p } else { m });
                g.extension[k] = g.extension[k].max((c - a).length() / length[k]);
                let axis = (c - a).normalize();
                let off = (b - a) - axis * (b - a).dot(axis);
                g.knee_forward[k] = g.knee_forward[k].min(off.dot(forward));
            }
            g.ankle.push(ankle);
            g.sole.push(sole);
        }
        g
    }

    /// Per stance: horizontal ankle slide from the first contact frame, lowest and highest
    /// sole height over the contact frames.
    fn stances(g: &Gait) -> Vec<[f32; 3]> {
        STANCES
            .iter()
            .map(|&(k, first, last)| {
                let start = g.ankle[first][k];
                let mut m = [0f32, f32::MAX, f32::MIN];
                for f in first..=last {
                    let d = g.ankle[f][k] - start;
                    m[0] = m[0].max(Vec3::new(d.x, 0., d.z).length());
                    m[1] = m[1].min(g.sole[f][k].y);
                    m[2] = m[2].max(g.sole[f][k].y);
                }
                m
            })
            .collect()
    }

    /// Largest frame-to-frame change of ankle velocity over the whole take, per foot.
    fn pop(g: &Gait) -> [f32; 2] {
        let mut out = [0f32; 2];
        for f in 1..g.ankle.len() - 1 {
            for (k, o) in out.iter_mut().enumerate() {
                let a = g.ankle[f + 1][k] - 2. * g.ankle[f][k] + g.ankle[f - 1][k];
                *o = o.max(a.length());
            }
        }
        out
    }

    fn report(g: &Gait) -> String {
        let mut s = String::new();
        for (&(k, a, b), m) in STANCES.iter().zip(stances(g)) {
            s += &format!(
                "{} frames {a}-{b}: slide {:.4} m, sole {:.4}..{:.4} m\n",
                ["left", "right"][k],
                m[0],
                m[1],
                m[2]
            );
        }
        s += &format!(
            "pop {:?} extension {:?} knee_forward {:?}\n",
            pop(g),
            g.extension,
            g.knee_forward
        );
        s
    }

    #[test]
    fn walk_into_idle_foot_lock_removes_stance_slide() {
        let rig = rig();
        let before = gait(&rig, &film(None));
        let after = gait(&rig, &film(Some(recipe())));
        let text = format!("BEFORE\n{}AFTER\n{}", report(&before), report(&after));
        // The unlocked clip slides on every contact and sinks the sole about 2 cm.
        for m in stances(&before) {
            assert!(m[0] > 0.06 && m[1] < -0.015, "{text}");
        }
        for m in stances(&after) {
            assert!(m[0] <= 0.01, "slide {text}");
            assert!(m[1] >= -0.003 && m[2] <= 0.003, "clearance {text}");
        }
        let (pb, pa) = (pop(&before), pop(&after));
        for k in 0..2 {
            assert!(pa[k] <= pb[k] * 1.5, "no sharp plant or release {text}");
            assert!(after.extension[k] <= 0.9995, "no overextension {text}");
            assert!(
                after.knee_forward[k] > 0.005,
                "knees keep bending forward {text}"
            );
        }
    }

    use luro_core::footing::{AutoFooting, Detection};

    fn detect(
        rig: &SkinnedAsset,
        track: &CinematicTrack,
        auto: &AutoFooting,
    ) -> Result<Detection, String> {
        let world = LuroWorld::new("Footing", SceneMode::D3);
        detect_footing(rig, "builtin://mara", &world, track, auto)
    }

    /// Contacts as (foot 0 left / 1 right, first frame, last frame).
    fn frames_of(d: &Detection) -> Vec<(usize, usize, usize)> {
        d.contacts
            .iter()
            .map(|c| (usize::from(!c.limb.is_left()), c.first_frame, c.last_frame))
            .collect()
    }

    /// Per contact: horizontal ankle drift from its first frame, lowest and highest skinned
    /// sole height over its frames.
    fn measure(g: &Gait, contacts: &[(usize, usize, usize)]) -> Vec<[f32; 3]> {
        contacts
            .iter()
            .map(|&(k, first, last)| {
                let last = last.min(g.ankle.len() - 1);
                let start = g.ankle[first][k];
                let mut m = [0f32, f32::MAX, f32::MIN];
                for f in first..=last {
                    let d = g.ankle[f][k] - start;
                    m[0] = m[0].max(Vec3::new(d.x, 0., d.z).length());
                    m[1] = m[1].min(g.sole[f][k].y);
                    m[2] = m[2].max(g.sole[f][k].y);
                }
                m
            })
            .collect()
    }

    /// Per-frame uncorrected data for diagnosis: sole height and horizontal ankle speed.
    fn dump(g: &Gait) -> String {
        let mut s = String::new();
        for f in 0..g.ankle.len() {
            let v = |k: usize| {
                let (a, b) = (g.ankle[f.saturating_sub(1)][k], g.ankle[(f + 1).min(g.ankle.len() - 1)][k]);
                Vec3::new(b.x - a.x, 0., b.z - a.z).length() * FPS / 2.
            };
            s += &format!(
                "{f:2}: L sole {:+.3} v {:.2} | R sole {:+.3} v {:.2}\n",
                g.sole[f][0].y,
                v(0),
                g.sole[f][1].y,
                v(1)
            );
        }
        s
    }

    /// Shared checks for any detected take: valid, deterministic, never locks a lifted foot,
    /// removes stance drift and does not sharpen pops beyond the manual recipe's margin.
    fn locked_take(rig: &SkinnedAsset, track: &CinematicTrack) -> (Detection, String) {
        let auto = AutoFooting::new("Mara");
        let d = detect(rig, track, &auto).unwrap();
        assert_eq!(d, detect(rig, track, &auto).unwrap(), "deterministic");
        assert!(d.track.validate(track.duration()).is_ok());
        let got = frames_of(&d);
        let before = gait(rig, track);
        let mut locked = track.clone();
        locked.footing = vec![d.track.clone()];
        let after = gait(rig, &locked);
        let (mb, ma) = (measure(&before, &got), measure(&after, &got));
        let (pb, pa) = (pop(&before), pop(&after));
        let mut text = format!("{got:?}\n");
        for ((c, b), a) in got.iter().zip(&mb).zip(&ma) {
            text += &format!(
                "{c:?}: drift {:.4} -> {:.4} m, sole {:.4}..{:.4} -> {:.4}..{:.4} m\n",
                b[0], a[0], b[1], b[2], a[1], a[2]
            );
        }
        text += &format!("pop {pb:?} -> {pa:?}\nblends {:?}\n", d.contacts.iter().map(|c| (c.first_frame, c.blend)).collect::<Vec<_>>());
        let acc = |g: &Gait, f: usize, k: usize| (g.ankle[f + 1][k] - 2. * g.ankle[f][k] + g.ankle[f - 1][k]).length();
        for f in 1..before.ankle.len() - 1 {
            text += &format!(
                "{f:2}: acc L {:.3}->{:.3} R {:.3}->{:.3}\n",
                acc(&before, f, 0),
                acc(&after, f, 0),
                acc(&before, f, 1),
                acc(&after, f, 1)
            );
        }
        text += &dump(&before);
        for (&(k, a, b), m) in got.iter().zip(&mb) {
            // Lifted feet are never locked: every contact frame is low before the lock.
            assert!(m[2] <= d.height_tolerance[k] + 0.005, "lifted {k} {a}-{b}\n{text}");
        }
        for m in &ma {
            assert!(m[0] <= 0.01, "drift\n{text}");
            assert!(m[1] >= -0.003 && m[2] <= d.height_tolerance[0] + 0.005, "clearance\n{text}");
        }
        for k in 0..2 {
            assert!(pa[k] <= pb[k] * 1.5 + 1e-4, "no sharper pops\n{text}");
            assert!(after.extension[k] <= 0.9995, "no overextension\n{text}");
        }
        (d, text)
    }

    fn keys(clip: &str, points: [([f32; 3], f32, f32); 4]) -> ActorTrack {
        ActorTrack {
            target: "Mara".into(),
            keys: points
                .iter()
                .enumerate()
                .map(|(i, &(position, yaw, speed))| ActorKey {
                    time: i as f32,
                    position,
                    yaw,
                    clip: clip.into(),
                    speed,
                    ease: false,
                })
                .collect(),
        }
    }

    fn with_actor(actor: ActorTrack) -> CinematicTrack {
        let mut t = film(None);
        t.actors = vec![actor];
        t
    }

    #[test]
    fn detected_walk_into_idle_matches_measured_contacts() {
        let rig = rig();
        let plain = film(None);
        let (d, text) = locked_take(&rig, &plain);
        let got = frames_of(&d);
        let text = format!("{d:#?}\n{text}");
        // The five walk contacts plus the left foot settling into Idle (both feet stand).
        assert_eq!(got.len(), 6, "{text}");
        assert!(
            got.iter().any(|&(k, a, b)| k == 0 && (49..=52).contains(&a) && b == 72),
            "{text}"
        );
        for &(k, a, b) in &STANCES {
            let into_idle = k == 1 && a == 46;
            assert!(
                got.iter()
                    .any(|&(gk, ga, gb)| gk == k && ga == a && (gb == b || into_idle && gb >= b)),
                "{k} {a}-{b}\n{text}"
            );
        }
        // Same measured stances as the manual recipe test.
        let after = gait(&rig, &film(Some(d.track.clone())));
        for m in stances(&after) {
            assert!(m[0] <= 0.01 && m[1] >= -0.003 && m[2] <= 0.003, "{text}");
        }
        for k in 0..2 {
            assert!(after.knee_forward[k] > 0.005, "{text}");
        }
    }

    #[test]
    fn detected_walk_is_not_sharper_than_the_manual_recipe() {
        let rig = rig();
        let plain = film(None);
        let (d, _) = locked_take(&rig, &plain);
        let before = gait(&rig, &plain);
        let auto = gait(&rig, &film(Some(d.track.clone())));
        let manual = gait(&rig, &film(Some(recipe())));
        let summary = format!(
            "BEFORE\n{}AUTO\n{}MANUAL\n{}blends {:?}\n",
            report(&before),
            report(&auto),
            report(&manual),
            d.contacts.iter().map(|c| (c.first_frame, c.last_frame, c.blend, c.predicted_peak)).collect::<Vec<_>>()
        );
        let (pa, pm) = (pop(&auto), pop(&manual));
        for k in 0..2 {
            assert!(pa[k] <= pm[k] + 1e-4, "automatic blends are not sharper than the manual recipe\n{summary}");
        }
        for m in stances(&auto) {
            assert!(m[0] <= 0.01 && m[1] >= -0.003 && m[2] <= 0.003, "{summary}");
        }
    }

    #[test]
    fn detected_run_other_rig_and_turn() {
        let mara = rig();
        let x = |x: f32| [x, 0.85, 0.];
        let run = with_actor(keys(
            "Run",
            [(x(-8.4), 90., 1.), (x(-4.9), 90., 1.), (x(-1.4), 90., 1.), (x(2.1), 90., 1.)],
        ));
        let (d, text) = locked_take(&mara, &run);
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            assert!(d.contacts.iter().any(|c| c.limb == limb), "{text}");
        }
        let elias = SkinnedAsset::load_character("builtin://elias").unwrap();
        let (d, text) = locked_take(&elias, &film(None));
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            assert!(d.contacts.iter().filter(|c| c.limb == limb).count() >= 2, "{text}");
        }
        // Turning 90 degrees while slowing down.
        let turn = with_actor(keys(
            "Walk",
            [
                (x(-8.4), 90., 1.),
                (x(-7.), 90., 1.),
                ([-6.4, 0.85, 0.6], 0., 0.6),
                ([-6.4, 0.85, 1.2], 0., 0.6),
            ],
        ));
        let (d, text) = locked_take(&mara, &turn);
        assert!(d.contacts.len() >= 4, "{text}");
    }

    #[test]
    fn detected_idle_holds_both_feet_for_the_whole_take() {
        let rig = rig();
        let p = [-5.6, 0.85, 0.];
        let idle = with_actor(keys("Idle", [(p, 90., 1.); 4]));
        let (d, text) = locked_take(&rig, &idle);
        assert_eq!(frames_of(&d), vec![(0, 0, 72), (1, 0, 72)], "{text}");
        assert!(d.track.plants.iter().all(|p| p.start == 0. && p.end == 3.));
    }

    #[test]
    fn detection_rejects_invalid_input() {
        let rig = rig();
        let plain = film(None);
        let auto = AutoFooting::new("Mara");
        let hero = SkinnedAsset::procedural_rigged_hero();
        assert!(detect(&hero, &plain, &auto).unwrap_err().contains("footing"));
        assert!(detect(&rig, &plain, &AutoFooting::new("Ghost")).is_err());
        let mut fast = auto.clone();
        fast.fps = 0.;
        assert!(detect(&rig, &plain, &fast).is_err());
        // Manual plants for the same actor are an explicit conflict, not merged.
        assert!(detect(&rig, &film(Some(recipe())), &auto)
            .unwrap_err()
            .contains("manual"));
        let mut still = plain.clone();
        still.actors[0].keys.iter_mut().for_each(|k| k.clip.clear());
        assert!(detect(&rig, &still, &auto).is_err(), "no clip, no pose to read");
    }

    #[test]
    fn rigs_without_leg_chains_are_reported() {
        assert!(rig().check_footing(&recipe()).is_ok());
        let hero = SkinnedAsset::procedural_rigged_hero();
        assert!(hero
            .check_footing(&recipe())
            .unwrap_err()
            .contains("footing"));
        let mut none = recipe();
        none.plants.clear();
        assert!(hero.check_footing(&none).is_ok());
    }

    #[test]
    fn foot_lock_is_seek_stable_and_absent_by_default() {
        let rig = rig();
        let plain = film(None);
        let locked = film(Some(recipe()));
        let order = [61, 3, 47, 12, 0, 72, 25, 36, 49, 12];
        let first: Vec<_> = order
            .iter()
            .map(|&f| frame(&rig, &locked, f as f32 / FPS).0)
            .collect();
        let again: Vec<_> = order
            .iter()
            .rev()
            .map(|&f| frame(&rig, &locked, f as f32 / FPS).0)
            .collect();
        assert!(first.iter().eq(again.iter().rev()), "pure function of time");
        // Without a footing track the shared path is the existing acted pose, bit for bit.
        let acting = &plain.acting[0];
        let mut zero = recipe();
        zero.plants.iter_mut().for_each(|p| p.weight = 0.);
        let zeroed = film(Some(zero));
        for f in [0, 13, 40, 60] {
            let t = f as f32 / FPS;
            let s = plain.actors[0]
                .sample_with_crossfade(t, Vec3::ONE, 0.24)
                .unwrap();
            let locate = |_: &str, _: f32| -> Option<Mat4> { None };
            let stage = crate::acting::Stage {
                model: s.model,
                locate: &locate,
                motion: &|_| None,
            };
            let local = || rig.directed_local(&s);
            assert!(
                rig.acted_pose(local(), acting, t, &stage)
                    == rig.acted_pose_with(local(), acting, None, t, &stage)
            );
            let want = frame(&rig, &plain, t).0;
            assert!(frame(&rig, &zeroed, t).0 == want);
            // Between plants the lock is inactive.
            if f == 40 {
                assert!(frame(&rig, &locked, t).0 == want);
            }
        }
    }

    #[test]
    fn manual_reach_overrides_the_lock_and_no_acting_track_still_locks() {
        let rig = rig();
        let mut track = film(Some(recipe()));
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
        // Same lock without any acting track (default 0.10 s crossfade on both sides).
        let mut bare = film(Some(recipe()));
        bare.acting.clear();
        let locked = film(Some(recipe()));
        let s = bare.actors[0]
            .sample_with_crossfade(t, Vec3::ONE, 0.10)
            .unwrap();
        let footing = Footing {
            track: &bare.footing[0],
            actor: &bare.actors[0],
            crossfade: 0.10,
            scale: Vec3::ONE,
        };
        let a = rig.footed_pose(&s, &footing, t);
        let locate = |_: &str, _: f32| -> Option<Mat4> { None };
        let stage = crate::acting::Stage {
            model: s.model,
            locate: &locate,
            motion: &|_| None,
        };
        let empty = ActingTrack {
            target: "Mara".into(),
            ..Default::default()
        };
        let b = rig.acted_pose_with(rig.directed_local(&s), &empty, Some(&footing), t, &stage);
        assert!(a == b);
        let _ = locked;
        assert!(a != rig.directed_pose(&s));
    }
}
