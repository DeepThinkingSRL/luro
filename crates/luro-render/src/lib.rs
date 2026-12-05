//! Unified 2D/3D `wgpu` AAA rendering engine:
//! - 2048x2048 PCF Soft Shadow Maps
//! - Procedural PBR Albedo + Normal Map Synthesis
//! - HDR Pipeline + Multi-pass Gaussian Bloom + ACES Filmic Tone Mapping
//! - Animated Stylized Water + Additive 3D Particles VFX + Editable Terrain Heightfield

pub mod mesh;
pub mod shader_graph;
pub mod skeleton;
pub mod terrain;
pub mod textures;
pub mod wgpu_renderer;

use glam::{Mat4, Vec3, Vec4};
use luro_core::{LuroWorld, SceneMode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use mesh::{load_gltf_mesh, LineVertex, MeshData, Vertex3D};
pub use shader_graph::{validate_wgsl_with_naga, ShaderGraph, ShaderLink, ShaderNode, ShaderNodeKind};
pub use skeleton::{AnimationClip, Bone, SkinnedAsset};
pub use terrain::{EditableTerrain, TerrainBrush};
pub use wgpu_renderer::{GizmoAxis, RenderDebugMode, RenderOverlayOptions, WgpuSceneRenderer};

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
            position: Vec3::new(0.0, 6.8, 13.5),
            target: Vec3::new(0.0, 1.0, -1.5),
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

    /// Unreal-style free-fly movement relative to camera look direction.
    pub fn fly_move(&mut self, forward_amt: f32, right_amt: f32, up_amt: f32, speed: f32, dt: f32) {
        let forward = (self.target - self.position).normalize_or_zero();
        let right = forward.cross(self.up).normalize_or_zero();
        let shift = (forward * forward_amt + right * right_amt + Vec3::Y * up_amt) * speed * dt;
        self.position += shift;
        self.target += shift;
    }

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
                let new_len = (offset.length() * factor).clamp(1.2, 140.0);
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

    /// Tests if a world ray hits one of the X/Y/Z axis handles of a gizmo at `origin`.
    pub fn pick_gizmo_axis(&self, ray_origin: Vec3, ray_dir: Vec3, origin: Vec3, len: f32) -> GizmoAxis {
        let axes = [
            (GizmoAxis::X, Vec3::X),
            (GizmoAxis::Y, Vec3::Y),
            (GizmoAxis::Z, Vec3::Z),
        ];
        let mut best: Option<(f32, GizmoAxis)> = None;
        for (axis_id, axis_dir) in axes {
            if let Some((dist, t_axis)) = ray_segment_distance(ray_origin, ray_dir, origin, axis_dir, len) {
                if dist < 0.28 && t_axis > 0.15 && t_axis <= len + 0.2 {
                    if best.map(|(bd, _)| dist < bd).unwrap_or(true) {
                        best = Some((dist, axis_id));
                    }
                }
            }
        }
        best.map(|(_, a)| a).unwrap_or(GizmoAxis::None)
    }

    /// Intersects a world ray with the horizontal plane `y = plane_y`.
    pub fn ray_plane_y(&self, ray_origin: Vec3, ray_dir: Vec3, plane_y: f32) -> Option<Vec3> {
        if ray_dir.y.abs() < 1e-4 {
            return None;
        }
        let t = (plane_y - ray_origin.y) / ray_dir.y;
        if t > 0.0 && t < 300.0 {
            Some(ray_origin + ray_dir * t)
        } else {
            None
        }
    }
}

fn ray_segment_distance(ro: Vec3, rd: Vec3, seg_o: Vec3, seg_dir: Vec3, seg_len: f32) -> Option<(f32, f32)> {
    let w0 = ro - seg_o;
    let a = rd.dot(rd);
    let b = rd.dot(seg_dir);
    let c = seg_dir.dot(seg_dir);
    let d = rd.dot(w0);
    let e = seg_dir.dot(w0);
    let denom = a * c - b * b;
    if denom.abs() < 1e-5 {
        return None;
    }
    let sc = ((b * e - c * d) / denom).max(0.0);
    let tc = ((a * e - b * d) / denom).clamp(0.0, seg_len);
    let p1 = ro + rd * sc;
    let p2 = seg_o + seg_dir * tc;
    Some(((p1 - p2).length(), tc))
}

#[derive(Debug, Default, Clone, Copy)]
pub struct FrameStats {
    pub rendered_entities: usize,
    pub draw_calls: usize,
}

pub trait RenderBackend {
    fn render_world(
        &mut self,
        world: &LuroWorld,
        camera: &ViewportCamera,
    ) -> Result<FrameStats, RenderError>;
}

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
