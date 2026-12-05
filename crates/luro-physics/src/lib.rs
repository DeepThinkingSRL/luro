//! Unified 2D/3D physics interface for Luro Engine (Phase 3 wires `rapier2d` & `rapier3d`).

use glam::Vec3;
use luro_core::{LuroWorld, SceneMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsConfig {
    pub mode: SceneMode,
    pub gravity: Vec3,
}

impl PhysicsConfig {
    pub fn for_mode(mode: SceneMode) -> Self {
        match mode {
            SceneMode::D2 => Self {
                mode,
                gravity: Vec3::new(0.0, -9.81, 0.0),
            },
            SceneMode::D3 => Self {
                mode,
                gravity: Vec3::new(0.0, -9.81, 0.0),
            },
        }
    }
}

#[derive(Debug)]
pub struct PhysicsWorld {
    pub config: PhysicsConfig,
    pub stepped_ticks: u64,
}

impl PhysicsWorld {
    pub fn new(mode: SceneMode) -> Self {
        Self {
            config: PhysicsConfig::for_mode(mode),
            stepped_ticks: 0,
        }
    }

    pub fn step(&mut self, _world: &mut LuroWorld, _fixed_dt: f32) {
        self.stepped_ticks += 1;
    }
}
