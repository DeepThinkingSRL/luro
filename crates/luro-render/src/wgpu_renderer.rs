use crate::hdri::{self, HdriImage, HdriPreset};
use crate::mesh::{self, LineVertex, MeshData, Vertex3D};
#[path="effects.rs"]
mod effects;
use crate::skeleton::SkinnedAsset;
use crate::textures;
use crate::{FrameStats, Frustum, GraphicsQuality, ViewportCamera};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use luro_core::{
    ColliderShape, GlobalTransform, LightComponent, LightKind, LuroWorld, MeshComponent,
    ParticleEmitterComponent, ParticlePreset, SceneMode, SpriteComponent, StableId, WeatherKind,
};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;
use uuid::Uuid;
use wgpu::util::DeviceExt;

const SHADOW_MAP_SIZE: u32 = 2048;
const CSM_CASCADES: u32 = 3;
const MAX_POINT_LIGHTS: usize = 128;
const MAX_SKIN_BONES: usize = 64;
const MSAA_SAMPLE_COUNT: u32 = 4;
const HDR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, Default)]
struct PointLightGpu {
    pos_radius: [f32; 4],
    color_intensity: [f32; 4],
    dir_inner: [f32; 4],
    spot_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    light_view_proj_0: [[f32; 4]; 4],
    light_view_proj_1: [[f32; 4]; 4],
    light_view_proj_2: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient_color: [f32; 4],
    fog_params: [f32; 4],
    sky_params: [f32; 4],
    render_flags: [f32; 4],
    hdri_params: [f32; 4],
    cine_params: [f32; 4],
    rig_fill: [f32; 4],
    rig_fill_color: [f32; 4],
    rig_rim: [f32; 4],
    rig_rim_color: [f32; 4],
    rig_ambient: [f32; 4],
    mirror_plane: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SkinUniforms {
    bones: [[[f32; 4]; 4]; MAX_SKIN_BONES],
}

impl Default for SkinUniforms {
    fn default() -> Self {
        Self {
            bones: [Mat4::IDENTITY.to_cols_array_2d(); MAX_SKIN_BONES],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub(crate) struct SkinnedVertexGpu {
    pub(crate) position: [f32; 3],
    pub(crate) normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
    joints: [u32; 4],
    weights: [f32; 4],
}

impl SkinnedVertexGpu {
    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SkinnedVertexGpu>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
                wgpu::VertexAttribute { offset: 32, shader_location: 3, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 48, shader_location: 10, format: wgpu::VertexFormat::Uint32x4 },
                wgpu::VertexAttribute { offset: 64, shader_location: 11, format: wgpu::VertexFormat::Float32x4 },
            ],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ShadowCascadeUniform {
    light_view_proj: [[f32; 4]; 4],
    time_params: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct InstanceGpuData {
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    material_flags: [f32; 4],
}

impl InstanceGpuData {
    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<InstanceGpuData>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 4, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 16, shader_location: 5, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 32, shader_location: 6, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 48, shader_location: 7, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 64, shader_location: 8, format: wgpu::VertexFormat::Float32x4 },
                wgpu::VertexAttribute { offset: 80, shader_location: 9, format: wgpu::VertexFormat::Float32x4 },
            ],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ParticleVertex {
    position: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

impl ParticleVertex {
    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ParticleVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x2 },
                wgpu::VertexAttribute { offset: 20, shader_location: 2, format: wgpu::VertexFormat::Float32x4 },
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderDebugMode {
    LitPbr = 0,
    Unlit = 1,
    Normals = 2,
    Shadows = 3,
    ShadowCascades = 4,
    Wireframe = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoVisualMode {
    Translate,
    Rotate,
    Scale,
}

pub use luro_core::PostProcessSettings;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PostParamsGpu {
    tone: [f32; 4],
    fx: [f32; 4],
    dof: [f32; 4],
    grade: [f32; 4],
    fog: [f32; 4],
    shafts: [f32; 4],
    planes: [f32; 4],
    /// Stage atmosphere fog (Cinema 43): rgb color, w density (0 skips).
    stage_fog: [f32; 4],
    /// x start, y base height, z height falloff, w max opacity.
    stage_fog_shape: [f32; 4],
    eye: [f32; 4],
    inv_view_proj: [[f32; 4]; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoAxis {
    None,
    X,
    Y,
    Z,
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    center: Vec3,
    bounding_radius: f32,
    wire_edges: Vec<[Vec3; 2]>,
}

// Scene access for one acting actor during a frame, shared with attachment placement.
use crate::attach::ActingContext;

struct GpuSkinnedMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
    bounding_radius: f32,
    bone_buffer: wgpu::Buffer,
    skin_bind_group: wgpu::BindGroup,
}

/// Reflection target and resources of the Cinema 42 planar mirror. Created when a mirror
/// first appears and rebuilt only on resize or HDRI change; nothing is allocated per frame
/// except growth of the pooled instance buffers.
struct MirrorPass {
    width: u32,
    height: u32,
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    /// Material bind group sampling the reflection target, used by the mirror surface.
    material_bg: wgpu::BindGroup,
    /// Frame uniforms of the reflected camera.
    frame_buffer: wgpu::Buffer,
    frame_bg: wgpu::BindGroup,
    static_instances: Option<(usize, wgpu::Buffer)>,
    skinned_instances: Option<(usize, wgpu::Buffer)>,
}

struct MsaaTargets {
    width: u32,
    height: u32,
    _hdr_msaa_tex: wgpu::Texture,
    hdr_msaa_view: wgpu::TextureView,
    _depth_msaa_tex: wgpu::Texture,
    depth_msaa_view: wgpu::TextureView,
    depth_resolve_bg: wgpu::BindGroup,
}

struct GpuMaterialTextures {
    _albedo_tex: wgpu::Texture,
    _normal_tex: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

struct PostTargets {
    width: u32,
    height: u32,
    _hdr_tex: wgpu::Texture,
    hdr_view: wgpu::TextureView,
    _bloom_a_tex: wgpu::Texture,
    bloom_a_view: wgpu::TextureView,
    _bloom_b_tex: wgpu::Texture,
    bloom_b_view: wgpu::TextureView,
    extract_bg: wgpu::BindGroup,
    blur_h_bg: wgpu::BindGroup,
    blur_v_bg: wgpu::BindGroup,
    composite_bg: wgpu::BindGroup,
}

#[derive(Debug, Clone)]
pub struct RenderOverlayOptions {
    pub show_grid: bool,
    pub show_colliders: bool,
    pub enable_shadows: bool,
    pub enable_bloom: bool,
    pub enable_particles: bool,
    pub debug_mode: RenderDebugMode,
    pub active_gizmo_axis: GizmoAxis,
    pub gizmo_visual_mode: GizmoVisualMode,
    pub selected_entity: Option<Uuid>,
    /// Additional entities highlighted during multi-selection (`Shift+Click` / Marquee Box).
    pub multi_selected: Vec<Uuid>,
    /// Optional Sims-style ground placement ring `(center, radius, yaw_rad, is_clear)`.
    pub free_drag_ring: Option<(Vec3, f32, f32, bool)>,
    /// Optional 3D Terrain Sculpt / Foliage brush ring `(center, radius, rgba_color)`.
    pub brush_ring: Option<(Vec3, f32, [f32; 4])>,
    /// Enable 4x Hardware MSAA with depth resolve into SSAO/Bloom pipeline.
    pub msaa_4x: bool,
    /// Platform graphics quality tier (`HighDesktop`, `Medium`, `LowMobile`).
    pub graphics_quality: GraphicsQuality,
    /// Real-time Post-Processing & Color Grading volume parameters.
    pub post_process: PostProcessSettings,
    pub clear_color: [f64; 4],
}

impl Default for RenderOverlayOptions {
    fn default() -> Self {
        Self {
            show_grid: false,
            show_colliders: false,
            enable_shadows: true,
            enable_bloom: true,
            enable_particles: true,
            debug_mode: RenderDebugMode::LitPbr,
            active_gizmo_axis: GizmoAxis::None,
            gizmo_visual_mode: GizmoVisualMode::Translate,
            selected_entity: None,
            multi_selected: Vec::new(),
            free_drag_ring: None,
            brush_ring: None,
            msaa_4x: false,
            graphics_quality: GraphicsQuality::HighDesktop,
            post_process: PostProcessSettings::default(),
            clear_color: [0.08, 0.10, 0.14, 1.0],
        }
    }
}

/// AAA Multi-Pass `wgpu` Renderer:
/// 2048px 3-Cascade CSM + GPU Skinning + HDRI IBL + 128 Storage Point Lights + MSAA 4x + SSAO + Bloom + FXAA + ACES.
pub struct WgpuSceneRenderer {
    format: wgpu::TextureFormat,
    shadow_pipeline: wgpu::RenderPipeline,
    skinned_shadow_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    sky_pipeline_msaa: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    mesh_pipeline_msaa: wgpu::RenderPipeline,
    skinned_mesh_pipeline: wgpu::RenderPipeline,
    skinned_mesh_pipeline_msaa: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    particle_pipeline_msaa: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    line_pipeline_msaa: wgpu::RenderPipeline,
    depth_resolve_pipeline: wgpu::RenderPipeline,
    bloom_extract_pipeline: wgpu::RenderPipeline,
    bloom_blur_h_pipeline: wgpu::RenderPipeline,
    bloom_blur_v_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    frame_bgl: wgpu::BindGroupLayout,
    skin_bgl: wgpu::BindGroupLayout,
    depth_resolve_bgl: wgpu::BindGroupLayout,
    empty_bg: wgpu::BindGroup,
    frame_buffer: wgpu::Buffer,
    post_params_buffer: wgpu::Buffer,
    lights_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    shadow_cascade_buffers: [wgpu::Buffer; 3],
    shadow_cascade_bgs: [wgpu::BindGroup; 3],
    _shadow_tex: wgpu::Texture,
    shadow_array_view: wgpu::TextureView,
    shadow_sampler: wgpu::Sampler,
    shadow_layer_views: [wgpu::TextureView; 3],
    _hdri_tex: wgpu::Texture,
    hdri_view: wgpu::TextureView,
    hdri_blend: f32,
    hdri_exposure: f32,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    post_bind_group_layout: wgpu::BindGroupLayout,
    lut_texture: wgpu::Texture,
    lut_view: wgpu::TextureView,
    lut_grade: Option<luro_core::grade::Grade>,
    repeat_sampler: wgpu::Sampler,
    clamp_sampler: wgpu::Sampler,
    default_mat: GpuMaterialTextures,
    materials: HashMap<String, GpuMaterialTextures>,
    custom_shader_layout: wgpu::PipelineLayout,
    custom_shader_pipelines: HashMap<String, (wgpu::RenderPipeline, wgpu::RenderPipeline)>,
    meshes: HashMap<String, GpuMesh>,
    skinned_meshes: HashMap<String, GpuSkinnedMesh>,
    actor_rigs: HashMap<String, (String, Result<SkinnedAsset, String>)>,
    /// Rigs used to place bone attachments, keyed by model URI.
    attach_rigs: crate::attach::RigCache,
    /// Retargeted acting motions keyed by rig, resolved source, clip and bone map.
    motion_clips: HashMap<String, Result<crate::skeleton::AnimationClip, String>>,
    /// Morph targets per model URI (empty when the model has none).
    morph_targets: HashMap<String, Vec<crate::morph::MorphTarget>>,
    /// Last morph weights uploaded per actor slot.
    morph_state: HashMap<String, crate::morph::FaceMorphs>,
    /// Vertex range of each slot's buffer currently holding a garment fit (Cinema 47c).
    garment_fitted: HashMap<String, std::ops::Range<u32>>,
    pose_override: Option<(usize, f32)>,
    film_time: Option<f32>,
    shadow_instance_buffer: Option<(usize, wgpu::Buffer)>,
    main_instance_buffer: Option<(usize, wgpu::Buffer)>,
    skinned_shadow_instance_buffer: Option<(usize, wgpu::Buffer)>,
    skinned_main_instance_buffer: Option<(usize, wgpu::Buffer)>,
    /// Cinema 44: instance data of profiled draws (one instance per draw).
    profile_instance_buffer: Option<(usize, wgpu::Buffer)>,
    /// Cinema 44: primitive ranges of skinned models, by model uri.
    material_ranges: HashMap<String, Vec<crate::material_render::PrimitiveRange>>,
    /// Cinema 44 glass: index skinned * 4 + msaa * 2 + add.
    glass_pipelines: Vec<wgpu::RenderPipeline>,
    line_buffer: Option<(usize, wgpu::Buffer)>,
    particle_buffer: Option<(usize, wgpu::Buffer)>,
    depth_texture: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
    msaa_targets: Option<MsaaTargets>,
    post_targets: Option<PostTargets>,
    mirror_pass: Option<MirrorPass>,
    started_at: Instant,
}

impl WgpuSceneRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("luro_aaa_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });

        // 3-Cascade Shadow Map D2Array texture & comparison sampler
        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_csm_shadow_map"),
            size: wgpu::Extent3d {
                width: SHADOW_MAP_SIZE,
                height: SHADOW_MAP_SIZE,
                depth_or_array_layers: CSM_CASCADES,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_array_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor {
            label: Some("luro_csm_array_view"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(CSM_CASCADES),
            ..Default::default()
        });
        let make_layer_view = |layer: u32| {
            shadow_tex.create_view(&wgpu::TextureViewDescriptor {
                label: Some(&format!("luro_csm_layer_{layer}")),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let shadow_layer_views = [make_layer_view(0), make_layer_view(1), make_layer_view(2)];
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("luro_shadow_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_frame_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        sample_type: wgpu::TextureSampleType::Depth,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let skin_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_skin_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let empty_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_empty_bgl"),
            entries: &[],
        });
        let empty_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_empty_bg"),
            layout: &empty_bgl,
            entries: &[],
        });

        let depth_resolve_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_depth_resolve_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    multisampled: true,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    sample_type: wgpu::TextureSampleType::Depth,
                },
                count: None,
            }],
        });

        let texture_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_texture_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_post_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Depth,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D3,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        // Pass 0: Shadow Depth Pipeline (binds ONLY frame uniform buffer, NOT shadow_map!)
        let shadow_frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("luro_shadow_frame_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_shadow_layout"),
            bind_group_layouts: &[&shadow_frame_bgl],
            push_constant_ranges: &[],
        });
        let skinned_shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_skinned_shadow_layout"),
            bind_group_layouts: &[&shadow_frame_bgl, &empty_bgl, &skin_bgl],
            push_constant_ranges: &[],
        });
        let shadow_depth_state = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        };
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_shadow_pipeline"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                buffers: &[Vertex3D::layout(), InstanceGpuData::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(shadow_depth_state.clone()),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let skinned_shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_skinned_shadow_pipeline"),
            layout: Some(&skinned_shadow_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_skinned_shadow"),
                buffers: &[SkinnedVertexGpu::layout(), InstanceGpuData::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(shadow_depth_state),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let msaa_state = |count: u32| wgpu::MultisampleState {
            count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };

        // Pass 1A: Sky HDR Pipeline (1x & 4x MSAA)
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_sky_layout"),
            bind_group_layouts: &[&frame_bgl],
            push_constant_ranges: &[],
        });
        let make_sky = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if count > 1 { "luro_sky_pipeline_msaa" } else { "luro_sky_pipeline" }),
                layout: Some(&sky_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_sky"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_sky"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let sky_pipeline = make_sky(1);
        let sky_pipeline_msaa = make_sky(MSAA_SAMPLE_COUNT);

        // Pass 1B: Instanced & GPU-Skinned Mesh PBR HDR Pipelines (1x & 4x MSAA)
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_mesh_layout"),
            bind_group_layouts: &[&frame_bgl, &texture_bgl],
            push_constant_ranges: &[],
        });
        let skinned_mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_skinned_mesh_layout"),
            bind_group_layouts: &[&frame_bgl, &texture_bgl, &skin_bgl],
            push_constant_ranges: &[],
        });
        let make_mesh = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if count > 1 { "luro_mesh_pipeline_msaa" } else { "luro_mesh_pipeline" }),
                layout: Some(&mesh_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_mesh"),
                    buffers: &[Vertex3D::layout(), InstanceGpuData::layout()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_mesh"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let make_skinned_mesh = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if count > 1 { "luro_skinned_mesh_pipeline_msaa" } else { "luro_skinned_mesh_pipeline" }),
                layout: Some(&skinned_mesh_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_skinned_mesh"),
                    buffers: &[SkinnedVertexGpu::layout(), InstanceGpuData::layout()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_mesh"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let mesh_pipeline = make_mesh(1);
        let mesh_pipeline_msaa = make_mesh(MSAA_SAMPLE_COUNT);
        let skinned_mesh_pipeline = make_skinned_mesh(1);
        let skinned_mesh_pipeline_msaa = make_skinned_mesh(MSAA_SAMPLE_COUNT);
        // Cinema 44 glass: a multiplicative transmission draw, then an additive surface draw,
        // both depth tested without depth writes. Index: skinned * 4 + msaa * 2 + add.
        let make_glass = |count: u32, skinned: bool, add: bool| {
            let buffers = if skinned {
                [SkinnedVertexGpu::layout(), InstanceGpuData::layout()]
            } else {
                [Vertex3D::layout(), InstanceGpuData::layout()]
            };
            let keep = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            let color = if add {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::Src,
                    operation: wgpu::BlendOperation::Add,
                }
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("luro_glass_pipeline"),
                layout: Some(if skinned { &skinned_mesh_layout } else { &mesh_layout }),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if skinned { "vs_skinned_mesh" } else { "vs_mesh" }),
                    buffers: &buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if add { "fs_mesh" } else { "fs_glass_transmit" }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState { color, alpha: keep }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let mut glass_pipelines = Vec::with_capacity(8);
        for skinned in [false, true] {
            for count in [1, MSAA_SAMPLE_COUNT] {
                for add in [false, true] {
                    glass_pipelines.push(make_glass(count, skinned, add));
                }
            }
        }

        // Pass 1C: Additive 3D Particles Pipeline (1x & 4x MSAA)
        let make_particle = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if count > 1 { "luro_particle_pipeline_msaa" } else { "luro_particle_pipeline" }),
                layout: Some(&sky_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_particle"),
                    buffers: &[ParticleVertex::layout()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_particle"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::SrcAlpha,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent::OVER,
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let particle_pipeline = make_particle(1);
        let particle_pipeline_msaa = make_particle(MSAA_SAMPLE_COUNT);

        // Pass 1D: Line / Grid / Gizmo HDR Pipeline (1x & 4x MSAA)
        let make_line = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(if count > 1 { "luro_line_pipeline_msaa" } else { "luro_line_pipeline" }),
                layout: Some(&sky_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_line"),
                    buffers: &[LineVertex::layout()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_line"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::LineList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: msaa_state(count),
                multiview: None,
                cache: None,
            })
        };
        let line_pipeline = make_line(1);
        let line_pipeline_msaa = make_line(MSAA_SAMPLE_COUNT);

        // Pass 1E: Hardware MSAA 4x Depth Resolve -> 1x Depth for SSAO
        let depth_resolve_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_depth_resolve_layout"),
            bind_group_layouts: &[&depth_resolve_bgl],
            push_constant_ranges: &[],
        });
        let depth_resolve_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_depth_resolve_pipeline"),
            layout: Some(&depth_resolve_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_post"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_depth_resolve"),
                targets: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // Pass 2: Post-Processing Pipelines (Bloom Extract, Blur H/V, Composite)
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_post_layout"),
            bind_group_layouts: &[&post_bgl],
            push_constant_ranges: &[],
        });

        let make_post = |label: &str, entry: &str, target_fmt: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&post_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_post"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: target_fmt,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };

        let bloom_extract_pipeline = make_post("luro_bloom_extract", "fs_bloom_extract", HDR_FORMAT);
        let bloom_blur_h_pipeline = make_post("luro_bloom_blur_h", "fs_bloom_blur_h", HDR_FORMAT);
        let bloom_blur_v_pipeline = make_post("luro_bloom_blur_v", "fs_bloom_blur_v", HDR_FORMAT);
        let composite_pipeline = make_post("luro_composite", "fs_composite", format);

        let init_uniform = FrameUniforms {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            light_view_proj_0: Mat4::IDENTITY.to_cols_array_2d(),
            light_view_proj_1: Mat4::IDENTITY.to_cols_array_2d(),
            light_view_proj_2: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 4.0, 8.0, 1.0],
            light_dir: [-0.4, -0.8, -0.35, 0.0],
            light_color: [1.0, 0.97, 0.92, 2.0],
            ambient_color: [0.18, 0.22, 0.26, 1.0],
            fog_params: [0.52, 0.72, 0.88, 0.011],
            sky_params: [0.14, 0.34, 0.64, 0.0],
            render_flags: [0.0, 0.0, 0.65, 1.0],
            hdri_params: [0.0, 1.0, 1.0, 1.0],
            cine_params: [0.0; 4],
            rig_fill: [0.0; 4],
            rig_fill_color: [0.0; 4],
            rig_rim: [0.0; 4],
            rig_rim_color: [0.0; 4],
            rig_ambient: [0.0; 4],
            mirror_plane: [0.0; 4],
        };
        let frame_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_frame_uniforms"),
            contents: bytemuck::bytes_of(&init_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let init_post = PostParamsGpu {
            tone: [1.05, 0.52, 1.0, 1.07],
            fx: [0.24, 1.02, 0.0, 0.0],
            dof: [0.0, 14.0, 10.0, 0.0],
            grade: [0.0; 4],
            fog: [0.0; 4],
            shafts: [0.0; 4],
            planes: [0.1, 500.0, 0.0, 0.0],
            stage_fog: [0.0; 4],
            stage_fog_shape: [0.0; 4],
            eye: [0.0; 4],
            inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
        };
        let post_params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_post_params_u"),
            contents: bytemuck::bytes_of(&init_post),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        // Graded 3D LUT for cinematic looks; only sampled when a track enables grading.
        let lut_size = luro_core::grade::LUT_SIZE as u32;
        let lut_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_grade_lut_3d"),
            size: wgpu::Extent3d { width: lut_size, height: lut_size, depth_or_array_layers: lut_size },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let lut_view = lut_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let init_lights = vec![PointLightGpu::default(); MAX_POINT_LIGHTS];
        let lights_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_128_point_lights_ssbo"),
            contents: bytemuck::cast_slice(&init_lights),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let repeat_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("luro_repeat_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let clamp_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("luro_clamp_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let default_hdri = hdri::generate_studio_hdri(HdriPreset::StudioSoftbox);
        let (hdri_tex, hdri_view) = Self::upload_hdri_texture(device, queue, &default_hdri);

        let frame_bind_group = Self::build_frame_bind_group(
            device,
            &frame_bgl,
            &frame_buffer,
            &shadow_array_view,
            &shadow_sampler,
            &hdri_view,
            &repeat_sampler,
            &lights_buffer,
        );
        let init_cascade = ShadowCascadeUniform {
            light_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            time_params: [0.0; 4],
        };
        let make_cascade_buf = |i: usize| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("luro_csm_u_{i}")),
                contents: bytemuck::bytes_of(&init_cascade),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        };
        let shadow_cascade_buffers = [make_cascade_buf(0), make_cascade_buf(1), make_cascade_buf(2)];
        let make_cascade_bg = |i: usize, buf: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("luro_csm_bg_{i}")),
                layout: &shadow_frame_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf.as_entire_binding(),
                }],
            })
        };
        let shadow_cascade_bgs = [
            make_cascade_bg(0, &shadow_cascade_buffers[0]),
            make_cascade_bg(1, &shadow_cascade_buffers[1]),
            make_cascade_bg(2, &shadow_cascade_buffers[2]),
        ];

        let default_mat = Self::create_material_textures(
            device,
            queue,
            &texture_bgl,
            &repeat_sampler,
            1,
            1,
            &[255, 255, 255, 255],
            &[128, 128, 255, 255],
            "default_mat",
        );

        let mut renderer = Self {
            format,
            shadow_pipeline,
            skinned_shadow_pipeline,
            sky_pipeline,
            sky_pipeline_msaa,
            mesh_pipeline,
            mesh_pipeline_msaa,
            skinned_mesh_pipeline,
            skinned_mesh_pipeline_msaa,
            particle_pipeline,
            particle_pipeline_msaa,
            line_pipeline,
            line_pipeline_msaa,
            depth_resolve_pipeline,
            bloom_extract_pipeline,
            bloom_blur_h_pipeline,
            bloom_blur_v_pipeline,
            composite_pipeline,
            frame_bgl,
            skin_bgl,
            depth_resolve_bgl,
            empty_bg,
            frame_buffer,
            post_params_buffer,
            lights_buffer,
            frame_bind_group,
            shadow_cascade_buffers,
            shadow_cascade_bgs,
            _shadow_tex: shadow_tex,
            shadow_array_view,
            shadow_sampler,
            shadow_layer_views,
            _hdri_tex: hdri_tex,
            hdri_view,
            hdri_blend: 0.0,
            hdri_exposure: 1.0,
            texture_bind_group_layout: texture_bgl,
            post_bind_group_layout: post_bgl,
            lut_texture,
            lut_view,
            lut_grade: None,
            repeat_sampler,
            clamp_sampler,
            default_mat,
            materials: HashMap::new(),
            custom_shader_layout: sky_layout,
            custom_shader_pipelines: HashMap::new(),
            meshes: HashMap::new(),
            skinned_meshes: HashMap::new(),
            actor_rigs: HashMap::new(),
            attach_rigs: HashMap::new(),
            motion_clips: HashMap::new(),
            morph_targets: HashMap::new(),
            morph_state: HashMap::new(),
            garment_fitted: HashMap::new(),
            pose_override: None,
            film_time: None,
            shadow_instance_buffer: None,
            mirror_pass: None,
            main_instance_buffer: None,
            skinned_shadow_instance_buffer: None,
            skinned_main_instance_buffer: None,
            profile_instance_buffer: None,
            material_ranges: HashMap::new(),
            glass_pipelines,
            line_buffer: None,
            particle_buffer: None,
            depth_texture: None,
            msaa_targets: None,
            post_targets: None,
            started_at: Instant::now(),
        };

        // Pre-synthesize procedural PBR textures (Albedo + Normal Map pairs, 0 external files!)
        for tex_key in ["tex://soil", "tex://grass", "tex://stone", "tex://wood", "tex://metal", "tex://crystal"] {
            let gen = textures::generate_pbr_texture(tex_key);
            let mat = Self::create_material_textures(
                device,
                queue,
                &renderer.texture_bind_group_layout,
                &renderer.repeat_sampler,
                gen.width,
                gen.height,
                &gen.albedo_rgba,
                &gen.normal_rgba,
                tex_key,
            );
            renderer.materials.insert(tex_key.to_string(), mat);
        }

        // Upload built-in & stylized multi-part 3D models
        renderer.upload_mesh(device, "builtin://cube", &mesh::cube());
        renderer.upload_mesh(device, "builtin://plane", &mesh::plane());
        renderer.upload_mesh(device, "builtin://water", &mesh::plane());
        renderer.upload_mesh(device, "builtin://sphere", &mesh::sphere(20, 14));
        renderer.upload_mesh(device, "builtin://capsule", &mesh::capsule(0.35, 0.5, 18, 7));
        renderer.upload_mesh(device, "builtin://pyramid", &mesh::pyramid());
        renderer.upload_mesh(device, "builtin://quad2d", &mesh::quad_2d());
        renderer.upload_mesh(device, "builtin://hero", &mesh::stylized_hero());
        renderer.upload_mesh(device, "builtin://summit", &mesh::summit());
        renderer.upload_mesh(device, "builtin://basalt", &mesh::basalt());
        renderer.upload_mesh(device, "builtin://desert_palm", &mesh::desert_palm());
        renderer.upload_mesh(device, "builtin://halo_gate", &mesh::halo_gate());
        renderer.upload_mesh(device, "builtin://meadow", &mesh::meadow());
        renderer.upload_mesh(device, "builtin://spire", &mesh::spire());
        renderer.upload_mesh(device, "builtin://pine_tree", &mesh::stylized_pine_tree());
        renderer.upload_mesh(device, "builtin://crystal", &mesh::stylized_crystal());
        renderer.upload_mesh(device, "builtin://ruin_arch", &mesh::stylized_ruin_arch());
        renderer.upload_mesh(device, "builtin://sentinel", &mesh::stylized_sentinel());
        renderer.upload_mesh(device, "builtin://house", &mesh::stylized_house());
        renderer.upload_mesh(device, "builtin://tower", &mesh::stylized_tower());
        renderer.upload_mesh(device, "builtin://rock", &mesh::stylized_rock());
        renderer.upload_mesh(device, "builtin://chest", &mesh::stylized_chest());
        renderer.upload_mesh(device, "builtin://crate_wood", &mesh::stylized_crate());
        renderer.upload_mesh(device, "builtin://beast_seraph", &mesh::stylized_beast_seraph());
        renderer.upload_mesh(device, "builtin://beast_paladin", &mesh::stylized_beast_paladin());
        renderer.upload_mesh(device, "builtin://beast_reaper", &mesh::stylized_beast_reaper());
        renderer.upload_mesh(device, "builtin://beast_behemoth", &mesh::stylized_beast_behemoth());
        renderer.upload_mesh(device, "builtin://beast_stalker", &mesh::stylized_beast_stalker());

        // Lightweight LOD1 proxy meshes swapped automatically at distance based on GraphicsQuality
        renderer.upload_mesh(device, "builtin://pine_tree_lod", &mesh::pyramid());
        renderer.upload_mesh(device, "builtin://rock_lod", &mesh::sphere(6, 4));
        renderer.upload_mesh(device, "builtin://sphere_lod", &mesh::sphere(8, 6));
        renderer.upload_mesh(device, "builtin://house_lod", &mesh::cube());
        renderer.upload_mesh(device, "builtin://tower_lod", &mesh::cube());

        let default_terrain = crate::terrain::EditableTerrain::default_valley(64, 48.0);
        renderer.upload_mesh(device, "procedural://terrain", &default_terrain.build_mesh());

        // Pre-compile built-in live ShaderGraph presets on GPU so `.lscene` files work immediately
        for preset in [
            crate::shader_graph::ShaderGraph::preset_lava(),
            crate::shader_graph::ShaderGraph::preset_hologram(),
            crate::shader_graph::ShaderGraph::preset_emerald_crystal(),
        ] {
            let _ = renderer.register_shader_graph(device, &preset);
        }

        renderer
    }

    /// Validates a live 3D WGSL shader with `naga` and hot-compiles 1x & 4x MSAA GPU pipelines
    /// bound to `uri` (e.g. `"shader://VolcanicLava"`).
    pub fn register_custom_shader(
        &mut self,
        device: &wgpu::Device,
        uri: &str,
        live_wgsl: &str,
    ) -> Result<(), String> {
        crate::shader_graph::validate_wgsl_with_naga(live_wgsl)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(uri),
            source: wgpu::ShaderSource::Wgsl(live_wgsl.into()),
        });
        let make_custom = |count: u32| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(uri),
                layout: Some(&self.custom_shader_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_custom"),
                    buffers: &[Vertex3D::layout(), InstanceGpuData::layout()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_custom"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::LessEqual,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview: None,
                cache: None,
            })
        };
        let p1 = make_custom(1);
        let p4 = make_custom(MSAA_SAMPLE_COUNT);
        self.custom_shader_pipelines.insert(uri.to_string(), (p1, p4));
        Ok(())
    }

    /// Compiles a visual `ShaderGraph` directly to live GPU pipelines and returns its `shader://` URI.
    pub fn register_shader_graph(
        &mut self,
        device: &wgpu::Device,
        graph: &crate::shader_graph::ShaderGraph,
    ) -> Result<String, String> {
        let uri = graph.shader_uri();
        let wgsl = graph.compile_live_scene_wgsl();
        self.register_custom_shader(device, &uri, &wgsl)?;
        Ok(uri)
    }

    pub fn has_custom_shader(&self, uri: &str) -> bool {
        self.custom_shader_pipelines.contains_key(uri)
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    #[allow(clippy::too_many_arguments)]
    fn build_frame_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        frame_buffer: &wgpu::Buffer,
        shadow_array_view: &wgpu::TextureView,
        shadow_sampler: &wgpu::Sampler,
        hdri_view: &wgpu::TextureView,
        sky_sampler: &wgpu::Sampler,
        lights_buffer: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_frame_bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(shadow_array_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(shadow_sampler) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(hdri_view) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(sky_sampler) },
                wgpu::BindGroupEntry { binding: 5, resource: lights_buffer.as_entire_binding() },
            ],
        })
    }

    fn upload_hdri_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        img: &HdriImage,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let size = wgpu::Extent3d {
            width: img.width.max(1),
            height: img.height.max(1),
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_sky_hdri_tex"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&img.rgba16f),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(8 * size.width),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    }

    /// Switches between the physical 3D Procedural Skybox and built-in equirectangular HDRI IBL presets.
    pub fn set_hdri_preset(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, preset: HdriPreset) {
        if preset == HdriPreset::ProceduralSky {
            self.hdri_blend = 0.0;
            return;
        }
        // The mirror frame bind group references the HDRI view; rebuild it lazily.
        self.mirror_pass = None;
        let img = hdri::generate_studio_hdri(preset);
        let (tex, view) = Self::upload_hdri_texture(device, queue, &img);
        self._hdri_tex = tex;
        self.hdri_view = view;
        self.hdri_blend = 1.0;
        self.hdri_exposure = 1.0;
        self.frame_bind_group = Self::build_frame_bind_group(
            device,
            &self.frame_bgl,
            &self.frame_buffer,
            &self.shadow_array_view,
            &self.shadow_sampler,
            &self.hdri_view,
            &self.repeat_sampler,
            &self.lights_buffer,
        );
    }

    /// Loads an external Radiance `.hdr` or equirectangular `.png`/`.jpg` skybox for 360° background + PBR IBL.
    pub fn load_hdri_file(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let img = hdri::load_hdri_from_file(path)?;
        let (tex, view) = Self::upload_hdri_texture(device, queue, &img);
        self._hdri_tex = tex;
        self.hdri_view = view;
        self.hdri_blend = 1.0;
        self.hdri_exposure = 1.0;
        self.frame_bind_group = Self::build_frame_bind_group(
            device,
            &self.frame_bgl,
            &self.frame_buffer,
            &self.shadow_array_view,
            &self.shadow_sampler,
            &self.hdri_view,
            &self.repeat_sampler,
            &self.lights_buffer,
        );
        self.mirror_pass = None;
        Ok(())
    }

    /// Uploads a rigged skeletal mesh once to VRAM for real-time GPU Vertex Shader Skinning (up to 64 bones).
    pub fn upload_skinned_asset(&mut self, device: &wgpu::Device, uri: impl Into<String>, asset: &SkinnedAsset) {
        let verts = Self::skinned_gpu_vertices(asset, None);
        let bounding_radius = verts
            .iter()
            .map(|v| Vec3::from_array(v.position).length())
            .fold(1.2_f32, f32::max);
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_skinned_vb"),
            contents: bytemuck::cast_slice(&verts),
            // COPY_DST lets acting rewrite positions when glTF morph weights change.
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        self.finish_skinned_upload(device, uri.into(), asset, vertex_buffer, bounding_radius);
    }

    fn skinned_gpu_vertices(asset: &SkinnedAsset, positions: Option<&[[f32; 3]]>) -> Vec<SkinnedVertexGpu> {
        asset
            .vertices
            .iter()
            .enumerate()
            .map(|(i, sv)| SkinnedVertexGpu {
                position: positions.and_then(|p| p.get(i)).copied().unwrap_or(sv.base.position),
                normal: sv.base.normal,
                uv: sv.base.uv,
                color: sv.base.color,
                joints: [
                    sv.joints[0] as u32,
                    sv.joints[1] as u32,
                    sv.joints[2] as u32,
                    sv.joints[3] as u32,
                ],
                weights: sv.weights,
            })
            .collect()
    }

    fn finish_skinned_upload(
        &mut self,
        device: &wgpu::Device,
        uri: String,
        asset: &SkinnedAsset,
        vertex_buffer: wgpu::Buffer,
        bounding_radius: f32,
    ) {
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_skinned_ib"),
            contents: bytemuck::cast_slice(&asset.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let init_skin = SkinUniforms::default();
        let bone_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_skin_bones_u"),
            contents: bytemuck::bytes_of(&init_skin),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let skin_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_skin_bg"),
            layout: &self.skin_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bone_buffer.as_entire_binding(),
            }],
        });
        self.skinned_meshes.insert(
            uri,
            GpuSkinnedMesh {
                vertex_buffer,
                index_buffer,
                index_count: asset.indices.len() as u32,
                bounding_radius,
                bone_buffer,
                skin_bind_group,
            },
        );
    }

    /// Streams evaluated bone skinning matrices (~4 KB) to GPU uniform buffer — zero vertex buffer reallocation!
    pub fn update_skin_pose(&self, queue: &wgpu::Queue, uri: &str, matrices: &[Mat4]) {
        let Some(sk) = self.skinned_meshes.get(uri) else {
            return;
        };
        let mut uniform = SkinUniforms::default();
        for (i, m) in matrices.iter().take(MAX_SKIN_BONES).enumerate() {
            uniform.bones[i] = m.to_cols_array_2d();
        }
        queue.write_buffer(&sk.bone_buffer, 0, bytemuck::bytes_of(&uniform));
    }

    pub fn has_gpu_skinned_mesh(&self, uri: &str) -> bool {
        self.skinned_meshes.contains_key(uri)
    }

    pub fn remove_skinned_asset(&mut self, uri: &str) {
        self.skinned_meshes.remove(uri);
    }

    fn ensure_msaa_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        let need = match &self.msaa_targets {
            Some(m) => m.width != w || m.height != h,
            None => true,
        };
        if !need {
            return;
        }
        let hdr_msaa_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_hdr_msaa4x"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let hdr_msaa_view = hdr_msaa_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_msaa_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_depth_msaa4x"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_msaa_view = depth_msaa_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_resolve_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_depth_resolve_bg"),
            layout: &self.depth_resolve_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&depth_msaa_view),
            }],
        });

        self.msaa_targets = Some(MsaaTargets {
            width: w,
            height: h,
            _hdr_msaa_tex: hdr_msaa_tex,
            hdr_msaa_view,
            _depth_msaa_tex: depth_msaa_tex,
            depth_msaa_view,
            depth_resolve_bg,
        });
    }

    /// Loads a custom PBR Albedo + Normal Map pair from disk (e.g. from the Multimodal AI Generator).
    pub fn load_pbr_pair(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: impl Into<String>,
        albedo_path: impl AsRef<std::path::Path>,
        normal_path: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let key = key.into();
        let albedo = image::open(albedo_path.as_ref())
            .map_err(|e| format!("albedo load error: {e}"))?
            .to_rgba8();
        let (w, h) = albedo.dimensions();
        let normal = image::open(normal_path.as_ref())
            .map(|i| i.to_rgba8().into_raw())
            .unwrap_or_else(|_| vec![128, 128, 255, 255].repeat((w * h) as usize));

        let mat = Self::create_material_textures(
            device,
            queue,
            &self.texture_bind_group_layout,
            &self.repeat_sampler,
            w,
            h,
            &albedo,
            &normal,
            &key,
        );
        self.materials.insert(key, mat);
        Ok(())
    }

    /// Registers an in-memory RGBA8 Albedo (+ optional Normal Map) texture pair directly onto the GPU.
    /// Ideal for procedural PBR arena slabs, etched runes, and live 3D textured cards on tabletop boards.
    #[allow(clippy::too_many_arguments)]
    pub fn register_pbr_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: impl Into<String>,
        width: u32,
        height: u32,
        albedo_rgba: &[u8],
        normal_rgba: Option<&[u8]>,
    ) {
        let key = key.into();
        let flat_normal;
        let normal_bytes = match normal_rgba {
            Some(n) if n.len() == (width * height * 4) as usize => n,
            _ => {
                flat_normal = vec![128u8, 128, 255, 255].repeat((width * height) as usize);
                &flat_normal
            }
        };
        let mat = Self::create_material_textures(
            device,
            queue,
            &self.texture_bind_group_layout,
            &self.repeat_sampler,
            width,
            height,
            albedo_rgba,
            normal_bytes,
            &key,
        );
        self.materials.insert(key, mat);
    }

    pub fn has_material(&self, key: &str) -> bool {
        self.materials.contains_key(key)
    }

    pub fn upload_mesh(&mut self, device: &wgpu::Device, uri: impl Into<String>, data: &MeshData) {
        let mut min_v = Vec3::splat(f32::MAX);
        let mut max_v = Vec3::splat(f32::MIN);
        for v in &data.vertices {
            let p = Vec3::from_array(v.position);
            min_v = min_v.min(p);
            max_v = max_v.max(p);
        }
        let center = if data.vertices.is_empty() {
            Vec3::ZERO
        } else {
            (min_v + max_v) * 0.5
        };
        let bounding_radius = data
            .vertices
            .iter()
            .map(|v| (Vec3::from_array(v.position) - center).length())
            .fold(0.8_f32, f32::max);

        // Extract triangle edges for cross-GPU Wireframe debug mode (capped for huge meshes)
        let mut wire_edges = Vec::new();
        if data.indices.len() <= 24_000 {
            let tri_count = data.indices.len() / 3;
            wire_edges.reserve(tri_count * 3);
            for tri in data.indices.chunks_exact(3) {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if let (Some(v0), Some(v1), Some(v2)) = (
                    data.vertices.get(i0),
                    data.vertices.get(i1),
                    data.vertices.get(i2),
                ) {
                    let p0 = Vec3::from_array(v0.position);
                    let p1 = Vec3::from_array(v1.position);
                    let p2 = Vec3::from_array(v2.position);
                    wire_edges.push([p0, p1]);
                    wire_edges.push([p1, p2]);
                    wire_edges.push([p2, p0]);
                }
            }
        }

        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_mesh_vb"),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_mesh_ib"),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.meshes.insert(
            uri.into(),
            GpuMesh {
                vertex_buffer,
                index_buffer,
                index_count: data.indices.len() as u32,
                center,
                bounding_radius,
                wire_edges,
            },
        );
    }

    /// Renders a studio-lit 3D GPU thumbnail of any built-in or `.glb` mesh for the Content Browser.
    pub fn render_mesh_thumbnail(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mesh_uri: &str,
        base_color: [f32; 4],
        size: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let dim = size.clamp(32, 256);
        self.ensure_mesh_loaded(device, queue, mesh_uri);

        let (center, radius) = self
            .meshes
            .get(mesh_uri)
            .map(|m| (m.center, m.bounding_radius.max(0.45)))
            .unwrap_or((Vec3::ZERO, 1.0));

        let mut scene = luro_core::SceneDocument::new("ThumbnailStudio", SceneMode::D3);
        scene.ambient_color = [0.24, 0.28, 0.36, 1.0];

        // Key studio sun light + warm rim point light
        let mut key_light = luro_core::EntityBlueprint::new("StudioKey");
        key_light.transform.position = Vec3::new(10.0, 14.0, 12.0);
        key_light.light = Some(LightComponent {
            kind: LightKind::Directional,
            color: [1.0, 0.96, 0.90],
            intensity: 2.6,
            shadows: false,
        });
        scene.entities.push(key_light);

        let mut rim_light = luro_core::EntityBlueprint::new("StudioRim");
        rim_light.transform.position = center + Vec3::new(-radius * 2.2, radius * 1.4, -radius * 1.8);
        rim_light.light = Some(LightComponent {
            kind: LightKind::Point,
            color: [0.32, 0.78, 1.0],
            intensity: 2.8,
            shadows: false,
        });
        scene.entities.push(rim_light);

        let mut subject = luro_core::EntityBlueprint::new("Subject");
        subject.mesh = Some(MeshComponent {
            mesh_uri: mesh_uri.to_string(),
            material_uri: None,
            base_color,
            metallic: if mesh_uri == "builtin://crystal" || mesh_uri == "builtin://hero" { 0.45 } else { 0.18 },
            roughness: if mesh_uri == "builtin://water" { 0.12 } else { 0.42 },
            cast_shadows: false,
        });
        scene.entities.push(subject);

        let world = LuroWorld::from_scene(&scene);
        let dist = (radius * 2.55).clamp(1.6, 16.0);
        let cam = ViewportCamera {
            position: center + Vec3::new(dist * 0.62, dist * 0.44, dist * 0.78),
            target: center,
            up: Vec3::Y,
            fov_degrees: 40.0,
            ortho_size: 4.0,
            aspect_ratio: 1.0,
            near: 0.05,
            far: 200.0,
        };

        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_asset_thumbnail"),
            size: wgpu::Extent3d {
                width: dim,
                height: dim,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

        let _ = self.render_to_view(
            device,
            queue,
            &view,
            dim,
            dim,
            &world,
            &cam,
            RenderOverlayOptions {
                show_grid: false,
                show_colliders: false,
                enable_shadows: false,
                enable_bloom: true,
                enable_particles: false,
                debug_mode: RenderDebugMode::LitPbr,
                clear_color: [0.07, 0.09, 0.13, 1.0],
                ..Default::default()
            },
        );
        (tex, view)
    }

    fn upload_instance_buffer(
        slot: &mut Option<(usize, wgpu::Buffer)>,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[InstanceGpuData],
        label: &str,
    ) {
        if data.is_empty() {
            return;
        }
        let needed = data.len();
        let recreate = match slot {
            Some((cap, _)) => *cap < needed,
            None => true,
        };
        if recreate {
            let cap = needed.next_power_of_two().max(64);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (cap * std::mem::size_of::<InstanceGpuData>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *slot = Some((cap, buf));
        }
        if let Some((_, buf)) = slot {
            queue.write_buffer(buf, 0, bytemuck::cast_slice(data));
        }
    }

    /// Ensures the mirror reflection target matches the frame size (see [`MirrorPass`]).
    fn ensure_mirror_pass(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if self.mirror_pass.as_ref().is_some_and(|m| m.width == width && m.height == height) {
            return;
        }
        let make = |label: &str, format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let color = make(
            "luro_mirror_color",
            HDR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = make("luro_mirror_depth", wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let normal_view = self.default_mat._normal_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let material_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_mirror_material"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&color_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&normal_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.clamp_sampler) },
            ],
        });
        let (frame_buffer, frame_bg, static_instances, skinned_instances) = match self.mirror_pass.take() {
            Some(old) => (old.frame_buffer, old.frame_bg, old.static_instances, old.skinned_instances),
            None => {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("luro_mirror_frame_uniforms"),
                    size: std::mem::size_of::<FrameUniforms>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bg = Self::build_frame_bind_group(
                    device,
                    &self.frame_bgl,
                    &buffer,
                    &self.shadow_array_view,
                    &self.shadow_sampler,
                    &self.hdri_view,
                    &self.repeat_sampler,
                    &self.lights_buffer,
                );
                (buffer, bg, None, None)
            }
        };
        self.mirror_pass = Some(MirrorPass {
            width,
            height,
            _color: color,
            color_view,
            _depth: depth,
            depth_view,
            material_bg,
            frame_buffer,
            frame_bg,
            static_instances,
            skinned_instances,
        });
    }

    pub fn player_rig(&self, uri: &str) -> Option<&Result<SkinnedAsset, String>> {
        self.actor_rigs.get("runtime://player").filter(|(key, _)| key == uri).map(|(_, rig)| rig)
    }

    fn prepare_actor(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, slot:&str,
        uri: &str, motion: luro_core::PlayerMotion, sample: Option<&luro_core::ActorSample<'_>>, performance:(&str, f32, Option<&luro_core::CinematicTrack>), acting_ctx: Option<ActingContext<'_>>) -> bool {
        if !self.actor_rigs.get(slot).is_some_and(|(key,_)|key==uri) {
            let rig = if uri == "builtin://hero" { Ok(SkinnedAsset::procedural_rigged_hero()) }
                else { SkinnedAsset::load_character(uri) };
            self.remove_skinned_asset(slot);
            if let Ok(asset) = &rig {
                self.upload_skinned_asset(device, slot, asset);
                if uri.ends_with(".glb") { self.ensure_mesh_loaded(device, queue, uri); }
            }
            self.actor_rigs.insert(slot.into(),(uri.into(),rig));
            self.morph_state.remove(slot);
        }
        let Some((_, Ok(rig))) = self.actor_rigs.get(slot) else { return false };
        // Same function as attachment placement, so worn items follow the drawn bones.
        let (pose, morphs) = crate::attach::body_pose(rig, uri, &mut self.motion_clips, motion, sample,
            performance, acting_ctx.as_ref(), self.pose_override);
        self.update_skin_pose(queue, slot, &pose);
        if self.morph_state.get(slot).copied().unwrap_or_default() != morphs {
            if !self.morph_targets.contains_key(uri) {
                let targets = if uri == "builtin://hero" { Vec::new() } else { crate::morph::load(uri).unwrap_or_default() };
                self.morph_targets.insert(uri.into(), targets);
            }
            if let (Some(targets), Some(sk)) = (self.morph_targets.get(uri), self.skinned_meshes.get(slot)) {
                if !targets.is_empty() {
                    let positions = crate::morph::apply(&rig.vertices, targets, &morphs);
                    let verts = Self::skinned_gpu_vertices(rig, Some(&positions));
                    queue.write_buffer(&sk.vertex_buffer, 0, bytemuck::cast_slice(&verts));
                }
            }
            self.morph_state.insert(slot.into(), morphs);
        }
        // Opt-in lower garment fit (Cinema 47c), skipped in clip previews.
        let fit = crate::garment_fit::fit_actor(uri, rig, performance.2, performance.0, &pose)
            .filter(|_| self.pose_override.is_none())
            .and_then(Result::ok)
            .filter(|f| !f.overrides.is_empty());
        let was = self.garment_fitted.remove(slot);
        if fit.is_some() || was.is_some() {
            let targets = self.morph_targets.get(uri).filter(|t| !t.is_empty());
            let positions = targets
                .map(|t| crate::morph::apply(&rig.vertices, t, &self.morph_state.get(slot).copied().unwrap_or_default()));
            if let Some((span, part)) = Self::garment_upload(rig, positions.as_deref(), fit.as_ref(), was) {
                if let Some(sk) = self.skinned_meshes.get(slot) {
                    let size = std::mem::size_of::<SkinnedVertexGpu>() as u64;
                    queue.write_buffer(&sk.vertex_buffer, span.start as u64 * size, bytemuck::cast_slice(&part));
                }
                if fit.is_some() {
                    self.garment_fitted.insert(slot.into(), span);
                }
            }
        }
        true
    }

    /// Vertex range and GPU records written to a slot's own buffer for a garment fit
    /// (Cinema 47c): the fitted band over the base or morph positions, also covering the
    /// range fitted last frame so it is restored when the fit stops. `None` when nothing
    /// changes.
    pub(crate) fn garment_upload(rig: &SkinnedAsset, positions: Option<&[[f32; 3]]>,
        fit: Option<&crate::garment_fit::Fitted>, was: Option<std::ops::Range<u32>>)
        -> Option<(std::ops::Range<u32>, Vec<SkinnedVertexGpu>)> {
        let mut verts = Self::skinned_gpu_vertices(rig, positions);
        let mut span = was;
        for o in fit.map_or(&[][..], |f| &f.overrides[..]) {
            if let Some(v) = verts.get_mut(o.index as usize) {
                v.position = o.position;
                v.normal = o.normal;
                span = Some(match span {
                    Some(prev) => prev.start.min(o.index)..prev.end.max(o.index + 1),
                    None => o.index..o.index + 1,
                });
            }
        }
        let span = span?;
        let end = (span.end as usize).min(verts.len());
        (span.start as usize) .lt(&end).then(|| (span.clone(), verts[span.start as usize..end].to_vec()))
    }

    /// Let the editor pick up a Blender re-export under the same file name.
    pub fn invalidate_model(&mut self, uri: &str) {
        self.actor_rigs.retain(|_,(key,_)|key!=uri);
        self.attach_rigs.remove(uri);
        self.skinned_meshes.retain(|key,_| !key.starts_with("runtime://") || self.actor_rigs.contains_key(key));
        self.meshes.remove(uri);
        self.materials.remove(&format!("gltf_mat::{uri}"));
        // Cinema 44: a re-export may change primitive order or materials.
        self.material_ranges.remove(uri);
    }

    fn ensure_mesh_loaded(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, uri: &str) {
        if self.meshes.contains_key(uri) {
            return;
        }
        if crate::library::get(uri).is_some() || ((uri.ends_with(".glb") || uri.ends_with(".gltf"))
            && (uri.starts_with("lpak://") || std::path::Path::new(uri).exists())) {
            if let Ok(asset) = mesh::load_gltf_asset(uri) {
                self.upload_mesh(device, uri, &asset.mesh);
                if asset.base_color_tex.is_some() || asset.normal_tex.is_some() {
                    let (w, h, albedo_bytes) = if let Some(tex) = &asset.base_color_tex {
                        (tex.width, tex.height, tex.rgba.clone())
                    } else if let Some(ntex) = &asset.normal_tex {
                        (
                            ntex.width,
                            ntex.height,
                            vec![255u8; (ntex.width * ntex.height * 4) as usize],
                        )
                    } else {
                        (1, 1, vec![255, 255, 255, 255])
                    };

                    let normal_bytes = match &asset.normal_tex {
                        Some(ntex) if ntex.width == w && ntex.height == h => ntex.rgba.clone(),
                        _ => vec![128, 128, 255, 255].repeat((w * h) as usize),
                    };

                    let mat_key = format!("gltf_mat::{uri}");
                    let mat = Self::create_material_textures(
                        device,
                        queue,
                        &self.texture_bind_group_layout,
                        &self.repeat_sampler,
                        w,
                        h,
                        &albedo_bytes,
                        &normal_bytes,
                        &mat_key,
                    );
                    self.materials.insert(mat_key, mat);
                }
            }
        }
    }

    fn ensure_image_loaded(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, path: &str) {
        if path.is_empty() || self.materials.contains_key(path) {
            return;
        }
        if let Ok(img) = image::open(path) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let flat_normal = vec![128, 128, 255, 255].repeat((w * h) as usize);
            let mat = Self::create_material_textures(
                device,
                queue,
                &self.texture_bind_group_layout,
                &self.clamp_sampler,
                w,
                h,
                &rgba,
                &flat_normal,
                path,
            );
            self.materials.insert(path.to_string(), mat);
        }
    }

    fn create_material_textures(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        albedo_rgba: &[u8],
        normal_rgba: &[u8],
        label: &str,
    ) -> GpuMaterialTextures {
        let make_tex = |fmt: wgpu::TextureFormat, bytes: &[u8], suffix: &str| {
            let size = wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(&format!("{label}_{suffix}")),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * size.width),
                    rows_per_image: Some(size.height),
                },
                size,
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (tex, view)
        };

        let (albedo_tex, albedo_view) = make_tex(wgpu::TextureFormat::Rgba8UnormSrgb, albedo_rgba, "albedo");
        let (normal_tex, normal_view) = make_tex(wgpu::TextureFormat::Rgba8Unorm, normal_rgba, "normal");

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&albedo_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&normal_view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        });

        GpuMaterialTextures {
            _albedo_tex: albedo_tex,
            _normal_tex: normal_tex,
            bind_group,
        }
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);

        let need_depth = match &self.depth_texture {
            Some((dw, dh, _, _)) => *dw != w || *dh != h,
            None => true,
        };
        if need_depth {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("luro_depth_buffer"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.depth_texture = Some((w, h, tex, view));
        }

        let need_post = need_depth
            || match &self.post_targets {
                Some(p) => p.width != w || p.height != h,
                None => true,
            };
        if need_post {
            let depth_view = &self.depth_texture.as_ref().unwrap().3;
            let make_hdr = |tw: u32, th: u32, label: &str| {
                let tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: tw.max(1), height: th.max(1), depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                (tex, view)
            };

            let (hdr_tex, hdr_view) = make_hdr(w, h, "luro_hdr_color");
            let bw = (w / 2).max(1);
            let bh = (h / 2).max(1);
            let (bloom_a_tex, bloom_a_view) = make_hdr(bw, bh, "luro_bloom_a");
            let (bloom_b_tex, bloom_b_view) = make_hdr(bw, bh, "luro_bloom_b");

            let make_bg = |label: &str, a: &wgpu::TextureView, b: &wgpu::TextureView| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(label),
                    layout: &self.post_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(a) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(b) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&self.clamp_sampler) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(depth_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: self.post_params_buffer.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&self.lut_view) },
                    ],
                })
            };

            let extract_bg = make_bg("extract_bg", &hdr_view, &hdr_view);
            let blur_h_bg = make_bg("blur_h_bg", &bloom_a_view, &bloom_a_view);
            let blur_v_bg = make_bg("blur_v_bg", &bloom_b_view, &bloom_b_view);
            let composite_bg = make_bg("composite_bg", &hdr_view, &bloom_a_view);

            self.post_targets = Some(PostTargets {
                width: w,
                height: h,
                _hdr_tex: hdr_tex,
                hdr_view,
                _bloom_a_tex: bloom_a_tex,
                bloom_a_view,
                _bloom_b_tex: bloom_b_tex,
                bloom_b_view,
                extract_bg,
                blur_h_bg,
                blur_v_bg,
                composite_bg,
            });
        }
    }

    pub fn render_to_view(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        world: &LuroWorld,
        camera: &ViewportCamera,
        overlay: RenderOverlayOptions,
    ) -> FrameStats {
        let w = width.max(1);
        let h = height.max(1);
        self.ensure_targets(device, w, h);
        let use_msaa = overlay.msaa_4x && overlay.graphics_quality != GraphicsQuality::LowMobile;
        if use_msaa {
            self.ensure_msaa_targets(device, w, h);
        }
        let effective_shadows = overlay.enable_shadows && world.mode == SceneMode::D3;
        let effective_bloom = overlay.enable_bloom && overlay.graphics_quality != GraphicsQuality::LowMobile;

        let cursor = self.film_time.or(world.cinematic_cursor);
        let optics = crate::movie::lens::live(world, self.film_time, camera, overlay.post_process);
        let camera = optics.as_ref().map_or(camera, |(cam, _)| cam);
        let elapsed = cursor.unwrap_or_else(||self.started_at.elapsed().as_secs_f32());
        let weather = cursor.and_then(|t| world.cinematic_track.as_ref()?.sample(t)?.weather)
            .unwrap_or(world.environment.weather);

        // Extract directional light + up to 128 dynamic point lights via GPU Storage Buffer!
        let mut light_dir = Vec3::new(-0.48, -0.80, -0.36).normalize();
        let mut light_color = [1.0, 0.96, 0.88, 2.2];
        let mut point_lights = vec![PointLightGpu::default(); MAX_POINT_LIGHTS];
        let mut pl_count = 0usize;

        for (_e, (light, global)) in world.ecs.query::<(&LightComponent, &GlobalTransform)>().iter() {
            let (_s, rot, pos) = global.0.to_scale_rotation_translation();
            match light.kind {
                LightKind::Directional => {
                    if pos.length_squared() > 0.01 {
                        light_dir = (-pos).normalize();
                    }
                    light_color = [light.color[0], light.color[1], light.color[2], light.intensity];
                }
                LightKind::Point => {
                    if pl_count < MAX_POINT_LIGHTS {
                        point_lights[pl_count] = PointLightGpu {
                            pos_radius: [pos.x, pos.y, pos.z, 12.0],
                            color_intensity: [light.color[0], light.color[1], light.color[2], light.intensity * 1.4],
                            dir_inner: [0.0, -1.0, 0.0, 0.0],
                            spot_params: [0.0, 0.0, 0.0, 0.0],
                        };
                        pl_count += 1;
                    }
                }
                LightKind::Spot => {
                    if pl_count < MAX_POINT_LIGHTS {
                        let fwd = rot * Vec3::NEG_Z;
                        let dir = if fwd.length_squared() > 1e-4 {
                            fwd.normalize()
                        } else {
                            Vec3::NEG_Y
                        };
                        let inner_cos = 18.0_f32.to_radians().cos();
                        let outer_cos = 34.0_f32.to_radians().cos();
                        point_lights[pl_count] = PointLightGpu {
                            pos_radius: [pos.x, pos.y, pos.z, 22.0],
                            color_intensity: [light.color[0], light.color[1], light.color[2], light.intensity * 2.2],
                            dir_inner: [dir.x, dir.y, dir.z, inner_cos],
                            spot_params: [outer_cos, 1.0, 0.0, 0.0],
                        };
                        pl_count += 1;
                    }
                }
            }
        }

        // Optional photographic stage (Cinema 41 and 42), applied to this frame only: the rig
        // key replaces the sun (and drives the shadow map) without touching scene lights.
        let stage = crate::stage_render::active(world, cursor);
        let stage_lights = crate::stage_render::lights(stage);
        // Optional stage atmosphere (Cinema 43): depth fog and bounded particle volumes.
        let atmosphere = crate::atmosphere_render::active(world, cursor);
        let stage_fog = crate::atmosphere_render::fog_uniforms(atmosphere);
        if let Some((dir, color)) = stage_lights.key {
            light_dir = dir;
            light_color = color;
        }
        let effective_shadows = effective_shadows && stage_lights.shadows.unwrap_or(true);
        let stage_mirror = stage.and_then(|s| s.mirror.clone());
        let mirror_visible = stage_mirror.as_ref().is_some_and(|m| m.sees(camera.position));

        // 3-Cascade Shadow Maps centered around camera target (near: 12m, mid: 28m, far: 64m)
        let shadow_center = Vec3::new(camera.target.x, 0.0, camera.target.z);
        let cascade_extents = [12.0_f32, 28.0_f32, 64.0_f32];
        let mut light_vps = [Mat4::IDENTITY; 3];
        for (i, &ext) in cascade_extents.iter().enumerate() {
            let light_eye = shadow_center - light_dir * (ext * 1.45 + 16.0);
            let light_view = Mat4::look_at_rh(light_eye, shadow_center, Vec3::Y);
            let light_proj = Mat4::orthographic_rh(-ext, ext, -ext, ext, 1.0, ext * 3.5 + 36.0);
            light_vps[i] = light_proj * light_view;
            let cu = ShadowCascadeUniform {
                light_view_proj: light_vps[i].to_cols_array_2d(),
                time_params: [elapsed, 0.0, 0.0, 0.0],
            };
            queue.write_buffer(&self.shadow_cascade_buffers[i], 0, bytemuck::bytes_of(&cu));
        }

        /// Cinema 44: one draw of a profiled entity (a whole mesh or one primitive range).
        struct Profiled {
            mesh_uri: String,
            mat_key: String,
            skinned: bool,
            range: Option<(u32, u32)>,
            instance: InstanceGpuData,
            glass: bool,
            world_pos: Vec3,
        }
        use luro_core::material_look::{MaterialAssignment, MaterialProfile, Selector};

        struct DrawItem {
            mesh_uri: String,
            mat_key: String,
            sort_order: i32,
            cast_shadows: bool,
            is_water: bool,
            /// Drawn in the mirror reflection (false for excluded entities and the mirror).
            reflect: bool,
            world_pos: Vec3,
            max_scale: f32,
            instance: InstanceGpuData,
        }

        let view_proj = camera.view_projection_for_mode(world.mode);
        let frustum = Frustum::from_view_proj(view_proj);

        let mut items = Vec::with_capacity(world.entity_count());
        let mut selected_pos: Option<Vec3> = None;
        let mut uris_to_load = Vec::new();
        let mut images_to_load = Vec::new();
        let mut particle_anchors: Vec<(Vec3, [f32; 4])> = Vec::new();

        let direction = cursor.zip(world.cinematic_track.as_ref());
        // Cinema 44 material profiles of this frame (None keeps the legacy draw for every entity).
        let materials_on = world
            .cinema_materials
            .as_ref()
            .filter(|m| world.mode == SceneMode::D3 && m.active(cursor));
        let mut profiled: Vec<Profiled> = Vec::new();
        // Items drawn through `profiled`; they still feed the shadow and mirror passes.
        let mut profiled_items = std::collections::HashSet::new();
        // Entities following actor bones (asset studio wearables). Empty for most scenes.
        let attached = crate::attach::evaluate_with(world, cursor, elapsed, &mut self.attach_rigs,
            &mut self.motion_clips, self.pose_override);
        let mut used_slots = std::collections::HashSet::new();
        // Acting anchors may follow any named actor or entity at any timeline time.
        let named: Vec<(String, Mat4)> = if direction.is_some_and(|(_, t)| !t.acting.is_empty()) {
            world.ecs.query::<(&luro_core::Name, &GlobalTransform)>().iter()
                .map(|(_, (n, g))| (n.0.clone(), g.0)).collect()
        } else { Vec::new() };
        let locate = |name: &str, at: f32| -> Option<Mat4> {
            let (_, global) = named.iter().find(|(n, _)| n == name)?;
            let track = direction.and_then(|(_, t)| t.actors.iter().find(|a| a.target == name));
            Some(track.and_then(|a| a.sample(at, global.to_scale_rotation_translation().0)).map_or(*global, |s| s.model))
        };
        for (entity, (stable, global)) in world.ecs.query::<(&StableId, &GlobalTransform)>().iter() {
            let sample = direction.and_then(|(time,track)| {
                let name=world.ecs.get::<&luro_core::Name>(entity).ok()?;
                let crossfade = track.acting_for(&name.0).and_then(|a| a.crossfade).unwrap_or(0.10);
                track.actors.iter().find(|a|a.target==name.0)?
                    .sample_with_crossfade(time,global.0.to_scale_rotation_translation().0,crossfade)
            });
            let attached_model = if attached.is_empty() { None } else {
                world.ecs.get::<&luro_core::Name>(entity).ok().and_then(|n| attached.get(&n.0).copied())
            };
            let model = attached_model.unwrap_or_else(|| sample.as_ref().map_or(global.0, |s|s.model));
            let (scale, _r, world_pos) = model.to_scale_rotation_translation();
            let max_scale = scale.x.abs().max(scale.y.abs()).max(scale.z.abs()).max(0.1);
            let is_primary_selected = overlay.selected_entity == Some(stable.0);
            let is_selected = is_primary_selected || overlay.multi_selected.contains(&stable.0);
            if is_primary_selected {
                selected_pos = Some(world_pos);
            }

            if let Ok(mesh_comp) = world.ecs.get::<&MeshComponent>(entity) {
                let mut model_uri = crate::model_uri(world, &mesh_comp.mesh_uri);
                let source_uri = model_uri.clone();
                let builtin_actor = crate::library::get(&model_uri).is_some_and(|a|a.character());
                let player = world.ecs.get::<&luro_core::Tag>(entity).is_ok_and(|t| t.0 == "Player");
                let directed = crate::attach::directed(sample.as_ref(), direction.map(|(_, t)| t),
                    world.ecs.get::<&luro_core::Name>(entity).ok().as_deref().map_or("", |n| n.0.as_str()));
                let candidate = builtin_actor || model_uri.ends_with(".glb")
                    || (model_uri == "builtin://hero" && (directed || !self.has_gpu_skinned_mesh("builtin://hero")));
                let mut skin_tex = None;
                let mut animated=false;
                if candidate && world.mode==SceneMode::D3 && (player || directed || (builtin_actor && world.scene_name != "ThumbnailStudio")) {
                    let slot=if player {"runtime://player".to_string()} else {format!("runtime://actor/{}",stable.0)};
                    let motion=if player {world.player_motion} else {
                        luro_core::PlayerMotion { seconds:elapsed, ..Default::default() }
                    };
                    let name=world.ecs.get::<&luro_core::Name>(entity).ok();
                    let performance=(name.as_ref().map_or("",|n|n.0.as_str()),cursor.unwrap_or(elapsed),direction.map(|(_,t)|t));
                    let acting_ctx = name.as_ref()
                        .filter(|n| direction.is_some_and(|(_, t)| t.acting_for(&n.0).is_some()))
                        .map(|_| ActingContext { model, locate: &locate, world });
                    if self.prepare_actor(device,queue,&slot,&model_uri,motion,sample.as_ref(),performance,acting_ctx) {
                        let key=format!("gltf_mat::{model_uri}");
                        if self.materials.contains_key(&key) { skin_tex=Some(key); }
                        model_uri=slot.clone();
                        animated=true;
                    }
                    used_slots.insert(slot);
                }
                if !animated && !self.meshes.contains_key(model_uri.as_str()) {
                    uris_to_load.push(model_uri.clone());
                }

                // Auto-attach dynamic point lights & glowing particle anchors (up to 128 dynamic lights!)
                if mesh_comp.mesh_uri == "builtin://crystal" {
                    particle_anchors.push((world_pos + Vec3::Y * 0.7, [0.35, 0.92, 1.0, 0.9]));
                    if pl_count < MAX_POINT_LIGHTS {
                        point_lights[pl_count] = PointLightGpu {
                            pos_radius: [world_pos.x, world_pos.y + 0.9, world_pos.z, 8.5],
                            color_intensity: [0.30, 0.88, 1.0, 2.2],
                            dir_inner: [0.0, -1.0, 0.0, 0.0],
                            spot_params: [0.0, 0.0, 0.0, 0.0],
                        };
                        pl_count += 1;
                    }
                } else if mesh_comp.mesh_uri == "builtin://tower" && pl_count < MAX_POINT_LIGHTS {
                    particle_anchors.push((world_pos + Vec3::Y * 5.2, [1.0, 0.82, 0.35, 0.9]));
                    point_lights[pl_count] = PointLightGpu {
                        pos_radius: [world_pos.x, world_pos.y + 5.2, world_pos.z, 14.0],
                        color_intensity: [1.0, 0.78, 0.32, 2.6],
                        dir_inner: [0.0, -1.0, 0.0, 0.0],
                        spot_params: [0.0, 0.0, 0.0, 0.0],
                    };
                    pl_count += 1;
                } else if mesh_comp.mesh_uri == "builtin://sentinel" {
                    particle_anchors.push((world_pos, [1.0, 0.32, 0.22, 0.85]));
                }

                let is_water = mesh_comp.mesh_uri == "builtin://water";
                let is_emissive_mat = mesh_comp
                    .material_uri
                    .as_deref()
                    .is_some_and(|u| u.starts_with("emissive://"));
                let surface_mode = if is_water {
                    3.0
                } else if matches!(mesh_comp.mesh_uri.as_str(), "builtin://pine_tree" | "builtin://desert_palm" | "builtin://meadow") {
                    4.0
                } else if mesh_comp.mesh_uri == "procedural://terrain" {
                    5.0
                } else if is_emissive_mat
                    || mesh_comp.mesh_uri == "builtin://crystal"
                    || (mesh_comp.metallic > 0.75 && mesh_comp.roughness < 0.25)
                {
                    2.0
                } else {
                    0.0
                };

                // Automatic procedural PBR normal/albedo texture binding by mesh type
                let mat_key = mesh_comp
                    .material_uri
                    .clone()
                    .or(skin_tex)
                    .unwrap_or_else(|| default_material_for_mesh(&mesh_comp.mesh_uri).to_string());

                let reflect = stage_mirror.as_ref().is_none_or(|m| {
                    world.ecs.get::<&luro_core::Name>(entity).ok().is_none_or(|n| !m.exclude.contains(&n.0))
                });
                let mut reflect = reflect;
                let mut cast_shadows = mesh_comp.cast_shadows && !is_water;
                if let Some(cm) = materials_on {
                    let name = world.ecs.get::<&luro_core::Name>(entity).ok().map(|n| n.0.clone()).unwrap_or_default();
                    let own: Vec<&MaterialAssignment> = cm.assignments.iter().filter(|a| a.entity == name).collect();
                    if !own.is_empty() {
                        let instance = InstanceGpuData {
                            model: model.to_cols_array_2d(),
                            base_color: mesh_comp.base_color,
                            material_flags: [mesh_comp.metallic, mesh_comp.roughness, if is_selected { 1.0 } else { 0.0 }, surface_mode],
                        };
                        // The profile only changes this entity's instance data; tint 1 keeps colors.
                        let profiled_of = |a: &MaterialAssignment| {
                            let r = a.resolve();
                            let mut c = instance.base_color;
                            for i in 0..3 {
                                c[i] *= r.tint[i];
                            }
                            InstanceGpuData {
                                model: instance.model,
                                base_color: c,
                                material_flags: [r.strength, r.roughness, instance.material_flags[2], r.profile.surface_mode()],
                            }
                        };
                        let mut draws: Vec<(Option<(u32, u32)>, InstanceGpuData, bool)> = Vec::new();
                        if let Some(a) = own.iter().find(|a| a.selector() == Selector::Entity) {
                            let glass = a.profile == MaterialProfile::Glass;
                            draws.push((None, profiled_of(a), glass));
                            if glass {
                                reflect = false;
                                cast_shadows = false;
                            }
                        } else if animated {
                            if !self.material_ranges.contains_key(&source_uri) {
                                let r = crate::material_render::primitive_ranges(&source_uri).unwrap_or_default();
                                self.material_ranges.insert(source_uri.clone(), r);
                            }
                            let ranges = &self.material_ranges[&source_uri];
                            let picks = crate::material_render::assign(cm, &name, ranges);
                            for (r, p) in ranges.iter().zip(picks) {
                                draws.push((
                                    Some((r.start, r.count)),
                                    p.map_or(instance, |a| profiled_of(a)),
                                    p.is_some_and(|a| a.profile == MaterialProfile::Glass),
                                ));
                            }
                        }
                        if !draws.is_empty() {
                            profiled_items.insert(items.len());
                            for (range, inst, glass) in draws {
                                profiled.push(Profiled {
                                    mesh_uri: model_uri.clone(),
                                    mat_key: mat_key.clone(),
                                    skinned: animated,
                                    range,
                                    instance: inst,
                                    glass,
                                    world_pos,
                                });
                            }
                        }
                    }
                }
                items.push(DrawItem {
                    reflect,
                    mesh_uri: model_uri,
                    mat_key,
                    sort_order: 0,
                    cast_shadows,
                    is_water,
                    world_pos,
                    max_scale,
                    instance: InstanceGpuData {
                        model: model.to_cols_array_2d(),
                        base_color: mesh_comp.base_color,
                        material_flags: [
                            mesh_comp.metallic,
                            mesh_comp.roughness,
                            if is_selected { 1.0 } else { 0.0 },
                            surface_mode,
                        ],
                    },
                });
            }

            if let Ok(sprite) = world.ecs.get::<&SpriteComponent>(entity) {
                if !sprite.texture_path.is_empty() && !self.materials.contains_key(&sprite.texture_path) {
                    images_to_load.push(sprite.texture_path.clone());
                }
                let mut model = global.0;
                if sprite.flip_x {
                    model *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
                }
                if sprite.flip_y {
                    model *= Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
                }
                let sprite_mesh_uri = if sprite.sheet_cols > 1 || sprite.sheet_rows > 1 {
                    let cols = sprite.sheet_cols.max(1);
                    let rows = sprite.sheet_rows.max(1);
                    let total = cols * rows;
                    let frame = if sprite.anim_fps > 0.01 {
                        ((elapsed * sprite.anim_fps).floor() as u32 + sprite.frame_index) % total
                    } else {
                        sprite.frame_index % total
                    };
                    let key = format!("builtin://quad2d::{cols}x{rows}::{frame}");
                    if !self.meshes.contains_key(key.as_str()) {
                        let [u0, v0, u1, v1] = sprite.uv_rect(elapsed);
                        let quad = MeshData {
                            vertices: vec![
                                Vertex3D { position: [-0.5, -0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [u0, v1], color: [1.0; 4] },
                                Vertex3D { position: [0.5, -0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [u1, v1], color: [1.0; 4] },
                                Vertex3D { position: [0.5, 0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [u1, v0], color: [1.0; 4] },
                                Vertex3D { position: [-0.5, 0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [u0, v0], color: [1.0; 4] },
                            ],
                            indices: vec![0, 1, 2, 0, 2, 3],
                        };
                        self.upload_mesh(device, &key, &quad);
                    }
                    key
                } else {
                    "builtin://quad2d".to_string()
                };
                items.push(DrawItem {
                    reflect: true,
                    mesh_uri: sprite_mesh_uri,
                    mat_key: sprite.texture_path.clone(),
                    sort_order: sprite.sorting_layer,
                    cast_shadows: false,
                    is_water: false,
                    world_pos,
                    max_scale,
                    instance: InstanceGpuData {
                        model: model.to_cols_array_2d(),
                        base_color: sprite.color,
                        material_flags: [0.0, 1.0, if is_selected { 1.0 } else { 0.0 }, 1.0],
                    },
                });
            }
        }

        // Optional pen ink: flat world-space ribbons on the paper, cut at the cursor time.
        if let Some((now, _)) = direction.filter(|_| crate::ink::has_ink(world)) {
            for (uri, data, color) in crate::ink::meshes(world, now, &mut self.attach_rigs, &mut self.motion_clips) {
                let n = data.vertices.len().max(1) as f32;
                let world_pos = data.vertices.iter().map(|v| Vec3::from_array(v.position)).sum::<Vec3>() / n;
                self.upload_mesh(device, uri.clone(), &data);
                items.push(DrawItem {
                    reflect: true,
                    mesh_uri: uri,
                    mat_key: default_material_for_mesh("runtime://ink").to_string(),
                    sort_order: 0,
                    cast_shadows: false,
                    is_water: false,
                    world_pos,
                    max_scale: 1.0,
                    instance: InstanceGpuData {
                        model: Mat4::IDENTITY.to_cols_array_2d(),
                        base_color: color,
                        material_flags: [0.0, 0.8, 0.0, 0.0],
                    },
                });
            }
        }

        // Cinema 42: the bounded mirror surface. It is never reflected (no recursion).
        if let Some(m) = &stage_mirror {
            if !self.meshes.contains_key(crate::stage_render::MIRROR_MESH) {
                self.upload_mesh(device, crate::stage_render::MIRROR_MESH, &crate::stage_render::mirror_quad());
            }
            self.ensure_mirror_pass(device, w, h);
            items.push(DrawItem {
                reflect: false,
                mesh_uri: crate::stage_render::MIRROR_MESH.to_string(),
                mat_key: crate::stage_render::MIRROR_MATERIAL.to_string(),
                sort_order: 0,
                cast_shadows: false,
                is_water: false,
                world_pos: m.center(),
                max_scale: m.width.max(m.height),
                instance: InstanceGpuData {
                    model: m.surface_model().to_cols_array_2d(),
                    base_color: [m.tint[0], m.tint[1], m.tint[2], 1.0],
                    material_flags: [
                        if mirror_visible { 1.0 } else { 0.0 },
                        1.0,
                        0.0,
                        crate::stage_render::MIRROR_SURFACE_MODE,
                    ],
                },
            });
        }

        if world.mode == SceneMode::D3 && world.scene_name != "ThumbnailStudio" {
            self.actor_rigs.retain(|slot,_|used_slots.contains(slot));
            self.skinned_meshes.retain(|key,_| !key.starts_with("runtime://") || used_slots.contains(key));
        }

        let (cues, fx_time) = direction.map_or((world.effects.as_slice(),world.fx_time),|(t,track)|(track.effects.as_slice(),t));
        let active_fx:Vec<_>=cues.iter().filter(|fx|fx.active(fx_time)).take(48).collect();
        if overlay.enable_particles {
            for fx in &active_fx {
                if pl_count>=MAX_POINT_LIGHTS {break;}
                let [r,g,b]=fx.color;
                let [x,y,z]=fx.origin;
                let strength=(1.-fx.progress(fx_time))*if fx.kind==luro_core::FxKind::Impact {6.} else {1.4};
                point_lights[pl_count]=PointLightGpu{ pos_radius:[x,y+0.24,z,3.8],color_intensity:[r,g,b,strength],
                    dir_inner:[0.,-1.,0.,0.],spot_params:[0.;4]};
                pl_count+=1;
            }
        }
        // Optional cinematic lighting: the three-point rig becomes ordinary spot lights
        // around its subject, sampled at the same timeline time as the actors.
        let lighting = direction.and_then(|(_, t)| t.lighting.as_ref());
        if let (Some(l), Some((now, track))) = (lighting, direction) {
            let subject = l.rig.as_ref().and_then(|rig| {
                let global = world.ecs.query::<(&luro_core::Name, &GlobalTransform)>().iter()
                    .find(|(_, (n, _))| n.0 == rig.subject).map(|(_, (_, g))| g.0)?;
                let model = track.actors.iter().find(|a| a.target == rig.subject)
                    .and_then(|a| a.sample(now, global.to_scale_rotation_translation().0))
                    .map_or(global, |s| s.model);
                Some(model.w_axis.truncate())
            });
            for rl in subject.and_then(|s| l.rig_lights(s, camera.position)).into_iter().flatten() {
                if pl_count >= MAX_POINT_LIGHTS || rl.intensity <= 0.0 { continue; }
                point_lights[pl_count] = PointLightGpu {
                    pos_radius: [rl.position.x, rl.position.y, rl.position.z, rl.radius],
                    color_intensity: [rl.color[0], rl.color[1], rl.color[2], rl.intensity],
                    dir_inner: [rl.direction.x, rl.direction.y, rl.direction.z, rl.inner_degrees.to_radians().cos()],
                    spot_params: [rl.outer_degrees.to_radians().cos(), 1.0, 0.0, 0.0],
                };
                pl_count += 1;
            }
        }
        let amb = world.ambient_color;
        let (mut fog_params, sky_params) = if world.mode == SceneMode::D2 {
            ([0.11, 0.13, 0.18, 0.0], [0.07, 0.09, 0.13, elapsed])
        } else {
            // Crossfade the sky as the sun sets. Ambient temperature also lets artists
            // choose a warmer or cooler palette with a frozen day/night cycle.
            let elevation = ((world.environment.time_of_day - 6.0) * std::f32::consts::PI / 12.0).sin();
            let night = ((0.14 - elevation) / 0.36).clamp(0.0, 1.0);
            let warmth = ((amb[0] - amb[2] + 0.02) * 6.0).clamp(0.0, 1.0)
                .max((1.0 - elevation.abs() * 3.0).clamp(0.0, 1.0));
            let blend = |day: [f32; 4], dusk: [f32; 4], dark: [f32; 4]| {
                glam::Vec4::from_array(day).lerp(glam::Vec4::from_array(dusk), warmth)
                    .lerp(glam::Vec4::from_array(dark), night).to_array()
            };
            (
                blend([0.52, 0.72, 0.88, 0.010], [0.84, 0.46, 0.28, 0.012], [0.15, 0.13, 0.34, 0.015]),
                blend([0.14, 0.34, 0.64, elapsed], [0.18, 0.16, 0.40, elapsed], [0.04, 0.05, 0.15, elapsed]),
            )
        };
        fog_params[3] *= overlay.post_process.fog_scale.clamp(0.0, 3.0);

        // Optional film finish (Cinema 45), applied once after live or offline lens optics.
        let finish = crate::finish_render::active(world, cursor);
        let pp = crate::finish_render::post(
            finish,
            world,
            optics.as_ref().map_or(overlay.post_process, |(_, pp)| *pp),
        );
        let ssao_eff = if overlay.graphics_quality == GraphicsQuality::LowMobile {
            0.0
        } else {
            pp.ssao_strength
        };
        let dof_eff = if overlay.graphics_quality == GraphicsQuality::LowMobile {
            0.0
        } else {
            pp.dof_strength
        };
        let mut extras = crate::cinema_look::post_extras(lighting, view_proj, camera.position, camera.target, light_dir);
        // A grading finish uses the same LUT slot; validation refuses it together with a
        // grading track lighting, so the image is never graded twice.
        let finish_grade = crate::finish_render::grade(finish);
        if let Some((_, strength)) = finish_grade {
            extras.grade = [strength, luro_core::grade::LUT_SIZE as f32, 0.0, 0.0];
        }
        let lut = finish_grade.map(|(g, _)| g).or_else(|| lighting.map(|l| l.effective_grade()));
        if let Some(grade) = lut.filter(|g| self.lut_grade != Some(*g)) {
            let n = luro_core::grade::LUT_SIZE as u32;
            queue.write_texture(
                wgpu::ImageCopyTexture {
                    texture: &self.lut_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&grade.bake()),
                wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * n), rows_per_image: Some(n) },
                wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
            );
            self.lut_grade = Some(grade);
        }
        let post_gpu = PostParamsGpu {
            grade: extras.grade,
            fog: extras.fog,
            shafts: extras.shafts,
            planes: [camera.near, camera.far, 0.0, 0.0],
            stage_fog: stage_fog[0],
            stage_fog_shape: stage_fog[1],
            eye: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            tone: [
                pp.exposure,
                if effective_bloom { pp.bloom_intensity } else { 0.0 },
                ssao_eff,
                pp.saturation,
            ],
            fx: [pp.vignette, pp.contrast, pp.chromatic_aberration, 0.0],
            dof: [dof_eff, pp.dof_focus_distance, pp.dof_focus_range,
                if cursor.is_some() && (world.cinematic_track.as_ref()
                    .and_then(|t| t.lens.as_ref()).is_some_and(|l| !l.focus.is_empty())
                    || crate::finish_render::fixed_focus(finish, world))
                { 1.0 } else { 0.0 }],
        };
        queue.write_buffer(&self.post_params_buffer, 0, bytemuck::bytes_of(&post_gpu));

        let frame_uniforms = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            light_view_proj_0: light_vps[0].to_cols_array_2d(),
            light_view_proj_1: light_vps[1].to_cols_array_2d(),
            light_view_proj_2: light_vps[2].to_cols_array_2d(),
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
            light_color,
            ambient_color: amb,
            fog_params,
            sky_params,
            render_flags: [
                pl_count as f32,
                overlay.debug_mode as u32 as f32,
                if effective_bloom { 0.65 } else { 0.0 },
                if effective_shadows { 1.0 } else { 0.0 },
            ],
            hdri_params: [
                if world.mode == SceneMode::D3 { self.hdri_blend } else { 0.0 },
                self.hdri_exposure,
                if overlay.graphics_quality == GraphicsQuality::LowMobile { 0.0 } else { 1.0 },
                if use_msaa { 0.0 } else { 1.0 },
            ],
            cine_params: [
                lighting.map_or(0.0, |l| l.shadow_softness).max(stage_lights.softness),
                stage_lights.shadow_fade,
                stage_lights.bias_extra,
                0.0,
            ],
            rig_fill: stage_lights.fill[0],
            rig_fill_color: stage_lights.fill[1],
            rig_rim: stage_lights.rim[0],
            rig_rim_color: stage_lights.rim[1],
            rig_ambient: stage_lights.ambient,
            mirror_plane: [0.0; 4],
        };
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame_uniforms));
        // The reflection pass sees the scene from the camera reflected in the mirror plane,
        // with the same lights and shadow map and a clip plane at the mirror.
        if let (Some(m), Some(mp)) = (stage_mirror.as_ref().filter(|_| mirror_visible), &self.mirror_pass) {
            let reflection = m.reflection();
            let reflected_vp = view_proj * reflection;
            let eye = reflection.transform_point3(camera.position);
            let mut u = frame_uniforms;
            u.view_proj = reflected_vp.to_cols_array_2d();
            u.inv_view_proj = reflected_vp.inverse().to_cols_array_2d();
            u.camera_pos = [eye.x, eye.y, eye.z, 1.0];
            u.mirror_plane = m.plane();
            queue.write_buffer(&mp.frame_buffer, 0, bytemuck::bytes_of(&u));
        }
        queue.write_buffer(&self.lights_buffer, 0, bytemuck::cast_slice(&point_lights));

        for uri in uris_to_load {
            self.ensure_mesh_loaded(device, queue, &uri);
        }
        for path in images_to_load {
            self.ensure_image_loaded(device, queue, &path);
        }

        // Frustum Culling + Automatic GPU Instancing batching (static meshes + GPU-skinned rigs!)
        let mut shadow_groups: BTreeMap<String, Vec<InstanceGpuData>> = BTreeMap::new();
        let mut main_groups: BTreeMap<(bool, i32, String, String), Vec<InstanceGpuData>> = BTreeMap::new();
        let mut skinned_shadow_groups: BTreeMap<String, Vec<InstanceGpuData>> = BTreeMap::new();
        let mut skinned_main_groups: BTreeMap<(String, String), Vec<InstanceGpuData>> = BTreeMap::new();
        // Reflection draws are not frustum culled against the direct camera.
        let mut refl_groups: BTreeMap<(String, String), Vec<InstanceGpuData>> = BTreeMap::new();
        let mut refl_skinned_groups: BTreeMap<(String, String), Vec<InstanceGpuData>> = BTreeMap::new();
        let mut rendered_entities = 0usize;
        let mut culled_entities = 0usize;
        let mut lod_swaps = 0usize;
        let lod_threshold = match overlay.graphics_quality {
            GraphicsQuality::HighDesktop => 34.0_f32,
            GraphicsQuality::Medium => 24.0_f32,
            GraphicsQuality::LowMobile => 15.0_f32,
        };

        for (item_idx, item) in items.iter().enumerate() {
            let main = !profiled_items.contains(&item_idx);
            let is_skinned = self.skinned_meshes.contains_key(item.mesh_uri.as_str());
            if is_skinned {
                let mesh_radius = self
                    .skinned_meshes
                    .get(item.mesh_uri.as_str())
                    .map(|m| m.bounding_radius)
                    .unwrap_or(1.5);
                if item.cast_shadows {
                    skinned_shadow_groups
                        .entry(item.mesh_uri.clone())
                        .or_default()
                        .push(item.instance);
                }
                if mirror_visible && item.reflect {
                    refl_skinned_groups
                        .entry((item.mesh_uri.clone(), item.mat_key.clone()))
                        .or_default()
                        .push(item.instance);
                }
                if !main {
                    continue;
                }
                let bound_r = (mesh_radius * item.max_scale).max(1.2) + 0.5;
                if world.mode == SceneMode::D3 && !frustum.intersects_sphere(item.world_pos, bound_r) {
                    culled_entities += 1;
                    continue;
                }
                rendered_entities += 1;
                skinned_main_groups
                    .entry((item.mesh_uri.clone(), item.mat_key.clone()))
                    .or_default()
                    .push(item.instance);
                continue;
            }

            let resolved_mesh_key = if self.meshes.contains_key(item.mesh_uri.as_str()) {
                item.mesh_uri.as_str()
            } else {
                "builtin://cube"
            };
            let mesh_radius = self
                .meshes
                .get(resolved_mesh_key)
                .map(|m| m.bounding_radius)
                .unwrap_or(1.5);

            if item.cast_shadows {
                shadow_groups
                    .entry(resolved_mesh_key.to_string())
                    .or_default()
                    .push(item.instance);
            }
            if mirror_visible && item.reflect {
                let gltf_mat = format!("gltf_mat::{}", item.mesh_uri);
                let mat = if item.mat_key.is_empty() && self.materials.contains_key(gltf_mat.as_str()) {
                    gltf_mat
                } else {
                    item.mat_key.clone()
                };
                refl_groups
                    .entry((resolved_mesh_key.to_string(), mat))
                    .or_default()
                    .push(item.instance);
            }

            if !main {
                continue;
            }
            let is_huge_ground = resolved_mesh_key == "procedural://terrain"
                || resolved_mesh_key == "builtin://plane"
                || item.max_scale > 12.0;
            let bound_r = (mesh_radius * item.max_scale).max(1.2) + 0.5;
            if !is_huge_ground && world.mode == SceneMode::D3 && !frustum.intersects_sphere(item.world_pos, bound_r) {
                culled_entities += 1;
                continue;
            }

            rendered_entities += 1;
            let cam_dist = (item.world_pos - camera.position).length();
            let final_mesh_key = if world.mode == SceneMode::D3 && cam_dist > lod_threshold {
                let candidate = format!("{resolved_mesh_key}_lod");
                if self.meshes.contains_key(candidate.as_str()) {
                    lod_swaps += 1;
                    candidate
                } else {
                    resolved_mesh_key.to_string()
                }
            } else {
                resolved_mesh_key.to_string()
            };
            let effective_mat_key = if item.mat_key.is_empty() {
                let gltf_mat = format!("gltf_mat::{}", item.mesh_uri);
                if self.materials.contains_key(gltf_mat.as_str()) {
                    gltf_mat
                } else {
                    item.mat_key.clone()
                }
            } else {
                item.mat_key.clone()
            };
            main_groups
                .entry((item.is_water, item.sort_order, final_mesh_key, effective_mat_key))
                .or_default()
                .push(item.instance);
        }

        let mut shadow_instances: Vec<InstanceGpuData> = Vec::new();
        let mut shadow_batches: Vec<(String, u32, u32)> = Vec::new();
        for (mesh_key, group) in shadow_groups {
            let start = shadow_instances.len() as u32;
            shadow_instances.extend(group);
            let end = shadow_instances.len() as u32;
            shadow_batches.push((mesh_key, start, end));
        }

        let mut main_instances: Vec<InstanceGpuData> = Vec::new();
        let mut main_batches: Vec<(String, String, u32, u32)> = Vec::new();
        for ((_is_water, _sort_order, mesh_key, mat_key), group) in main_groups {
            let start = main_instances.len() as u32;
            main_instances.extend(group);
            let end = main_instances.len() as u32;
            main_batches.push((mesh_key, mat_key, start, end));
        }

        let mut skinned_shadow_instances: Vec<InstanceGpuData> = Vec::new();
        let mut skinned_shadow_batches: Vec<(String, u32, u32)> = Vec::new();
        for (mesh_key, group) in skinned_shadow_groups {
            let start = skinned_shadow_instances.len() as u32;
            skinned_shadow_instances.extend(group);
            let end = skinned_shadow_instances.len() as u32;
            skinned_shadow_batches.push((mesh_key, start, end));
        }

        let mut skinned_main_instances: Vec<InstanceGpuData> = Vec::new();
        let mut skinned_main_batches: Vec<(String, String, u32, u32)> = Vec::new();
        for ((mesh_key, mat_key), group) in skinned_main_groups {
            let start = skinned_main_instances.len() as u32;
            skinned_main_instances.extend(group);
            let end = skinned_main_instances.len() as u32;
            skinned_main_batches.push((mesh_key, mat_key, start, end));
        }

        Self::upload_instance_buffer(
            &mut self.shadow_instance_buffer,
            device,
            queue,
            &shadow_instances,
            "luro_shadow_instances",
        );
        Self::upload_instance_buffer(
            &mut self.main_instance_buffer,
            device,
            queue,
            &main_instances,
            "luro_main_instances",
        );
        Self::upload_instance_buffer(
            &mut self.skinned_shadow_instance_buffer,
            device,
            queue,
            &skinned_shadow_instances,
            "luro_skinned_shadow_instances",
        );
        Self::upload_instance_buffer(
            &mut self.skinned_main_instance_buffer,
            device,
            queue,
            &skinned_main_instances,
            "luro_skinned_main_instances",
        );
        let profile_instances: Vec<InstanceGpuData> = profiled.iter().map(|p| p.instance).collect();
        if !profile_instances.is_empty() {
            Self::upload_instance_buffer(&mut self.profile_instance_buffer, device, queue, &profile_instances, "luro_profile_instances");
        }
        // Glass is drawn back to front after every opaque surface.
        let mut glass_order: Vec<usize> = (0..profiled.len()).filter(|i| profiled[*i].glass).collect();
        glass_order.sort_by(|a, b| {
            let d = |i: &usize| (profiled[*i].world_pos - camera.position).length_squared();
            d(b).total_cmp(&d(a))
        });
        let flatten = |groups: BTreeMap<(String, String), Vec<InstanceGpuData>>| {
            let mut instances: Vec<InstanceGpuData> = Vec::new();
            let mut batches: Vec<(String, String, u32, u32)> = Vec::new();
            for ((mesh_key, mat_key), group) in groups {
                let start = instances.len() as u32;
                instances.extend(group);
                batches.push((mesh_key, mat_key, start, instances.len() as u32));
            }
            (instances, batches)
        };
        let (refl_instances, refl_batches) = flatten(refl_groups);
        let (refl_skinned_instances, refl_skinned_batches) = flatten(refl_skinned_groups);
        if let Some(mp) = &mut self.mirror_pass {
            Self::upload_instance_buffer(&mut mp.static_instances, device, queue, &refl_instances, "luro_mirror_instances");
            Self::upload_instance_buffer(&mut mp.skinned_instances, device, queue, &refl_skinned_instances, "luro_mirror_skinned_instances");
        }

        // Build animated 3D billboarded particles (fireflies / crystal energy motes)
        let mut particle_verts = Vec::new();
        if overlay.enable_particles && world.mode == SceneMode::D3 {
            let forward = (camera.target - camera.position).normalize_or_zero();
            let right = forward.cross(camera.up).normalize_or_zero();
            let up = right.cross(forward).normalize_or_zero();
            for fx in active_fx { effects::draw(&mut particle_verts,fx,fx_time,right,up); }
            for (anchor_idx, (center, color)) in particle_anchors.iter().enumerate() {
                for p in 0..4 {
                    let phase = elapsed * 1.4 + (anchor_idx as f32) * 1.7 + (p as f32) * 1.57;
                    let offset = Vec3::new(
                        phase.cos() * 0.75,
                        ((phase * 0.8).sin() * 0.5 + 0.5) * 1.2,
                        phase.sin() * 0.75,
                    );
                    push_particle_quad(&mut particle_verts, *center + offset, right, up, 0.14, *color);
                }
            }

            // Per-entity configurable GPU ParticleEmitterComponent (Fire, Magic, Sparks, Smoke, Rain)
            for (em_idx, (_e, (global, emitter))) in world
                .ecs
                .query::<(&GlobalTransform, &ParticleEmitterComponent)>()
                .iter()
                .enumerate()
            {
                if !emitter.enabled || emitter.count == 0 {
                    continue;
                }
                let origin = global.0.transform_point3(Vec3::ZERO);
                let count = emitter.count.min(96);
                let base_size = emitter.size.clamp(0.03, 1.2);
                for i in 0..count {
                    let seed = (em_idx as f32) * 19.37 + (i as f32) * 2.399_963_2; // golden angle
                    let life = (elapsed * emitter.speed.max(0.1) * 0.45 + (i as f32) / (count as f32)).fract();
                    let (offset, size, mut col) = match emitter.preset {
                        ParticlePreset::Fire => {
                            let ang = seed + elapsed * 2.2;
                            let r = emitter.spread * (1.0 - life * 0.65) * (0.25 + 0.75 * ((i * 7) % 10) as f32 / 10.0);
                            let pos = Vec3::new(ang.cos() * r, life * emitter.rise_height, ang.sin() * r);
                            let s = base_size * (1.15 - life * 0.75);
                            let c = [
                                (emitter.color[0] * (1.15 - life * 0.25)).min(1.5),
                                emitter.color[1] * (1.0 - life * 0.65),
                                emitter.color[2] * (1.0 - life * 0.9),
                                emitter.color[3] * (1.0 - life),
                            ];
                            (pos, s, c)
                        }
                        ParticlePreset::Magic => {
                            let ang = seed + elapsed * emitter.speed * 1.6 + life * 4.0;
                            let r = emitter.spread * (0.55 + 0.45 * (life * std::f32::consts::PI).sin());
                            let pos = Vec3::new(ang.cos() * r, life * emitter.rise_height, ang.sin() * r);
                            let s = base_size * (0.7 + 0.5 * (life * std::f32::consts::PI).sin());
                            let c = [
                                emitter.color[0],
                                emitter.color[1],
                                emitter.color[2],
                                emitter.color[3] * (life * std::f32::consts::PI).sin(),
                            ];
                            (pos, s, c)
                        }
                        ParticlePreset::Sparks => {
                            let ang = seed;
                            let horiz = emitter.spread * life;
                            let y = (life * 2.2 - life * life * 2.2).max(0.0) * emitter.rise_height;
                            let pos = Vec3::new(ang.cos() * horiz, y, ang.sin() * horiz);
                            let s = base_size * (1.0 - life * 0.6);
                            let c = [emitter.color[0] * 1.2, emitter.color[1] * 1.1, emitter.color[2], emitter.color[3] * (1.0 - life)];
                            (pos, s, c)
                        }
                        ParticlePreset::Smoke => {
                            let ang = seed + life * 1.2;
                            let r = emitter.spread * (0.3 + life * 1.2);
                            let pos = Vec3::new(ang.cos() * r, life * emitter.rise_height, ang.sin() * r);
                            let s = base_size * (0.65 + life * 1.35);
                            let c = [emitter.color[0], emitter.color[1], emitter.color[2], emitter.color[3] * (1.0 - life) * 0.75];
                            (pos, s, c)
                        }
                        ParticlePreset::Rain => {
                            let rx = ((seed * 13.7).sin()) * emitter.spread;
                            let rz = ((seed * 29.3).cos()) * emitter.spread;
                            let y = (1.0 - life) * emitter.rise_height;
                            let pos = Vec3::new(rx, y, rz);
                            let c = [emitter.color[0], emitter.color[1], emitter.color[2], emitter.color[3] * (1.0 - (life - 0.5).abs() * 1.4).max(0.15)];
                            (pos, base_size, c)
                        }
                    };
                    col[3] = col[3].clamp(0.05, 1.0);
                    push_particle_quad(&mut particle_verts, origin + offset, right, up, size, col);
                }
            }

            // Optional stage atmosphere: world-space volumes sampled purely from timeline time,
            // depth tested like every particle so walls and actors hide what is behind them.
            if let Some(a) = atmosphere {
                for q in crate::atmosphere_render::quads(a, cursor.unwrap_or(elapsed), camera.position, right, up) {
                    push_quad_corners(&mut particle_verts, q.corners, q.color);
                }
            }

            // Camera-centered Dynamic GPU Weather System (Rain, Snow, Volcanic Embers)
            if weather != WeatherKind::Clear {
                let weather_origin = camera.target;
                let w_count = 96u32;
                for i in 0..w_count {
                    let s1 = ((i as f32) * 12.9898 + 4.1414).sin() * 43_758.547;
                    let s2 = ((i as f32) * 78.233 + 1.618).sin() * 21_345.123;
                    let rx = (s1.fract().abs() * 2.0 - 1.0) * 16.0;
                    let rz = (s2.fract().abs() * 2.0 - 1.0) * 16.0;
                    let phase = (i as f32) / (w_count as f32);
                    match weather {
                        WeatherKind::Rain => {
                            let fall = (elapsed * 1.45 + phase).fract();
                            let pos = weather_origin + Vec3::new(rx - fall * 1.8, (1.0 - fall) * 13.0, rz);
                            push_particle_quad(
                                &mut particle_verts,
                                pos,
                                right * 0.35,
                                up * 2.6,
                                0.08,
                                [0.70, 0.86, 1.0, 0.62],
                            );
                        }
                        WeatherKind::Snow => {
                            let fall = (elapsed * 0.24 + phase).fract();
                            let sway_x = (elapsed * 1.6 + i as f32).sin() * 1.1;
                            let sway_z = (elapsed * 1.2 + i as f32 * 0.7).cos() * 1.1;
                            let pos = weather_origin + Vec3::new(rx + sway_x, (1.0 - fall) * 11.5, rz + sway_z);
                            push_particle_quad(
                                &mut particle_verts,
                                pos,
                                right,
                                up,
                                0.11,
                                [0.95, 0.98, 1.0, 0.85],
                            );
                        }
                        WeatherKind::Embers => {
                            let rise = (elapsed * 0.42 + phase).fract();
                            let swirl = (elapsed * 2.1 + i as f32).sin() * 1.4;
                            let pos = weather_origin + Vec3::new(rx + swirl, rise * 10.0, rz + swirl * 0.6);
                            let alpha = (1.0 - rise) * 0.95;
                            push_particle_quad(
                                &mut particle_verts,
                                pos,
                                right,
                                up,
                                0.09,
                                [1.3, 0.56 * (1.0 - rise * 0.4), 0.12, alpha],
                            );
                        }
                        WeatherKind::Clear => {}
                    }
                }
            }
            if !particle_verts.is_empty() {
                let needed = particle_verts.len();
                let recreate = match &self.particle_buffer {
                    Some((cap, _)) => *cap < needed,
                    None => true,
                };
                if recreate {
                    let cap = needed.next_power_of_two().max(128);
                    let buf = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("luro_particles_pool"),
                        size: (cap * std::mem::size_of::<ParticleVertex>()) as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    self.particle_buffer = Some((cap, buf));
                }
                if let Some((_, buf)) = &self.particle_buffer {
                    queue.write_buffer(buf, 0, bytemuck::cast_slice(&particle_verts));
                }
            }
        }

        // Debug lines (Grid + Interactive Gizmo + Sims Placement Ring + Brush Ring + Wireframe + Colliders)
        let mut line_verts = Vec::new();
        if overlay.show_grid {
            push_grid_lines(&mut line_verts, world.mode);
        }
        if let Some((ring_pos, ring_radius, yaw_rad, is_clear)) = overlay.free_drag_ring {
            push_sims_placement_ring(&mut line_verts, ring_pos, ring_radius, yaw_rad, is_clear);
        }
        if let Some((brush_pos, brush_radius, brush_col)) = overlay.brush_ring {
            push_brush_ring(&mut line_verts, brush_pos, brush_radius, brush_col);
        }
        if overlay.debug_mode == RenderDebugMode::Wireframe {
            for item in &items {
                let mesh_key = if self.meshes.contains_key(item.mesh_uri.as_str()) {
                    item.mesh_uri.as_str()
                } else {
                    "builtin://cube"
                };
                if let Some(gpu_mesh) = self.meshes.get(mesh_key) {
                    let model = Mat4::from_cols_array_2d(&item.instance.model);
                    let col = if item.instance.material_flags[2] > 0.5 {
                        [1.0, 0.72, 0.18, 0.95]
                    } else {
                        [0.34, 0.80, 0.98, 0.72]
                    };
                    for &[a, b] in &gpu_mesh.wire_edges {
                        let wa = model.transform_point3(a);
                        let wb = model.transform_point3(b);
                        push_line(&mut line_verts, wa, wb, col);
                    }
                }
            }
        }
        if let Some(pos) = selected_pos {
            push_axis_gizmo(&mut line_verts, pos, 2.0, overlay.active_gizmo_axis, overlay.gizmo_visual_mode);
        }
        if overlay.show_colliders {
            push_collider_wireframes(&mut line_verts, world);
        }
        if !line_verts.is_empty() {
            let needed = line_verts.len();
            let recreate = match &self.line_buffer {
                Some((cap, _)) => *cap < needed,
                None => true,
            };
            if recreate {
                let cap = needed.next_power_of_two().max(256);
                let buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("luro_lines_pool"),
                    size: (cap * std::mem::size_of::<LineVertex>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.line_buffer = Some((cap, buf));
            }
            if let Some((_, buf)) = &self.line_buffer {
                queue.write_buffer(buf, 0, bytemuck::cast_slice(&line_verts));
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("luro_aaa_encoder"),
        });

        let mut draw_calls = 0usize;
        let mut triangles = 0usize;

        // --- PASS 0: Instanced & GPU-Skinned 3-Cascade Directional Shadow Maps (CSM) ---
        if effective_shadows && (!shadow_batches.is_empty() || !skinned_shadow_batches.is_empty()) {
            for cascade_idx in 0..3 {
                let mut spass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("luro_csm_shadow_pass"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.shadow_layer_views[cascade_idx],
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                if let Some((_, shadow_inst_buf)) = &self.shadow_instance_buffer {
                    if !shadow_batches.is_empty() {
                        spass.set_pipeline(&self.shadow_pipeline);
                        spass.set_bind_group(0, &self.shadow_cascade_bgs[cascade_idx], &[]);
                        spass.set_vertex_buffer(1, shadow_inst_buf.slice(..));
                        for (mesh_key, start, end) in &shadow_batches {
                            let Some(mesh) = self.meshes.get(mesh_key.as_str()) else {
                                continue;
                            };
                            spass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                            spass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                            spass.draw_indexed(0..mesh.index_count, 0, *start..*end);
                            draw_calls += 1;
                        }
                    }
                }
                if let Some((_, sk_shadow_inst_buf)) = &self.skinned_shadow_instance_buffer {
                    if !skinned_shadow_batches.is_empty() {
                        spass.set_pipeline(&self.skinned_shadow_pipeline);
                        spass.set_bind_group(0, &self.shadow_cascade_bgs[cascade_idx], &[]);
                        spass.set_bind_group(1, &self.empty_bg, &[]);
                        spass.set_vertex_buffer(1, sk_shadow_inst_buf.slice(..));
                        for (mesh_key, start, end) in &skinned_shadow_batches {
                            let Some(sk) = self.skinned_meshes.get(mesh_key.as_str()) else {
                                continue;
                            };
                            spass.set_bind_group(2, &sk.skin_bind_group, &[]);
                            spass.set_vertex_buffer(0, sk.vertex_buffer.slice(..));
                            spass.set_index_buffer(sk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                            spass.draw_indexed(0..sk.index_count, 0, *start..*end);
                            draw_calls += 1;
                        }
                    }
                }
            }
        }

        // --- PASS 0B: Cinema 42 planar mirror, the scene from the reflected camera ---
        if let Some(mp) = self.mirror_pass.as_ref().filter(|_| mirror_visible) {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("luro_mirror_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &mp.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: overlay.clear_color[0],
                            g: overlay.clear_color[1],
                            b: overlay.clear_color[2],
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &mp.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(&self.sky_pipeline);
            rpass.set_bind_group(0, &mp.frame_bg, &[]);
            rpass.draw(0..3, 0..1);
            draw_calls += 1;
            if let Some((_, buf)) = mp.static_instances.as_ref().filter(|_| !refl_batches.is_empty()) {
                rpass.set_pipeline(&self.mesh_pipeline);
                rpass.set_bind_group(0, &mp.frame_bg, &[]);
                rpass.set_vertex_buffer(1, buf.slice(..));
                for (mesh_key, mat_key, start, end) in &refl_batches {
                    let Some(mesh) = self.meshes.get(mesh_key.as_str()) else {
                        continue;
                    };
                    let mat_bg = self
                        .materials
                        .get(mat_key.as_str())
                        .map(|m| &m.bind_group)
                        .unwrap_or(&self.default_mat.bind_group);
                    rpass.set_bind_group(1, mat_bg, &[]);
                    rpass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    rpass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..mesh.index_count, 0, *start..*end);
                    triangles += (mesh.index_count as usize / 3) * (*end - *start) as usize;
                    draw_calls += 1;
                }
            }
            if let Some((_, buf)) = mp.skinned_instances.as_ref().filter(|_| !refl_skinned_batches.is_empty()) {
                rpass.set_pipeline(&self.skinned_mesh_pipeline);
                rpass.set_bind_group(0, &mp.frame_bg, &[]);
                rpass.set_vertex_buffer(1, buf.slice(..));
                for (mesh_key, mat_key, start, end) in &refl_skinned_batches {
                    let Some(sk) = self.skinned_meshes.get(mesh_key.as_str()) else {
                        continue;
                    };
                    let mat_bg = self
                        .materials
                        .get(mat_key.as_str())
                        .map(|m| &m.bind_group)
                        .unwrap_or(&self.default_mat.bind_group);
                    rpass.set_bind_group(1, mat_bg, &[]);
                    rpass.set_bind_group(2, &sk.skin_bind_group, &[]);
                    rpass.set_vertex_buffer(0, sk.vertex_buffer.slice(..));
                    rpass.set_index_buffer(sk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(0..sk.index_count, 0, *start..*end);
                    triangles += (sk.index_count as usize / 3) * (*end - *start) as usize;
                    draw_calls += 1;
                }
            }
        }

        let depth_view = &self.depth_texture.as_ref().unwrap().3;
        let post = self.post_targets.as_ref().unwrap();
        let (color_view, resolve_target, active_depth_view) = if use_msaa {
            let msaa = self.msaa_targets.as_ref().unwrap();
            (&msaa.hdr_msaa_view, Some(&post.hdr_view), &msaa.depth_msaa_view)
        } else {
            (&post.hdr_view, None, depth_view)
        };

        // --- PASS 1: HDR Main Scene Pass (1x or Hardware MSAA 4x) ---
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("luro_hdr_scene_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: overlay.clear_color[0],
                            g: overlay.clear_color[1],
                            b: overlay.clear_color[2],
                            a: overlay.clear_color[3],
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: active_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // 1A. Sky Backdrop (Procedural 3D Volumetric Clouds or Equirectangular HDRI — 3D scenes only!)
            if world.mode == SceneMode::D3 {
                rpass.set_pipeline(if use_msaa { &self.sky_pipeline_msaa } else { &self.sky_pipeline });
                rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                rpass.draw(0..3, 0..1);
                draw_calls += 1;
            }

            // 1B. Instanced Lit PBR Meshes + Live Custom ShaderGraph Pipelines + Water + Sprites
            if let Some((_, main_inst_buf)) = &self.main_instance_buffer {
                if !main_batches.is_empty() {
                    rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                    rpass.set_vertex_buffer(1, main_inst_buf.slice(..));
                    let mut bound_standard = false;
                    for (mesh_key, mat_key, start, end) in &main_batches {
                        let Some(mesh) = self.meshes.get(mesh_key.as_str()) else {
                            continue;
                        };
                        if let Some((custom_1x, custom_msaa)) = self.custom_shader_pipelines.get(mat_key.as_str()) {
                            rpass.set_pipeline(if use_msaa { custom_msaa } else { custom_1x });
                            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                            bound_standard = false;
                        } else {
                            if !bound_standard {
                                rpass.set_pipeline(if use_msaa { &self.mesh_pipeline_msaa } else { &self.mesh_pipeline });
                                rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                                bound_standard = true;
                            }
                            let mat_bg = if mat_key == crate::stage_render::MIRROR_MATERIAL {
                                self.mirror_pass.as_ref().map(|m| &m.material_bg)
                            } else {
                                self.materials.get(mat_key.as_str()).map(|m| &m.bind_group)
                            }
                            .unwrap_or(&self.default_mat.bind_group);
                            rpass.set_bind_group(1, mat_bg, &[]);
                        }

                        rpass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                        rpass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..mesh.index_count, 0, *start..*end);
                        let count = (*end - *start) as usize;
                        triangles += (mesh.index_count as usize / 3) * count;
                        draw_calls += 1;
                    }
                }
            }

            // 1B-Skin. GPU-Skinned Skeletal Characters (64-bone hardware vertex skinning!)
            if let Some((_, sk_inst_buf)) = &self.skinned_main_instance_buffer {
                if !skinned_main_batches.is_empty() {
                    rpass.set_pipeline(if use_msaa { &self.skinned_mesh_pipeline_msaa } else { &self.skinned_mesh_pipeline });
                    rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                    rpass.set_vertex_buffer(1, sk_inst_buf.slice(..));
                    for (mesh_key, mat_key, start, end) in &skinned_main_batches {
                        let Some(sk) = self.skinned_meshes.get(mesh_key.as_str()) else {
                            continue;
                        };
                        let mat_bg = self
                            .materials
                            .get(mat_key.as_str())
                            .map(|m| &m.bind_group)
                            .unwrap_or(&self.default_mat.bind_group);

                        rpass.set_bind_group(1, mat_bg, &[]);
                        rpass.set_bind_group(2, &sk.skin_bind_group, &[]);
                        rpass.set_vertex_buffer(0, sk.vertex_buffer.slice(..));
                        rpass.set_index_buffer(sk.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                        rpass.draw_indexed(0..sk.index_count, 0, *start..*end);
                        let count = (*end - *start) as usize;
                        triangles += (sk.index_count as usize / 3) * count;
                        draw_calls += 1;
                    }
                }
            }

            // 1B-Cinema 44. Profiled draws: opaque ranges first, then glass back to front.
            if let Some((_, pbuf)) = self.profile_instance_buffer.as_ref().filter(|_| !profiled.is_empty()) {
                let msaa = usize::from(use_msaa);
                let opaque: Vec<usize> = (0..profiled.len()).filter(|i| !profiled[*i].glass).collect();
                let passes: Vec<(usize, Option<usize>)> = opaque
                    .iter()
                    .map(|i| (*i, None))
                    .chain(glass_order.iter().flat_map(|i| [(*i, Some(0usize)), (*i, Some(1usize))]))
                    .collect();
                for (i, glass) in passes {
                    let p = &profiled[i];
                    let pipeline = match glass {
                        None => match (p.skinned, use_msaa) {
                            (true, true) => &self.skinned_mesh_pipeline_msaa,
                            (true, false) => &self.skinned_mesh_pipeline,
                            (false, true) => &self.mesh_pipeline_msaa,
                            (false, false) => &self.mesh_pipeline,
                        },
                        Some(add) => &self.glass_pipelines[usize::from(p.skinned) * 4 + msaa * 2 + add],
                    };
                    let mat_key = if p.mat_key.is_empty() { format!("gltf_mat::{}", p.mesh_uri) } else { p.mat_key.clone() };
                    let mat_bg = self.materials.get(mat_key.as_str()).map(|m| &m.bind_group).unwrap_or(&self.default_mat.bind_group);
                    let (vb, ib, total, skin_bg) = if p.skinned {
                        let Some(sk) = self.skinned_meshes.get(p.mesh_uri.as_str()) else { continue };
                        (&sk.vertex_buffer, &sk.index_buffer, sk.index_count, Some(&sk.skin_bind_group))
                    } else {
                        let Some(m) = self.meshes.get(p.mesh_uri.as_str()) else { continue };
                        (&m.vertex_buffer, &m.index_buffer, m.index_count, None)
                    };
                    let (start, count) = p.range.unwrap_or((0, total));
                    let end = start.saturating_add(count).min(total);
                    if start >= end {
                        continue;
                    }
                    rpass.set_pipeline(pipeline);
                    rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                    rpass.set_bind_group(1, mat_bg, &[]);
                    if let Some(bg) = skin_bg {
                        rpass.set_bind_group(2, bg, &[]);
                    }
                    rpass.set_vertex_buffer(0, vb.slice(..));
                    rpass.set_vertex_buffer(1, pbuf.slice(..));
                    rpass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                    rpass.draw_indexed(start..end, 0, i as u32..i as u32 + 1);
                    triangles += (end - start) as usize / 3;
                    draw_calls += 1;
                }
            }

            // 1C. Additive 3D Particles VFX
            if !particle_verts.is_empty() {
                if let Some((_, pb)) = &self.particle_buffer {
                    rpass.set_pipeline(if use_msaa { &self.particle_pipeline_msaa } else { &self.particle_pipeline });
                    rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                    rpass.set_vertex_buffer(0, pb.slice(..));
                    rpass.draw(0..particle_verts.len() as u32, 0..1);
                    draw_calls += 1;
                }
            }

            // 1D. Grid, Interactive Gizmos, Brush Rings, Wireframe & Colliders
            if !line_verts.is_empty() {
                if let Some((_, lb)) = &self.line_buffer {
                    rpass.set_pipeline(if use_msaa { &self.line_pipeline_msaa } else { &self.line_pipeline });
                    rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                    rpass.set_vertex_buffer(0, lb.slice(..));
                    rpass.draw(0..line_verts.len() as u32, 0..1);
                    draw_calls += 1;
                }
            }
        }

        // --- PASS 1E: Resolve MSAA 4x Depth -> 1x Depth Buffer so SSAO works seamlessly with MSAA! ---
        if use_msaa {
            if let Some(msaa) = &self.msaa_targets {
                let mut dpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("luro_msaa_depth_resolve"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                dpass.set_pipeline(&self.depth_resolve_pipeline);
                dpass.set_bind_group(0, &msaa.depth_resolve_bg, &[]);
                dpass.draw(0..3, 0..1);
                draw_calls += 1;
            }
        }

        // --- PASS 2: Bloom Extract + Separable Blur H/V ---
        if effective_bloom {
            let mut run_post = |label: &str, pipeline: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, target: &wgpu::TextureView| {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            };

            run_post("bloom_extract", &self.bloom_extract_pipeline, &post.extract_bg, &post.bloom_a_view);
            run_post("bloom_blur_h", &self.bloom_blur_h_pipeline, &post.blur_h_bg, &post.bloom_b_view);
            run_post("bloom_blur_v", &self.bloom_blur_v_pipeline, &post.blur_v_bg, &post.bloom_a_view);
            draw_calls += 3;
        } else {
            // Clear bloom target to black when bloom is toggled off
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bloom_clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &post.bloom_a_view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
        }

        // --- PASS 3: Final ACES Filmic Composite into Viewport Target ---
        {
            let mut cpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("luro_composite_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            cpass.set_pipeline(&self.composite_pipeline);
            cpass.set_bind_group(0, &post.composite_bg, &[]);
            cpass.draw(0..3, 0..1);
            draw_calls += 1;
        }

        queue.submit(Some(encoder.finish()));

        FrameStats {
            rendered_entities,
            culled_entities,
            instanced_batches: main_batches.len() + skinned_main_batches.len(),
            draw_calls,
            triangles,
            lod_swaps,
        }
    }
}

fn default_material_for_mesh(mesh_uri: &str) -> &'static str {
    match mesh_uri {
        "procedural://terrain" => "tex://grass",
        "builtin://ruin_arch" | "builtin://tower" | "builtin://rock" | "builtin://house" => "tex://stone",
        "builtin://crate_wood" | "builtin://chest" | "builtin://pine_tree" => "tex://wood",
        "builtin://hero"
        | "builtin://sentinel"
        | "builtin://beast_seraph"
        | "builtin://beast_paladin"
        | "builtin://beast_reaper"
        | "builtin://beast_behemoth"
        | "builtin://beast_stalker" => "tex://metal",
        "builtin://crystal" => "tex://crystal",
        _ => "",
    }
}

fn push_particle_quad(out: &mut Vec<ParticleVertex>, center: Vec3, right: Vec3, up: Vec3, half: f32, color: [f32; 4]) {
    let p0 = (center - right * half - up * half).to_array();
    let p1 = (center + right * half - up * half).to_array();
    let p2 = (center + right * half + up * half).to_array();
    let p3 = (center - right * half + up * half).to_array();

    out.push(ParticleVertex { position: p0, uv: [0.0, 1.0], color });
    out.push(ParticleVertex { position: p1, uv: [1.0, 1.0], color });
    out.push(ParticleVertex { position: p2, uv: [1.0, 0.0], color });
    out.push(ParticleVertex { position: p0, uv: [0.0, 1.0], color });
    out.push(ParticleVertex { position: p2, uv: [1.0, 0.0], color });
    out.push(ParticleVertex { position: p3, uv: [0.0, 0.0], color });
}

/// Quad from four world corners in `push_particle_quad` order (uv v = 1 at the first edge).
fn push_quad_corners(out: &mut Vec<ParticleVertex>, c: [Vec3; 4], color: [f32; 4]) {
    let [p0, p1, p2, p3] = c.map(|v| v.to_array());
    out.push(ParticleVertex { position: p0, uv: [0.0, 1.0], color });
    out.push(ParticleVertex { position: p1, uv: [1.0, 1.0], color });
    out.push(ParticleVertex { position: p2, uv: [1.0, 0.0], color });
    out.push(ParticleVertex { position: p0, uv: [0.0, 1.0], color });
    out.push(ParticleVertex { position: p2, uv: [1.0, 0.0], color });
    out.push(ParticleVertex { position: p3, uv: [0.0, 0.0], color });
}

fn push_line(out: &mut Vec<LineVertex>, a: Vec3, b: Vec3, color: [f32; 4]) {
    out.push(LineVertex { position: a.to_array(), color });
    out.push(LineVertex { position: b.to_array(), color });
}

fn push_grid_lines(out: &mut Vec<LineVertex>, mode: SceneMode) {
    let half = 25;
    let minor = [0.46, 0.54, 0.68, 0.14];
    let major = [0.58, 0.68, 0.84, 0.34];
    let axis_x = [0.96, 0.26, 0.30, 0.88];
    let axis_z = [0.24, 0.58, 0.98, 0.88];
    let axis_y = [0.26, 0.90, 0.44, 0.88];

    match mode {
        SceneMode::D3 => {
            for i in -half..=half {
                let f = i as f32;
                let col_x = if i == 0 {
                    axis_x
                } else if i % 5 == 0 {
                    major
                } else {
                    minor
                };
                let col_z = if i == 0 {
                    axis_z
                } else if i % 5 == 0 {
                    major
                } else {
                    minor
                };
                push_line(out, Vec3::new(-half as f32, 0.035, f), Vec3::new(half as f32, 0.035, f), col_x);
                push_line(out, Vec3::new(f, 0.035, -half as f32), Vec3::new(f, 0.035, half as f32), col_z);
            }
        }
        SceneMode::D2 => {
            for i in -half..=half {
                let f = i as f32;
                let col_x = if i == 0 { axis_x } else if i % 5 == 0 { major } else { minor };
                let col_y = if i == 0 { axis_y } else if i % 5 == 0 { major } else { minor };
                push_line(out, Vec3::new(-half as f32, f, -0.1), Vec3::new(half as f32, f, -0.1), col_x);
                push_line(out, Vec3::new(f, -half as f32, -0.1), Vec3::new(f, half as f32, -0.1), col_y);
            }
        }
    }
}

fn push_axis_gizmo(
    out: &mut Vec<LineVertex>,
    origin: Vec3,
    len: f32,
    active: GizmoAxis,
    mode: GizmoVisualMode,
) {
    let yellow = [1.0, 0.95, 0.25, 1.0];
    let col_x = if active == GizmoAxis::X { yellow } else { [0.98, 0.24, 0.26, 1.0] };
    let col_y = if active == GizmoAxis::Y { yellow } else { [0.22, 0.94, 0.38, 1.0] };
    let col_z = if active == GizmoAxis::Z { yellow } else { [0.26, 0.60, 1.0, 1.0] };

    match mode {
        GizmoVisualMode::Translate => {
            for off in [Vec3::ZERO, Vec3::splat(0.016)] {
                push_line(out, origin + off, origin + off + Vec3::X * len, col_x);
                push_line(out, origin + off, origin + off + Vec3::Y * len, col_y);
                push_line(out, origin + off, origin + off + Vec3::Z * len, col_z);
            }
            let tip = 0.24;
            push_line(out, origin + Vec3::X * len, origin + Vec3::new(len - tip, tip * 0.6, 0.0), col_x);
            push_line(out, origin + Vec3::X * len, origin + Vec3::new(len - tip, -tip * 0.6, 0.0), col_x);
            push_line(out, origin + Vec3::X * len, origin + Vec3::new(len - tip, 0.0, tip * 0.6), col_x);
            push_line(out, origin + Vec3::X * len, origin + Vec3::new(len - tip, 0.0, -tip * 0.6), col_x);

            push_line(out, origin + Vec3::Y * len, origin + Vec3::new(tip * 0.6, len - tip, 0.0), col_y);
            push_line(out, origin + Vec3::Y * len, origin + Vec3::new(-tip * 0.6, len - tip, 0.0), col_y);
            push_line(out, origin + Vec3::Y * len, origin + Vec3::new(0.0, len - tip, tip * 0.6), col_y);
            push_line(out, origin + Vec3::Y * len, origin + Vec3::new(0.0, len - tip, -tip * 0.6), col_y);

            push_line(out, origin + Vec3::Z * len, origin + Vec3::new(0.0, tip * 0.6, len - tip), col_z);
            push_line(out, origin + Vec3::Z * len, origin + Vec3::new(0.0, -tip * 0.6, len - tip), col_z);
            push_line(out, origin + Vec3::Z * len, origin + Vec3::new(tip * 0.6, 0.0, len - tip), col_z);
            push_line(out, origin + Vec3::Z * len, origin + Vec3::new(-tip * 0.6, 0.0, len - tip), col_z);

            // Unreal/Unity corner plane handles (XY, XZ, YZ)
            let p = len * 0.24;
            push_line(out, origin + Vec3::new(p, 0.0, 0.0), origin + Vec3::new(p, p, 0.0), [0.95, 0.90, 0.25, 0.72]);
            push_line(out, origin + Vec3::new(0.0, p, 0.0), origin + Vec3::new(p, p, 0.0), [0.95, 0.90, 0.25, 0.72]);
            push_line(out, origin + Vec3::new(p, 0.0, 0.0), origin + Vec3::new(p, 0.0, p), [0.35, 0.92, 0.92, 0.72]);
            push_line(out, origin + Vec3::new(0.0, 0.0, p), origin + Vec3::new(p, 0.0, p), [0.35, 0.92, 0.92, 0.72]);
        }
        GizmoVisualMode::Rotate => {
            // 3 crisp RGB 3D rotation rings (Unity / Unreal Engine style)
            let r = len * 0.85;
            let segs = 36;
            for i in 0..segs {
                let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
                let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
                // X-axis ring (YZ plane)
                push_line(
                    out,
                    origin + Vec3::new(0.0, a0.cos() * r, a0.sin() * r),
                    origin + Vec3::new(0.0, a1.cos() * r, a1.sin() * r),
                    col_x,
                );
                // Y-axis ring (XZ plane)
                push_line(
                    out,
                    origin + Vec3::new(a0.cos() * r, 0.0, a0.sin() * r),
                    origin + Vec3::new(a1.cos() * r, 0.0, a1.sin() * r),
                    col_y,
                );
                // Z-axis ring (XY plane)
                push_line(
                    out,
                    origin + Vec3::new(a0.cos() * r, a0.sin() * r, 0.0),
                    origin + Vec3::new(a1.cos() * r, a1.sin() * r, 0.0),
                    col_z,
                );
            }
        }
        GizmoVisualMode::Scale => {
            // 3 axes ending in 3D wireframe cubes (Unity / Unreal Engine style)
            for off in [Vec3::ZERO, Vec3::splat(0.016)] {
                push_line(out, origin + off, origin + off + Vec3::X * len, col_x);
                push_line(out, origin + off, origin + off + Vec3::Y * len, col_y);
                push_line(out, origin + off, origin + off + Vec3::Z * len, col_z);
            }
            let draw_tip_cube = |out: &mut Vec<LineVertex>, c: Vec3, h: f32, col: [f32; 4]| {
                let pts = [
                    c + Vec3::new(-h, -h, -h),
                    c + Vec3::new(h, -h, -h),
                    c + Vec3::new(h, h, -h),
                    c + Vec3::new(-h, h, -h),
                    c + Vec3::new(-h, -h, h),
                    c + Vec3::new(h, -h, h),
                    c + Vec3::new(h, h, h),
                    c + Vec3::new(-h, h, h),
                ];
                for (a, b) in [
                    (0, 1), (1, 2), (2, 3), (3, 0),
                    (4, 5), (5, 6), (6, 7), (7, 4),
                    (0, 4), (1, 5), (2, 6), (3, 7),
                ] {
                    push_line(out, pts[a], pts[b], col);
                }
            };
            draw_tip_cube(out, origin + Vec3::X * len, 0.13, col_x);
            draw_tip_cube(out, origin + Vec3::Y * len, 0.13, col_y);
            draw_tip_cube(out, origin + Vec3::Z * len, 0.13, col_z);
        }
    }
}

/// Draws a glowing Sims-style ground placement footprint ring & forward facing arrow under
/// an object being dragged freely across the world.
fn push_sims_placement_ring(
    out: &mut Vec<LineVertex>,
    center: Vec3,
    radius: f32,
    yaw_rad: f32,
    is_clear: bool,
) {
    let col = if is_clear {
        [0.20, 0.96, 0.56, 0.95] // Sims placement green
    } else {
        [1.0, 0.34, 0.22, 0.95] // Overlap warning red/orange
    };
    let r = radius.clamp(0.55, 6.0);
    let y = center.y + 0.08;
    let segs = 32;
    for ring_scale in [1.0_f32, 0.88_f32] {
        let rr = r * ring_scale;
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            let p0 = Vec3::new(center.x + a0.cos() * rr, y, center.z + a0.sin() * rr);
            let p1 = Vec3::new(center.x + a1.cos() * rr, y, center.z + a1.sin() * rr);
            push_line(out, p0, p1, col);
        }
    }
    // Forward direction arrow (Sims facing chevron)
    let fwd = Vec3::new(yaw_rad.sin(), 0.0, yaw_rad.cos());
    let right = Vec3::new(fwd.z, 0.0, -fwd.x);
    let tip = Vec3::new(center.x, y, center.z) + fwd * (r + 0.55);
    let base_l = Vec3::new(center.x, y, center.z) + fwd * r + right * 0.28;
    let base_r = Vec3::new(center.x, y, center.z) + fwd * r - right * 0.28;
    push_line(out, base_l, tip, col);
    push_line(out, base_r, tip, col);
}

/// Draws a 3D terrain brush ring (double concentric circle + center crosshair) for Sculpting & Foliage Painting.
fn push_brush_ring(out: &mut Vec<LineVertex>, center: Vec3, radius: f32, color: [f32; 4]) {
    let r = radius.clamp(0.5, 20.0);
    let y = center.y + 0.12;
    let segs = 36;
    for scale in [1.0_f32, 0.94_f32] {
        let rr = r * scale;
        for i in 0..segs {
            let a0 = (i as f32 / segs as f32) * std::f32::consts::TAU;
            let a1 = ((i + 1) as f32 / segs as f32) * std::f32::consts::TAU;
            push_line(
                out,
                Vec3::new(center.x + a0.cos() * rr, y, center.z + a0.sin() * rr),
                Vec3::new(center.x + a1.cos() * rr, y, center.z + a1.sin() * rr),
                color,
            );
        }
    }
    let ch = (r * 0.14).clamp(0.25, 0.75);
    push_line(out, Vec3::new(center.x - ch, y, center.z), Vec3::new(center.x + ch, y, center.z), color);
    push_line(out, Vec3::new(center.x, y, center.z - ch), Vec3::new(center.x, y, center.z + ch), color);
}

fn push_collider_wireframes(out: &mut Vec<LineVertex>, world: &LuroWorld) {
    let green = [0.25, 0.95, 0.48, 0.85];
    for (_e, (collider, global)) in world.ecs.query::<(&ColliderShape, &GlobalTransform)>().iter() {
        let (_s, _r, c) = global.0.to_scale_rotation_translation();
        let he = match collider {
            ColliderShape::Box { half_extents } => Vec3::from_array(*half_extents),
            ColliderShape::Sphere { radius } => Vec3::splat(*radius),
            ColliderShape::Capsule { half_height, radius } => Vec3::new(*radius, half_height + radius, *radius),
        };
        let corners = [
            c + Vec3::new(-he.x, -he.y, -he.z),
            c + Vec3::new(he.x, -he.y, -he.z),
            c + Vec3::new(he.x, he.y, -he.z),
            c + Vec3::new(-he.x, he.y, -he.z),
            c + Vec3::new(-he.x, -he.y, he.z),
            c + Vec3::new(he.x, -he.y, he.z),
            c + Vec3::new(he.x, he.y, he.z),
            c + Vec3::new(-he.x, he.y, he.z),
        ];
        let edges = [
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        for (a, b) in edges {
            push_line(out, corners[a], corners[b], green);
        }
    }
}

/// Renders a `LuroWorld` (and optional custom `EditableTerrain`) offscreen on GPU (`wgpu`) and encodes a PNG image.
/// Used by `luro-mcp` (`luro_render_screenshot`) so AI agents can visually inspect scenes they build!
pub fn render_world_to_png_bytes(
    world: &LuroWorld,
    terrain: Option<&crate::terrain::EditableTerrain>,
    camera: &ViewportCamera,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, crate::RenderError> {
    let views = [(camera, world.post_process)];
    render_world_views_to_png(world, terrain, &views, width, height).map(|mut images| images.remove(0))
}

/// Render a contact sheet's views using a single device, mesh cache and readback buffer.
pub fn render_world_views_to_png(
    world: &LuroWorld,
    terrain: Option<&crate::terrain::EditableTerrain>,
    views: &[(&ViewportCamera, PostProcessSettings)],
    width: u32,
    height: u32,
) -> Result<Vec<Vec<u8>>, crate::RenderError> {
    render_frames(world, terrain, views, &[], width, height, &[], None)
}

/// Sample multiple clip times on a single GPU without changing the simulation.
pub fn render_player_poses(
    world: &LuroWorld, terrain: Option<&crate::terrain::EditableTerrain>,
    camera: &ViewportCamera, poses: &[(usize, f32)], width: u32, height: u32,
) -> Result<Vec<Vec<u8>>, crate::RenderError> {
    let views = vec![(camera, world.post_process); poses.len()];
    render_frames(world, terrain, &views, poses, width, height, &[], None)
}

pub(crate) fn render_frames(
    world: &LuroWorld, terrain: Option<&crate::terrain::EditableTerrain>,
    views: &[(&ViewportCamera, PostProcessSettings)], poses: &[(usize, f32)],
    width: u32, height: u32,
    times: &[f32], mut output: Option<&mut dyn std::io::Write>,
) -> Result<Vec<Vec<u8>>, crate::RenderError> {
    // The raw video pipe must receive exactly the size announced to FFmpeg.
    let (w, h) = if !times.is_empty() && height > width {
        (width.clamp(64, 1080), height.clamp(64, 1920))
    } else {
        (width.clamp(64, 1920), height.clamp(64, 1080))
    };

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .or_else(|| {
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: true,
        }))
    })
    .ok_or_else(|| crate::RenderError::BackendInit("No compatible wgpu GPU adapter available".into()))?;

    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
        .map_err(|e| crate::RenderError::BackendInit(format!("wgpu device error: {e}")))?;

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = WgpuSceneRenderer::new(&device, &queue, format);
    if let Some(t) = terrain {
        renderer.upload_mesh(&device, "procedural://terrain", &t.build_mesh());
    }

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("luro_mcp_screenshot_tex"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());

    let bytes_per_pixel = 4u32;
    let unpadded_bpr = w * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bpr = unpadded_bpr.div_ceil(align) * align;

    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("luro_mcp_screenshot_staging"),
        size: (padded_bpr * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut images = Vec::with_capacity(views.len());
    for (i, &(camera, post_process)) in views.iter().enumerate() {
        renderer.pose_override = poses.get(i).copied();
        renderer.film_time = times.get(i).copied();
        let mut cam = camera.clone();
        cam.aspect_ratio = w as f32 / h as f32;
        let _stats = renderer.render_to_view(
            &device,
            &queue,
            &view,
            w,
            h,
            world,
            &cam,
            RenderOverlayOptions {
                show_grid: false,
                show_colliders: false,
                enable_shadows: true,
                enable_bloom: true,
                enable_particles: true,
                msaa_4x: false,
                debug_mode: RenderDebugMode::LitPbr,
                post_process,
                ..Default::default()
            },
        );

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("luro_mcp_screenshot_copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &staging,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| crate::RenderError::BackendInit(format!("GPU map channel error: {e}")))?
            .map_err(|e| crate::RenderError::BackendInit(format!("GPU buffer map failed: {e}")))?;

        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            let start = row * padded_bpr as usize;
            rgba.extend_from_slice(&mapped[start..start + unpadded_bpr as usize]);
        }
        drop(mapped);
        staging.unmap();

        if let Some(writer) = output.as_deref_mut() {
            writer.write_all(&rgba).map_err(|e|crate::RenderError::BackendInit(format!("FFmpeg: {e}")))?;
            continue;
        }
        let img = image::RgbaImage::from_raw(w, h, rgba)
            .ok_or_else(|| crate::RenderError::BackendInit("Failed to assemble RGBA image".into()))?;
        let mut png_bytes = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        img.write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|e| crate::RenderError::BackendInit(format!("PNG encode failed: {e}")))?;
        images.push(png_bytes);
    }
    Ok(images)
}
