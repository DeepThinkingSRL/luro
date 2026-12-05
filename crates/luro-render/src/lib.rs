//! Unified 2D/3D rendering abstraction for Luro Engine (Phase 1 integrates the full `wgpu` backend).

use glam::{Mat4, Vec3};
use luro_core::LuroWorld;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("Render backend initialization failed: {0}")]
    BackendInit(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphicsQuality {
    LowMobile,
    Medium,
    HighDesktop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewportCamera {
    pub position: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_degrees: f32,
    pub aspect_ratio: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for ViewportCamera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 4.0, 8.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_degrees: 60.0,
            aspect_ratio: 16.0 / 9.0,
            near: 0.1,
            far: 500.0,
        }
    }
}

impl ViewportCamera {
    pub fn view_projection(&self) -> Mat4 {
        let view = Mat4::look_at_rh(self.position, self.target, self.up);
        let proj = Mat4::perspective_rh(
            self.fov_degrees.to_radians(),
            self.aspect_ratio.max(0.01),
            self.near,
            self.far,
        );
        proj * view
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameStats {
    pub rendered_entities: usize,
    pub draw_calls: usize,
}

/// Pluggable render backend (Headless for CI/AI Smoke Tests, `wgpu` for Desktop/Steam/Mobile).
pub trait RenderBackend {
    fn render_world(
        &mut self,
        world: &LuroWorld,
        camera: &ViewportCamera,
    ) -> Result<FrameStats, RenderError>;
}

/// Zero-GPU backend used by headless CI tests and the AI Director's automated smoke tester.
#[derive(Debug, Default)]
pub struct HeadlessRenderer {
    pub frames_rendered: u64,
}

impl RenderBackend for HeadlessRenderer {
    fn render_world(
        &mut self,
        world: &LuroWorld,
        _camera: &ViewportCamera,
    ) -> Result<FrameStats, RenderError> {
        self.frames_rendered += 1;
        let count = world.entity_count();
        Ok(FrameStats {
            rendered_entities: count,
            draw_calls: count,
        })
    }
}
