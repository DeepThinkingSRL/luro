//! Name references from cinematic data to scene entities.
//!
//! Cinematic tracks and worn items refer to scene entities by name: actor poses, acting
//! (including `relative_to` anchors of reach, pole and gaze keys), footing, secondary motion,
//! strands, facial layers, terrain actors and bone attachments (both the worn item and its
//! carrier). This module finds those references and performs renames and deletions
//! atomically: either every reference is updated or nothing changes and a [`Refusal`]
//! explains what blocks the edit. It is pure data manipulation, shared by the editor and
//! any other authoring tool.

use crate::asset_studio::BoneAttachment;
use crate::scene::CinematicTrack;

/// Where a name is referenced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RefKind {
    /// Directed root poses (`CinematicTrack.actors`).
    Poses,
    Acting,
    Footing,
    Secondary,
    Strands,
    Facial,
    Terrain,
    /// The name is a worn item of `owner` (the carrier).
    WornItem,
    /// The name carries the worn item `owner`.
    Carrier,
    /// A reach target of `owner` follows the name.
    ReachAnchor,
    /// A reach pole of `owner` follows the name.
    PoleAnchor,
    /// A gaze target of `owner` follows the name.
    GazeAnchor,
}

impl RefKind {
    /// Stable short identifier, usable as a localization key suffix.
    pub fn key(self) -> &'static str {
        match self {
            Self::Poses => "poses",
            Self::Acting => "acting",
            Self::Footing => "footing",
            Self::Secondary => "secondary",
            Self::Strands => "strands",
            Self::Facial => "facial",
            Self::Terrain => "terrain",
            Self::WornItem => "worn_item",
            Self::Carrier => "carrier",
            Self::ReachAnchor => "reach_anchor",
            Self::PoleAnchor => "pole_anchor",
            Self::GazeAnchor => "gaze_anchor",
        }
    }
}

/// One reference to a name. `owner` is the actor or worn item whose data holds it; for
/// the layers of the name itself it is the name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CinemaRef {
    pub kind: RefKind,
    pub owner: String,
}

/// Why an edit was refused. Nothing was changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    EmptyName,
    /// Another entity or cinematic reference already uses the name.
    NameTaken {
        name: String,
    },
    /// Several entities share a referenced name, so the references are ambiguous.
    SharedName {
        name: String,
        count: usize,
    },
    /// Deleting would leave these references of other entities dangling.
    Blocked {
        name: String,
        refs: Vec<CinemaRef>,
    },
    /// The last directed pose of an actor that still has these layers.
    LastPose {
        actor: String,
        refs: Vec<CinemaRef>,
    },
    NoSuchPose {
        actor: String,
        index: usize,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |refs: &[CinemaRef]| {
            refs.iter()
                .map(|r| format!("{} of {}", r.kind.key(), r.owner))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            Self::EmptyName => write!(f, "Names cannot be empty"),
            Self::NameTaken { name } => write!(f, "The name {name} is already used"),
            Self::SharedName { name, count } => write!(
                f,
                "{count} entities are named {name} and cinematic data refers to that name; give them unique names first"
            ),
            Self::Blocked { name, refs } => write!(
                f,
                "Deleting {name} would break {}; remove or retarget them first",
                list(refs)
            ),
            Self::LastPose { actor, refs } => write!(
                f,
                "{actor} needs at least one pose while it has {}; remove the actor with its layers instead",
                list(refs)
            ),
            Self::NoSuchPose { actor, index } => write!(f, "{actor} has no pose {index}"),
        }
    }
}

/// Layers an entity would lose with it, and references of other entities that block it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeletePlan {
    /// Names that no remaining entity bears after the deletion.
    pub names: Vec<String>,
    pub owned: Vec<CinemaRef>,
    pub blocking: Vec<CinemaRef>,
}

impl DeletePlan {
    /// Nothing cinematic refers to the deleted names.
    pub fn is_plain(&self) -> bool {
        self.owned.is_empty() && self.blocking.is_empty()
    }
}

/// Counts of the cinematic layers of one actor, for inspection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActorLayers {
    pub poses: usize,
    pub reach: usize,
    pub gaze: usize,
    pub face: usize,
    pub visemes: usize,
    pub motions: usize,
    pub plants: usize,
    pub secondary: bool,
    pub strands: usize,
    pub facial: bool,
    pub terrain: bool,
    pub worn: usize,
}

fn named(kind: RefKind, owner: &str) -> CinemaRef {
    CinemaRef {
        kind,
        owner: owner.to_string(),
    }
}

/// Layers stored for `name` itself (poses, acting, footing, secondary, strands, facial,
/// terrain), in that order.
fn own_layers(track: &CinematicTrack, name: &str) -> Vec<CinemaRef> {
    let hits = [
        (
            track.actors.iter().any(|a| a.target == name),
            RefKind::Poses,
        ),
        (
            // A presence layer always sits on the actor's acting track, so it is reported,
            // renamed and removed together with it.
            track.acting.iter().any(|a| a.target == name)
                || track.presence.iter().any(|a| a.target == name),
            RefKind::Acting,
        ),
        (
            track.footing.iter().any(|a| a.target == name),
            RefKind::Footing,
        ),
        (
            track.secondary.iter().any(|a| a.target == name),
            RefKind::Secondary,
        ),
        (
            track.strands.iter().any(|a| a.target == name),
            RefKind::Strands,
        ),
        (
            track.facial.iter().any(|a| a.target == name),
            RefKind::Facial,
        ),
        (
            track
                .terrain
                .as_ref()
                .is_some_and(|t| t.actors.iter().any(|a| a.target == name)),
            RefKind::Terrain,
        ),
    ];
    hits.into_iter()
        .filter(|(hit, _)| *hit)
        .map(|(_, kind)| named(kind, name))
        .collect()
}

/// Acting anchors of any actor that follow `name`, one reference per owner and kind.
fn anchor_refs(track: &CinematicTrack, name: &str) -> Vec<CinemaRef> {
    let is = |a: &crate::acting::Anchor| a.relative_to.as_deref() == Some(name);
    let mut out = Vec::new();
    for a in &track.acting {
        if a.reach.iter().any(|k| is(&k.target)) {
            out.push(named(RefKind::ReachAnchor, &a.target));
        }
        if a.reach.iter().any(|k| k.pole.as_ref().is_some_and(is)) {
            out.push(named(RefKind::PoleAnchor, &a.target));
        }
        if a.gaze.iter().any(|k| is(&k.target)) {
            out.push(named(RefKind::GazeAnchor, &a.target));
        }
    }
    // Presence looks are gaze targets too.
    for p in &track.presence {
        let r = named(RefKind::GazeAnchor, &p.target);
        if p.looks.iter().any(|l| is(&l.target)) && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// Every reference to `name`.
pub fn references(
    track: Option<&CinematicTrack>,
    attachments: &[BoneAttachment],
    name: &str,
) -> Vec<CinemaRef> {
    let mut out = Vec::new();
    if let Some(t) = track {
        out.extend(own_layers(t, name));
        out.extend(anchor_refs(t, name));
    }
    for a in attachments {
        if a.entity == name {
            out.push(named(RefKind::WornItem, &a.actor));
        }
        if a.actor == name {
            out.push(named(RefKind::Carrier, &a.entity));
        }
    }
    out
}

fn retarget(track: &mut CinematicTrack, old: &str, new: &str) {
    let set = |s: &mut String| {
        if s == old {
            *s = new.to_string();
        }
    };
    let anchor = |a: &mut crate::acting::Anchor| {
        if a.relative_to.as_deref() == Some(old) {
            a.relative_to = Some(new.to_string());
        }
    };
    track.actors.iter_mut().for_each(|a| set(&mut a.target));
    for a in &mut track.acting {
        set(&mut a.target);
        for k in &mut a.reach {
            anchor(&mut k.target);
            if let Some(p) = &mut k.pole {
                anchor(p);
            }
        }
        a.gaze.iter_mut().for_each(|k| anchor(&mut k.target));
    }
    track.footing.iter_mut().for_each(|a| set(&mut a.target));
    track.secondary.iter_mut().for_each(|a| set(&mut a.target));
    track.strands.iter_mut().for_each(|a| set(&mut a.target));
    track.facial.iter_mut().for_each(|a| set(&mut a.target));
    for p in &mut track.presence {
        set(&mut p.target);
        p.looks.iter_mut().for_each(|l| anchor(&mut l.target));
    }
    if let Some(t) = &mut track.terrain {
        t.actors.iter_mut().for_each(|a| set(&mut a.target));
    }
}

/// Renames every reference of `old` to `new`. `scene_names` lists the entity names of the
/// scene, repeated when shared. Returns the number of updated references; with none the
/// caller may rename the entity as usual. On refusal nothing changes.
pub fn rename(
    track: &mut Option<CinematicTrack>,
    attachments: &mut Vec<BoneAttachment>,
    scene_names: &[String],
    old: &str,
    new: &str,
) -> Result<usize, Refusal> {
    if new.trim().is_empty() {
        return Err(Refusal::EmptyName);
    }
    if old == new {
        return Ok(0);
    }
    let refs = references(track.as_ref(), attachments, old);
    if refs.is_empty() {
        return Ok(0);
    }
    let count = scene_names.iter().filter(|n| *n == old).count();
    if count > 1 {
        return Err(Refusal::SharedName {
            name: old.to_string(),
            count,
        });
    }
    if scene_names.iter().any(|n| n == new)
        || !references(track.as_ref(), attachments, new).is_empty()
    {
        return Err(Refusal::NameTaken {
            name: new.to_string(),
        });
    }
    // Edit copies and commit both together, so a failure can never leave a partial rename.
    let mut next_track = track.clone();
    let mut next_worn = attachments.clone();
    if let Some(t) = &mut next_track {
        retarget(t, old, new);
    }
    for a in &mut next_worn {
        if a.entity == old {
            a.entity = new.to_string();
        }
        if a.actor == old {
            a.actor = new.to_string();
        }
    }
    *track = next_track;
    *attachments = next_worn;
    Ok(refs.len())
}

/// Plans the deletion of entities named `deleted` (repeated per deleted entity). A name
/// still borne by a remaining entity keeps its references. Layers of the deleted names
/// and attachments between deleted entities are owned; references held by remaining
/// actors or worn items block.
pub fn plan_delete(
    track: Option<&CinematicTrack>,
    attachments: &[BoneAttachment],
    scene_names: &[String],
    deleted: &[String],
) -> DeletePlan {
    let count = |list: &[String], n: &str| list.iter().filter(|x| *x == n).count();
    let mut plan = DeletePlan::default();
    for n in deleted {
        if !plan.names.contains(n) && count(deleted, n) >= count(scene_names, n) {
            plan.names.push(n.clone());
        }
    }
    for n in &plan.names {
        for r in references(track, attachments, n) {
            let owned = match r.kind {
                RefKind::Carrier
                | RefKind::ReachAnchor
                | RefKind::PoleAnchor
                | RefKind::GazeAnchor => plan.names.contains(&r.owner),
                _ => true,
            };
            let list = if owned {
                &mut plan.owned
            } else {
                &mut plan.blocking
            };
            if !list.contains(&r) {
                list.push(r);
            }
        }
    }
    plan
}

/// Removes the layers owned by the planned names; apply a plan made from the current data.
/// Refused, with nothing changed, while anything blocks.
pub fn apply_delete(
    track: &mut Option<CinematicTrack>,
    attachments: &mut Vec<BoneAttachment>,
    plan: &DeletePlan,
) -> Result<(), Refusal> {
    if !plan.blocking.is_empty() {
        return Err(Refusal::Blocked {
            name: plan.names.join(", "),
            refs: plan.blocking.clone(),
        });
    }
    if let Some(t) = track {
        for n in &plan.names {
            remove_actor(t, n);
        }
    }
    attachments.retain(|a| !plan.names.contains(&a.entity) && !plan.names.contains(&a.actor));
    Ok(())
}

/// Whether `actor` has layers of its own besides its poses.
pub fn has_own_layers(track: &CinematicTrack, actor: &str) -> bool {
    own_layers(track, actor)
        .iter()
        .any(|r| r.kind != RefKind::Poses)
}

/// Removes pose `index` of `actor`. Returns `true` when that was its last pose and the
/// actor left the track, which is refused while the actor has other layers of its own.
pub fn remove_actor_key(
    track: &mut CinematicTrack,
    actor: &str,
    index: usize,
) -> Result<bool, Refusal> {
    let missing = || Refusal::NoSuchPose {
        actor: actor.to_string(),
        index,
    };
    let pos = track
        .actors
        .iter()
        .position(|a| a.target == actor)
        .ok_or_else(missing)?;
    let keys = &mut track.actors[pos].keys;
    if index >= keys.len() {
        return Err(missing());
    }
    if keys.len() > 1 {
        keys.remove(index);
        return Ok(false);
    }
    let refs: Vec<CinemaRef> = own_layers(track, actor)
        .into_iter()
        .filter(|r| r.kind != RefKind::Poses)
        .collect();
    if !refs.is_empty() {
        return Err(Refusal::LastPose {
            actor: actor.to_string(),
            refs,
        });
    }
    track.actors.remove(pos);
    Ok(true)
}

/// Removes `actor` and every layer of its own from the track (an explicit destructive
/// action) and returns what was removed. Worn items stay, since they follow the entity,
/// not its poses. Anchors of other actors that follow it keep resolving to the entity.
pub fn remove_actor(track: &mut CinematicTrack, actor: &str) -> Vec<CinemaRef> {
    let removed = own_layers(track, actor);
    track.actors.retain(|a| a.target != actor);
    track.acting.retain(|a| a.target != actor);
    track.footing.retain(|a| a.target != actor);
    track.secondary.retain(|a| a.target != actor);
    track.strands.retain(|a| a.target != actor);
    track.facial.retain(|a| a.target != actor);
    track.presence.retain(|a| a.target != actor);
    if let Some(t) = &mut track.terrain {
        t.actors.retain(|a| a.target != actor);
    }
    removed
}

/// Layer counts of `actor`.
pub fn layers(
    track: Option<&CinematicTrack>,
    attachments: &[BoneAttachment],
    actor: &str,
) -> ActorLayers {
    let mut l = ActorLayers {
        worn: attachments.iter().filter(|a| a.actor == actor).count(),
        ..Default::default()
    };
    let Some(t) = track else {
        return l;
    };
    if let Some(a) = t.actors.iter().find(|a| a.target == actor) {
        l.poses = a.keys.len();
    }
    if let Some(a) = t.acting_for(actor) {
        l.reach = a.reach.len();
        l.gaze = a.gaze.len();
        l.face = a.face.len();
        l.visemes = a.visemes.len();
        l.motions = a.motions.len();
    }
    l.plants = t.footing_for(actor).map_or(0, |f| f.plants.len());
    l.secondary = t.secondary.iter().any(|s| s.target == actor);
    l.strands = t
        .strands
        .iter()
        .filter(|s| s.target == actor)
        .map(|s| s.strands.len().max(1))
        .sum();
    l.facial = t.facial.iter().any(|s| s.target == actor);
    l.terrain = t
        .terrain
        .as_ref()
        .is_some_and(|g| g.actors.iter().any(|a| a.target == actor));
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{Anchor, GazeKey, Limb, ReachKey};
    use crate::{
        ActingTrack, ActorKey, ActorTrack, FacialTrack, FootingTrack, SceneDocument, SceneMode,
        SecondaryTrack, StrandTrack, Terrain, TerrainActor,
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

    fn follow(name: &str) -> Anchor {
        Anchor {
            position: [0.1, 0., 0.],
            relative_to: Some(name.into()),
        }
    }

    fn track() -> CinematicTrack {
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
            reach: vec![ReachKey {
                time: 1.,
                limb: Limb::RightArm,
                target: follow("Lantern"),
                weight: 1.,
                pole: Some(follow("Elias")),
                grip: 0.5,
                plant: false,
                grasp: None,
            }],
            gaze: vec![GazeKey {
                time: 1.,
                target: follow("Elias"),
                weight: 1.,
            }],
            ..Default::default()
        }];
        t.footing = vec![FootingTrack {
            target: "Mara".into(),
            ..Default::default()
        }];
        t.secondary = vec![SecondaryTrack {
            target: "Mara".into(),
            ..Default::default()
        }];
        t.strands = vec![StrandTrack {
            target: "Mara".into(),
            strands: vec![],
            links: vec![],
            colliders: vec![],
            wind: None,
            iterations: 4,
        }];
        t.facial = vec![FacialTrack {
            target: "Mara".into(),
            ..Default::default()
        }];
        t.terrain = Some(Terrain {
            surfaces: vec![],
            actors: vec![TerrainActor::new("Mara")],
        });
        t
    }

    fn worn() -> Vec<BoneAttachment> {
        vec![BoneAttachment {
            entity: "Lantern".into(),
            actor: "Mara".into(),
            bone: "hand_r".into(),
            offset: [0.; 3],
            rotation_degrees: [0.; 3],
            scale: 1.,
        }]
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn scene() -> Vec<String> {
        names(&["Mara", "Elias", "Lantern", "Crate"])
    }

    fn text(track: &Option<CinematicTrack>, worn: &[BoneAttachment]) -> String {
        format!("{:?}{:?}", track, worn)
    }

    #[test]
    fn references_cover_every_layer_and_anchor() {
        let t = track();
        let w = worn();
        let mara = references(Some(&t), &w, "Mara");
        for kind in [
            RefKind::Poses,
            RefKind::Acting,
            RefKind::Footing,
            RefKind::Secondary,
            RefKind::Strands,
            RefKind::Facial,
            RefKind::Terrain,
            RefKind::Carrier,
        ] {
            assert!(mara.iter().any(|r| r.kind == kind), "{kind:?} of Mara");
        }
        let lantern = references(Some(&t), &w, "Lantern");
        assert!(lantern.contains(&CinemaRef {
            kind: RefKind::ReachAnchor,
            owner: "Mara".into()
        }));
        assert!(lantern.contains(&CinemaRef {
            kind: RefKind::WornItem,
            owner: "Mara".into()
        }));
        let elias = references(Some(&t), &w, "Elias");
        assert!(elias.iter().any(|r| r.kind == RefKind::PoleAnchor));
        assert!(elias.iter().any(|r| r.kind == RefKind::GazeAnchor));
        assert!(references(Some(&t), &w, "Crate").is_empty());
        assert!(references(None, &[], "Mara").is_empty());
    }

    #[test]
    fn rename_updates_every_reference_atomically() {
        let mut t = Some(track());
        let mut w = worn();
        assert_eq!(rename(&mut t, &mut w, &scene(), "Mara", "Ana"), Ok(8));
        let all = text(&t, &w);
        assert!(!all.contains("\"Mara\""), "no dangling Mara: {all}");
        assert_eq!(w[0].actor, "Ana");
        let tr = t.as_ref().unwrap();
        assert!(tr.validate_footing().is_ok());
        assert!(tr
            .validate_acting(&|n| ["Lantern", "Elias"].contains(&n))
            .is_ok());
        let scene = names(&["Ana", "Elias", "Lantern", "Crate"]);
        assert_eq!(rename(&mut t, &mut w, &scene, "Lantern", "Lamp"), Ok(2));
        assert_eq!(w[0].entity, "Lamp");
        let scene = names(&["Ana", "Elias", "Lamp", "Crate"]);
        assert_eq!(rename(&mut t, &mut w, &scene, "Elias", "Eli"), Ok(3));
        assert!(!text(&t, &w).contains("\"Elias\""));
        // Round trip back restores the exact data.
        let scene = names(&["Ana", "Eli", "Lamp", "Crate"]);
        rename(&mut t, &mut w, &scene, "Ana", "Mara").unwrap();
        rename(
            &mut t,
            &mut w,
            &names(&["Mara", "Eli", "Lamp", "Crate"]),
            "Lamp",
            "Lantern",
        )
        .unwrap();
        rename(
            &mut t,
            &mut w,
            &names(&["Mara", "Eli", "Lantern", "Crate"]),
            "Eli",
            "Elias",
        )
        .unwrap();
        assert_eq!(t, Some(track()));
        assert_eq!(w, worn());
    }

    #[test]
    fn rename_refuses_unsafe_cases_without_changes() {
        let original = (Some(track()), worn());
        let (mut t, mut w) = original.clone();
        assert_eq!(
            rename(&mut t, &mut w, &scene(), "Mara", "Elias"),
            Err(Refusal::NameTaken {
                name: "Elias".into()
            })
        );
        assert_eq!(
            rename(&mut t, &mut w, &scene(), "Mara", "  "),
            Err(Refusal::EmptyName)
        );
        let shared = names(&["Mara", "Mara", "Elias", "Lantern"]);
        assert_eq!(
            rename(&mut t, &mut w, &shared, "Mara", "Ana"),
            Err(Refusal::SharedName {
                name: "Mara".into(),
                count: 2
            })
        );
        // A free name that cinematic data already refers to would capture that data.
        let mut ghost = track();
        ghost.actors.push(ActorTrack {
            target: "Ghost".into(),
            keys: vec![key(0.)],
        });
        let mut tg = Some(ghost.clone());
        assert_eq!(
            rename(&mut tg, &mut w, &scene(), "Mara", "Ghost"),
            Err(Refusal::NameTaken {
                name: "Ghost".into()
            })
        );
        assert_eq!(tg, Some(ghost));
        assert_eq!((t, w), original);
    }

    #[test]
    fn rename_without_references_or_cinema_changes_nothing() {
        let mut t = Some(track());
        let mut w = worn();
        assert_eq!(rename(&mut t, &mut w, &scene(), "Crate", "Box"), Ok(0));
        assert_eq!((t, w), (Some(track()), worn()));
        let mut none = None;
        let mut empty = Vec::new();
        assert_eq!(
            rename(&mut none, &mut empty, &scene(), "Mara", "Ana"),
            Ok(0)
        );
        assert!(none.is_none() && empty.is_empty());
        // Unchanged names are a no-op even when referenced.
        let mut t = Some(track());
        let mut w = worn();
        assert_eq!(rename(&mut t, &mut w, &scene(), "Mara", "Mara"), Ok(0));
    }

    #[test]
    fn delete_blocks_dangling_references_and_removes_owned_layers() {
        let t = track();
        let w = worn();
        let elias = plan_delete(Some(&t), &w, &scene(), &names(&["Elias"]));
        assert!(elias.blocking.iter().all(|r| r.owner == "Mara"));
        assert_eq!(elias.blocking.len(), 2, "pole and gaze of Mara");
        let (mut tc, mut wc) = (Some(t.clone()), w.clone());
        assert!(matches!(
            apply_delete(&mut tc, &mut wc, &elias),
            Err(Refusal::Blocked { .. })
        ));
        assert_eq!((tc, wc), (Some(track()), worn()));

        let lantern = plan_delete(Some(&t), &w, &scene(), &names(&["Lantern"]));
        assert_eq!(
            lantern.blocking,
            vec![CinemaRef {
                kind: RefKind::ReachAnchor,
                owner: "Mara".into()
            }]
        );
        let mara = plan_delete(Some(&t), &w, &scene(), &names(&["Mara"]));
        assert_eq!(
            mara.blocking,
            vec![CinemaRef {
                kind: RefKind::Carrier,
                owner: "Lantern".into()
            }]
        );

        let both = plan_delete(Some(&t), &w, &scene(), &names(&["Mara", "Lantern"]));
        assert!(both.blocking.is_empty() && !both.owned.is_empty());
        let (mut tc, mut wc) = (Some(t.clone()), w.clone());
        apply_delete(&mut tc, &mut wc, &both).unwrap();
        let tr = tc.as_ref().unwrap();
        assert!(!text(&tc, &wc).contains("\"Mara\""));
        assert!(wc.is_empty());
        assert_eq!(tr.actors.len(), 1, "Elias keeps its poses");
        assert_eq!(tr.actors[0].keys, vec![key(0.)]);
        assert!(tr.validate_footing().is_ok() && tr.validate_terrain().is_ok());
        assert_eq!(tr.keyframes, track().keyframes, "camera untouched");

        let plain = plan_delete(Some(&t), &w, &scene(), &names(&["Crate"]));
        assert!(plain.is_plain());
        // One of two entities sharing a name leaves the references to the other.
        let shared = names(&["Mara", "Mara", "Elias", "Lantern"]);
        assert!(plan_delete(Some(&t), &w, &shared, &names(&["Mara"])).is_plain());
        assert!(plan_delete(None, &[], &scene(), &names(&["Mara"])).is_plain());
    }

    #[test]
    fn last_pose_is_protected_while_layers_remain() {
        let mut t = track();
        assert_eq!(
            remove_actor_key(&mut t, "Mara", 5),
            Err(Refusal::NoSuchPose {
                actor: "Mara".into(),
                index: 5
            })
        );
        assert_eq!(remove_actor_key(&mut t, "Mara", 0), Ok(false));
        assert_eq!(t.actors[0].keys, vec![key(2.)]);
        let before = t.clone();
        assert!(matches!(
            remove_actor_key(&mut t, "Mara", 0),
            Err(Refusal::LastPose { .. })
        ));
        assert_eq!(t, before);
        // Elias only has poses; others' anchors still resolve to the scene entity.
        assert_eq!(remove_actor_key(&mut t, "Elias", 0), Ok(true));
        assert!(t.actors.iter().all(|a| a.target != "Elias"));
        assert_eq!(t.acting, before.acting);
        let removed = remove_actor(&mut t, "Mara");
        assert!(removed.iter().any(|r| r.kind == RefKind::Footing));
        assert!(t.actors.is_empty() && t.acting.is_empty() && t.footing.is_empty());
        assert!(t.secondary.is_empty() && t.strands.is_empty() && t.facial.is_empty());
        assert!(t.terrain.as_ref().unwrap().actors.is_empty());
        assert_eq!(t.keyframes, before.keyframes);
    }

    #[test]
    fn layers_summarize_an_actor() {
        let t = track();
        let l = layers(Some(&t), &worn(), "Mara");
        assert_eq!((l.poses, l.reach, l.gaze, l.worn), (2, 1, 1, 1));
        assert!(l.secondary && l.facial && l.terrain);
        assert_eq!(l.strands, 1);
        assert_eq!(layers(None, &[], "Mara"), ActorLayers::default());
        assert!(has_own_layers(&t, "Mara") && !has_own_layers(&t, "Elias"));
    }

    #[test]
    fn scenes_round_trip_after_rename_and_legacy_files_are_unchanged() {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let legacy = ron::to_string(&doc).unwrap();
        let scene: Vec<String> = doc.entities.iter().map(|e| e.name.clone()).collect();
        let mut t = doc.cinematic_track.clone();
        let mut w = doc.attachments.clone();
        assert_eq!(rename(&mut t, &mut w, &scene, "Crate", "Box"), Ok(0));
        assert_eq!(
            (t, w),
            (doc.cinematic_track.clone(), doc.attachments.clone())
        );
        assert_eq!(ron::to_string(&doc).unwrap(), legacy);

        doc.cinematic_track = Some(track());
        doc.attachments = worn();
        let mut scene = scene;
        scene.extend(names(&["Mara", "Elias", "Lantern"]));
        rename(
            &mut doc.cinematic_track,
            &mut doc.attachments,
            &scene,
            "Mara",
            "Ana",
        )
        .unwrap();
        let saved = ron::to_string(&doc).unwrap();
        let back: SceneDocument = ron::from_str(&saved).unwrap();
        assert_eq!(back.cinematic_track, doc.cinematic_track);
        assert_eq!(back.attachments, doc.attachments);
    }
}
