//! Editor transactions that keep cinematic references consistent.
//!
//! Renames, deletions, pose removal and automatic plant baking go through the shared
//! `luro_core::cinema_refs` logic and the renderer's shared footing detection. Each
//! successful edit is one `SceneSnapshot` on the existing undo stack; a refusal changes
//! nothing and pushes nothing.

use crate::cinema_i18n::{tr, tr_fmt};
use crate::{EditorCommand, EditorSession};
use luro_core::cinema_refs::{self, CinemaRef, DeletePlan, Refusal};
use luro_core::{AutoFooting, LuroWorld, Name, SceneDocument};
use uuid::Uuid;

/// Result of a delete request.
#[derive(Debug, Clone, PartialEq)]
pub enum DeleteOutcome {
    Deleted(usize),
    /// The entities own cinema layers; call again with `confirmed` to delete them too.
    NeedsConfirmation(DeletePlan),
}

/// Transient state of the Cinema tools and their confirmation dialogs.
#[derive(Debug, Clone, Default)]
pub struct CinemaUiState {
    pub pending_delete: Option<(Vec<Uuid>, DeletePlan)>,
    pub pending_actor_remove: Option<String>,
    pub pending_bake_replace: Option<String>,
    pub rename: Option<(Uuid, String)>,
    /// Last outcome: `(is_error, text)`.
    pub message: Option<(bool, String)>,
    pub bake_fps: Option<f32>,
}

/// Entity names of the world, repeated when shared.
pub fn scene_names(world: &LuroWorld) -> Vec<String> {
    world.list_entities().into_iter().map(|e| e.1).collect()
}

/// Whether cinematic data refers to `name`.
pub fn is_referenced(world: &LuroWorld, name: &str) -> bool {
    !cinema_refs::references(world.cinematic_track.as_ref(), &world.attachments, name).is_empty()
        || world.cinema_stage.as_ref().is_some_and(|s| s.references(name))
        || world.cinema_materials.as_ref().is_some_and(|m| m.references(name))
}

fn name_of(world: &LuroWorld, id: Uuid) -> Option<String> {
    let entity = world.entity_by_uuid(id)?;
    let name = world.ecs.get::<&Name>(entity).ok()?;
    Some(name.0.clone())
}

fn record(session: &mut EditorSession, key: &str, before: SceneDocument, world: &LuroWorld) {
    let after = world.to_scene_document();
    if before != after {
        session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: tr(key),
            before,
            after,
        });
    }
}

/// Renames entity `id` and every cinematic reference to its name, as one undoable edit.
/// Returns the number of updated references.
pub fn rename_entity(
    session: &mut EditorSession,
    world: &mut LuroWorld,
    id: Uuid,
    new: &str,
) -> Result<usize, Refusal> {
    let Some(old) = name_of(world, id) else {
        return Ok(0);
    };
    if new.trim().is_empty() {
        return Err(Refusal::EmptyName);
    }
    if old == new {
        return Ok(0);
    }
    let before = world.to_scene_document();
    let names = scene_names(world);
    // Mirror exclusions (scene stage) refer to names too; refuse a rename that would make
    // one ambiguous before anything changes.
    // Material profiles (Cinema 44) follow the same rule.
    let staged = world.cinema_stage.as_ref().is_some_and(|s| s.references(&old))
        || world.cinema_materials.as_ref().is_some_and(|m| m.references(&old));
    if staged && names.iter().any(|n| n == new) {
        return Err(Refusal::NameTaken {
            name: new.to_string(),
        });
    }
    if staged && names.iter().filter(|n| **n == old).count() > 1 {
        return Err(Refusal::SharedName {
            name: old.clone(),
            count: names.iter().filter(|n| **n == old).count(),
        });
    }
    // The shared rename is atomic; the entity name only changes after it succeeds.
    let mut n = cinema_refs::rename(
        &mut world.cinematic_track,
        &mut world.attachments,
        &names,
        &old,
        new,
    )?;
    if let Some(stage) = &mut world.cinema_stage {
        n += stage.rename(&old, new);
    }
    if let Some(materials) = &mut world.cinema_materials {
        n += materials.rename(&old, new);
    }
    if let Some(entity) = world.entity_by_uuid(id) {
        if let Ok(mut name) = world.ecs.get::<&mut Name>(entity) {
            name.0 = new.to_string();
        }
    }
    record(session, "cinema.undo.rename", before, world);
    Ok(n)
}

/// Deletes entities `ids`. Plain entities are deleted at once; entities with cinema layers
/// need `confirmed`; references held by remaining entities refuse the whole deletion.
pub fn delete_entities(
    session: &mut EditorSession,
    world: &mut LuroWorld,
    ids: &[Uuid],
    confirmed: bool,
) -> Result<DeleteOutcome, Refusal> {
    let names: Vec<String> = ids.iter().filter_map(|id| name_of(world, *id)).collect();
    let plan = cinema_refs::plan_delete(
        world.cinematic_track.as_ref(),
        &world.attachments,
        &scene_names(world),
        &names,
    );
    if !plan.blocking.is_empty() {
        return Err(Refusal::Blocked {
            name: plan.names.join(", "),
            refs: plan.blocking,
        });
    }
    if !plan.owned.is_empty() && !confirmed {
        return Ok(DeleteOutcome::NeedsConfirmation(plan));
    }
    let before = world.to_scene_document();
    cinema_refs::apply_delete(&mut world.cinematic_track, &mut world.attachments, &plan)?;
    // An exclusion of a deleted entity has no meaning; it leaves in the same undo step.
    if let Some(stage) = &mut world.cinema_stage {
        stage.forget(&plan.names);
    }
    // Material profiles belong to their entity and leave with it; an emptied set is removed
    // so the scene does not keep an invalid empty `cinema_materials`.
    if let Some(materials) = &mut world.cinema_materials {
        for name in &plan.names {
            materials.remove_entity(name);
        }
        if materials.assignments.is_empty() {
            world.cinema_materials = None;
        }
    }
    let count = ids.iter().filter(|id| world.despawn_by_uuid(**id)).count();
    record(session, "cinema.undo.delete", before, world);
    Ok(DeleteOutcome::Deleted(count))
}

/// Removes pose `index` of `actor` (see `cinema_refs::remove_actor_key`).
pub fn remove_pose(
    session: &mut EditorSession,
    world: &mut LuroWorld,
    actor: &str,
    index: usize,
) -> Result<bool, Refusal> {
    let mut next = world.cinematic_track.clone().ok_or(Refusal::NoSuchPose {
        actor: actor.to_string(),
        index,
    })?;
    let last = cinema_refs::remove_actor_key(&mut next, actor, index)?;
    let before = world.to_scene_document();
    world.cinematic_track = Some(next);
    record(session, "cinema.undo.pose", before, world);
    Ok(last)
}

/// Removes `actor` and its own layers from the track, as one undoable edit.
pub fn remove_actor(
    session: &mut EditorSession,
    world: &mut LuroWorld,
    actor: &str,
) -> Vec<CinemaRef> {
    let Some(mut next) = world.cinematic_track.clone() else {
        return Vec::new();
    };
    let removed = cinema_refs::remove_actor(&mut next, actor);
    if !removed.is_empty() {
        let before = world.to_scene_document();
        world.cinematic_track = Some(next);
        record(session, "cinema.undo.actor", before, world);
    }
    removed
}

/// Detects foot plants of `actor` once with the renderer's shared detection and stores
/// them as an ordinary footing track. Existing plants are only replaced with `replace`.
/// The whole timeline is validated before and after; on error nothing changes.
pub fn bake_auto_plants(
    session: &mut EditorSession,
    world: &mut LuroWorld,
    actor: &str,
    fps: f32,
    replace: bool,
) -> Result<usize, String> {
    let mut doc = world.to_scene_document();
    let Some(track) = doc.cinematic_track.as_mut() else {
        return Err(tr("cinema.panel.no_track"));
    };
    if !track.actors.iter().any(|a| a.target == actor) {
        return Err(tr_fmt("cinema.bake.not_actor", &[("actor", actor)]));
    }
    let ground = track.footing_for(actor).map(|f| f.ground);
    if ground.is_some() && !replace {
        return Err(tr_fmt("cinema.bake.exists", &[("actor", actor)]));
    }
    track.footing.retain(|f| f.target != actor);
    let request: AutoFooting = serde_json::from_value(serde_json::json!({
        "target": actor,
        "ground": ground.unwrap_or(0.),
        "fps": fps,
    }))
    .map_err(|e| e.to_string())?;
    // Same path as MCP `footing_auto`: validate, detect once, merge, validate again.
    luro_render::movie::validate(&doc)?;
    let found = luro_render::footing::detect_in_scene(&doc, &[request])?;
    let plants = found.iter().map(|d| d.track.plants.len()).sum();
    if let Some(t) = doc.cinematic_track.as_mut() {
        t.footing.extend(found.into_iter().map(|d| d.track));
    }
    luro_render::movie::validate(&doc)?;
    let before = world.to_scene_document();
    world.cinematic_track = doc.cinematic_track;
    record(session, "cinema.undo.bake", before, world);
    Ok(plants)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::acting::{Anchor, GazeKey};
    use luro_core::{
        ActingTrack, ActorKey, ActorTrack, BoneAttachment, CinematicTrack, EntityBlueprint,
        FootingTrack, SceneDocument, SceneMode,
    };

    fn key(time: f32) -> ActorKey {
        ActorKey {
            time,
            position: [0.; 3],
            yaw: 0.,
            clip: String::new(),
            speed: 1.,
            ease: false,
        }
    }

    /// Starter scene plus Mara (two poses, acting, footing) carrying a Lantern and gazing at
    /// Elias (one pose).
    fn setup() -> (LuroWorld, EditorSession) {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        for (n, uri) in [
            ("Mara", "builtin://mara"),
            ("Elias", "builtin://elias"),
            ("Lantern", "builtin://cube"),
        ] {
            let mut bp = EntityBlueprint::new(n);
            bp.mesh = Some(luro_core::MeshComponent::primitive(uri, [1.; 4]));
            doc.entities.push(bp);
        }
        let mut t = CinematicTrack::preset_valley_pan();
        t.actors = vec![
            ActorTrack {
                target: "Mara".into(),
                keys: vec![key(0.), key(2.)],
            },
            ActorTrack {
                target: "Elias".into(),
                keys: vec![key(0.)],
            },
        ];
        t.acting = vec![ActingTrack {
            target: "Mara".into(),
            gaze: vec![GazeKey {
                time: 1.,
                target: Anchor {
                    position: [0., 1.6, 0.],
                    relative_to: Some("Elias".into()),
                },
                weight: 1.,
            }],
            ..Default::default()
        }];
        t.footing = vec![FootingTrack {
            target: "Mara".into(),
            ..Default::default()
        }];
        doc.cinematic_track = Some(t);
        doc.attachments = vec![BoneAttachment {
            entity: "Lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset: [0.; 3],
            rotation_degrees: [0.; 3],
            scale: 1.,
        }];
        (LuroWorld::from_scene(&doc), EditorSession::default())
    }

    fn id(world: &LuroWorld, name: &str) -> Uuid {
        world
            .list_entities()
            .into_iter()
            .find(|e| e.1 == name)
            .unwrap()
            .0
    }

    fn exclusions(world: &LuroWorld) -> Vec<String> {
        world.cinema_stage.as_ref().unwrap().mirror.as_ref().unwrap().exclude.clone()
    }

    #[test]
    fn mirror_exclusions_follow_renames_and_deletions() {
        use luro_core::stage::{CinemaStage, PlanarMirror};
        let (mut world, mut session) = setup();
        world.spawn_blueprint(&EntityBlueprint::new("Lamp"));
        world.spawn_blueprint(&EntityBlueprint::new("Desk"));
        world.cinema_stage = Some(CinemaStage {
            mirror: Some(PlanarMirror {
                exclude: vec!["Elias".into(), "Lamp".into()],
                ..PlanarMirror::new([0., 1.5, -2.], 0., 1., 1.)
            }),
            ..Default::default()
        });
        assert!(is_referenced(&world, "Lamp"));
        // Elias: track references and the exclusion are renamed together.
        let elias = id(&world, "Elias");
        let n = rename_entity(&mut session, &mut world, elias, "Count").unwrap();
        assert!(n >= 3, "pose, gaze anchor and exclusion: {n}");
        assert_eq!(exclusions(&world), ["Count", "Lamp"]);
        // Lamp is referenced only by the mirror.
        let lamp = id(&world, "Lamp");
        assert_eq!(rename_entity(&mut session, &mut world, lamp, "Sconce").unwrap(), 1);
        assert_eq!(exclusions(&world), ["Count", "Sconce"]);
        // Renaming onto another entity's name would make the exclusion ambiguous.
        let before = world.to_scene_document();
        assert!(matches!(
            rename_entity(&mut session, &mut world, lamp, "Desk"),
            Err(Refusal::NameTaken { .. })
        ));
        assert_eq!(world.to_scene_document(), before, "refusal changes nothing");
        // Deleting an excluded entity drops its exclusion with it, as one edit.
        let out = delete_entities(&mut session, &mut world, &[lamp], false).unwrap();
        assert_eq!(out, DeleteOutcome::Deleted(1));
        assert_eq!(exclusions(&world), ["Count"]);
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(exclusions(&world), ["Count", "Sconce"], "one undo step restores both");
    }

    #[test]
    fn material_profiles_follow_renames_and_deletions() {
        use luro_core::material_look::CinemaMaterials;
        let (mut world, mut session) = setup();
        world.spawn_blueprint(&EntityBlueprint::new("Pane"));
        world.spawn_blueprint(&EntityBlueprint::new("Desk"));
        world.cinema_materials = Some(
            serde_json::from_value::<CinemaMaterials>(serde_json::json!({"assignments":[
                {"entity":"Mara","material":"Skin","profile":"skin"},
                {"entity":"Pane","profile":"glass","opacity":0.1}]}))
            .unwrap(),
        );
        assert!(is_referenced(&world, "Pane"));
        let pane = id(&world, "Pane");
        assert_eq!(rename_entity(&mut session, &mut world, pane, "Window").unwrap(), 1);
        let m = world.cinema_materials.clone().unwrap();
        assert_eq!(m.assignments[1].entity, "Window");
        let before = world.to_scene_document();
        assert!(matches!(
            rename_entity(&mut session, &mut world, pane, "Desk"),
            Err(Refusal::NameTaken { .. })
        ));
        assert_eq!(world.to_scene_document(), before, "refusal changes nothing");
        assert_eq!(
            delete_entities(&mut session, &mut world, &[pane], false).unwrap(),
            DeleteOutcome::Deleted(1)
        );
        assert_eq!(world.cinema_materials.as_ref().unwrap().assignments.len(), 1);
        // Renaming the actor carries its per-material profile along with its track layers.
        let mara = id(&world, "Mara");
        rename_entity(&mut session, &mut world, mara, "Ana").unwrap();
        assert_eq!(world.cinema_materials.as_ref().unwrap().assignments[0].entity, "Ana");
        // Deleting the last profiled entity removes the empty set.
        // Ana carries the Lantern, so both leave together.
        let (ana, lantern) = (id(&world, "Ana"), id(&world, "Lantern"));
        delete_entities(&mut session, &mut world, &[ana, lantern], true).unwrap();
        assert_eq!(world.cinema_materials, None);
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.cinema_materials.as_ref().unwrap().assignments[0].entity, "Ana");
    }

    fn mentions(world: &LuroWorld, name: &str) -> bool {
        let quoted = format!("{name:?}");
        format!("{:?}{:?}", world.cinematic_track, world.attachments).contains(&quoted)
    }

    #[test]
    fn rename_updates_entity_and_references_with_undo_redo() {
        let (mut world, mut session) = setup();
        let before = world.to_scene_document();
        assert!(is_referenced(&world, "Mara") && !is_referenced(&world, "Crate"));
        let mara = id(&world, "Mara");
        assert!(rename_entity(&mut session, &mut world, mara, "Ana").unwrap() >= 4);
        assert!(scene_names(&world).contains(&"Ana".to_string()));
        assert!(!mentions(&world, "Mara") && mentions(&world, "Ana"));
        let after = world.to_scene_document();
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), before);
        assert!(session.undo_stack.redo(&mut world));
        assert_eq!(world.to_scene_document(), after);
    }

    #[test]
    fn refused_rename_changes_nothing_and_records_nothing() {
        let (mut world, mut session) = setup();
        let before = world.to_scene_document();
        let mara = id(&world, "Mara");
        assert_eq!(
            rename_entity(&mut session, &mut world, mara, "Elias"),
            Err(Refusal::NameTaken {
                name: "Elias".into()
            })
        );
        assert_eq!(
            rename_entity(&mut session, &mut world, mara, ""),
            Err(Refusal::EmptyName)
        );
        assert_eq!(world.to_scene_document(), before);
        assert!(!session.undo_stack.undo(&mut world));
    }

    #[test]
    fn delete_refuses_dangling_references_and_confirms_owned_layers() {
        let (mut world, mut session) = setup();
        let before = world.to_scene_document();
        let (mara, elias, lantern) = (
            id(&world, "Mara"),
            id(&world, "Elias"),
            id(&world, "Lantern"),
        );
        assert!(matches!(
            delete_entities(&mut session, &mut world, &[elias], true),
            Err(Refusal::Blocked { .. })
        ));
        assert!(matches!(
            delete_entities(&mut session, &mut world, &[mara], true),
            Err(Refusal::Blocked { .. })
        ));
        assert!(matches!(
            delete_entities(&mut session, &mut world, &[mara, lantern], false),
            Ok(DeleteOutcome::NeedsConfirmation(_))
        ));
        assert_eq!(world.to_scene_document(), before);
        assert!(!session.undo_stack.undo(&mut world), "nothing recorded");
        assert_eq!(
            delete_entities(&mut session, &mut world, &[mara, lantern], true),
            Ok(DeleteOutcome::Deleted(2))
        );
        assert!(!mentions(&world, "Mara") && world.attachments.is_empty());
        let t = world.cinematic_track.as_ref().unwrap();
        assert_eq!(t.actors.len(), 1, "Elias keeps its pose");
        let valid = |d: &SceneDocument| luro_render::movie::validate(d).map(|_| ());
        assert_eq!(valid(&before), Ok(()), "fixture");
        assert_eq!(valid(&world.to_scene_document()), Ok(()));
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), before);
    }

    #[test]
    fn plain_and_legacy_deletes_and_renames_are_unchanged() {
        let (mut world, mut session) = setup();
        let crate_id = id(&world, "Crate");
        let cinema = (world.cinematic_track.clone(), world.attachments.clone());
        assert_eq!(
            rename_entity(&mut session, &mut world, crate_id, "Box"),
            Ok(0)
        );
        assert!(scene_names(&world).contains(&"Box".to_string()));
        assert_eq!(
            delete_entities(&mut session, &mut world, &[crate_id], false),
            Ok(DeleteOutcome::Deleted(1))
        );
        assert_eq!(
            (world.cinematic_track.clone(), world.attachments.clone()),
            cinema
        );

        let mut legacy = LuroWorld::from_scene(&SceneDocument::default_starter(SceneMode::D3));
        let crate_id = id(&legacy, "Crate");
        assert_eq!(
            rename_entity(&mut session, &mut legacy, crate_id, "Box"),
            Ok(0)
        );
        assert_eq!(
            delete_entities(&mut session, &mut legacy, &[crate_id], false),
            Ok(DeleteOutcome::Deleted(1))
        );
        assert!(legacy.cinematic_track.is_none() && legacy.attachments.is_empty());
        assert!(!serde_json::to_string(&legacy.to_scene_document())
            .unwrap()
            .contains("attachments"));
    }

    #[test]
    fn last_pose_is_protected_and_actor_removal_is_undoable() {
        let (mut world, mut session) = setup();
        assert_eq!(remove_pose(&mut session, &mut world, "Mara", 0), Ok(false));
        let one = world.to_scene_document();
        assert!(matches!(
            remove_pose(&mut session, &mut world, "Mara", 0),
            Err(Refusal::LastPose { .. })
        ));
        assert_eq!(world.to_scene_document(), one);
        let removed = remove_actor(&mut session, &mut world, "Mara");
        assert!(removed.len() >= 3);
        let t = world.cinematic_track.as_ref().unwrap();
        assert!(t.acting.is_empty() && t.footing.is_empty());
        assert_eq!(world.attachments.len(), 1, "worn items follow the entity");
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), one);
        assert_eq!(remove_pose(&mut session, &mut world, "Elias", 0), Ok(true));
    }

    #[test]
    fn bake_matches_shared_detection_and_is_undoable() {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Mara");
        e.transform.position.x = -8.4;
        e.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://mara",
            [1.; 4],
        ));
        doc.entities.push(e);
        let mut t = CinematicTrack::preset_valley_pan();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = 3.;
        let pose = |time: f32, x: f32, clip: &str| ActorKey {
            time,
            position: [x, 0.85, 0.],
            yaw: 90.,
            clip: clip.into(),
            speed: 1.,
            ease: false,
        };
        t.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: vec![
                pose(0., -8.4, "Walk"),
                pose(1., -7., "Walk"),
                pose(2., -5.6, "Idle"),
                pose(3., -5.6, "Idle"),
            ],
        }];
        doc.cinematic_track = Some(t);
        let mut world = LuroWorld::from_scene(&doc);
        let mut session = EditorSession::default();
        let before = world.to_scene_document();
        let request: AutoFooting =
            serde_json::from_value(serde_json::json!({"target":"Mara","fps":24})).unwrap();
        let shared = luro_render::footing::detect_in_scene(&before, &[request]).unwrap();

        let n = bake_auto_plants(&mut session, &mut world, "Mara", 24., false).unwrap();
        assert!(n > 0);
        let baked = world
            .cinematic_track
            .as_ref()
            .unwrap()
            .footing_for("Mara")
            .cloned()
            .unwrap();
        assert_eq!(
            baked, shared[0].track,
            "same shared logic as MCP footing_auto"
        );
        let after = world.to_scene_document();
        assert!(bake_auto_plants(&mut session, &mut world, "Mara", 24., false).is_err());
        assert_eq!(
            bake_auto_plants(&mut session, &mut world, "Mara", 24., true),
            Ok(n)
        );
        assert_eq!(world.to_scene_document(), after, "replace is deterministic");
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), before);
    }

    #[test]
    fn bake_refuses_unknown_actors_and_existing_plants_without_changes() {
        let (mut world, mut session) = setup();
        let before = world.to_scene_document();
        let e = bake_auto_plants(&mut session, &mut world, "Nobody", 24., false).unwrap_err();
        assert!(e.contains("Nobody"), "{e}");
        let e = bake_auto_plants(&mut session, &mut world, "Mara", 24., false).unwrap_err();
        assert!(e.contains("Mara"), "{e}");
        assert_eq!(world.to_scene_document(), before);
        assert!(!session.undo_stack.undo(&mut world));
    }
}
