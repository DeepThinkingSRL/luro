//! Unified 2D/3D `wgpu` AAA rendering engine:
//! - 2048x2048 PCF Soft Shadow Maps
//! - Procedural PBR Albedo + Normal Map Synthesis
//! - HDR Pipeline + Multi-pass Gaussian Bloom + ACES Filmic Tone Mapping
//! - Animated Stylized Water + Additive 3D Particles VFX + Editable Terrain Heightfield

pub mod hdri;
pub mod hud_renderer;
pub mod library;
pub mod foley;
pub mod speech;
pub mod soundstage;
mod performance;
pub mod acting;
pub mod facial;
pub mod grasp;
pub mod pen;
pub mod contact;
pub mod ink;
pub mod attach;
pub mod secondary;
pub mod strands;
pub mod footing;
pub mod grounding;
pub mod stride_walk;
pub mod garment_fit;
mod ground;
mod cinema_look;
pub mod stage_render;
pub mod atmosphere_render;
pub mod material_render;
pub mod finish_render;
pub mod mocap;
pub mod morph;
pub mod surface_audit;
pub mod pose_audit;
pub mod gait_audit;
pub mod presence;
pub mod choreo;
pub mod motion_quality;
pub mod movie;
pub mod mesh;
pub mod shader_graph;
pub mod skeleton;
pub mod terrain;
pub mod textures;
pub mod wgpu_renderer;

/// Resolve an acting motion source (`.bvh`, `.glb`, `.gltf` or `builtin://`) against the
/// project or packed asset root, without changing what the scene stores.
pub fn motion_uri(world: &luro_core::LuroWorld, source: &str) -> String {
    if source.starts_with("builtin://") {
        return source.into();
    }
    if let Some(root) = &world.asset_root {
        if root.extension().is_some_and(|e| e == "lpak") {
            return format!("lpak://{}#{source}", root.display());
        }
        return root.join(source).to_string_lossy().replace('\\', "/");
    }
    source.into()
}

/// Resolve once per draw item without changing the URI saved by the editor.
pub fn model_uri(world: &luro_core::LuroWorld, uri: &str) -> String {
    if uri.starts_with("assets/models/") && uri.ends_with(".glb") {
        if let Some(root) = &world.asset_root {
            if root.extension().is_some_and(|e| e == "lpak") {
                return format!("lpak://{}#{uri}", root.display());
            }
            return root.join(uri).to_string_lossy().replace('\\', "/");
        }
    }
    uri.into()
}

use glam::{Mat4, Vec3, Vec4};
use luro_core::{LuroWorld, SceneMode};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use hdri::{decode_radiance_hdr, generate_studio_hdri, load_hdri_from_file, HdriImage, HdriPreset};
pub use hud_renderer::{GpuHudRenderer, StandaloneHudState};
pub use mesh::{
    load_gltf_asset, load_gltf_mesh, GltfTextureRgba, LineVertex, LoadedGltfAsset, MeshData,
    Vertex3D,
};
pub use shader_graph::{validate_wgsl_with_naga, ShaderGraph, ShaderLink, ShaderNode, ShaderNodeKind};
pub use skeleton::{AnimCrossFadeState, AnimationClip, BeastAnimState, Bone, SkinnedAsset};
pub use terrain::{EditableTerrain, TerrainBrush};
pub use wgpu_renderer::{
    render_player_poses, render_world_to_png_bytes, render_world_views_to_png, GizmoAxis, GizmoVisualMode, PostProcessSettings, RenderDebugMode,
    RenderOverlayOptions, WgpuSceneRenderer,
};

/// Six-plane view frustum extracted from a `view_proj` matrix (wgpu `[0, 1]` Z depth range).
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [Vec4; 6],
}

impl Frustum {
    /// Extracts normalized Gribb-Hartmann frustum planes from `view_proj`.
    pub fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);

        let raw = [
            r3 + r0, // Left
            r3 - r0, // Right
            r3 + r1, // Bottom
            r3 - r1, // Top
            r2,      // Near (wgpu Z >= 0)
            r3 - r2, // Far  (wgpu Z <= W)
        ];

        let mut planes = [Vec4::ZERO; 6];
        for (i, p) in raw.into_iter().enumerate() {
            let len = p.truncate().length();
            planes[i] = if len > 1e-6 { p / len } else { p };
        }
        Self { planes }
    }

    /// Returns `true` if a world-space sphere `(center, radius)` is at least partially inside the frustum.
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        let r = radius.max(0.0);
        for p in &self.planes {
            let dist = p.x * center.x + p.y * center.y + p.z * center.z + p.w;
            if dist < -r {
                return false;
            }
        }
        true
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraViewPreset {
    Perspective,
    Top,
    Front,
    Side,
    Isometric,
}

impl CameraViewPreset {
    pub fn label(&self) -> &'static str {
        match self {
            CameraViewPreset::Perspective => "Perspectiva",
            CameraViewPreset::Top => "Superior (Top)",
            CameraViewPreset::Front => "Frontal (Z+)",
            CameraViewPreset::Side => "Lateral (X+)",
            CameraViewPreset::Isometric => "Isométrica",
        }
    }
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

    /// Returns camera orthonormal basis `(right, up, forward)` in world space (for 3D orientation compass).
    pub fn camera_basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.position).normalize_or_zero();
        let right = forward.cross(self.up).normalize_or_zero();
        let cam_up = right.cross(forward).normalize_or_zero();
        (right, cam_up, forward)
    }

    /// Snaps the camera around its current target to a standard Unreal/Unity view angle.
    pub fn apply_view_preset(&mut self, preset: CameraViewPreset) {
        let dist = (self.position - self.target).length().clamp(6.0, 42.0);
        match preset {
            CameraViewPreset::Perspective => {
                self.position = self.target + Vec3::new(0.0, dist * 0.45, dist * 0.90);
            }
            CameraViewPreset::Top => {
                self.position = self.target + Vec3::new(0.0, dist * 1.15, 0.15);
            }
            CameraViewPreset::Front => {
                self.position = self.target + Vec3::new(0.0, dist * 0.12, dist);
            }
            CameraViewPreset::Side => {
                self.position = self.target + Vec3::new(dist, dist * 0.12, 0.0);
            }
            CameraViewPreset::Isometric => {
                let d = dist * 0.65;
                self.position = self.target + Vec3::new(d, d * 0.85, d);
            }
        }
    }

    /// Smoothly frames an object at `center` with approximate `radius` (Unreal/Unity `F` shortcut).
    pub fn focus_on(&mut self, center: Vec3, radius: f32) {
        let dir = (self.position - self.target).normalize_or_zero();
        let dir = if dir.length_squared() < 0.01 {
            Vec3::new(0.0, 0.45, 0.89).normalize()
        } else {
            dir
        };
        let dist = (radius * 3.6).clamp(4.5, 28.0);
        self.target = center;
        self.position = center + dir * dist;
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

    /// Projects a world-space point into normalized `[0..1, 0..1]` viewport coordinates (for Marquee Box selection).
    pub fn world_to_screen_norm(&self, world_pos: Vec3, mode: SceneMode) -> Option<(f32, f32)> {
        let clip = self.view_projection_for_mode(mode) * world_pos.extend(1.0);
        if clip.w <= 1e-4 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.z < 0.0 || ndc.z > 1.0 {
            return None;
        }
        Some(((ndc.x + 1.0) * 0.5, (1.0 - ndc.y) * 0.5))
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

    /// Intersects a world ray with an arbitrary terrain heightfield `height_fn(x, z)` using
    /// progressive ray-marching + binary refinement (for accurate Sims-style ground dragging over hills).
    pub fn ray_terrain_hit<F>(&self, ray_origin: Vec3, ray_dir: Vec3, height_fn: F) -> Option<Vec3>
    where
        F: Fn(f32, f32) -> f32,
    {
        let dir = ray_dir.normalize_or_zero();
        if dir.length_squared() < 1e-6 {
            return None;
        }
        let mut prev_t = 0.2_f32;
        let prev_p = ray_origin + dir * prev_t;
        let mut prev_diff = prev_p.y - height_fn(prev_p.x, prev_p.z);

        let step = 0.65_f32;
        let mut t = prev_t + step;
        while t < 160.0 {
            let p = ray_origin + dir * t;
            let diff = p.y - height_fn(p.x, p.z);
            if diff <= 0.0 && prev_diff >= 0.0 {
                // Binary search refinement for millimeter terrain accuracy
                let mut lo = prev_t;
                let mut hi = t;
                for _ in 0..8 {
                    let mid = 0.5 * (lo + hi);
                    let mp = ray_origin + dir * mid;
                    if mp.y - height_fn(mp.x, mp.z) > 0.0 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let final_p = ray_origin + dir * (0.5 * (lo + hi));
                return Some(Vec3::new(final_p.x, height_fn(final_p.x, final_p.z), final_p.z));
            }
            prev_t = t;
            prev_diff = diff;
            t += step;
        }
        self.ray_plane_y(ray_origin, dir, 0.0)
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
    pub culled_entities: usize,
    pub instanced_batches: usize,
    pub draw_calls: usize,
    pub triangles: usize,
    pub lod_swaps: usize,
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
            culled_entities: 0,
            instanced_batches: count,
            draw_calls: count,
            triangles: count * 12,
            lod_swaps: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frustum_culling_accepts_front_objects_and_rejects_behind_camera() {
        let cam = ViewportCamera::default();
        let frustum = Frustum::from_view_proj(cam.view_projection());

        // Target is directly in front of camera
        assert!(frustum.intersects_sphere(cam.target, 1.0));
        // Point far behind the camera should be culled
        assert!(!frustum.intersects_sphere(cam.position + Vec3::new(0.0, 0.0, 40.0), 1.0));
        // Point way off to the far left outside FOV should be culled
        assert!(!frustum.intersects_sphere(Vec3::new(-120.0, 0.0, 0.0), 1.0));
    }

    #[test]
    fn shaders_wgsl_passes_naga_validation() {
        let src = include_str!("shaders.wgsl");
        shader_graph::validate_wgsl_with_naga(src).expect("shaders.wgsl must pass naga validation");
    }

    #[test]
    fn ray_terrain_hit_intersects_sloped_hill_accurately() {
        let cam = ViewportCamera {
            position: Vec3::new(0.0, 10.0, 10.0),
            target: Vec3::ZERO,
            ..Default::default()
        };
        let (ro, rd) = cam.screen_to_ray(0.5, 0.5, SceneMode::D3);
        let hit = cam
            .ray_terrain_hit(ro, rd, |x, z| 2.0 * (-((x * x + z * z) / 25.0)).exp())
            .expect("should hit hill");
        assert!(hit.y > 0.5, "Hit should land on elevated hill, got {hit:?}");
    }

    #[test]
    fn camera_view_presets_preserve_target_and_orthonormal_basis() {
        let mut cam = ViewportCamera::default();
        cam.focus_on(Vec3::new(4.0, 1.0, -2.0), 2.0);
        assert_eq!(cam.target, Vec3::new(4.0, 1.0, -2.0));
        cam.apply_view_preset(CameraViewPreset::Top);
        assert!(cam.position.y > cam.target.y + 5.0);
        let (r, u, f) = cam.camera_basis();
        assert!((r.length() - 1.0).abs() < 1e-3);
        assert!((u.length() - 1.0).abs() < 1e-3);
        assert!((f.length() - 1.0).abs() < 1e-3);
    }

    #[test]
    fn wgpu_renderer_renders_csm_instanced_frame_offscreen() {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        });
        let Some(adapter) = adapter else {
            return; // Headless CI without GPU adapter
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
        else {
            return;
        };

        let fmt = wgpu::TextureFormat::Bgra8UnormSrgb;
        let mut renderer = WgpuSceneRenderer::new(&device, &queue, fmt);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test_offscreen_target"),
            size: wgpu::Extent3d {
                width: 256,
                height: 144,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let doc = luro_core::SceneDocument::default_starter(SceneMode::D3);
        let world = LuroWorld::from_scene(&doc);
        let cam = ViewportCamera::default();
        let stats = renderer.render_to_view(
            &device,
            &queue,
            &view,
            256,
            144,
            &world,
            &cam,
            RenderOverlayOptions::default(),
        );
        assert!(stats.rendered_entities > 0);
        assert!(stats.instanced_batches > 0);
        assert!(stats.draw_calls > 0);

        // Also validate Wireframe debug pass + studio 3D GPU Asset Thumbnail rendering!
        let wire_stats = renderer.render_to_view(
            &device,
            &queue,
            &view,
            256,
            144,
            &world,
            &cam,
            RenderOverlayOptions {
                debug_mode: RenderDebugMode::Wireframe,
                brush_ring: Some((Vec3::ZERO, 3.0, [0.2, 0.95, 0.55, 0.95])),
                ..Default::default()
            },
        );
        assert!(wire_stats.draw_calls > 0);

        let (thumb_tex, _thumb_view) =
            renderer.render_mesh_thumbnail(&device, &queue, "builtin://house", [1.0, 1.0, 1.0, 1.0], 96);
        assert_eq!(thumb_tex.width(), 96);
        assert_eq!(thumb_tex.height(), 96);

        // Validate HDRI IBL + GPU Vertex Shader Skinning + Hardware MSAA 4x with Depth Resolve on real GPU!
        let hero_rig = SkinnedAsset::procedural_rigged_hero();
        renderer.upload_skinned_asset(&device, "builtin://hero", &hero_rig);
        let pose = hero_rig.evaluate_skin_matrices(1, 0.25);
        renderer.update_skin_pose(&queue, "builtin://hero", &pose);
        renderer.set_hdri_preset(&device, &queue, HdriPreset::StudioSoftbox);
        let msaa_stats = renderer.render_to_view(
            &device,
            &queue,
            &view,
            256,
            144,
            &world,
            &cam,
            RenderOverlayOptions {
                msaa_4x: true,
                graphics_quality: GraphicsQuality::HighDesktop,
                ..Default::default()
            },
        );
        assert!(msaa_stats.draw_calls > 0);
    }

    #[test]
    fn live_custom_shader_spot_light_and_chromatic_aberration_render_on_gpu() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        })) else {
            return;
        };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
        else {
            return;
        };

        let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = WgpuSceneRenderer::new(&device, &queue, fmt);
        assert!(renderer.has_custom_shader("shader://VolcanicLava"));
        assert!(renderer.has_custom_shader("shader://SciFiHologram"));
        assert!(renderer.has_custom_shader("shader://MagicCrystal"));

        // Register a freshly customized ShaderGraph on GPU
        let mut custom_graph = ShaderGraph::preset_hologram();
        custom_graph.name = "CustomPlasmaTest".into();
        let uri = renderer
            .register_shader_graph(&device, &custom_graph)
            .expect("custom shader compiles on GPU");
        assert_eq!(uri, "shader://CustomPlasmaTest");
        assert!(renderer.has_custom_shader(&uri));

        let mut doc = luro_core::SceneDocument::default_starter(SceneMode::D3);
        let mut orb = luro_core::EntityBlueprint::new("PlasmaOrb");
        let mut orb_mesh = luro_core::MeshComponent::primitive("builtin://sphere", [1.0, 1.0, 1.0, 1.0]);
        orb_mesh.material_uri = Some(uri);
        orb.mesh = Some(orb_mesh);
        doc.entities.push(orb);

        let mut glow_cube = luro_core::EntityBlueprint::new("EmissiveBeacon");
        let mut glow_mesh = luro_core::MeshComponent::primitive("builtin://cube", [0.2, 0.9, 1.0, 1.0]);
        glow_mesh.material_uri = Some("emissive://glow".into());
        glow_cube.mesh = Some(glow_mesh);
        doc.entities.push(glow_cube);

        let mut spot = luro_core::EntityBlueprint::new("StageSpotLight");
        spot.transform.position = Vec3::new(0.0, 6.0, 2.0);
        spot.transform.rotation = glam::Quat::from_euler(glam::EulerRot::YXZ, 0.0, -1.1, 0.0);
        spot.light = Some(luro_core::LightComponent {
            kind: luro_core::LightKind::Spot,
            color: [1.0, 0.85, 0.4],
            intensity: 4.0,
            shadows: false,
        });
        doc.entities.push(spot);

        let world = LuroWorld::from_scene(&doc);
        let cam = ViewportCamera::default();
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_custom_shader_test_target"),
            size: wgpu::Extent3d {
                width: 256,
                height: 144,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let stats = renderer.render_to_view(
            &device,
            &queue,
            &view,
            256,
            144,
            &world,
            &cam,
            RenderOverlayOptions {
                msaa_4x: true,
                post_process: PostProcessSettings::cyber_neon(),
                ..Default::default()
            },
        );
        assert!(stats.draw_calls > 0);
        assert!(stats.rendered_entities >= 3);
    }

    #[test]
    fn offscreen_gpu_screenshot_outputs_valid_png_bytes() {
        let doc = luro_core::SceneDocument::default_starter(SceneMode::D3);
        let world = LuroWorld::from_scene(&doc);
        let cam = ViewportCamera::default();
        if let Ok(png) = render_world_to_png_bytes(&world, None, &cam, 256, 144) {
            assert!(png.len() > 256, "PNG should contain rendered frame data");
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "Must be valid PNG header");
        }
    }
}
