//! Bone attachments: scene entities that follow a bone of a skinned actor.
//!
//! The renderer and this module compute an actor's body pose with the same function,
//! [`body_pose`]: directed clip with crossfade (or player state, or idle loop), then, while a
//! cinematic cursor is set, retargeted motion layers, acting IK, grip and gaze, speech
//! performance, face shapes and secondary motion. Attachments therefore follow the final
//! drawn bone in game play, editor playback, storyboards and video exports, and no stage is
//! applied twice.
use crate::morph::FaceMorphs;
use crate::skeleton::AnimationClip;
use crate::SkinnedAsset;
use glam::Mat4;
use luro_core::acting::MotionKey;
use luro_core::{
    ActorSample, BoneAttachment, CinematicTrack, GlobalTransform, LuroWorld, MeshComponent, Name,
    PlayerMotion, SceneMode, Tag,
};
use std::collections::HashMap;

/// Rigs loaded for attachment evaluation, keyed by resolved model URI.
pub type RigCache = HashMap<String, Result<SkinnedAsset, String>>;

/// Retargeted acting motions keyed by rig, resolved source, clip and bone map.
pub type MotionClips = HashMap<String, Result<AnimationClip, String>>;

/// Scene access for one acting actor during a frame.
pub struct ActingContext<'a> {
    /// The actor's drawn model matrix (rig space to world).
    pub model: Mat4,
    /// World matrix of a named actor or entity at a timeline time.
    pub locate: &'a dyn Fn(&str, f32) -> Option<Mat4>,
    pub world: &'a LuroWorld,
}

/// Final skinning pose of an actor and its facial morph weights, in drawing order.
///
/// `performance` is (actor name, timeline time, cinematic track while the cursor is set).
/// `pose_override` is the editor's clip preview; it disables acting and secondary motion.
#[allow(clippy::too_many_arguments)]
pub(crate) fn body_pose(
    rig: &SkinnedAsset,
    uri: &str,
    clips: &mut MotionClips,
    mut motion: PlayerMotion,
    sample: Option<&ActorSample<'_>>,
    performance: (&str, f32, Option<&CinematicTrack>),
    acting_ctx: Option<&ActingContext<'_>>,
    pose_override: Option<(usize, f32)>,
) -> (Vec<Mat4>, FaceMorphs) {
    if pose_override.is_some() {
        motion.preview = pose_override;
    }
    let acting = performance
        .2
        .and_then(|t| t.acting_for(performance.0))
        .zip(acting_ctx)
        .filter(|_| pose_override.is_none());
    // Optional ground foot lock for a directed actor of the cinematic track.
    let footing = performance
        .2
        .filter(|_| pose_override.is_none())
        .and_then(|track| {
            let feet = track.footing_for(performance.0)?;
            let actor = track.actors.iter().find(|a| a.target == performance.0)?;
            let s = sample.filter(|s| !s.clip.is_empty())?;
            Some(crate::footing::Footing {
                track: feet,
                actor,
                crossfade: track
                    .acting_for(performance.0)
                    .and_then(|a| a.crossfade)
                    .unwrap_or(0.10),
                scale: s.model.to_scale_rotation_translation().0,
            })
        });
    // Optional terrain adaptation of that foot lock.
    let ground = performance
        .2
        .filter(|_| footing.is_some())
        .and_then(|t| crate::ground::Ground::of(t, performance.0));
    let mut morphs = FaceMorphs::default();
    let mut pose = if let Some((a, ctx)) = acting {
        let key = |m: &MotionKey| {
            format!(
                "{uri}\u{1f}{}\u{1f}{}\u{1f}{:?}",
                crate::motion_uri(ctx.world, &m.source),
                m.clip,
                m.bones
            )
        };
        for m in &a.motions {
            clips.entry(key(m)).or_insert_with(|| {
                crate::mocap::load_clip(
                    &crate::motion_uri(ctx.world, &m.source),
                    &m.clip,
                    rig,
                    &m.bones,
                )
            });
        }
        let clips = &*clips;
        let motion_clip = |m: &MotionKey| clips.get(&key(m)).and_then(|c| c.as_ref().ok());
        let local = match sample.filter(|s| !s.clip.is_empty()) {
            Some(s) => rig.directed_local(s),
            None => rig.sample_local_pose(
                rig.action_clip(luro_core::Action::Idle).unwrap_or(0),
                performance.1,
            ),
        };
        let stage = crate::acting::Stage {
            model: ctx.model,
            locate: ctx.locate,
            motion: &motion_clip,
        };
        // Optional presence layer of this actor (breathing, beats, looks).
        let presence = performance.2.and_then(|t| t.presence_for(performance.0));
        let mut pose = rig.acted_pose_full(
            local,
            a,
            footing.as_ref(),
            ground.as_ref(),
            presence,
            performance.1,
            &stage,
        );
        // Imported visemes replace phone-driven lip sync for this actor.
        let speech = if a.visemes.is_empty() {
            performance.2
        } else {
            None
        };
        rig.perform(&mut pose, speech, performance.0, performance.1);
        let facial = performance.2.and_then(|t| t.facial_for(performance.0));
        morphs = match (facial, presence) {
            (layer, Some(p)) => rig.act_presence_face(&mut pose, a, layer, p, performance.1),
            (Some(layer), None) => rig.act_facial(&mut pose, a, layer, performance.1),
            (None, None) => rig.act_face(&mut pose, a, performance.1),
        };
        pose
    } else {
        let mut pose = match (sample.filter(|s| !s.clip.is_empty()), &footing) {
            (Some(s), Some(f)) => rig.footed_pose_on(s, f, ground.as_ref(), performance.1),
            (Some(s), None) => rig.directed_pose(s),
            (None, _) => rig.player_pose(motion),
        };
        rig.perform(&mut pose, performance.2, performance.0, performance.1);
        pose
    };
    // Optional secondary motion runs last so chains follow the acted body.
    if let Some(track) = performance.2.filter(|_| pose_override.is_none()) {
        if let Some(secondary) = track.secondary_for(performance.0) {
            let actor = track.actors.iter().find(|a| a.target == performance.0);
            rig.apply_secondary(&mut pose, secondary, actor, performance.1);
        }
        // Optional constrained strands follow the final body, including secondary motion.
        if let Some(strands) = track.strands_for(performance.0) {
            let actor = track.actors.iter().find(|a| a.target == performance.0);
            rig.apply_strands(&mut pose, strands, actor, performance.1);
        }
    }
    (pose, morphs)
}

/// Whether the cinematic track poses the rig of `actor` from its `sample`: a sample with a
/// clip, or a clip-less sample of an actor that opted into a presence layer (with the acting
/// track presence requires). The clip-less body then starts from the rig's Idle clip, or its
/// first clip when it has none named Idle, exactly as [`body_pose`] samples it. Without
/// presence a clip-less sample keeps the legacy static draw of non-bundled meshes.
pub(crate) fn directed(
    sample: Option<&luro_core::ActorSample<'_>>,
    track: Option<&CinematicTrack>,
    actor: &str,
) -> bool {
    sample.is_some_and(|s| {
        !s.clip.is_empty()
            || track.is_some_and(|t| {
                t.presence_for(actor).is_some() && t.acting_for(actor).is_some()
            })
    })
}

/// World matrix of a named actor or entity at timeline time `at`, as acting anchors see it:
/// its directed root while the track moves it, otherwise its scene transform.
pub(crate) fn locate(
    world: &LuroWorld,
    track: Option<&CinematicTrack>,
    name: &str,
    at: f32,
) -> Option<Mat4> {
    let mut query = world.ecs.query::<(&Name, &GlobalTransform)>();
    let global = query
        .iter()
        .find(|(_, (n, _))| n.0 == name)
        .map(|(_, (_, g))| g.0)?;
    let actor = track.and_then(|t| t.actors.iter().find(|a| a.target == name));
    Some(
        actor
            .and_then(|a| a.sample(at, global.to_scale_rotation_translation().0))
            .map_or(global, |s| s.model),
    )
}

/// Model-space transform of `bone` for a skin pose, or the bind pose when `pose` is `None`.
pub fn bone_world(rig: &SkinnedAsset, pose: Option<&[Mat4]>, bone: &str) -> Option<Mat4> {
    let i = rig.bones.iter().position(|b| b.name == bone)?;
    // Skin matrices are `global * inverse_bind`; undo the inverse bind to get the bone.
    let bind = rig.bones[i].inverse_bind_matrix.inverse();
    Some(match pose {
        Some(p) => *p.get(i)? * bind,
        None => bind,
    })
}

fn load<'a>(cache: &'a mut RigCache, uri: &str) -> Option<&'a SkinnedAsset> {
    cache
        .entry(uri.to_string())
        .or_insert_with(|| {
            if uri == "builtin://hero" {
                Ok(SkinnedAsset::procedural_rigged_hero())
            } else {
                SkinnedAsset::load_character(uri)
            }
        })
        .as_ref()
        .ok()
}

/// Check that the actor rig has the attachment bone.
pub fn check(rig: &SkinnedAsset, attachment: &BoneAttachment) -> Result<(), String> {
    attachment.validate()?;
    if rig.bones.iter().any(|b| b.name == attachment.bone) {
        Ok(())
    } else {
        Err(format!(
            "{} has no bone {}",
            attachment.actor, attachment.bone
        ))
    }
}

/// World transforms of every attached entity, by entity name, at the current frame.
pub fn evaluate(
    world: &LuroWorld,
    cursor: Option<f32>,
    elapsed: f32,
    cache: &mut RigCache,
) -> HashMap<String, Mat4> {
    evaluate_with(world, cursor, elapsed, cache, &mut MotionClips::new(), None)
}

/// Like [`evaluate`], sharing the renderer's motion cache and clip preview so attachments
/// follow exactly the pose that is drawn.
pub fn evaluate_with(
    world: &LuroWorld,
    cursor: Option<f32>,
    elapsed: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
    pose_override: Option<(usize, f32)>,
) -> HashMap<String, Mat4> {
    let mut out = HashMap::new();
    if world.attachments.is_empty() {
        return out;
    }
    for att in &world.attachments {
        let Some((uri, model, pose)) = actor_pose(
            world,
            cursor,
            elapsed,
            cache,
            clips,
            pose_override,
            &att.actor,
        ) else {
            continue;
        };
        let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()) else {
            continue;
        };
        if let Some(bone) = bone_world(rig, pose.as_deref(), &att.bone) {
            out.insert(att.entity.clone(), model * bone * att.local());
        }
    }
    out
}

/// Final drawn skin pose and model matrix of the actor called `actor` at timeline time
/// `time` (cinematic cursor set), as the renderer draws it. `None` when the actor has no
/// loadable rig or is drawn in its bind pose.
pub fn drawn_pose(
    world: &LuroWorld,
    time: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
    actor: &str,
) -> Option<(String, Mat4, Vec<Mat4>)> {
    let (uri, model, pose) = actor_pose(world, Some(time), time, cache, clips, None, actor)?;
    Some((uri, model, pose?))
}

/// Resolved rig URI (loaded into `cache`), drawn model matrix and final skin pose of an
/// actor; the pose is `None` when the actor is drawn in its static bind pose.
fn actor_pose(
    world: &LuroWorld,
    cursor: Option<f32>,
    elapsed: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
    pose_override: Option<(usize, f32)>,
    actor: &str,
) -> Option<(String, Mat4, Option<Vec<Mat4>>)> {
    let direction = cursor.zip(world.cinematic_track.as_ref());
    let anchor = |name: &str, at: f32| locate(world, direction.map(|(_, t)| t), name, at);
    {
        let mut query = world
            .ecs
            .query::<(&Name, &GlobalTransform, &MeshComponent, Option<&Tag>)>();
        let (_, (name, global, mesh, tag)) = query.iter().find(|(_, (n, ..))| n.0 == actor)?;
        let uri = crate::model_uri(world, &mesh.mesh_uri);
        let player = tag.is_some_and(|t| t.0 == "Player");
        let sample = direction.and_then(|(time, track)| {
            let crossfade = track
                .acting_for(&name.0)
                .and_then(|a| a.crossfade)
                .unwrap_or(0.10);
            track
                .actors
                .iter()
                .find(|a| a.target == name.0)?
                .sample_with_crossfade(time, global.0.to_scale_rotation_translation().0, crossfade)
        });
        let model = sample.as_ref().map_or(global.0, |s| s.model);
        let builtin = crate::library::get(&uri).is_some_and(|a| a.character());
        let directed = directed(sample.as_ref(), direction.map(|(_, t)| t), &name.0);
        // Mirror the renderer's choice of animated actors; any other carrier is drawn in its
        // static bind pose.
        let candidate = builtin || uri.ends_with(".glb") || uri == "builtin://hero";
        let animated = candidate
            && world.mode == SceneMode::D3
            && (player || directed || (builtin && world.scene_name != "ThumbnailStudio"));
        let rig = load(cache, &uri)?;
        let pose = animated.then(|| {
            let motion = if player {
                world.player_motion
            } else {
                PlayerMotion {
                    seconds: elapsed,
                    ..Default::default()
                }
            };
            let performance = (
                name.0.as_str(),
                cursor.unwrap_or(elapsed),
                direction.map(|(_, t)| t),
            );
            let ctx = direction
                .filter(|(_, t)| t.acting_for(&name.0).is_some())
                .map(|_| ActingContext {
                    model,
                    locate: &anchor,
                    world,
                });
            body_pose(
                rig,
                &uri,
                clips,
                motion,
                sample.as_ref(),
                performance,
                ctx.as_ref(),
                pose_override,
            )
            .0
        });
        Some((uri, model, pose))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use luro_core::{
        ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, MeshComponent, SceneDocument,
        SceneMode, Transform3D,
    };

    fn scene() -> SceneDocument {
        let mut doc = SceneDocument::new("Attach", SceneMode::D3);
        let mut mara = EntityBlueprint::new("Mara");
        mara.transform = Transform3D::from_xyz(2.0, 0.0, 0.0);
        mara.mesh = Some(MeshComponent::primitive("builtin://mara", [1.0; 4]));
        let mut lantern = EntityBlueprint::new("Mara.lantern");
        lantern.mesh = Some(MeshComponent::primitive("builtin://lantern", [1.0; 4]));
        doc.entities.extend([mara, lantern]);
        doc.attachments.push(BoneAttachment {
            entity: "Mara.lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset: [0.0, -0.05, 0.0],
            rotation_degrees: [0.0; 3],
            scale: 0.4,
        });
        doc
    }

    #[test]
    fn bone_world_and_checks_use_rig_bones() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let hand = bone_world(&rig, None, "Hand.R").unwrap();
        let head = bone_world(&rig, None, "Head").unwrap();
        assert!(head.w_axis.y > hand.w_axis.y, "head above the resting hand");
        assert!(bone_world(&rig, None, "Tail").is_none());
        let doc = scene();
        assert!(check(&rig, &doc.attachments[0]).is_ok());
        let mut bad = doc.attachments[0].clone();
        bad.bone = "Tail".into();
        assert!(check(&rig, &bad).unwrap_err().contains("Tail"));
    }

    #[test]
    fn film_validation_checks_attachments() {
        let mut doc = scene();
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors.clear();
        doc.cinematic_track = Some(track);
        assert!(crate::movie::validate(&doc).is_ok());
        doc.attachments[0].bone = "Tail".into();
        assert!(crate::movie::validate(&doc).unwrap_err().contains("Tail"));
        doc.attachments[0].bone = "Hand.R".into();
        doc.entities.retain(|e| e.name != "Mara.lantern");
        assert!(crate::movie::validate(&doc)
            .unwrap_err()
            .contains("Mara.lantern"));
    }

    #[test]
    fn attachments_follow_static_and_directed_actors() {
        let mut cache = RigCache::new();
        let mut world = LuroWorld::from_scene(&SceneDocument::new("Empty", SceneMode::D3));
        assert!(
            evaluate(&world, None, 0.0, &mut cache).is_empty(),
            "no attachments, no work"
        );

        let mut doc = scene();
        world = LuroWorld::from_scene(&doc);
        let rest = evaluate(&world, None, 0.0, &mut cache)["Mara.lantern"];
        assert!(
            rest.w_axis.x > 1.0,
            "follows the actor transform: {}",
            rest.w_axis
        );
        let key = |time: f32, x: f32| ActorKey {
            time,
            position: [x, 0.0, 0.0],
            yaw: 0.0,
            clip: "Walk".into(),
            speed: 1.0,
            ease: false,
        };
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: vec![key(0.0, 0.0), key(2.0, 3.0)],
        }];
        doc.cinematic_track = Some(track);
        world = LuroWorld::from_scene(&doc);
        let a = evaluate(&world, Some(0.0), 0.0, &mut cache)["Mara.lantern"];
        let b = evaluate(&world, Some(1.0), 0.0, &mut cache)["Mara.lantern"];
        let moved = (b.w_axis - a.w_axis).truncate();
        assert!(
            (moved.x - 1.5).abs() < 0.6,
            "follows the directed walk: {moved}"
        );
        let again = evaluate(&world, Some(1.0), 5.0, &mut cache)["Mara.lantern"];
        assert_eq!(again, b, "seek-stable: depends on timeline time only");
        let scale = b.to_scale_rotation_translation().0;
        assert!((scale - Vec3::splat(scale.x)).length() < 1e-3 && scale.x < 1.0);
    }

    fn nowhere(_: &str, _: f32) -> Option<Mat4> {
        None
    }

    /// Mara raises the lantern hand with acting IK while crossfading Idle into Walk. The
    /// lantern must sit on the hand of the pose the renderer draws, at every time.
    #[test]
    fn attachments_follow_the_final_acted_pose() {
        use crate::acting::Stage;
        use luro_core::acting::{ActingTrack, Anchor, GazeKey, Limb, MotionKey, ReachKey};
        use luro_core::secondary::{Breathing, IdleMotion, SecondaryTrack};

        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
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
        let joint = |name: &str| {
            bone_world(&rig, Some(&rest), name)
                .unwrap()
                .w_axis
                .truncate()
        };
        let shoulder = joint("UpperArm.R");
        let reach = (joint("Forearm.R") - shoulder).length()
            + (joint("Hand.R") - joint("Forearm.R")).length();
        let raised_rig = shoulder + Vec3::new(0.0, 0.87, 0.5).normalize() * reach * 0.7;

        let key = |time: f32, clip: &str| ActorKey {
            time,
            position: [2.0, 0.85, -1.0],
            yaw: 35.0,
            clip: clip.into(),
            speed: 1.0,
            ease: false,
        };
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: vec![key(0.0, "Idle"), key(1.0, "Walk")],
        }];
        let model0 = track.actors[0].sample(0.0, Vec3::ONE).unwrap().model;
        let raised = model0.transform_point3(raised_rig);
        let mut acting = ActingTrack {
            target: "Mara".into(),
            crossfade: Some(0.4),
            ..Default::default()
        };
        acting.reach.push(ReachKey {
            time: 0.0,
            limb: Limb::RightArm,
            target: Anchor {
                position: raised.to_array(),
                relative_to: None,
            },
            weight: 1.0,
            pole: None,
            grip: 0.6,
            plant: false,
            grasp: None,
        });
        acting.gaze.push(GazeKey {
            time: 0.0,
            target: Anchor {
                position: (raised + Vec3::Y * 0.1).to_array(),
                relative_to: None,
            },
            weight: 1.0,
        });
        track.acting = vec![acting.clone()];

        let mut doc = scene();
        doc.cinematic_track = Some(track.clone());
        let world = LuroWorld::from_scene(&doc);
        let att = doc.attachments[0].clone();
        let mut cache = RigCache::new();
        let times = [0.0, 0.5, 0.9, 1.1, 1.6];
        for &t in &times {
            let lantern = evaluate(&world, Some(t), 0.0, &mut cache)["Mara.lantern"];
            let hand = (lantern * att.local().inverse()).w_axis.truncate();
            assert!(
                (hand - raised).length() < 2e-3,
                "hand holds the raised lantern at {t}: {hand} vs {raised}"
            );
        }

        // Add a retargeted motion layer and secondary motion, and compare with the renderer's
        // stage order: directed crossfade, acting body, performance, face, secondary.
        let clip =
            crate::mocap::load_clip("builtin://mara", "Walk", &rig, &Default::default()).unwrap();
        acting.motions.push(MotionKey {
            time: 0.0,
            source: "builtin://mara".into(),
            clip: "Walk".into(),
            speed: 1.0,
            weight: 0.5,
            fade: 0.25,
            looping: true,
            duration: None,
            bones: Default::default(),
        });
        let secondary = SecondaryTrack {
            target: "Mara".into(),
            breathing: Some(Breathing {
                rate: 14.0,
                depth: 1.5,
            }),
            idle: Some(IdleMotion {
                amount: 1.5,
                seed: 3,
            }),
            ..Default::default()
        };
        track.acting = vec![acting.clone()];
        track.secondary = vec![secondary.clone()];
        doc.cinematic_track = Some(track.clone());
        let world = LuroWorld::from_scene(&doc);
        for &t in &times {
            let sample = track.actors[0]
                .sample_with_crossfade(t, Vec3::ONE, 0.4)
                .unwrap();
            let stage = Stage {
                model: sample.model,
                locate: &nowhere,
                motion: &|_: &MotionKey| Some(&clip),
            };
            let mut pose = rig.acted_pose(rig.directed_local(&sample), &acting, t, &stage);
            rig.perform(&mut pose, Some(&track), "Mara", t);
            rig.act_face(&mut pose, &acting, t);
            rig.apply_secondary(&mut pose, &secondary, Some(&track.actors[0]), t);
            let want =
                sample.model * bone_world(&rig, Some(&pose), "Hand.R").unwrap() * att.local();
            let got = evaluate(&world, Some(t), 0.0, &mut cache)["Mara.lantern"];
            assert!(
                got.abs_diff_eq(want, 1e-4),
                "lantern on the final pose at {t}: {} vs {}",
                got.w_axis,
                want.w_axis
            );
        }
        let again = evaluate(&world, Some(1.1), 9.0, &mut cache)["Mara.lantern"];
        assert_eq!(
            again,
            evaluate(&world, Some(1.1), 0.0, &mut cache)["Mara.lantern"]
        );

        // Free play ignores cinematic-only layers: same as the scene without a track.
        let free = evaluate(&world, None, 0.7, &mut cache)["Mara.lantern"];
        doc.cinematic_track = None;
        let plain = evaluate(&LuroWorld::from_scene(&doc), None, 0.7, &mut cache)["Mara.lantern"];
        assert_eq!(free, plain, "free play is unchanged by an unplayed track");
    }
}
