//! Memory-only WebGPU / WASM Runtime Bridge (`WebRuntimeBridge`).
//!
//! Designed for `wasm32-unknown-unknown` browser & itch.io builds: loads `.lscene` RON
//! directly from memory (zero `std::fs` / `std::net` calls), accepts JS keyboard/gamepad/touch
//! events, and advances deterministic gameplay + physics + HUD state cleanly at fixed timesteps.

use luro_core::{LuroWorld, SceneDocument, SceneError};
use luro_input::{InputMap, InputSource, InputState};
use luro_physics::PhysicsWorld;
use luro_stdlib::{GamePlayStatus, StdlibRuntimeState};
use serde::{Deserialize, Serialize};

/// Lightweight JSON-serializable HUD & gameplay snapshot returned to JS/WebGPU every frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WebFrameSummary {
    pub scene_name: String,
    pub entity_count: usize,
    pub player_hp: f32,
    pub player_max_hp: f32,
    pub score: u32,
    pub enemies_defeated: u32,
    pub status: String,
    pub elapsed: f32,
}

/// Pure in-memory runtime bridge ready for `wasm-bindgen` / WebGPU canvas loops.
pub struct WebRuntimeBridge {
    pub world: LuroWorld,
    pub physics: PhysicsWorld,
    pub input: InputState,
    pub stdlib: StdlibRuntimeState,
}

impl WebRuntimeBridge {
    /// Initializes a playable web runtime directly from an in-memory `.lscene` RON string.
    pub fn from_scene_ron(scene_ron: &str) -> Result<Self, SceneError> {
        let doc = SceneDocument::from_ron_str(scene_ron)?;
        let world = LuroWorld::from_scene(&doc);
        let mut physics = PhysicsWorld::new(doc.mode);
        if let Some(td) = &doc.terrain_data {
            let gs = td.grid_size as usize;
            if gs >= 4 && td.heights.len() == gs * gs {
                physics.sync_terrain_heightfield(gs, td.world_size, &td.heights);
            }
        }
        Ok(Self {
            world,
            physics,
            input: InputState::new(InputMap::default_action_map()),
            stdlib: StdlibRuntimeState::default(),
        })
    }

    pub fn set_key(&mut self, key: &str, pressed: bool) {
        self.input.set_source(InputSource::Key(key.to_string()), pressed);
    }

    pub fn set_analog_axes(&mut self, move_x: f32, move_y: f32) {
        self.input.set_axis("move_x", move_x);
        self.input.set_axis("move_y", move_y);
    }

    pub fn step(&mut self, dt_secs: f32) -> WebFrameSummary {
        let dt = dt_secs.clamp(0.001, 0.05);
        self.stdlib
            .tick_with_physics(&mut self.world, &mut self.physics, &self.input, dt, |_, _| 0.0);
        self.physics.step(&mut self.world, dt);
        self.world.propagate_transforms();
        self.input.begin_frame();

        let status = match self.stdlib.game_status {
            GamePlayStatus::Playing => "Playing",
            GamePlayStatus::Victory => "Victory",
            GamePlayStatus::Defeated => "Defeated",
        };
        WebFrameSummary {
            scene_name: self.world.scene_name.clone(),
            entity_count: self.world.entity_count(),
            player_hp: self.stdlib.player_hp,
            player_max_hp: self.stdlib.player_max_hp,
            score: self.stdlib.score,
            enemies_defeated: self.stdlib.enemies_defeated,
            status: status.to_string(),
            elapsed: self.stdlib.elapsed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

    #[test]
    fn web_runtime_bridge_steps_scene_without_filesystem_or_udp() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let ron = doc.to_ron_pretty().expect("serialize starter");
        let mut web = WebRuntimeBridge::from_scene_ron(&ron).expect("boot web bridge");
        web.set_key("W", true);
        let summary = web.step(1.0 / 60.0);
        assert_eq!(summary.scene_name, doc.name);
        assert!(summary.entity_count >= 4);
        assert_eq!(summary.status, "Playing");
        assert!(summary.elapsed > 0.0);
    }
}
