//! Unified 2D/3D `wgpu` rendering engine, glTF 2.0 loader, procedural meshes, grid, and gizmos.

pub mod mesh;
pub mod wgpu_renderer;

use glam::{Mat4, Vec3, Vec4};
use luro_core::{LuroWorld, SceneMode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use mesh::{load_gltf_mesh, LineVertex, MeshData, Vertex3D};
pub use wgpu_renderer::{RenderOverlayOptions, WgpuSceneRenderer};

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
    pub ortho_size: f32,
    pub aspect_ratio: f32,
    pub near: f32,
    pub far: f32,
}

impl Default for ViewportCamera {
    fn default() -> Self {
        Self {
            position: Vec3::new(5.5, 4.8, 8.5),
            target: Vec3::new(0.0, 0.8, 0.0),
            up: Vec3::Y,
            fov_degrees: 55.0,
            ortho_size: 8.0,
            aspect_ratio: 16.0 / 9.0,
            near: 0.1,
            far: 500.0,
        }
    }
}

impl ViewportCamera {
    pub fn default_2d() -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 12.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_degrees: 55.0,
            ortho_size: 8.0,
            aspect_ratio: 16.0 / 9.0,
            near: 0.1,
            far: 100.0,
        }
    }

    pub fn view_projection(&self) -> Mat4 {
        self.view_projection_for_mode(SceneMode::D3)
    }

    pub fn view_projection_for_mode(&self, mode: SceneMode) -> Mat4 {
        let aspect = self.aspect_ratio.max(0.01);
        match mode {
            SceneMode::D3 => {
                let view = Mat4::look_at_rh(self.position, self.target, self.up);
                let proj = Mat4::perspective_rh(
                    self.fov_degrees.to_radians(),
                    aspect,
                    self.near,
                    self.far,
                );
                proj * view
            }
            SceneMode::D2 => {
                let half_h = self.ortho_size * 0.5;
                let half_w = half_h * aspect;
                let view = Mat4::look_at_rh(
                    Vec3::new(self.target.x, self.target.y, 12.0),
                    Vec3::new(self.target.x, self.target.y, 0.0),
                    Vec3::Y,
                );
                let proj = Mat4::orthographic_rh(-half_w, half_w, -half_h, half_h, 0.1, 100.0);
                proj * view
            }
        }
    }

    /// Orbits the 3D editor camera smoothly around `self.target`.
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        let offset = self.position - self.target;
        let radius = offset.length().max(0.8);
        let mut yaw = offset.x.atan2(offset.z) - delta_yaw;
        let mut pitch = (offset.y / radius).clamp(-0.99, 0.99).asin() + delta_pitch;
        pitch = pitch.clamp(-1.48, 1.48);
        yaw %= std::f32::consts::TAU;

        self.position = self.target
            + Vec3::new(
                radius * pitch.cos() * yaw.sin(),
                radius * pitch.sin(),
                radius * pitch.cos() * yaw.cos(),
            );
    }

    pub fn zoom(&mut self, factor: f32, mode: SceneMode) {
        match mode {
            SceneMode::D3 => {
                let offset = self.position - self.target;
                let new_len = (offset.length() * factor).clamp(1.2, 120.0);
                self.position = self.target + offset.normalize_or_zero() * new_len;
            }
            SceneMode::D2 => {
                self.ortho_size = (self.ortho_size * factor).clamp(1.5, 60.0);
            }
        }
    }

    pub fn pan(&mut self, dx: f32, dy: f32, mode: SceneMode) {
        match mode {
            SceneMode::D3 => {
                let forward = (self.target - self.position).normalize_or_zero();
                let right = forward.cross(self.up).normalize_or_zero();
                let cam_up = right.cross(forward).normalize_or_zero();
                let dist = (self.position - self.target).length().max(1.0);
                let shift = (-right * dx + cam_up * dy) * dist * 0.002;
                self.position += shift;
                self.target += shift;
            }
            SceneMode::D2 => {
                let scale = self.ortho_size * 0.002;
                self.target.x -= dx * scale;
                self.target.y += dy * scale;
            }
        }
    }

    /// Unprojects normalized viewport coordinates `[0..1, 0..1]` into a world-space ray `(origin, dir)`.
    pub fn screen_to_ray(&self, norm_x: f32, norm_y: f32, mode: SceneMode) -> (Vec3, Vec3) {
        let ndc_x = norm_x * 2.0 - 1.0;
        let ndc_y = 1.0 - norm_y * 2.0;
        let inv_vp = self.view_projection_for_mode(mode).inverse();
        let near_p = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let far_p = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let near = near_p.truncate() / near_p.w.max(1e-6);
        let far = far_p.truncate() / far_p.w.max(1e-6);
        (near, (far - near).normalize_or_zero())
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameStats {
    pub rendered_entities: usize,
    pub draw_calls: usize,
}

/// Pluggable render backend (Headless for CI/AI Smoke Tests, `WgpuSceneRenderer` for Desktop/Steam/Mobile).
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
