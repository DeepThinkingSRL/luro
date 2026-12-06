//! Unified Rapier 2D & 3D physics simulation, Kinematic Character Controller with wall sliding,
//! and dynamic A* `NavGrid` pathfinding for Luro Engine.

use glam::{Quat, Vec3};
use luro_core::{
    ColliderShape as LuroColliderShape, LuroWorld, MeshComponent, Name, RigidBodyKind, SceneMode,
    StableId, Tag, Transform3D,
};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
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

/// Dynamic 2.5D navigation grid for A* pathfinding over 3D terrain & static obstacles.
/// Marks cells blocked based on static colliders/landmarks and terrain slope.
#[derive(Debug, Clone)]
pub struct NavGrid {
    pub origin_x: f32,
    pub origin_z: f32,
    pub cell_size: f32,
    pub width: usize,
    pub depth: usize,
    pub max_slope: f32,
    blocked: Vec<bool>,
}

impl Default for NavGrid {
    fn default() -> Self {
        Self::new(24.0, 1.0)
    }
}

impl NavGrid {
    /// Creates a square navigation grid covering `[-half_extent, +half_extent]` on X and Z.
    pub fn new(half_extent: f32, cell_size: f32) -> Self {
        let cell = cell_size.max(0.25);
        let span = (half_extent * 2.0 / cell).ceil().max(4.0) as usize;
        Self {
            origin_x: -half_extent,
            origin_z: -half_extent,
            cell_size: cell,
            width: span,
            depth: span,
            max_slope: 0.72,
            blocked: vec![false; span * span],
        }
    }

    pub fn clear(&mut self) {
        self.blocked.fill(false);
    }

    #[inline]
    fn idx(&self, gx: usize, gz: usize) -> usize {
        gz * self.width + gx
    }

    pub fn is_walkable(&self, gx: usize, gz: usize) -> bool {
        gx < self.width && gz < self.depth && !self.blocked[self.idx(gx, gz)]
    }

    pub fn set_blocked(&mut self, gx: usize, gz: usize, is_blocked: bool) {
        if gx < self.width && gz < self.depth {
            let i = self.idx(gx, gz);
            self.blocked[i] = is_blocked;
        }
    }

    pub fn blocked_cell_count(&self) -> usize {
        self.blocked.iter().filter(|&&b| b).count()
    }

    pub fn world_to_grid(&self, x: f32, z: f32) -> Option<(usize, usize)> {
        let gx = ((x - self.origin_x) / self.cell_size).floor() as isize;
        let gz = ((z - self.origin_z) / self.cell_size).floor() as isize;
        if gx >= 0 && gz >= 0 && (gx as usize) < self.width && (gz as usize) < self.depth {
            Some((gx as usize, gz as usize))
        } else {
            None
        }
    }

    pub fn grid_to_world(&self, gx: usize, gz: usize) -> Vec3 {
        Vec3::new(
            self.origin_x + (gx as f32 + 0.5) * self.cell_size,
            0.0,
            self.origin_z + (gz as f32 + 0.5) * self.cell_size,
        )
    }

    /// Rebuilds obstacle & terrain-slope walkability from the live ECS `world`.
    pub fn rebuild_from_world<F>(&mut self, world: &LuroWorld, height_sampler: F, agent_radius: f32)
    where
        F: Fn(f32, f32) -> f32,
    {
        self.clear();
        let pad = agent_radius.max(0.2);

        // 1. Mark steep terrain slopes as non-walkable
        let eps = (self.cell_size * 0.5).max(0.35);
        for gz in 0..self.depth {
            for gx in 0..self.width {
                let p = self.grid_to_world(gx, gz);
                let dx = (height_sampler(p.x + eps, p.z) - height_sampler(p.x - eps, p.z))
                    / (2.0 * eps);
                let dz = (height_sampler(p.x, p.z + eps) - height_sampler(p.x, p.z - eps))
                    / (2.0 * eps);
                let slope = (dx * dx + dz * dz).sqrt();
                if slope > self.max_slope {
                    self.set_blocked(gx, gz, true);
                }
            }
        }

        // 2. Mark static obstacles from colliders and solid architectural/prop meshes
        for (entity, transform) in world.ecs.query::<&Transform3D>().iter() {
            if let Ok(tag) = world.ecs.get::<&Tag>(entity) {
                if tag.0 == "Player" || tag.0 == "Enemy" || tag.0 == "Collectible" {
                    continue;
                }
            }
            let mesh_uri = world
                .ecs
                .get::<&MeshComponent>(entity)
                .ok()
                .map(|m| m.mesh_uri.clone())
                .unwrap_or_default();
            if mesh_uri == "procedural://terrain"
                || mesh_uri == "builtin://plane"
                || mesh_uri == "builtin://water"
            {
                continue;
            }

            let rb_kind = world.ecs.get::<&RigidBodyKind>(entity).ok().map(|r| *r);
            let collider = world
                .ecs
                .get::<&LuroColliderShape>(entity)
                .ok()
                .map(|c| (*c).clone());

            let footprint = obstacle_footprint_xz(rb_kind, collider.as_ref(), &mesh_uri, transform);
            if let Some((hx, hz)) = footprint {
                let min_x = transform.position.x - (hx + pad);
                let max_x = transform.position.x + (hx + pad);
                let min_z = transform.position.z - (hz + pad);
                let max_z = transform.position.z + (hz + pad);

                let gx_min = (((min_x - self.origin_x) / self.cell_size).floor() as isize)
                    .clamp(0, self.width as isize - 1) as usize;
                let gx_max = (((max_x - self.origin_x) / self.cell_size).floor() as isize)
                    .clamp(0, self.width as isize - 1) as usize;
                let gz_min = (((min_z - self.origin_z) / self.cell_size).floor() as isize)
                    .clamp(0, self.depth as isize - 1) as usize;
                let gz_max = (((max_z - self.origin_z) / self.cell_size).floor() as isize)
                    .clamp(0, self.depth as isize - 1) as usize;

                for gz in gz_min..=gz_max {
                    for gx in gx_min..=gx_max {
                        self.set_blocked(gx, gz, true);
                    }
                }
            }
        }
    }

    fn nearest_walkable(&self, gx: usize, gz: usize, max_radius: isize) -> Option<(usize, usize)> {
        if self.is_walkable(gx, gz) {
            return Some((gx, gz));
        }
        for r in 1..=max_radius {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dz.abs() != r {
                        continue;
                    }
                    let nx = gx as isize + dx;
                    let nz = gz as isize + dz;
                    if nx >= 0
                        && nz >= 0
                        && (nx as usize) < self.width
                        && (nz as usize) < self.depth
                        && self.is_walkable(nx as usize, nz as usize)
                    {
                        return Some((nx as usize, nz as usize));
                    }
                }
            }
        }
        None
    }

    /// Computes a smooth 8-directional A* path in world XZ space from `start` to `goal`.
    pub fn find_path(&self, start: Vec3, goal: Vec3) -> Option<Vec<Vec3>> {
        let s_raw = self.world_to_grid(start.x, start.z)?;
        let g_raw = self.world_to_grid(goal.x, goal.z)?;
        let start_cell = self.nearest_walkable(s_raw.0, s_raw.1, 3)?;
        let goal_cell = self.nearest_walkable(g_raw.0, g_raw.1, 3)?;

        if start_cell == goal_cell {
            return Some(vec![goal]);
        }

        #[derive(Copy, Clone, Eq, PartialEq)]
        struct Node {
            f_cost: u32,
            g_cost: u32,
            pos: (usize, usize),
        }
        impl Ord for Node {
            fn cmp(&self, other: &Self) -> Ordering {
                other
                    .f_cost
                    .cmp(&self.f_cost)
                    .then_with(|| other.g_cost.cmp(&self.g_cost))
            }
        }
        impl PartialOrd for Node {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }

        let total = self.width * self.depth;
        let mut g_score = vec![u32::MAX; total];
        let mut came_from: Vec<Option<(usize, usize)>> = vec![None; total];
        let mut open = BinaryHeap::new();

        let heuristic = |a: (usize, usize), b: (usize, usize)| -> u32 {
            let dx = a.0.abs_diff(b.0) as u32;
            let dz = a.1.abs_diff(b.1) as u32;
            let diag = dx.min(dz);
            let straight = dx.max(dz) - diag;
            diag * 14 + straight * 10
        };

        let start_idx = self.idx(start_cell.0, start_cell.1);
        g_score[start_idx] = 0;
        open.push(Node {
            f_cost: heuristic(start_cell, goal_cell),
            g_cost: 0,
            pos: start_cell,
        });

        const DIRS: [(isize, isize, u32); 8] = [
            (1, 0, 10),
            (-1, 0, 10),
            (0, 1, 10),
            (0, -1, 10),
            (1, 1, 14),
            (1, -1, 14),
            (-1, 1, 14),
            (-1, -1, 14),
        ];

        let mut found = false;
        while let Some(current) = open.pop() {
            if current.pos == goal_cell {
                found = true;
                break;
            }
            let cur_idx = self.idx(current.pos.0, current.pos.1);
            if current.g_cost > g_score[cur_idx] {
                continue;
            }

            for &(dx, dz, step_cost) in &DIRS {
                let nx = current.pos.0 as isize + dx;
                let nz = current.pos.1 as isize + dz;
                if nx < 0 || nz < 0 {
                    continue;
                }
                let (ux, uz) = (nx as usize, nz as usize);
                if !self.is_walkable(ux, uz) {
                    continue;
                }
                // Prevent diagonal corner cutting through solid obstacles
                if dx != 0 && dz != 0 {
                    if !self.is_walkable((current.pos.0 as isize + dx) as usize, current.pos.1)
                        || !self.is_walkable(current.pos.0, (current.pos.1 as isize + dz) as usize)
                    {
                        continue;
                    }
                }

                let next_idx = self.idx(ux, uz);
                let tentative_g = current.g_cost.saturating_add(step_cost);
                if tentative_g < g_score[next_idx] {
                    came_from[next_idx] = Some(current.pos);
                    g_score[next_idx] = tentative_g;
                    open.push(Node {
                        f_cost: tentative_g + heuristic((ux, uz), goal_cell),
                        g_cost: tentative_g,
                        pos: (ux, uz),
                    });
                }
            }
        }

        if !found {
            return None;
        }

        // Reconstruct grid path and simplify collinear waypoints
        let mut cells = Vec::new();
        let mut cur = goal_cell;
        cells.push(cur);
        while let Some(prev) = came_from[self.idx(cur.0, cur.1)] {
            cur = prev;
            if cur == start_cell {
                break;
            }
            cells.push(cur);
        }
        cells.reverse();

        let mut waypoints: Vec<Vec3> = Vec::with_capacity(cells.len());
        let mut prev_dir: Option<(isize, isize)> = None;
        let mut prev_cell = start_cell;
        for cell in cells {
            let dir = (
                cell.0 as isize - prev_cell.0 as isize,
                cell.1 as isize - prev_cell.1 as isize,
            );
            if prev_dir == Some(dir) && !waypoints.is_empty() {
                // Extend straight segment instead of emitting redundant collinear node
                if let Some(last) = waypoints.last_mut() {
                    *last = self.grid_to_world(cell.0, cell.1);
                }
            } else {
                waypoints.push(self.grid_to_world(cell.0, cell.1));
            }
            prev_dir = Some(dir);
            prev_cell = cell;
        }

        if let Some(last) = waypoints.last_mut() {
            last.x = goal.x;
            last.z = goal.z;
        }
        Some(waypoints)
    }
}

/// Computes horizontal (half_x, half_z) obstacle footprint for a static world entity.
fn obstacle_footprint_xz(
    rb_kind: Option<RigidBodyKind>,
    collider: Option<&LuroColliderShape>,
    mesh_uri: &str,
    transform: &Transform3D,
) -> Option<(f32, f32)> {
    if let (Some(RigidBodyKind::Static), Some(col)) = (rb_kind, collider) {
        match *col {
            LuroColliderShape::Box { half_extents } => {
                // Skip giant flat ground floors
                if half_extents[0] > 8.0 && half_extents[2] > 8.0 && half_extents[1] <= 0.6 {
                    return None;
                }
                return Some((half_extents[0].max(0.25), half_extents[2].max(0.25)));
            }
            LuroColliderShape::Sphere { radius } => return Some((radius, radius)),
            LuroColliderShape::Capsule { radius, .. } => return Some((radius, radius)),
        }
    }

    // Fallback for landmark meshes that might not carry an explicit collider in older `.lscene` files
    let sx = transform.scale.x.abs().max(0.2);
    let sz = transform.scale.z.abs().max(0.2);
    match mesh_uri {
        "builtin://house" => Some((1.55 * sx, 1.55 * sz)),
        "builtin://tower" => Some((1.25 * sx, 1.25 * sz)),
        "builtin://rock" => Some((0.75 * sx, 0.75 * sz)),
        "builtin://pine_tree" => Some((0.45 * sx, 0.45 * sz)),
        "builtin://ruin_arch" => Some((1.25 * sx, 0.55 * sz)),
        _ => None,
    }
}

/// Lightweight deterministic horizontal collision resolution with **wall sliding** against static
/// obstacles in `LuroWorld`. Used both standalone and as a safety net alongside Rapier.
pub fn resolve_horizontal_collision_3d(
    world: &LuroWorld,
    self_uuid: Uuid,
    current_pos: Vec3,
    desired_pos: Vec3,
    agent_radius: f32,
) -> Vec3 {
    let mut pos = desired_pos;
    let r = agent_radius.max(0.2);

    // Run 2 projection passes so corner sliding resolves cleanly without snagging
    for _ in 0..2 {
        for (entity, (stable, transform)) in world.ecs.query::<(&StableId, &Transform3D)>().iter() {
            if stable.0 == self_uuid {
                continue;
            }
            if let Ok(tag) = world.ecs.get::<&Tag>(entity) {
                if tag.0 == "Collectible" || tag.0 == "Player" || tag.0 == "Enemy" {
                    continue;
                }
            }
            if let Ok(name) = world.ecs.get::<&Name>(entity) {
                let ln = name.0.to_lowercase();
                if ln.contains("terrain") || ln.contains("ground") || ln.contains("floor") {
                    continue;
                }
            }
            let mesh_uri = world
                .ecs
                .get::<&MeshComponent>(entity)
                .ok()
                .map(|m| m.mesh_uri.clone())
                .unwrap_or_default();
            if mesh_uri == "procedural://terrain"
                || mesh_uri == "builtin://plane"
                || mesh_uri == "builtin://water"
            {
                continue;
            }
            let rb_kind = world.ecs.get::<&RigidBodyKind>(entity).ok().map(|k| *k);
            let collider = world
                .ecs
                .get::<&LuroColliderShape>(entity)
                .ok()
                .map(|c| (*c).clone());

            let Some((hx, hz)) = obstacle_footprint_xz(rb_kind, collider.as_ref(), &mesh_uri, transform) else {
                continue;
            };

            let min_x = transform.position.x - hx;
            let max_x = transform.position.x + hx;
            let min_z = transform.position.z - hz;
            let max_z = transform.position.z + hz;

            let closest_x = pos.x.clamp(min_x, max_x);
            let closest_z = pos.z.clamp(min_z, max_z);
            let dx = pos.x - closest_x;
            let dz = pos.z - closest_z;
            let dist_sq = dx * dx + dz * dz;

            if dist_sq < r * r {
                if dist_sq > 1e-6 {
                    // Push out along the surface normal (preserves tangential velocity = wall sliding!)
                    let dist = dist_sq.sqrt();
                    let push = r - dist;
                    pos.x += (dx / dist) * push;
                    pos.z += (dz / dist) * push;
                } else {
                    // Center is inside AABB: slide back along minimum penetration axis
                    let pen_left = (pos.x - min_x).abs();
                    let pen_right = (max_x - pos.x).abs();
                    let pen_front = (pos.z - min_z).abs();
                    let pen_back = (max_z - pos.z).abs();
                    let m = pen_left.min(pen_right).min(pen_front).min(pen_back);
                    if (m - pen_left).abs() < 1e-4 {
                        pos.x = min_x - r;
                    } else if (m - pen_right).abs() < 1e-4 {
                        pos.x = max_x + r;
                    } else if (m - pen_front).abs() < 1e-4 {
                        pos.z = min_z - r;
                    } else {
                        pos.z = max_z + r;
                    }
                }
            }
        }
    }

    // Prevent runaway tunneling if an obstacle completely enveloped the point
    if (pos - current_pos).length_squared() > 25.0 {
        return current_pos;
    }
    pos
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
    query_pipeline: rapier3d::prelude::QueryPipeline,
    handles: HashMap<Uuid, rapier3d::prelude::RigidBodyHandle>,
    terrain_collider: Option<rapier3d::prelude::ColliderHandle>,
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
            query_pipeline: rapier3d::prelude::QueryPipeline::new(),
            handles: HashMap::new(),
            terrain_collider: None,
        }
    }

    fn sync_terrain_heightfield(&mut self, grid_size: usize, world_size: f32, heights: &[f32]) {
        use rapier3d::prelude::*;

        if grid_size < 2 || heights.len() < grid_size * grid_size || world_size <= 0.01 {
            return;
        }
        if let Some(old_handle) = self.terrain_collider.take() {
            self.colliders.remove(
                old_handle,
                &mut self.islands,
                &mut self.bodies,
                true,
            );
        }

        // Parry/Rapier3D HeightField maps row (r) -> Z axis and col (c) -> X axis.
        // EditableTerrain stores `heights[z * grid_size + x]`, so `heights[r * n + c]` matches 1:1.
        let n = grid_size;
        let matrix = DMatrix::from_fn(n, n, |r, c| heights[r * n + c]);
        let col = ColliderBuilder::heightfield(matrix, vector![world_size, 1.0, world_size])
            .restitution(0.15)
            .friction(0.85)
            .build();
        let handle = self.colliders.insert(col);
        self.terrain_collider = Some(handle);
        self.query_pipeline.update(&self.colliders);
    }

    fn register_missing_entities(&mut self, world: &LuroWorld) {
        use rapier3d::prelude::*;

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
                // If a real sculpted heightfield collider is active, skip the flat placeholder box on `procedural://terrain`
                if self.terrain_collider.is_some() {
                    if let Ok(mesh) = world.ecs.get::<&MeshComponent>(entity) {
                        if mesh.mesh_uri == "procedural://terrain" {
                            continue;
                        }
                    }
                }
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

        self.query_pipeline.update(&self.colliders);
    }

    fn move_character(
        &mut self,
        world: &LuroWorld,
        entity_uuid: Uuid,
        current_pos: Vec3,
        desired_translation: Vec3,
        half_height: f32,
        radius: f32,
        dt: f32,
    ) -> Vec3 {
        use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
        use rapier3d::prelude::*;

        self.register_missing_entities(world);

        let shape = Capsule::new_y(half_height.max(0.1), radius.max(0.15));
        let start_iso = Isometry::translation(current_pos.x, current_pos.y, current_pos.z);
        let mut controller = KinematicCharacterController::default();
        controller.slide = true;
        controller.max_slope_climb_angle = 48.0_f32.to_radians();
        controller.autostep = Some(CharacterAutostep {
            max_height: CharacterLength::Absolute(0.35),
            min_width: CharacterLength::Absolute(0.2),
            include_dynamic_bodies: false,
        });

        let mut filter = QueryFilter::default();
        if let Some(&rb_handle) = self.handles.get(&entity_uuid) {
            filter = filter.exclude_rigid_body(rb_handle);
        }

        let effective = controller.move_shape(
            dt.clamp(1.0 / 240.0, 0.05),
            &self.bodies,
            &self.colliders,
            &self.query_pipeline,
            &shape,
            &start_iso,
            vector![
                desired_translation.x,
                desired_translation.y,
                desired_translation.z
            ],
            filter,
            |_| {},
        );

        Vec3::new(
            effective.translation.x,
            effective.translation.y,
            effective.translation.z,
        )
    }

    fn sync_and_step(&mut self, world: &mut LuroWorld, gravity: Vec3, dt: f32) {
        use rapier3d::prelude::*;

        self.register_missing_entities(world);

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
            Some(&mut self.query_pipeline),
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

    /// Builds or replaces the real Rapier 3D `HeightField` static collider matching `EditableTerrain`.
    pub fn sync_terrain_heightfield(&mut self, grid_size: usize, world_size: f32, heights: &[f32]) {
        if self.config.mode == SceneMode::D3 {
            self.backend_3d
                .sync_terrain_heightfield(grid_size, world_size, heights);
        }
    }

    /// Moves a 3D capsule character against static/dynamic Rapier colliders with wall sliding & autostep.
    pub fn move_character_3d(
        &mut self,
        world: &LuroWorld,
        entity_uuid: Uuid,
        current_pos: Vec3,
        desired_translation: Vec3,
        half_height: f32,
        radius: f32,
        dt: f32,
    ) -> Vec3 {
        if self.config.mode != SceneMode::D3 {
            return desired_translation;
        }
        self.backend_3d.move_character(
            world,
            entity_uuid,
            current_pos,
            desired_translation,
            half_height,
            radius,
            dt,
        )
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

    #[test]
    fn navgrid_astar_routes_around_static_wall_and_steep_cliff() {
        let mut scene = SceneDocument::new("NavTest", SceneMode::D3);

        // Place a solid wall blocking z = 0 from x = -4..4
        let mut wall = EntityBlueprint::new("StoneWall");
        wall.transform = Transform3D::from_xyz(0.0, 1.0, 0.0);
        wall.rigid_body = Some(RigidBodyKind::Static);
        wall.collider = Some(LuroColliderShape::Box {
            half_extents: [4.0, 1.5, 0.6],
        });
        scene.entities.push(wall);

        let world = LuroWorld::from_scene(&scene);
        let mut nav = NavGrid::new(16.0, 1.0);
        nav.rebuild_from_world(&world, |_, _| 0.0, 0.45);

        assert!(nav.blocked_cell_count() >= 8);
        let path = nav
            .find_path(Vec3::new(0.0, 0.0, 4.0), Vec3::new(0.0, 0.0, -4.0))
            .expect("A* should find a route around the wall");

        assert!(path.len() >= 2, "Path should detour around wall: {path:?}");
        // Verify at least one waypoint steps outside the wall X range (|x| > 4.0)
        assert!(
            path.iter().any(|p| p.x.abs() > 4.0),
            "Expected detour around wall, got {path:?}"
        );
    }

    #[test]
    fn rapier3d_character_controller_slides_along_wall_without_penetrating() {
        let mut scene = SceneDocument::new("WallSlideTest", SceneMode::D3);

        let mut wall = EntityBlueprint::new("BarrierWall");
        wall.transform = Transform3D::from_xyz(2.0, 1.0, 0.0);
        wall.rigid_body = Some(RigidBodyKind::Static);
        wall.collider = Some(LuroColliderShape::Box {
            half_extents: [0.5, 2.0, 5.0],
        });
        scene.entities.push(wall);

        let mut player = EntityBlueprint::new("Hero");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.8, 1.0, 0.0);
        player.rigid_body = Some(RigidBodyKind::Kinematic);
        player.collider = Some(LuroColliderShape::Capsule {
            half_height: 0.5,
            radius: 0.35,
        });
        let player_id = player.uuid;
        scene.entities.push(player);

        let world = LuroWorld::from_scene(&scene);
        let mut physics = PhysicsWorld::new(SceneMode::D3);

        // Push diagonally into the wall (+X blocked at x=1.5, +Z should slide freely!)
        let mut pos = Vec3::new(0.8, 1.0, 0.0);
        for _ in 0..30 {
            let delta = physics.move_character_3d(
                &world,
                player_id,
                pos,
                Vec3::new(0.15, 0.0, 0.12),
                0.5,
                0.35,
                1.0 / 60.0,
            );
            pos += delta;
        }

        assert!(
            pos.x < 1.25,
            "Character should be stopped by wall face at x=1.5 - radius, got x={}",
            pos.x
        );
        assert!(
            pos.z > 2.5,
            "Character should slide smoothly along +Z wall face, got z={}",
            pos.z
        );
    }

    #[test]
    fn rapier3d_heightfield_collider_supports_box_on_sculpted_hill() {
        let n = 33usize;
        let world_size = 32.0f32;
        let mut heights = vec![0.0f32; n * n];
        // Sculpt an asymmetric plateau hill at (x = +6.0, z = -4.0) with height = 3.5
        for z in 0..n {
            let wz = ((z as f32 / (n - 1) as f32) - 0.5) * world_size;
            for x in 0..n {
                let wx = ((x as f32 / (n - 1) as f32) - 0.5) * world_size;
                let dist = ((wx - 6.0).powi(2) + (wz + 4.0).powi(2)).sqrt();
                if dist < 4.5 {
                    heights[z * n + x] = 3.5;
                }
            }
        }

        let mut scene = SceneDocument::new("TerrainPhysics", SceneMode::D3);
        let mut hill_box = EntityBlueprint::new("HillCrate");
        hill_box.rigid_body = Some(RigidBodyKind::Dynamic);
        hill_box.collider = Some(LuroColliderShape::Box {
            half_extents: [0.5, 0.5, 0.5],
        });
        hill_box.transform = Transform3D::from_xyz(6.0, 7.0, -4.0);
        let hill_id = hill_box.uuid;

        let mut valley_box = EntityBlueprint::new("ValleyCrate");
        valley_box.rigid_body = Some(RigidBodyKind::Dynamic);
        valley_box.collider = Some(LuroColliderShape::Box {
            half_extents: [0.5, 0.5, 0.5],
        });
        valley_box.transform = Transform3D::from_xyz(-6.0, 4.0, 4.0);
        let valley_id = valley_box.uuid;

        scene.entities.push(hill_box);
        scene.entities.push(valley_box);

        let mut world = LuroWorld::from_scene(&scene);
        let mut physics = PhysicsWorld::new(SceneMode::D3);
        physics.sync_terrain_heightfield(n, world_size, &heights);

        for _ in 0..180 {
            physics.step(&mut world, 1.0 / 60.0);
        }

        let hill_y = world
            .ecs
            .get::<&Transform3D>(world.entity_by_uuid(hill_id).unwrap())
            .unwrap()
            .position
            .y;
        let valley_y = world
            .ecs
            .get::<&Transform3D>(world.entity_by_uuid(valley_id).unwrap())
            .unwrap()
            .position
            .y;

        assert!(
            hill_y > 3.6 && hill_y < 4.5,
            "Hill box should rest on y=3.5 plateau (center ~4.0), got {hill_y}"
        );
        assert!(
            valley_y > 0.2 && valley_y < 1.1,
            "Valley box should rest on y=0.0 floor (center ~0.5), got {valley_y}"
        );
    }
}
