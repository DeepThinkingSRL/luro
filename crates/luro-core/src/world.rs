use crate::scene::{
    CameraComponent, ColliderShape, EntityBlueprint, LightComponent, MeshComponent, PrefabDocument,
    PrefabOverride, RigidBodyKind, SceneDocument, SceneMode, ScriptAttachment, SpriteComponent,
    UiCanvas,
};
use crate::transform::{GlobalTransform, Hierarchy, Transform3D};
use glam::Mat4;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub type EntityId = hecs::Entity;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Name(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StableId(pub Uuid);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScriptList(pub Vec<ScriptAttachment>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefabSource(pub String);

/// Runtime ECS world backed by `hecs`, with stable UUIDs, UI Canvas, and transform hierarchy propagation.
pub struct LuroWorld {
    pub ecs: hecs::World,
    pub mode: SceneMode,
    pub scene_name: String,
    pub asset_root: Option<std::path::PathBuf>,
    pub effects: Vec<crate::EffectCue>,
    pub fx_time: f32,
    pub cooldowns: [f32;3],
    pub player_motion: crate::PlayerMotion,
    pub post_process: crate::PostProcessSettings,
    pub ambient_color: [f32; 4],
    pub ui_canvas: UiCanvas,
    pub terrain_data: Option<crate::scene::TerrainHeightData>,
    pub environment: crate::scene::EnvironmentSettings,
    pub cinematic_cursor: Option<f32>,
    pub cinematic_track: Option<crate::scene::CinematicTrack>,
    /// Entities that follow actor bones when rendered. Empty for most scenes.
    pub attachments: Vec<crate::asset_studio::BoneAttachment>,
    /// Optional photographic light rig and planar mirror. `None` for most scenes.
    pub cinema_stage: Option<crate::stage::CinemaStage>,
    /// Optional depth fog and particle volumes. `None` for most scenes.
    pub cinema_atmosphere: Option<crate::atmosphere::StageAtmosphere>,
    /// Optional cinematic material profiles (Cinema 44). `None` for most scenes.
    pub cinema_materials: Option<crate::material_look::CinemaMaterials>,
    /// Optional reusable film finish (Cinema 45). `None` for most scenes.
    pub cinema_finish: Option<crate::finish::CinemaFinish>,
    uuid_to_entity: HashMap<Uuid, EntityId>,
}

impl LuroWorld {
    pub fn new(scene_name: impl Into<String>, mode: SceneMode) -> Self {
        Self {
            ecs: hecs::World::new(),
            mode,
            scene_name: scene_name.into(),
            asset_root: None,
            effects: Vec::new(), fx_time: 0., cooldowns: [0.;3],
            player_motion: Default::default(),
            post_process: Default::default(),
            ambient_color: [0.12, 0.13, 0.16, 1.0],
            ui_canvas: UiCanvas::default_hud(),
            terrain_data: None,
            environment: crate::scene::EnvironmentSettings::default(),
            cinematic_cursor: None,
            cinematic_track: None,
            attachments: Vec::new(),
            cinema_stage: None,
            cinema_atmosphere: None,
            cinema_materials: None,
            cinema_finish: None,
            uuid_to_entity: HashMap::new(),
        }
    }

    pub fn from_scene(doc: &SceneDocument) -> Self {
        let mut world = Self::new(&doc.name, doc.mode);
        world.asset_root = doc.asset_root.clone();
        world.post_process = doc.post_process;
        world.ambient_color = doc.ambient_color;
        world.ui_canvas = doc.ui_canvas.clone();
        world.terrain_data = doc.terrain_data.clone();
        world.environment = doc.environment.clone();
        world.cinematic_track = doc.cinematic_track.clone();
        world.attachments = doc.attachments.clone();
        world.cinema_stage = doc.cinema_stage.clone();
        world.cinema_atmosphere = doc.cinema_atmosphere.clone();
        world.cinema_materials = doc.cinema_materials.clone();
        world.cinema_finish = doc.cinema_finish.clone();
        for bp in &doc.entities {
            world.spawn_blueprint(bp);
        }
        world.propagate_transforms();
        world
    }

    pub fn spawn_blueprint(&mut self, bp: &EntityBlueprint) -> EntityId {
        let entity = self.ecs.spawn((
            StableId(bp.uuid),
            Name(bp.name.clone()),
            bp.transform,
            GlobalTransform(bp.transform.to_matrix()),
            Hierarchy { parent: bp.parent },
            ScriptList(bp.scripts.clone()),
        ));

        if let Some(tag) = &bp.tag {
            let _ = self.ecs.insert_one(entity, Tag(tag.clone()));
        }
        if let Some(sprite) = &bp.sprite {
            let _ = self.ecs.insert_one(entity, sprite.clone());
        }
        if let Some(mesh) = &bp.mesh {
            let _ = self.ecs.insert_one(entity, mesh.clone());
        }
        if let Some(camera) = &bp.camera {
            let _ = self.ecs.insert_one(entity, camera.clone());
        }
        if let Some(light) = &bp.light {
            let _ = self.ecs.insert_one(entity, light.clone());
        }
        if let Some(rb) = bp.rigid_body {
            let _ = self.ecs.insert_one(entity, rb);
        }
        if let Some(collider) = &bp.collider {
            let _ = self.ecs.insert_one(entity, collider.clone());
        }
        if let Some(prefab_src) = &bp.prefab_source {
            let _ = self.ecs.insert_one(entity, PrefabSource(prefab_src.clone()));
        }
        if let Some(emitter) = &bp.particle_emitter {
            let _ = self.ecs.insert_one(entity, emitter.clone());
        }

        self.uuid_to_entity.insert(bp.uuid, entity);
        entity
    }

    /// Extracts a single entity from the live ECS world into a serializable `EntityBlueprint`.
    pub fn extract_blueprint(&self, id: Uuid) -> Option<EntityBlueprint> {
        let entity = self.entity_by_uuid(id)?;
        let name = self.ecs.get::<&Name>(entity).ok()?.0.clone();
        let transform = *self.ecs.get::<&Transform3D>(entity).ok()?;
        let hierarchy = *self.ecs.get::<&Hierarchy>(entity).ok()?;
        let scripts = self
            .ecs
            .get::<&ScriptList>(entity)
            .ok()
            .map(|s| s.0.clone())
            .unwrap_or_default();

        Some(EntityBlueprint {
            uuid: id,
            name,
            tag: self.ecs.get::<&Tag>(entity).ok().map(|t| t.0.clone()),
            parent: hierarchy.parent,
            transform,
            sprite: self
                .ecs
                .get::<&SpriteComponent>(entity)
                .ok()
                .map(|c| (*c).clone()),
            mesh: self
                .ecs
                .get::<&MeshComponent>(entity)
                .ok()
                .map(|c| (*c).clone()),
            camera: self
                .ecs
                .get::<&CameraComponent>(entity)
                .ok()
                .map(|c| (*c).clone()),
            light: self
                .ecs
                .get::<&LightComponent>(entity)
                .ok()
                .map(|c| (*c).clone()),
            rigid_body: self.ecs.get::<&RigidBodyKind>(entity).ok().map(|c| *c),
            collider: self
                .ecs
                .get::<&ColliderShape>(entity)
                .ok()
                .map(|c| (*c).clone()),
            scripts,
            prefab_source: self
                .ecs
                .get::<&PrefabSource>(entity)
                .ok()
                .map(|p| p.0.clone()),
            particle_emitter: self
                .ecs
                .get::<&crate::scene::ParticleEmitterComponent>(entity)
                .ok()
                .map(|e| (*e).clone()),
        })
    }

    /// Captures an entity and all of its nested descendants as a reusable `.lprefab` document.
    pub fn extract_prefab(&self, root_id: Uuid, prefab_name: impl Into<String>) -> Option<PrefabDocument> {
        let mut root = self.extract_blueprint(root_id)?;
        root.parent = None;

        let all_entities = self.list_entities();
        let mut queue = vec![root_id];
        let mut children = Vec::new();
        while let Some(parent_id) = queue.pop() {
            for (child_id, _, p) in &all_entities {
                if *p == Some(parent_id) {
                    if let Some(bp) = self.extract_blueprint(*child_id) {
                        children.push(bp);
                        queue.push(*child_id);
                    }
                }
            }
        }

        Some(PrefabDocument {
            name: prefab_name.into(),
            version: "1.0".into(),
            root,
            children,
        })
    }

    /// Instantiates a `PrefabDocument` into the live ECS world with per-instance overrides.
    /// Returns the list of newly spawned entity UUIDs (root first).
    pub fn instantiate_prefab(
        &mut self,
        prefab: &PrefabDocument,
        source_uri: Option<&str>,
        overrides: &PrefabOverride,
    ) -> Vec<Uuid> {
        let blueprints = prefab.instantiate(source_uri, overrides);
        let mut ids = Vec::with_capacity(blueprints.len());
        for bp in &blueprints {
            ids.push(bp.uuid);
            self.spawn_blueprint(bp);
        }
        self.propagate_transforms();
        ids
    }

    pub fn entity_by_uuid(&self, id: Uuid) -> Option<EntityId> {
        self.uuid_to_entity.get(&id).copied()
    }

    pub fn despawn_by_uuid(&mut self, id: Uuid) -> bool {
        if let Some(entity) = self.uuid_to_entity.remove(&id) {
            let _ = self.ecs.despawn(entity);
            return true;
        }
        false
    }

    pub fn list_entities(&self) -> Vec<(Uuid, String, Option<Uuid>)> {
        let mut out = Vec::with_capacity(self.entity_count());
        for (_e, (stable, name, hierarchy)) in self
            .ecs
            .query::<(&StableId, &Name, &Hierarchy)>()
            .iter()
        {
            out.push((stable.0, name.0.clone(), hierarchy.parent));
        }
        out.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }

    pub fn entity_count(&self) -> usize {
        self.ecs.len() as usize
    }

    /// Picks the closest visible entity intersecting a world-space ray (for Editor viewport selection).
    pub fn pick_entity_ray(&self, ray_origin: glam::Vec3, ray_dir: glam::Vec3) -> Option<Uuid> {
        let dir = ray_dir.normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return None;
        }
        let mut best: Option<(f32, Uuid)> = None;

        for (entity, (stable, global)) in self.ecs.query::<(&StableId, &GlobalTransform)>().iter() {
            let has_visual = self.ecs.get::<&MeshComponent>(entity).is_ok()
                || self.ecs.get::<&SpriteComponent>(entity).is_ok()
                || self.ecs.get::<&LightComponent>(entity).is_ok();
            if !has_visual {
                continue;
            }
            let (scale, _rot, base_pos) = global.0.to_scale_rotation_translation();
            // Skip giant ground plane unless nothing else is hit closely
            let max_extent = scale.x.max(scale.y).max(scale.z);
            let mesh_uri = self
                .ecs
                .get::<&MeshComponent>(entity)
                .ok()
                .map(|m| m.mesh_uri.clone())
                .unwrap_or_default();

            let (y_offset, base_radius) = match mesh_uri.as_str() {
                "builtin://house" => (1.5 * scale.y, 2.0 * max_extent),
                "builtin://tower" => (2.6 * scale.y, 2.2 * max_extent),
                "builtin://basalt" | "builtin://summit" => (0.8 * scale.y, 1.05 * max_extent),
                "builtin://spire" => (1.75 * scale.y, 1.5 * max_extent),
                "builtin://halo_gate" | "builtin://desert_palm" => (1.9 * scale.y, 2.0 * max_extent),
                "builtin://pine_tree" => (1.8 * scale.y, 1.45 * max_extent),
                "builtin://ruin_arch" => (1.9 * scale.y, 1.9 * max_extent),
                "builtin://hero" => (0.9 * scale.y, 0.95 * max_extent),
                "builtin://rock" => (0.5 * scale.y, 1.05 * max_extent),
                "builtin://chest" => (0.4 * scale.y, 0.85 * max_extent),
                "builtin://crystal" => (0.6 * scale.y, 0.85 * max_extent),
                "builtin://sentinel" => (0.0, 1.0 * max_extent),
                _ => (0.0, max_extent * 0.72),
            };
            let center = base_pos + glam::Vec3::new(0.0, y_offset, 0.0);
            let radius = base_radius.clamp(0.55, 3.8);

            let oc = ray_origin - center;
            let b = oc.dot(dir);
            let c = oc.dot(oc) - radius * radius;
            let disc = b * b - c;
            if disc >= 0.0 {
                let t = -b - disc.sqrt();
                if t > 0.05 {
                    let is_ground = mesh_uri == "procedural://terrain" || mesh_uri == "builtin://plane";
                    let priority_t = if is_ground || max_extent > 10.0 { t + 100.0 } else { t };
                    if best.map(|(bt, _)| priority_t < bt).unwrap_or(true) {
                        best = Some((priority_t, stable.0));
                    }
                }
            }
        }
        best.map(|(_, id)| id)
    }

    /// Recomputes `GlobalTransform` matrices respecting parent-child relationships.
    pub fn propagate_transforms(&mut self) {
        let mut local_map: HashMap<Uuid, (Transform3D, Option<Uuid>)> = HashMap::new();
        for (_entity, (stable, transform, hierarchy)) in self
            .ecs
            .query::<(&StableId, &Transform3D, &Hierarchy)>()
            .iter()
        {
            local_map.insert(stable.0, (*transform, hierarchy.parent));
        }

        let mut cache: HashMap<Uuid, Mat4> = HashMap::new();
        for &uuid in local_map.keys() {
            resolve_global_matrix(uuid, &local_map, &mut cache, 0);
        }

        for (_entity, (stable, global)) in self.ecs.query_mut::<(&StableId, &mut GlobalTransform)>()
        {
            if let Some(mat) = cache.get(&stable.0) {
                global.0 = *mat;
            }
        }
    }

    /// Exports the live ECS world back into a serializable `.lscene` document.
    pub fn to_scene_document(&self) -> SceneDocument {
        let mut entities = Vec::with_capacity(self.entity_count());

        for (entity, (stable, name, transform, hierarchy, scripts)) in self
            .ecs
            .query::<(&StableId, &Name, &Transform3D, &Hierarchy, &ScriptList)>()
            .iter()
        {
            entities.push(EntityBlueprint {
                uuid: stable.0,
                name: name.0.clone(),
                tag: self.ecs.get::<&Tag>(entity).ok().map(|t| t.0.clone()),
                parent: hierarchy.parent,
                transform: *transform,
                sprite: self
                    .ecs
                    .get::<&SpriteComponent>(entity)
                    .ok()
                    .map(|c| (*c).clone()),
                mesh: self
                    .ecs
                    .get::<&MeshComponent>(entity)
                    .ok()
                    .map(|c| (*c).clone()),
                camera: self
                    .ecs
                    .get::<&CameraComponent>(entity)
                    .ok()
                    .map(|c| (*c).clone()),
                light: self
                    .ecs
                    .get::<&LightComponent>(entity)
                    .ok()
                    .map(|c| (*c).clone()),
                rigid_body: self.ecs.get::<&RigidBodyKind>(entity).ok().map(|c| *c),
                collider: self
                    .ecs
                    .get::<&ColliderShape>(entity)
                    .ok()
                    .map(|c| (*c).clone()),
                scripts: scripts.0.clone(),
                prefab_source: self
                    .ecs
                    .get::<&PrefabSource>(entity)
                    .ok()
                    .map(|p| p.0.clone()),
                particle_emitter: self
                    .ecs
                    .get::<&crate::scene::ParticleEmitterComponent>(entity)
                    .ok()
                    .map(|e| (*e).clone()),
            });
        }

        // Deterministic ordering by name then UUID for clean Git diffs.
        entities.sort_by(|a, b| a.name.cmp(&b.name).then(a.uuid.cmp(&b.uuid)));

        SceneDocument {
            name: self.scene_name.clone(),
            asset_root: self.asset_root.clone(),
            post_process: self.post_process,
            mode: self.mode,
            ambient_color: self.ambient_color,
            entities,
            ui_canvas: self.ui_canvas.clone(),
            terrain_data: self.terrain_data.clone(),
            environment: self.environment.clone(),
            cinematic_track: self.cinematic_track.clone(),
            attachments: self.attachments.clone(),
            cinema_stage: self.cinema_stage.clone(),
            cinema_atmosphere: self.cinema_atmosphere.clone(),
            cinema_materials: self.cinema_materials.clone(),
            cinema_finish: self.cinema_finish.clone(),
        }
    }
}

fn resolve_global_matrix(
    uuid: Uuid,
    local_map: &HashMap<Uuid, (Transform3D, Option<Uuid>)>,
    cache: &mut HashMap<Uuid, Mat4>,
    depth: u32,
) -> Mat4 {
    if let Some(existing) = cache.get(&uuid) {
        return *existing;
    }
    if depth > 64 {
        return Mat4::IDENTITY;
    }

    let Some((local, parent)) = local_map.get(&uuid) else {
        return Mat4::IDENTITY;
    };

    let matrix = match parent {
        Some(parent_uuid) => {
            let parent_mat = resolve_global_matrix(*parent_uuid, local_map, cache, depth + 1);
            parent_mat * local.to_matrix()
        }
        None => local.to_matrix(),
    };
    cache.insert(uuid, matrix);
    matrix
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::GameClock;
    use glam::Vec3;

    #[test]
    fn scene_roundtrip_preserves_entities_and_mode() {
        let original = SceneDocument::default_starter(SceneMode::D3);
        let ron = original.to_ron_pretty().expect("serialize scene");
        let parsed = SceneDocument::from_ron_str(&ron).expect("parse scene");

        let world = LuroWorld::from_scene(&parsed);
        assert_eq!(world.entity_count(), original.entities.len());
        assert_eq!(world.mode, SceneMode::D3);

        let exported = world.to_scene_document();
        assert_eq!(exported.entities.len(), original.entities.len());
    }

    #[test]
    fn transform_hierarchy_propagates_parent_to_child() {
        let mut scene = SceneDocument::new("HierarchyTest", SceneMode::D3);

        let mut parent = EntityBlueprint::new("Parent");
        parent.transform = Transform3D::from_xyz(10.0, 2.0, 0.0);
        let parent_id = parent.uuid;

        let mut child = EntityBlueprint::new("Child");
        child.parent = Some(parent_id);
        child.transform = Transform3D::from_xyz(0.0, 3.0, 5.0);
        let child_id = child.uuid;

        scene.entities.push(parent);
        scene.entities.push(child);

        let world = LuroWorld::from_scene(&scene);
        let child_entity = world.entity_by_uuid(child_id).expect("child exists");
        let global = world
            .ecs
            .get::<&GlobalTransform>(child_entity)
            .expect("global transform");

        let (_scale, _rot, pos) = global.0.to_scale_rotation_translation();
        assert!((pos - Vec3::new(10.0, 5.0, 5.0)).length() < 1e-4);
    }

    #[test]
    fn game_clock_accumulates_fixed_steps() {
        let mut clock = GameClock::new(60);
        assert_eq!(clock.advance(0.05), 3);
        assert_eq!(clock.fixed_step_count(), 3);
        assert_eq!(clock.frame_count(), 1);
    }

    #[test]
    fn prefab_roundtrip_instantiates_nested_hierarchy_with_overrides() {
        let mut scene = SceneDocument::new("PrefabSource", SceneMode::D3);
        let mut tower = EntityBlueprint::new("GuardTower");
        tower.transform = Transform3D::from_xyz(0.0, 0.0, 0.0);
        tower.mesh = Some(MeshComponent::primitive("builtin://tower", [1.0, 1.0, 1.0, 1.0]));
        let tower_id = tower.uuid;

        let mut beacon = EntityBlueprint::new("TowerBeacon");
        beacon.parent = Some(tower_id);
        beacon.transform = Transform3D::from_xyz(0.0, 4.0, 0.0);
        beacon.mesh = Some(MeshComponent::primitive("builtin://sphere", [1.0, 0.8, 0.2, 1.0]));

        scene.entities.push(tower);
        scene.entities.push(beacon);

        let mut world = LuroWorld::from_scene(&scene);
        let prefab = world
            .extract_prefab(tower_id, "GuardTower")
            .expect("extract prefab");
        assert_eq!(prefab.children.len(), 1);

        let ron = prefab.to_ron_pretty().expect("serialize .lprefab");
        let parsed = PrefabDocument::from_ron_str(&ron).expect("deserialize .lprefab");

        let overrides = PrefabOverride {
            name: Some("GuardTower_North".into()),
            position: Some(Vec3::new(10.0, 0.0, -5.0)),
            base_color: Some([0.2, 0.8, 0.9, 1.0]),
            ..Default::default()
        };
        let spawned = world.instantiate_prefab(&parsed, Some("prefabs/GuardTower.lprefab"), &overrides);
        assert_eq!(spawned.len(), 2);
        assert_ne!(spawned[0], tower_id);

        let child_entity = world.entity_by_uuid(spawned[1]).unwrap();
        let child_global = world.ecs.get::<&GlobalTransform>(child_entity).unwrap();
        let (_, _, child_world_pos) = child_global.0.to_scale_rotation_translation();
        assert!(
            (child_world_pos - Vec3::new(10.0, 4.0, -5.0)).length() < 1e-4,
            "Child should follow overridden prefab root, got {child_world_pos:?}"
        );
    }

    #[test]
    fn ui_canvas_roundtrip_and_legacy_scene_backward_compatibility() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        assert!(!doc.ui_canvas.widgets.is_empty());

        // Verify responsive rect resolution on Steam Deck (1280x800) and Android (1080x1920)
        let hp = &doc.ui_canvas.widgets[0];
        let deck_rect = hp.resolve_rect(1280.0, 800.0, doc.ui_canvas.reference_resolution);
        let phone_rect = hp.resolve_rect(1080.0, 1920.0, doc.ui_canvas.reference_resolution);
        assert!(deck_rect[2] > 100.0 && phone_rect[2] > 100.0);

        // Verify legacy `.lscene` without `ui_canvas` or `prefab_source` parses cleanly
        let legacy_ron = r#"(
            name: "LegacyScene",
            mode: d3,
            ambient_color: (0.1, 0.1, 0.1, 1.0),
            entities: [],
        )"#;
        let parsed = SceneDocument::from_ron_str(legacy_ron).expect("legacy .lscene parses");
        assert_eq!(parsed.name, "LegacyScene");
        assert!(parsed.ui_canvas.enabled);
    }

    #[test]
    fn terrain_height_data_roundtrips_inside_lscene() {
        let mut doc = SceneDocument::new("SculptedValley", SceneMode::D3);
        doc.terrain_data = Some(crate::scene::TerrainHeightData {
            grid_size: 4,
            world_size: 48.0,
            heights: vec![0.0, 1.5, 2.2, 0.4, 0.0, 3.1, 1.0, 0.2, 0.0, 0.5, 0.8, 0.0, 0.1, 0.2, 0.3, 0.4],
            splat_weights: vec![[0.0, 1.0, 0.0, 0.0]; 16],
        });
        let ron = doc.to_ron_pretty().expect("serialize with terrain");
        let parsed = SceneDocument::from_ron_str(&ron).expect("parse with terrain");
        let world = LuroWorld::from_scene(&parsed);
        let exported = world.to_scene_document();
        assert_eq!(exported.terrain_data, doc.terrain_data);
    }

    #[test]
    fn cinematic_track_roundtrips_and_interpolates_smoothly() {
        let mut doc = SceneDocument::new("CitadelIntro", SceneMode::D3);
        let track = crate::scene::CinematicTrack::preset_boss_reveal();
        assert!(track.autoplay_on_enter);
        assert!(track.duration() > 5.0);

        let mid = track.sample(1.3).expect("sample midpoint");
        assert!(!mid.finished);
        assert!(mid.fov_degrees < 58.0 && mid.fov_degrees > 44.0);
        assert!(!mid.subtitle.is_empty());

        let end = track.sample(99.0).expect("sample end");
        assert!(end.finished);
        assert!((end.progress - 1.0).abs() < 1e-4);

        doc.cinematic_track = Some(track);
        let ron = doc.to_ron_pretty().expect("serialize cinematic");
        let parsed = SceneDocument::from_ron_str(&ron).expect("parse cinematic");
        let world = LuroWorld::from_scene(&parsed);
        assert_eq!(world.to_scene_document().cinematic_track, doc.cinematic_track);
    }
}
