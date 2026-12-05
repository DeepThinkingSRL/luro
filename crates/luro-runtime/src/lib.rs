//! Lightweight standalone game runtime (no editor UI code).
//! Powers Steam/Desktop builds, Mobile builds, and Headless Smoke Tests for the AI Director.

use luro_audio::AudioEngine;
use luro_core::{EventBus, GameClock, LuroWorld, SceneDocument};
use luro_input::{InputMap, InputState};
use luro_physics::PhysicsWorld;
use luro_render::{FrameStats, HeadlessRenderer, RenderBackend, RenderError, ViewportCamera};
use luro_scripting::{SandboxPolicy, ScriptError, ScriptHost};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("Render error: {0}")]
    Render(#[from] RenderError),
    #[error("Script error: {0}")]
    Script(#[from] ScriptError),
}

pub struct LuroRuntime {
    pub world: LuroWorld,
    pub clock: GameClock,
    pub events: EventBus,
    pub physics: PhysicsWorld,
    pub input: InputState,
    pub audio: AudioEngine,
    pub scripts: ScriptHost,
    pub camera: ViewportCamera,
}

impl LuroRuntime {
    pub fn from_scene(doc: &SceneDocument, fixed_hz: u32) -> Self {
        let world = LuroWorld::from_scene(doc);
        let physics = PhysicsWorld::new(doc.mode);
        Self {
            world,
            clock: GameClock::new(fixed_hz),
            events: EventBus::new(),
            physics,
            input: InputState::new(InputMap::default_action_map()),
            audio: AudioEngine::default(),
            scripts: ScriptHost::new(SandboxPolicy::default()),
            camera: ViewportCamera::default(),
        }
    }

    pub fn step_frame<R: RenderBackend>(
        &mut self,
        dt: f64,
        renderer: &mut R,
    ) -> Result<FrameStats, RuntimeError> {
        self.input.begin_frame();
        let fixed_steps = self.clock.advance(dt);
        let fixed_dt = self.clock.fixed_dt() as f32;

        for _ in 0..fixed_steps {
            self.physics.step(&mut self.world, fixed_dt);
        }

        self.scripts.tick_scripts(&mut self.world, dt as f32)?;
        self.world.propagate_transforms();
        let stats = renderer.render_world(&self.world, &self.camera)?;
        let _ = self.events.drain();
        Ok(stats)
    }

    /// Runs `frames` deterministic headless ticks — used by CI and AI Director Quality Gates.
    pub fn run_headless_smoke_test(&mut self, frames: u32) -> Result<FrameStats, RuntimeError> {
        let mut renderer = HeadlessRenderer::default();
        let mut last_stats = FrameStats::default();
        for _ in 0..frames {
            last_stats = self.step_frame(1.0 / 60.0, &mut renderer)?;
        }
        Ok(last_stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

    #[test]
    fn headless_smoke_test_runs_120_frames_cleanly() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let mut runtime = LuroRuntime::from_scene(&doc, 60);
        let stats = runtime
            .run_headless_smoke_test(120)
            .expect("smoke test passes");
        assert_eq!(runtime.clock.frame_count(), 120);
        assert_eq!(stats.rendered_entities, doc.entities.len());
    }
}
