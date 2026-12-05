//! Unified Rapier 2D & 3D physics simulation for Luro Engine.

use glam::{Quat, Vec3};
use luro_core::{
    ColliderShape as LuroColliderShape, LuroWorld, RigidBodyKind, SceneMode, StableId, Transform3D,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsConfig {
    pub mode: SceneMode,
    pub gravity: Vec3,
}

impl PhysicsConfig {
    pub fn for_mode(mode: SceneMode) -> Self {
        Self {
            mode,
            gravity: Vec3::new(0.0, -9.81, 0.0),
        }
    }
}

struct Backend3D {
    pipeline: rapier3d::prelude::PhysicsPipeline,
    islands: rapier3d::prelude::IslandManager,
    broad_phase: rapier3d::prelude::DefaultBroadPhase,
    narrow_phase: rapier3d::prelude::NarrowPhase,
    bodies: rapier3d::prelude::RigidBodySet,
    colliders: rapier3d::prelude::ColliderSet,
    impulse_joints: rapier3d::prelude::ImpulseJointSet,
    multibody_joints: rapier3d::prelude::MultibodyJointSet,
    ccd: rapier3d::prelude::CCDSolver,
    handles: HashMap<Uuid, rapier3d::prelude::RigidBodyHandle>,
}

impl Backend3D {
    fn new() -> Self {
        Self {
            pipeline: rapier3d::prelude::PhysicsPipeline::new(),
            islands: rapier3d::prelude::IslandManager::new(),
            broad_phase: rapier3d::prelude::DefaultBroadPhase::new(),
            narrow_phase: rapier3d::prelude::NarrowPhase::new(),
            bodies: rapier3d::prelude::RigidBodySet::new(),
            colliders: rapier3d::prelude::ColliderSet::new(),
            impulse_joints: rapier3d::prelude::ImpulseJointSet::new(),
            multibody_joints: rapier3d::prelude::MultibodyJointSet::new(),
            ccd: rapier3d::prelude::CCDSolver::new(),
            handles: HashMap::new(),
        }
    }

    fn sync_and_step(&mut self, world: &mut LuroWorld, gravity: Vec3, dt: f32) {
        use rapier3d::prelude::*;

        // 1. Register any new physics entities & sync kinematic bodies from ECS
        let mut to_register = Vec::new();
        for (entity, (stable, transform, rb_kind)) in world
            .ecs
            .query::<(&StableId, &Transform3D, &RigidBodyKind)>()
            .iter()
        {
            if let Some(&handle) = self.handles.get(&stable.0) {
                if *rb_kind == RigidBodyKind::Kinematic {
                    if let Some(body) = self.bodies.get_mut(handle) {
                        body.set_next_kinematic_translation(vector![
                            transform.position.x,
                            transform.position.y,
                            transform.position.z
                        ]);
                    }
                }
            } else {
                let collider = world
                    .ecs
                    .get::<&LuroColliderShape>(entity)
                    .ok()
                    .map(|c| (*c).clone())
                    .unwrap_or(LuroColliderShape::Box {
                        half_extents: [0.5, 0.5, 0.5],
                    });
                to_register.push((stable.0, *transform, *rb_kind, collider));
            }
        }

        for (uuid, transform, rb_kind, shape) in to_register {
            let mut builder = match rb_kind {
                RigidBodyKind::Static => RigidBodyBuilder::fixed(),
                RigidBodyKind::Dynamic => RigidBodyBuilder::dynamic(),
                RigidBodyKind::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            };
            builder = builder.translation(vector![
                transform.position.x,
                transform.position.y,
                transform.position.z
            ]);
            let rb_handle = self.bodies.insert(builder.build());

            let col = match shape {
                LuroColliderShape::Box { half_extents } => {
                    ColliderBuilder::cuboid(half_extents[0], half_extents[1], half_extents[2])
                }
                LuroColliderShape::Sphere { radius } => ColliderBuilder::ball(radius),
                LuroColliderShape::Capsule {
                    half_height,
                    radius,
                } => ColliderBuilder::capsule_y(half_height, radius),
            }
            .restitution(0.2)
            .friction(0.7)
            .build();

            self.colliders
                .insert_with_parent(col, rb_handle, &mut self.bodies);
            self.handles.insert(uuid, rb_handle);
        }

        // 2. Step Rapier 3D
        let mut params = IntegrationParameters::default();
        params.dt = dt.clamp(1.0 / 240.0, 0.05);
        let g = vector![gravity.x, gravity.y, gravity.z];

        self.pipeline.step(
            &g,
            &params,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.ccd,
            None,
            &(),
            &(),
        );

        // 3. Write dynamic body transforms back into ECS
        for (_entity, (stable, transform, rb_kind)) in world
            .ecs
            .query_mut::<(&StableId, &mut Transform3D, &RigidBodyKind)>()
        {
            if *rb_kind == RigidBodyKind::Dynamic {
                if let Some(&handle) = self.handles.get(&stable.0) {
                    if let Some(body) = self.bodies.get(handle) {
                        let t = body.translation();
                        let r = body.rotation();
                        transform.position = Vec3::new(t.x, t.y, t.z);
                        transform.rotation = Quat::from_xyzw(r.i, r.j, r.k, r.w);
                    }
                }
            }
        }
    }
}

struct Backend2D {
    pipeline: rapier2d::prelude::PhysicsPipeline,
    islands: rapier2d::prelude::IslandManager,
    broad_phase: rapier2d::prelude::DefaultBroadPhase,
    narrow_phase: rapier2d::prelude::NarrowPhase,
    bodies: rapier2d::prelude::RigidBodySet,
    colliders: rapier2d::prelude::ColliderSet,
    impulse_joints: rapier2d::prelude::ImpulseJointSet,
    multibody_joints: rapier2d::prelude::MultibodyJointSet,
    ccd: rapier2d::prelude::CCDSolver,
    handles: HashMap<Uuid, rapier2d::prelude::RigidBodyHandle>,
}

impl Backend2D {
    fn new() -> Self {
        Self {
            pipeline: rapier2d::prelude::PhysicsPipeline::new(),
            islands: rapier2d::prelude::IslandManager::new(),
            broad_phase: rapier2d::prelude::DefaultBroadPhase::new(),
            narrow_phase: rapier2d::prelude::NarrowPhase::new(),
            bodies: rapier2d::prelude::RigidBodySet::new(),
            colliders: rapier2d::prelude::ColliderSet::new(),
            impulse_joints: rapier2d::prelude::ImpulseJointSet::new(),
            multibody_joints: rapier2d::prelude::MultibodyJointSet::new(),
            ccd: rapier2d::prelude::CCDSolver::new(),
            handles: HashMap::new(),
        }
    }

    fn sync_and_step(&mut self, world: &mut LuroWorld, gravity: Vec3, dt: f32) {
        use rapier2d::prelude::*;

        let mut to_register = Vec::new();
        for (entity, (stable, transform, rb_kind)) in world
            .ecs
            .query::<(&StableId, &Transform3D, &RigidBodyKind)>()
            .iter()
        {
            if let Some(&handle) = self.handles.get(&stable.0) {
                if *rb_kind == RigidBodyKind::Kinematic {
                    if let Some(body) = self.bodies.get_mut(handle) {
                        body.set_next_kinematic_translation(vector![
                            transform.position.x,
                            transform.position.y
                        ]);
                    }
                }
            } else {
                let collider = world
                    .ecs
                    .get::<&LuroColliderShape>(entity)
                    .ok()
                    .map(|c| (*c).clone())
                    .unwrap_or(LuroColliderShape::Box {
                        half_extents: [0.5, 0.5, 0.5],
                    });
                to_register.push((stable.0, *transform, *rb_kind, collider));
            }
        }

        for (uuid, transform, rb_kind, shape) in to_register {
            let mut builder = match rb_kind {
                RigidBodyKind::Static => RigidBodyBuilder::fixed(),
                RigidBodyKind::Dynamic => RigidBodyBuilder::dynamic().lock_rotations(),
                RigidBodyKind::Kinematic => RigidBodyBuilder::kinematic_position_based(),
            };
            builder = builder.translation(vector![transform.position.x, transform.position.y]);
            let rb_handle = self.bodies.insert(builder.build());

            let col = match shape {
                LuroColliderShape::Box { half_extents } => {
                    ColliderBuilder::cuboid(half_extents[0], half_extents[1])
                }
                LuroColliderShape::Sphere { radius } => ColliderBuilder::ball(radius),
                LuroColliderShape::Capsule {
                    half_height,
                    radius,
                } => ColliderBuilder::capsule_y(half_height, radius),
            }
            .restitution(0.1)
            .friction(0.6)
            .build();

            self.colliders
                .insert_with_parent(col, rb_handle, &mut self.bodies);
            self.handles.insert(uuid, rb_handle);
        }

        let mut params = IntegrationParameters::default();
        params.dt = dt.clamp(1.0 / 240.0, 0.05);
        let g = vector![gravity.x, gravity.y];

        self.pipeline.step(
            &g,
            &params,
            &mut self.islands,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.ccd,
            None,
            &(),
            &(),
        );

        for (_entity, (stable, transform, rb_kind)) in world
            .ecs
            .query_mut::<(&StableId, &mut Transform3D, &RigidBodyKind)>()
        {
            if *rb_kind == RigidBodyKind::Dynamic {
                if let Some(&handle) = self.handles.get(&stable.0) {
                    if let Some(body) = self.bodies.get(handle) {
                        let t = body.translation();
                        transform.position.x = t.x;
                        transform.position.y = t.y;
                    }
                }
            }
        }
    }
}

/// Unified 2D/3D Rapier physics engine attached to `LuroRuntime` and `luro-editor` Play Mode.
pub struct PhysicsWorld {
    pub config: PhysicsConfig,
    pub stepped_ticks: u64,
    backend_3d: Backend3D,
    backend_2d: Backend2D,
}

impl PhysicsWorld {
    pub fn new(mode: SceneMode) -> Self {
        Self {
            config: PhysicsConfig::for_mode(mode),
            stepped_ticks: 0,
            backend_3d: Backend3D::new(),
            backend_2d: Backend2D::new(),
        }
    }

    pub fn reset(&mut self, mode: SceneMode) {
        self.config = PhysicsConfig::for_mode(mode);
        self.stepped_ticks = 0;
        self.backend_3d = Backend3D::new();
        self.backend_2d = Backend2D::new();
    }

    pub fn step(&mut self, world: &mut LuroWorld, fixed_dt: f32) {
        match self.config.mode {
            SceneMode::D3 => self
                .backend_3d
                .sync_and_step(world, self.config.gravity, fixed_dt),
            SceneMode::D2 => self
                .backend_2d
                .sync_and_step(world, self.config.gravity, fixed_dt),
        }
        self.stepped_ticks += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::{EntityBlueprint, SceneDocument};

    #[test]
    fn rapier3d_drops_dynamic_box_onto_static_floor() {
        let mut scene = SceneDocument::new("PhysicsDrop", SceneMode::D3);

        let mut floor = EntityBlueprint::new("Floor");
        floor.rigid_body = Some(RigidBodyKind::Static);
        floor.collider = Some(LuroColliderShape::Box {
            half_extents: [10.0, 0.5, 10.0],
        });
        floor.transform = Transform3D::from_xyz(0.0, -0.5, 0.0);

        let mut box_bp = EntityBlueprint::new("FallingBox");
        box_bp.rigid_body = Some(RigidBodyKind::Dynamic);
        box_bp.collider = Some(LuroColliderShape::Box {
            half_extents: [0.5, 0.5, 0.5],
        });
        box_bp.transform = Transform3D::from_xyz(0.0, 5.0, 0.0);
        let box_id = box_bp.uuid;

        scene.entities.push(floor);
        scene.entities.push(box_bp);

        let mut world = LuroWorld::from_scene(&scene);
        let mut physics = PhysicsWorld::new(SceneMode::D3);

        for _ in 0..120 {
            physics.step(&mut world, 1.0 / 60.0);
        }

        let entity = world.entity_by_uuid(box_id).unwrap();
        let y = world.ecs.get::<&Transform3D>(entity).unwrap().position.y;
        assert!(y < 2.0 && y > 0.2, "Box should rest near y=0.5, got {y}");
    }
}
