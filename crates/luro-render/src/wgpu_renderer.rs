use crate::mesh::{self, LineVertex, MeshData, Vertex3D};
use crate::{FrameStats, ViewportCamera};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use luro_core::{
    ColliderShape, GlobalTransform, LightComponent, LightKind, LuroWorld, MeshComponent, SceneMode,
    SpriteComponent, StableId,
};
use std::collections::HashMap;
use uuid::Uuid;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient_color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ObjectUniforms {
    model: [[f32; 4]; 4],
    base_color: [f32; 4],
    material_flags: [f32; 4],
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    index_count: u32,
}

struct GpuTexture {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderOverlayOptions {
    pub show_grid: bool,
    pub show_colliders: bool,
    pub selected_entity: Option<Uuid>,
    pub clear_color: [f64; 4],
}

impl Default for RenderOverlayOptions {
    fn default() -> Self {
        Self {
            show_grid: true,
            show_colliders: false,
            selected_entity: None,
            clear_color: [0.09, 0.11, 0.15, 1.0],
        }
    }
}

/// Real unified 2D/3D `wgpu` renderer shared by both `luro-editor` and `luro-runtime`.
pub struct WgpuSceneRenderer {
    format: wgpu::TextureFormat,
    mesh_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    frame_buffer: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    object_bind_group_layout: wgpu::BindGroupLayout,
    texture_bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    white_texture: GpuTexture,
    textures: HashMap<String, GpuTexture>,
    meshes: HashMap<String, GpuMesh>,
    depth_texture: Option<(u32, u32, wgpu::Texture, wgpu::TextureView)>,
}

impl WgpuSceneRenderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("luro_unified_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()),
        });

        let frame_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("luro_frame_bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let object_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("luro_object_bgl"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });

        let texture_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let mesh_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_mesh_pipeline_layout"),
            bind_group_layouts: &[
                &frame_bind_group_layout,
                &object_bind_group_layout,
                &texture_bind_group_layout,
            ],
            push_constant_ranges: &[],
        });

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_mesh_pipeline"),
            layout: Some(&mesh_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                buffers: &[Vertex3D::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // Allow double-sided planes & 2D flipped sprites cleanly
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let line_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_line_pipeline_layout"),
            bind_group_layouts: &[&frame_bind_group_layout],
            push_constant_ranges: &[],
        });

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_line_pipeline"),
            layout: Some(&line_pipeline_layout),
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
                    format,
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
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let init_uniform = FrameUniforms {
            view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera_pos: [0.0, 4.0, 8.0, 1.0],
            light_dir: [-0.4, -0.8, -0.35, 0.0],
            light_color: [1.0, 0.97, 0.92, 1.8],
            ambient_color: [0.15, 0.17, 0.22, 1.0],
        };
        let frame_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("luro_frame_uniforms"),
            contents: bytemuck::bytes_of(&init_uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("luro_frame_bg"),
            layout: &frame_bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buffer.as_entire_binding(),
            }],
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("luro_default_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let white_texture = Self::create_rgba_texture(
            device,
            queue,
            &texture_bind_group_layout,
            &sampler,
            1,
            1,
            &[255, 255, 255, 255],
            "luro_white_tex",
        );

        let mut renderer = Self {
            format,
            mesh_pipeline,
            line_pipeline,
            frame_buffer,
            frame_bind_group,
            object_bind_group_layout,
            texture_bind_group_layout,
            sampler,
            white_texture,
            textures: HashMap::new(),
            meshes: HashMap::new(),
            depth_texture: None,
        };

        // Pre-upload built-in 2D/3D procedural primitives
        renderer.upload_mesh(device, "builtin://cube", &mesh::cube());
        renderer.upload_mesh(device, "builtin://plane", &mesh::plane());
        renderer.upload_mesh(device, "builtin://sphere", &mesh::sphere(24, 16));
        renderer.upload_mesh(device, "builtin://capsule", &mesh::capsule(0.35, 0.5, 20, 8));
        renderer.upload_mesh(device, "builtin://pyramid", &mesh::pyramid());
        renderer.upload_mesh(device, "builtin://quad2d", &mesh::quad_2d());
        renderer.upload_mesh(
            device,
            "procedural://terrain",
            &mesh::procedural_terrain(32, 0.14),
        );

        renderer
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn upload_mesh(&mut self, device: &wgpu::Device, uri: impl Into<String>, data: &MeshData) {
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
            },
        );
    }

    fn ensure_mesh_loaded(&mut self, device: &wgpu::Device, uri: &str) {
        if self.meshes.contains_key(uri) {
            return;
        }
        if (uri.ends_with(".glb") || uri.ends_with(".gltf")) && std::path::Path::new(uri).exists() {
            if let Ok(mesh_data) = mesh::load_gltf_mesh(uri) {
                self.upload_mesh(device, uri, &mesh_data);
            }
        }
    }

    fn ensure_texture_loaded(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        path: &str,
    ) {
        if path.is_empty() || self.textures.contains_key(path) {
            return;
        }
        if let Ok(img) = image::open(path) {
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            let gpu_tex = Self::create_rgba_texture(
                device,
                queue,
                &self.texture_bind_group_layout,
                &self.sampler,
                w,
                h,
                &rgba,
                path,
            );
            self.textures.insert(path.to_string(), gpu_tex);
        }
    }

    fn create_rgba_texture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        rgba: &[u8],
        label: &str,
    ) -> GpuTexture {
        let size = wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        GpuTexture {
            _texture: texture,
            bind_group,
        }
    }

    fn ensure_depth(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        let needs_recreate = match &self.depth_texture {
            Some((dw, dh, _, _)) => *dw != w || *dh != h,
            None => true,
        };
        if needs_recreate {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("luro_depth_buffer"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.depth_texture = Some((w, h, tex, view));
        }
    }

    /// Renders `world` into `target_view` (`width` x `height`) with optional Editor grid/gizmos.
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
        self.ensure_depth(device, w, h);

        // Extract directional light from scene if present
        let mut light_dir = Vec3::new(-0.45, -0.82, -0.35).normalize();
        let mut light_color = [1.0, 0.97, 0.92, 1.85];
        for (_e, (light, global)) in world
            .ecs
            .query::<(&LightComponent, &GlobalTransform)>()
            .iter()
        {
            if light.kind == LightKind::Directional {
                let (_s, _r, pos) = global.0.to_scale_rotation_translation();
                if pos.length_squared() > 0.01 {
                    light_dir = (-pos).normalize();
                }
                light_color = [light.color[0], light.color[1], light.color[2], light.intensity];
                break;
            }
        }

        let frame_uniforms = FrameUniforms {
            view_proj: camera.view_projection_for_mode(world.mode).to_cols_array_2d(),
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
            light_color,
            ambient_color: world.ambient_color,
        };
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame_uniforms));

        // Gather draw calls (3D meshes + 2D sprites)
        struct DrawItem {
            mesh_uri: String,
            texture_path: Option<String>,
            uniform: ObjectUniforms,
        }

        let mut items = Vec::new();
        let mut selected_pos: Option<Vec3> = None;
        let mut uris_to_load = Vec::new();
        let mut tex_to_load = Vec::new();

        for (entity, (stable, global)) in world
            .ecs
            .query::<(&StableId, &GlobalTransform)>()
            .iter()
        {
            let is_selected = overlay.selected_entity == Some(stable.0);
            if is_selected {
                let (_s, _r, pos) = global.0.to_scale_rotation_translation();
                selected_pos = Some(pos);
            }

            if let Ok(mesh_comp) = world.ecs.get::<&MeshComponent>(entity) {
                uris_to_load.push(mesh_comp.mesh_uri.clone());
                items.push(DrawItem {
                    mesh_uri: mesh_comp.mesh_uri.clone(),
                    texture_path: None,
                    uniform: ObjectUniforms {
                        model: global.0.to_cols_array_2d(),
                        base_color: mesh_comp.base_color,
                        material_flags: [
                            mesh_comp.metallic,
                            mesh_comp.roughness,
                            if is_selected { 1.0 } else { 0.0 },
                            0.0,
                        ],
                    },
                });
            }

            if let Ok(sprite) = world.ecs.get::<&SpriteComponent>(entity) {
                tex_to_load.push(sprite.texture_path.clone());
                let mut model = global.0;
                if sprite.flip_x {
                    model *= Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
                }
                if sprite.flip_y {
                    model *= Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
                }
                items.push(DrawItem {
                    mesh_uri: "builtin://quad2d".to_string(),
                    texture_path: Some(sprite.texture_path.clone()),
                    uniform: ObjectUniforms {
                        model: model.to_cols_array_2d(),
                        base_color: sprite.color,
                        material_flags: [0.0, 1.0, if is_selected { 1.0 } else { 0.0 }, 1.0],
                    },
                });
            }
        }

        for uri in uris_to_load {
            self.ensure_mesh_loaded(device, &uri);
        }
        for path in tex_to_load {
            self.ensure_texture_loaded(device, queue, &path);
        }

        // Pre-create per-object uniform buffers & bind groups for this frame
        let prepared: Vec<(String, Option<String>, wgpu::BindGroup)> = items
            .into_iter()
            .map(|item| {
                let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("luro_obj_u"),
                    contents: bytemuck::bytes_of(&item.uniform),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("luro_obj_bg"),
                    layout: &self.object_bind_group_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    }],
                });
                (item.mesh_uri, item.texture_path, bg)
            })
            .collect();

        // Build debug lines (Grid + Selected Axis Gizmo + Physics Collider Wireframes)
        let mut line_verts = Vec::new();
        if overlay.show_grid {
            push_grid_lines(&mut line_verts, world.mode);
        }
        if let Some(pos) = selected_pos {
            push_axis_gizmo(&mut line_verts, pos, 1.45);
        }
        if overlay.show_colliders {
            push_collider_wireframes(&mut line_verts, world);
        }

        let line_buffer = if !line_verts.is_empty() {
            Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("luro_debug_lines"),
                contents: bytemuck::cast_slice(&line_verts),
                usage: wgpu::BufferUsages::VERTEX,
            }))
        } else {
            None
        };

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("luro_scene_encoder"),
        });

        let depth_view = &self.depth_texture.as_ref().unwrap().3;
        let mut draw_calls = 0usize;

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("luro_main_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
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

            // 1. Render 3D meshes & 2D sprites
            rpass.set_pipeline(&self.mesh_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);

            for (mesh_uri, tex_path, obj_bg) in &prepared {
                let gpu_mesh = self
                    .meshes
                    .get(mesh_uri.as_str())
                    .or_else(|| self.meshes.get("builtin://cube"));
                let Some(mesh) = gpu_mesh else { continue };

                let tex_bg = tex_path
                    .as_deref()
                    .and_then(|p| self.textures.get(p))
                    .map(|t| &t.bind_group)
                    .unwrap_or(&self.white_texture.bind_group);

                rpass.set_bind_group(1, obj_bg, &[]);
                rpass.set_bind_group(2, tex_bg, &[]);
                rpass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                rpass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rpass.draw_indexed(0..mesh.index_count, 0, 0..1);
                draw_calls += 1;
            }

            // 2. Render Grid, Gizmos, and Collider Wireframes
            if let Some(lb) = &line_buffer {
                rpass.set_pipeline(&self.line_pipeline);
                rpass.set_bind_group(0, &self.frame_bind_group, &[]);
                rpass.set_vertex_buffer(0, lb.slice(..));
                rpass.draw(0..line_verts.len() as u32, 0..1);
                draw_calls += 1;
            }
        }

        queue.submit(Some(encoder.finish()));

        FrameStats {
            rendered_entities: prepared.len(),
            draw_calls,
        }
    }
}

fn push_line(out: &mut Vec<LineVertex>, a: Vec3, b: Vec3, color: [f32; 4]) {
    out.push(LineVertex {
        position: a.to_array(),
        color,
    });
    out.push(LineVertex {
        position: b.to_array(),
        color,
    });
}

fn push_grid_lines(out: &mut Vec<LineVertex>, mode: SceneMode) {
    let half = 16;
    let minor = [0.24, 0.28, 0.35, 0.55];
    let axis_x = [0.85, 0.26, 0.28, 0.85];
    let axis_z = [0.26, 0.56, 0.92, 0.85];
    let axis_y = [0.30, 0.85, 0.42, 0.85];

    match mode {
        SceneMode::D3 => {
            for i in -half..=half {
                let f = i as f32;
                let col_x = if i == 0 { axis_x } else { minor };
                let col_z = if i == 0 { axis_z } else { minor };
                push_line(out, Vec3::new(-half as f32, 0.005, f), Vec3::new(half as f32, 0.005, f), col_x);
                push_line(out, Vec3::new(f, 0.005, -half as f32), Vec3::new(f, 0.005, half as f32), col_z);
            }
        }
        SceneMode::D2 => {
            for i in -half..=half {
                let f = i as f32;
                let col_x = if i == 0 { axis_x } else { minor };
                let col_y = if i == 0 { axis_y } else { minor };
                push_line(out, Vec3::new(-half as f32, f, -0.1), Vec3::new(half as f32, f, -0.1), col_x);
                push_line(out, Vec3::new(f, -half as f32, -0.1), Vec3::new(f, half as f32, -0.1), col_y);
            }
        }
    }
}

fn push_axis_gizmo(out: &mut Vec<LineVertex>, origin: Vec3, len: f32) {
    push_line(out, origin, origin + Vec3::X * len, [1.0, 0.22, 0.22, 1.0]);
    push_line(out, origin, origin + Vec3::Y * len, [0.22, 1.0, 0.34, 1.0]);
    push_line(out, origin, origin + Vec3::Z * len, [0.25, 0.58, 1.0, 1.0]);
}

fn push_collider_wireframes(out: &mut Vec<LineVertex>, world: &LuroWorld) {
    let green = [0.25, 0.95, 0.45, 0.9];
    for (_e, (collider, global)) in world
        .ecs
        .query::<(&ColliderShape, &GlobalTransform)>()
        .iter()
    {
        let (_s, _r, c) = global.0.to_scale_rotation_translation();
        let he = match collider {
            ColliderShape::Box { half_extents } => Vec3::from_array(*half_extents),
            ColliderShape::Sphere { radius } => Vec3::splat(*radius),
            ColliderShape::Capsule { half_height, radius } => {
                Vec3::new(*radius, half_height + radius, *radius)
            }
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
