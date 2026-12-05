use crate::scene::{
    CameraComponent, ColliderShape, EntityBlueprint, LightComponent, MeshComponent, RigidBodyKind,
    SceneDocument, SceneMode, ScriptAttachment, SpriteComponent,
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

/// Runtime ECS world backed by `hecs`, with stable UUIDs and transform hierarchy propagation.
pub struct LuroWorld {
    pub ecs: hecs::World,
    pub mode: SceneMode,
    pub scene_name: String,
    pub ambient_color: [f32; 4],
    uuid_to_entity: HashMap<Uuid, EntityId>,
}

impl LuroWorld {
    pub fn new(scene_name: impl Into<String>, mode: SceneMode) -> Self {
        Self {
            ecs: hecs::World::new(),
            mode,
            scene_name: scene_name.into(),
            ambient_color: [0.12, 0.13, 0.16, 1.0],
            uuid_to_entity: HashMap::new(),
        }
    }

    pub fn from_scene(doc: &SceneDocument) -> Self {
        let mut world = Self::new(&doc.name, doc.mode);
        world.ambient_color = doc.ambient_color;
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

        self.uuid_to_entity.insert(bp.uuid, entity);
        entity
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
            let (scale, _rot, center) = global.0.to_scale_rotation_translation();
            // Skip giant ground plane unless nothing else is hit closely
            let max_extent = scale.x.max(scale.y).max(scale.z);
            let radius = (max_extent * 0.65).clamp(0.45, 3.0);

            let oc = ray_origin - center;
            let b = oc.dot(dir);
            let c = oc.dot(oc) - radius * radius;
            let disc = b * b - c;
            if disc >= 0.0 {
                let t = -b - disc.sqrt();
                if t > 0.05 {
                    let priority_t = if max_extent > 10.0 { t + 100.0 } else { t };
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
            });
        }

        // Deterministic ordering by name then UUID for clean Git diffs.
        entities.sort_by(|a, b| a.name.cmp(&b.name).then(a.uuid.cmp(&b.uuid)));

        SceneDocument {
            name: self.scene_name.clone(),
            mode: self.mode,
            ambient_color: self.ambient_color,
            entities,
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
}
