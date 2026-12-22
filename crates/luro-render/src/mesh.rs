use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::{PI, TAU};
use std::path::Path;

mod landscape;
pub use landscape::{basalt, desert_palm, halo_gate, meadow, spire, summit};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex3D {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

impl Vertex3D {
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex3D>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl LineVertex {
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub vertices: Vec<Vertex3D>,
    pub indices: Vec<u32>,
}

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// Composable procedural 3D model builder for multi-part stylized low-poly PBR assets (0 AI tokens).
struct MeshBuilder {
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn finish(self) -> MeshData {
        MeshData {
            vertices: self.vertices,
            indices: self.indices,
        }
    }

    fn append_mesh(&mut self, part: &MeshData, transform: Mat4, tint: [f32; 4]) {
        let base = self.vertices.len() as u32;
        let normal_matrix = glam::Mat3::from_mat4(transform).inverse().transpose();
        for v in &part.vertices {
            let p = transform.transform_point3(Vec3::from_array(v.position));
            let n = (normal_matrix * Vec3::from_array(v.normal)).normalize_or_zero();
            self.vertices.push(Vertex3D {
                position: p.to_array(),
                normal: n.to_array(),
                uv: v.uv,
                color: [
                    v.color[0] * tint[0],
                    v.color[1] * tint[1],
                    v.color[2] * tint[2],
                    v.color[3] * tint[3],
                ],
            });
        }
        for &idx in &part.indices {
            self.indices.push(base + idx);
        }
    }

    fn add_box(&mut self, pos: Vec3, scale: Vec3, rot: Quat, color: [f32; 4]) {
        let m = Mat4::from_scale_rotation_translation(scale, rot, pos);
        self.append_mesh(&cube(), m, color);
    }

    fn add_sphere(&mut self, pos: Vec3, scale: Vec3, color: [f32; 4]) {
        let m = Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, pos);
        self.append_mesh(&sphere(14, 10), m, color);
    }

    fn add_cone(&mut self, pos: Vec3, radius: f32, height: f32, sides: u32, rot: Quat, color: [f32; 4]) {
        let part = cone(sides);
        let m = Mat4::from_scale_rotation_translation(Vec3::new(radius * 2.0, height, radius * 2.0), rot, pos);
        self.append_mesh(&part, m, color);
    }

    fn add_cylinder(&mut self, pos: Vec3, radius_top: f32, radius_bot: f32, height: f32, sides: u32, rot: Quat, color: [f32; 4]) {
        let part = tapered_cylinder(radius_top, radius_bot, sides);
        let m = Mat4::from_scale_rotation_translation(Vec3::new(1.0, height, 1.0), rot, pos);
        self.append_mesh(&part, m, color);
    }
}

pub fn cube() -> MeshData {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        ([0.0, 0.0, 1.0], [[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]]),
        ([0.0, 0.0, -1.0], [[0.5, -0.5, -0.5], [-0.5, -0.5, -0.5], [-0.5, 0.5, -0.5], [0.5, 0.5, -0.5]]),
        ([1.0, 0.0, 0.0], [[0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]]),
        ([-1.0, 0.0, 0.0], [[-0.5, -0.5, -0.5], [-0.5, -0.5, 0.5], [-0.5, 0.5, 0.5], [-0.5, 0.5, -0.5]]),
        ([0.0, 1.0, 0.0], [[-0.5, 0.5, 0.5], [0.5, 0.5, 0.5], [0.5, 0.5, -0.5], [-0.5, 0.5, -0.5]]),
        ([0.0, -1.0, 0.0], [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5], [0.5, -0.5, 0.5], [-0.5, -0.5, 0.5]]),
    ];

    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);

    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        for (i, pos) in corners.iter().enumerate() {
            vertices.push(Vertex3D {
                position: *pos,
                normal,
                uv: uvs[i],
                color: WHITE,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshData { vertices, indices }
}

pub fn plane() -> MeshData {
    let vertices = vec![
        Vertex3D { position: [-0.5, 0.0, 0.5], normal: [0.0, 1.0, 0.0], uv: [0.0, 1.0], color: WHITE },
        Vertex3D { position: [0.5, 0.0, 0.5], normal: [0.0, 1.0, 0.0], uv: [1.0, 1.0], color: WHITE },
        Vertex3D { position: [0.5, 0.0, -0.5], normal: [0.0, 1.0, 0.0], uv: [1.0, 0.0], color: WHITE },
        Vertex3D { position: [-0.5, 0.0, -0.5], normal: [0.0, 1.0, 0.0], uv: [0.0, 0.0], color: WHITE },
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    MeshData { vertices, indices }
}

pub fn quad_2d() -> MeshData {
    let vertices = vec![
        Vertex3D { position: [-0.5, -0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.0, 1.0], color: WHITE },
        Vertex3D { position: [0.5, -0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [1.0, 1.0], color: WHITE },
        Vertex3D { position: [0.5, 0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [1.0, 0.0], color: WHITE },
        Vertex3D { position: [-0.5, 0.5, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.0, 0.0], color: WHITE },
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    MeshData { vertices, indices }
}

pub fn cone(sides: u32) -> MeshData {
    let n = sides.max(4);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let apex = Vec3::new(0.0, 0.5, 0.0);

    for i in 0..n {
        let a0 = (i as f32 / n as f32) * TAU;
        let a1 = ((i + 1) as f32 / n as f32) * TAU;
        let p0 = Vec3::new(a0.cos() * 0.5, -0.5, a0.sin() * 0.5);
        let p1 = Vec3::new(a1.cos() * 0.5, -0.5, a1.sin() * 0.5);
        let normal = (apex - p0).cross(p1 - p0).normalize_or_zero().to_array();
        let base = vertices.len() as u32;
        vertices.push(Vertex3D { position: p0.to_array(), normal, uv: [0.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: p1.to_array(), normal, uv: [1.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: apex.to_array(), normal, uv: [0.5, 0.0], color: WHITE });
        indices.extend_from_slice(&[base, base + 2, base + 1]);

        // Cap bottom
        let b2 = vertices.len() as u32;
        vertices.push(Vertex3D { position: [0.0, -0.5, 0.0], normal: [0.0, -1.0, 0.0], uv: [0.5, 0.5], color: WHITE });
        vertices.push(Vertex3D { position: p1.to_array(), normal: [0.0, -1.0, 0.0], uv: [1.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: p0.to_array(), normal: [0.0, -1.0, 0.0], uv: [0.0, 1.0], color: WHITE });
        indices.extend_from_slice(&[b2, b2 + 2, b2 + 1]);
    }
    MeshData { vertices, indices }
}

pub fn tapered_cylinder(r_top: f32, r_bot: f32, sides: u32) -> MeshData {
    let n = sides.max(5);
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for i in 0..n {
        let a0 = (i as f32 / n as f32) * TAU;
        let a1 = ((i + 1) as f32 / n as f32) * TAU;
        let b0 = Vec3::new(a0.cos() * r_bot, -0.5, a0.sin() * r_bot);
        let b1 = Vec3::new(a1.cos() * r_bot, -0.5, a1.sin() * r_bot);
        let t0 = Vec3::new(a0.cos() * r_top, 0.5, a0.sin() * r_top);
        let t1 = Vec3::new(a1.cos() * r_top, 0.5, a1.sin() * r_top);
        let normal = (t0 - b0).cross(b1 - b0).normalize_or_zero().to_array();
        let base = vertices.len() as u32;
        vertices.push(Vertex3D { position: b0.to_array(), normal, uv: [0.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: b1.to_array(), normal, uv: [1.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: t1.to_array(), normal, uv: [1.0, 0.0], color: WHITE });
        vertices.push(Vertex3D { position: t0.to_array(), normal, uv: [0.0, 0.0], color: WHITE });
        indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);

        // Top cap
        let tc = vertices.len() as u32;
        vertices.push(Vertex3D { position: [0.0, 0.5, 0.0], normal: [0.0, 1.0, 0.0], uv: [0.5, 0.5], color: WHITE });
        vertices.push(Vertex3D { position: t0.to_array(), normal: [0.0, 1.0, 0.0], uv: [0.0, 0.0], color: WHITE });
        vertices.push(Vertex3D { position: t1.to_array(), normal: [0.0, 1.0, 0.0], uv: [1.0, 0.0], color: WHITE });
        indices.extend_from_slice(&[tc, tc + 2, tc + 1]);
    }
    MeshData { vertices, indices }
}

pub fn sphere(segments: u32, rings: u32) -> MeshData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * PI;
        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let x = phi.sin() * theta.cos();
            let y = phi.cos();
            let z = phi.sin() * theta.sin();

            vertices.push(Vertex3D {
                position: [x * 0.5, y * 0.5, z * 0.5],
                normal: [x, y, z],
                uv: [u, v],
                color: WHITE,
            });
        }
    }

    let stride = segments + 1;
    for r in 0..rings {
        for s in 0..segments {
            let i0 = r * stride + s;
            let i1 = i0 + 1;
            let i2 = (r + 1) * stride + s;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    MeshData { vertices, indices }
}

pub fn capsule(radius: f32, half_height: f32, segments: u32, hemi_rings: u32) -> MeshData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let total_rings = hemi_rings * 2 + 1;

    for r in 0..=total_rings {
        let (y_center, phi) = if r <= hemi_rings {
            let t = r as f32 / hemi_rings as f32;
            (half_height, t * (PI * 0.5))
        } else {
            let t = (r - hemi_rings - 1) as f32 / hemi_rings as f32;
            (-half_height, (PI * 0.5) + t * (PI * 0.5))
        };

        let v = r as f32 / total_rings as f32;
        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * TAU;
            let nx = phi.sin() * theta.cos();
            let ny = phi.cos();
            let nz = phi.sin() * theta.sin();

            vertices.push(Vertex3D {
                position: [nx * radius, y_center + ny * radius, nz * radius],
                normal: [nx, ny, nz],
                uv: [u, v],
                color: WHITE,
            });
        }
    }

    let stride = segments + 1;
    for r in 0..total_rings {
        for s in 0..segments {
            let i0 = r * stride + s;
            let i1 = i0 + 1;
            let i2 = (r + 1) * stride + s;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    MeshData { vertices, indices }
}

pub fn pyramid() -> MeshData {
    cone(4)
}

// =========================================================================
// Rich Stylized Multi-Part Low-Poly PBR Assets (0 AI tokens, deterministic!)
// =========================================================================

/// Stylized armored adventurer character (head, glowing visor, torso, pauldrons, cape, boots).
pub fn stylized_hero() -> MeshData {
    let mut b = MeshBuilder::new();
    let armor = [0.22, 0.58, 0.92, 1.0];
    let trim = [0.95, 0.78, 0.28, 1.0];
    let dark = [0.18, 0.21, 0.28, 1.0];
    let cape = [0.86, 0.22, 0.26, 1.0];
    let visor = [0.45, 0.98, 1.0, 1.0];

    // Boots & legs
    b.add_box(Vec3::new(-0.18, -0.68, 0.04), Vec3::new(0.20, 0.22, 0.28), Quat::IDENTITY, dark);
    b.add_box(Vec3::new(0.18, -0.68, 0.04), Vec3::new(0.20, 0.22, 0.28), Quat::IDENTITY, dark);
    b.add_box(Vec3::new(-0.17, -0.38, 0.0), Vec3::new(0.18, 0.42, 0.20), Quat::IDENTITY, [0.28, 0.34, 0.44, 1.0]);
    b.add_box(Vec3::new(0.17, -0.38, 0.0), Vec3::new(0.18, 0.42, 0.20), Quat::IDENTITY, [0.28, 0.34, 0.44, 1.0]);

    // Torso & belt
    b.add_box(Vec3::new(0.0, 0.06, 0.0), Vec3::new(0.56, 0.54, 0.34), Quat::IDENTITY, armor);
    b.add_box(Vec3::new(0.0, -0.16, 0.0), Vec3::new(0.58, 0.10, 0.36), Quat::IDENTITY, trim);

    // Shoulder pauldrons & arms
    b.add_sphere(Vec3::new(-0.38, 0.22, 0.0), Vec3::splat(0.24), trim);
    b.add_sphere(Vec3::new(0.38, 0.22, 0.0), Vec3::splat(0.24), trim);
    b.add_box(Vec3::new(-0.38, -0.02, 0.02), Vec3::new(0.16, 0.38, 0.16), Quat::IDENTITY, armor);
    b.add_box(Vec3::new(0.38, -0.02, 0.02), Vec3::new(0.16, 0.38, 0.16), Quat::IDENTITY, armor);

    // Helmet & visor
    b.add_box(Vec3::new(0.0, 0.56, 0.0), Vec3::new(0.42, 0.40, 0.42), Quat::IDENTITY, armor);
    b.add_box(Vec3::new(0.0, 0.58, 0.19), Vec3::new(0.30, 0.11, 0.08), Quat::IDENTITY, visor);
    // Helmet crest
    b.add_box(Vec3::new(0.0, 0.78, -0.02), Vec3::new(0.08, 0.14, 0.34), Quat::IDENTITY, trim);

    // Flowing cape on back (-Z)
    b.add_box(
        Vec3::new(0.0, -0.06, -0.24),
        Vec3::new(0.50, 0.68, 0.06),
        Quat::from_rotation_x(0.18),
        cape,
    );

    b.finish()
}

/// Multi-tiered stylized low-poly pine tree (trunk + 3 lush foliage tiers).
pub fn stylized_pine_tree() -> MeshData {
    let mut b = MeshBuilder::new();
    b.add_cylinder(Vec3::new(0.0, 0.45, 0.0), 0.14, 0.22, 0.9, 7, Quat::IDENTITY, [0.42, 0.27, 0.16, 1.0]);
    b.add_cone(Vec3::new(0.0, 1.30, 0.0), 0.95, 1.15, 7, Quat::IDENTITY, [0.14, 0.44, 0.24, 1.0]);
    b.add_cone(Vec3::new(0.0, 2.00, 0.0), 0.74, 1.05, 7, Quat::from_rotation_y(0.4), [0.18, 0.54, 0.28, 1.0]);
    b.add_cone(Vec3::new(0.0, 2.62, 0.0), 0.50, 0.90, 7, Quat::from_rotation_y(0.8), [0.24, 0.66, 0.34, 1.0]);
    b.finish()
}

/// Faceted energy crystal cluster with stone base.
pub fn stylized_crystal() -> MeshData {
    let mut b = MeshBuilder::new();
    let stone = [0.34, 0.36, 0.42, 1.0];
    let main_c = [0.30, 0.92, 1.0, 1.0];
    let side_c = [0.55, 0.78, 1.0, 1.0];

    b.add_cylinder(Vec3::new(0.0, 0.12, 0.0), 0.42, 0.55, 0.24, 6, Quat::IDENTITY, stone);
    b.add_cone(Vec3::new(0.0, 0.85, 0.0), 0.26, 1.35, 5, Quat::IDENTITY, main_c);
    b.add_cone(
        Vec3::new(0.24, 0.58, 0.12),
        0.16,
        0.85,
        5,
        Quat::from_euler(glam::EulerRot::XYZ, 0.15, 0.2, -0.32),
        side_c,
    );
    b.add_cone(
        Vec3::new(-0.22, 0.52, -0.14),
        0.15,
        0.75,
        5,
        Quat::from_euler(glam::EulerRot::XYZ, -0.22, 0.5, 0.28),
        side_c,
    );
    b.finish()
}

/// Ancient carved stone temple arch / portal.
pub fn stylized_ruin_arch() -> MeshData {
    let mut b = MeshBuilder::new();
    let stone = [0.56, 0.58, 0.63, 1.0];
    let dark_stone = [0.40, 0.42, 0.48, 1.0];
    let moss = [0.24, 0.54, 0.30, 1.0];

    // Stepped pedestals
    b.add_box(Vec3::new(-1.25, 0.15, 0.0), Vec3::new(0.85, 0.30, 0.85), Quat::IDENTITY, dark_stone);
    b.add_box(Vec3::new(1.25, 0.15, 0.0), Vec3::new(0.85, 0.30, 0.85), Quat::IDENTITY, dark_stone);
    // Columns
    b.add_cylinder(Vec3::new(-1.25, 1.55, 0.0), 0.28, 0.32, 2.5, 8, Quat::IDENTITY, stone);
    b.add_cylinder(Vec3::new(1.25, 1.55, 0.0), 0.28, 0.32, 2.5, 8, Quat::IDENTITY, stone);
    // Capitals + top lintel
    b.add_box(Vec3::new(-1.25, 2.86, 0.0), Vec3::new(0.80, 0.22, 0.80), Quat::IDENTITY, dark_stone);
    b.add_box(Vec3::new(1.25, 2.86, 0.0), Vec3::new(0.80, 0.22, 0.80), Quat::IDENTITY, dark_stone);
    b.add_box(Vec3::new(0.0, 3.22, 0.0), Vec3::new(3.50, 0.50, 0.90), Quat::IDENTITY, stone);
    // Moss cap accent
    b.add_box(Vec3::new(-0.6, 3.50, 0.12), Vec3::new(1.1, 0.12, 0.45), Quat::IDENTITY, moss);
    b.finish()
}

/// Floating guardian sentinel enemy (armored core + wing blades + glowing eye).
pub fn stylized_sentinel() -> MeshData {
    let mut b = MeshBuilder::new();
    let hull = [0.22, 0.24, 0.32, 1.0];
    let accent = [0.88, 0.22, 0.28, 1.0];
    let eye = [1.0, 0.35, 0.20, 1.0];

    b.add_sphere(Vec3::ZERO, Vec3::splat(0.75), hull);
    b.add_sphere(Vec3::new(0.0, 0.0, 0.32), Vec3::splat(0.28), eye);
    // Floating twin wing blades
    b.add_box(
        Vec3::new(-0.65, 0.10, 0.0),
        Vec3::new(0.18, 0.95, 0.42),
        Quat::from_rotation_z(0.28),
        accent,
    );
    b.add_box(
        Vec3::new(0.65, 0.10, 0.0),
        Vec3::new(0.18, 0.95, 0.42),
        Quat::from_rotation_z(-0.28),
        accent,
    );
    // Crown spike
    b.add_cone(Vec3::new(0.0, 0.58, 0.0), 0.20, 0.42, 4, Quat::IDENTITY, accent);
    b.finish()
}

/// Stylized village cottage (stone base, cream walls, terracotta roof, door, glowing windows).
pub fn stylized_house() -> MeshData {
    let mut b = MeshBuilder::new();
    let base = [0.44, 0.46, 0.50, 1.0];
    let wall = [0.90, 0.86, 0.78, 1.0];
    let roof = [0.76, 0.28, 0.22, 1.0];
    let wood = [0.42, 0.26, 0.15, 1.0];
    let window = [1.0, 0.88, 0.48, 1.0];

    b.add_box(Vec3::new(0.0, 0.18, 0.0), Vec3::new(2.5, 0.36, 2.2), Quat::IDENTITY, base);
    b.add_box(Vec3::new(0.0, 1.05, 0.0), Vec3::new(2.3, 1.45, 2.0), Quat::IDENTITY, wall);
    b.add_cone(Vec3::new(0.0, 2.38, 0.0), 1.85, 1.35, 4, Quat::from_rotation_y(PI * 0.25), roof);
    // Door
    b.add_box(Vec3::new(0.0, 0.75, 1.02), Vec3::new(0.55, 0.95, 0.08), Quat::IDENTITY, wood);
    // Glowing windows
    b.add_box(Vec3::new(-0.72, 1.10, 1.02), Vec3::new(0.40, 0.40, 0.08), Quat::IDENTITY, window);
    b.add_box(Vec3::new(0.72, 1.10, 1.02), Vec3::new(0.40, 0.40, 0.08), Quat::IDENTITY, window);
    // Chimney
    b.add_box(Vec3::new(0.65, 2.45, -0.45), Vec3::new(0.32, 0.85, 0.32), Quat::IDENTITY, base);
    b.finish()
}

/// Stylized watchtower with battlements and glowing beacon spire.
pub fn stylized_tower() -> MeshData {
    let mut b = MeshBuilder::new();
    let stone = [0.54, 0.56, 0.62, 1.0];
    let roof = [0.22, 0.44, 0.76, 1.0];
    let beacon = [1.0, 0.85, 0.35, 1.0];

    b.add_cylinder(Vec3::new(0.0, 1.6, 0.0), 0.75, 0.92, 3.2, 8, Quat::IDENTITY, stone);
    b.add_cylinder(Vec3::new(0.0, 3.35, 0.0), 1.02, 0.96, 0.38, 8, Quat::IDENTITY, [0.42, 0.44, 0.50, 1.0]);
    b.add_cone(Vec3::new(0.0, 4.35, 0.0), 1.12, 1.65, 8, Quat::IDENTITY, roof);
    b.add_sphere(Vec3::new(0.0, 5.25, 0.0), Vec3::splat(0.35), beacon);
    b.finish()
}

/// Faceted granite rock cluster.
pub fn stylized_rock() -> MeshData {
    let mut b = MeshBuilder::new();
    let r1 = [0.46, 0.49, 0.54, 1.0];
    let r2 = [0.38, 0.42, 0.47, 1.0];
    b.add_sphere(Vec3::new(0.0, 0.36, 0.0), Vec3::new(1.15, 0.78, 0.98), r1);
    b.add_sphere(Vec3::new(0.55, 0.24, 0.25), Vec3::new(0.68, 0.52, 0.62), r2);
    b.add_sphere(Vec3::new(-0.48, 0.22, -0.20), Vec3::new(0.62, 0.46, 0.58), r2);
    b.finish()
}

/// Treasure chest with wooden body and gold trim.
pub fn stylized_chest() -> MeshData {
    let mut b = MeshBuilder::new();
    let wood = [0.54, 0.32, 0.16, 1.0];
    let gold = [0.98, 0.80, 0.22, 1.0];

    b.add_box(Vec3::new(0.0, 0.26, 0.0), Vec3::new(0.95, 0.52, 0.62), Quat::IDENTITY, wood);
    b.add_box(Vec3::new(0.0, 0.58, 0.0), Vec3::new(0.98, 0.18, 0.64), Quat::IDENTITY, wood);
    // Gold straps & clasp
    b.add_box(Vec3::new(-0.34, 0.38, 0.0), Vec3::new(0.09, 0.60, 0.66), Quat::IDENTITY, gold);
    b.add_box(Vec3::new(0.34, 0.38, 0.0), Vec3::new(0.09, 0.60, 0.66), Quat::IDENTITY, gold);
    b.add_box(Vec3::new(0.0, 0.44, 0.34), Vec3::new(0.18, 0.18, 0.08), Quat::IDENTITY, gold);
    b.finish()
}

/// Framed wooden supply crate with corner trim.
pub fn stylized_crate() -> MeshData {
    let mut b = MeshBuilder::new();
    let plank = [0.76, 0.52, 0.26, 1.0];
    let frame = [0.48, 0.30, 0.14, 1.0];
    b.add_box(Vec3::ZERO, Vec3::splat(0.92), Quat::IDENTITY, plank);
    b.add_box(Vec3::new(0.0, 0.46, 0.0), Vec3::new(1.02, 0.10, 1.02), Quat::IDENTITY, frame);
    b.add_box(Vec3::new(0.0, -0.46, 0.0), Vec3::new(1.02, 0.10, 1.02), Quat::IDENTITY, frame);
    b.add_box(Vec3::new(0.46, 0.0, 0.46), Vec3::new(0.10, 1.00, 0.10), Quat::IDENTITY, frame);
    b.add_box(Vec3::new(-0.46, 0.0, 0.46), Vec3::new(0.10, 1.00, 0.10), Quat::IDENTITY, frame);
    b.add_box(Vec3::new(0.46, 0.0, -0.46), Vec3::new(0.10, 1.00, 0.10), Quat::IDENTITY, frame);
    b.add_box(Vec3::new(-0.46, 0.0, -0.46), Vec3::new(0.10, 1.00, 0.10), Quat::IDENTITY, frame);
    b.finish()
}

// ============================================================================
// SCULPTED 3D TABLETOP CREATURES & BEASTS (Feet at y = 0.0, facing +Z)
// ============================================================================

/// Radiant 3D Seraph / Valkyrie warrior with sweeping feathered wings, solar halo & light lance.
pub fn stylized_beast_seraph() -> MeshData {
    let mut b = MeshBuilder::new();
    let ivory = [0.95, 0.93, 0.88, 1.0];
    let gold = [1.0, 0.82, 0.28, 1.0];
    let solar_emissive = [2.4, 1.95, 0.55, 1.0];
    let wing = [1.0, 0.94, 0.72, 1.0];
    let radiant = [0.95, 2.35, 2.75, 1.0];

    // Armored pedestal ring + floating robes & greaves
    b.add_cylinder(Vec3::new(0.0, 0.06, 0.0), 0.52, 0.58, 0.12, 12, Quat::IDENTITY, gold);
    b.add_cone(Vec3::new(0.0, 0.56, 0.0), 0.42, 0.96, 8, Quat::IDENTITY, ivory);
    b.add_box(Vec3::new(0.0, 1.15, 0.0), Vec3::new(0.56, 0.56, 0.34), Quat::IDENTITY, ivory);
    b.add_box(Vec3::new(0.0, 1.15, 0.18), Vec3::new(0.14, 0.44, 0.06), Quat::IDENTITY, gold);
    b.add_box(Vec3::new(0.0, 1.24, 0.18), Vec3::new(0.36, 0.10, 0.06), Quat::IDENTITY, gold);

    // Pauldrons, helmet & solar halo
    b.add_sphere(Vec3::new(-0.38, 1.32, 0.0), Vec3::splat(0.22), gold);
    b.add_sphere(Vec3::new(0.38, 1.32, 0.0), Vec3::splat(0.22), gold);
    b.add_sphere(Vec3::new(0.0, 1.66, 0.0), Vec3::new(0.24, 0.28, 0.24), ivory);
    b.add_box(Vec3::new(0.0, 1.67, 0.18), Vec3::new(0.22, 0.08, 0.08), Quat::IDENTITY, radiant);
    // Crown halo ring (6 emissive golden segments around head)
    for i in 0..6 {
        let a = (i as f32 / 6.0) * TAU;
        b.add_box(
            Vec3::new(a.cos() * 0.28, 2.02, a.sin() * 0.28 - 0.06),
            Vec3::new(0.16, 0.06, 0.06),
            Quat::from_rotation_y(-a),
            solar_emissive,
        );
    }

    // Sweeping multi-feathered Angel Wings (left & right)
    for side in [-1.0_f32, 1.0_f32] {
        for tier in 0..3 {
            let tf = tier as f32;
            b.add_box(
                Vec3::new(side * (0.58 + tf * 0.28), 1.48 - tf * 0.16, -0.26 - tf * 0.08),
                Vec3::new(0.68 - tf * 0.10, 0.24, 0.07),
                Quat::from_euler(glam::EulerRot::XYZ, 0.18, -side * 0.35, side * (0.42 - tf * 0.22)),
                if tier == 0 { gold } else { wing },
            );
        }
    }

    // Radiant Light Greatsword raised forward
    b.add_box(
        Vec3::new(0.46, 1.38, 0.34),
        Vec3::new(0.10, 1.25, 0.05),
        Quat::from_rotation_x(0.24),
        radiant,
    );
    b.add_box(
        Vec3::new(0.46, 0.90, 0.22),
        Vec3::new(0.32, 0.08, 0.08),
        Quat::IDENTITY,
        gold,
    );
    b.finish()
}

/// Heavy 3D Armored Paladin / Sentinel with tower shield and broadsword.
pub fn stylized_beast_paladin() -> MeshData {
    let mut b = MeshBuilder::new();
    let plate = [0.82, 0.84, 0.90, 1.0];
    let gold = [0.96, 0.76, 0.24, 1.0];
    let steel = [0.44, 0.48, 0.56, 1.0];
    let glow = [0.75, 2.20, 2.85, 1.0];

    b.add_cylinder(Vec3::new(0.0, 0.06, 0.0), 0.50, 0.56, 0.12, 10, Quat::IDENTITY, steel);
    // Legs & boots
    b.add_box(Vec3::new(-0.20, 0.42, 0.0), Vec3::new(0.22, 0.68, 0.24), Quat::IDENTITY, steel);
    b.add_box(Vec3::new(0.20, 0.42, 0.0), Vec3::new(0.22, 0.68, 0.24), Quat::IDENTITY, steel);
    // Broad chest plate & gold tabard
    b.add_box(Vec3::new(0.0, 1.06, 0.0), Vec3::new(0.68, 0.64, 0.42), Quat::IDENTITY, plate);
    b.add_box(Vec3::new(0.0, 0.82, 0.22), Vec3::new(0.26, 0.52, 0.05), Quat::IDENTITY, gold);
    // Pauldrons & crested helm
    b.add_sphere(Vec3::new(-0.46, 1.28, 0.0), Vec3::splat(0.26), gold);
    b.add_sphere(Vec3::new(0.46, 1.28, 0.0), Vec3::splat(0.26), gold);
    b.add_box(Vec3::new(0.0, 1.58, 0.0), Vec3::new(0.42, 0.42, 0.42), Quat::IDENTITY, plate);
    b.add_box(Vec3::new(0.0, 1.60, 0.21), Vec3::new(0.28, 0.09, 0.06), Quat::IDENTITY, glow);
    b.add_box(Vec3::new(0.0, 1.84, -0.02), Vec3::new(0.09, 0.16, 0.38), Quat::IDENTITY, gold);

    // Massive Golden Tower Shield on left arm
    b.add_box(
        Vec3::new(-0.56, 0.96, 0.30),
        Vec3::new(0.12, 1.05, 0.64),
        Quat::from_rotation_y(0.32),
        gold,
    );
    b.add_box(
        Vec3::new(-0.62, 0.96, 0.34),
        Vec3::new(0.06, 0.60, 0.12),
        Quat::from_rotation_y(0.32),
        glow,
    );

    // Broadsword raised on right arm
    b.add_box(
        Vec3::new(0.54, 1.32, 0.28),
        Vec3::new(0.11, 1.10, 0.06),
        Quat::from_rotation_x(0.20),
        plate,
    );
    b.add_box(Vec3::new(0.54, 0.88, 0.20), Vec3::new(0.30, 0.08, 0.08), Quat::IDENTITY, gold);
    b.finish()
}

/// Hooded 3D Soul Reaper / Wraith with glowing crimson eyes and giant sweeping Soul Scythe.
pub fn stylized_beast_reaper() -> MeshData {
    let mut b = MeshBuilder::new();
    let shroud = [0.11, 0.09, 0.16, 1.0];
    let bone = [0.82, 0.78, 0.72, 1.0];
    let crimson = [0.98, 0.16, 0.24, 1.0];
    let crimson_emissive = [2.85, 0.32, 0.48, 1.0];
    let iron = [0.28, 0.26, 0.34, 1.0];

    b.add_cylinder(Vec3::new(0.0, 0.06, 0.0), 0.50, 0.58, 0.12, 10, Quat::IDENTITY, crimson);
    // Flowing dark cloak cone + broad hooded torso
    b.add_cone(Vec3::new(0.0, 0.72, 0.0), 0.54, 1.24, 9, Quat::IDENTITY, shroud);
    b.add_box(Vec3::new(0.0, 1.24, 0.0), Vec3::new(0.64, 0.48, 0.38), Quat::IDENTITY, shroud);
    // Spiked shoulder armor
    b.add_cone(Vec3::new(-0.44, 1.46, 0.0), 0.22, 0.42, 6, Quat::from_rotation_z(0.55), iron);
    b.add_cone(Vec3::new(0.44, 1.46, 0.0), 0.22, 0.42, 6, Quat::from_rotation_z(-0.55), iron);
    // Pointed shadow hood + skull & blazing crimson eyes
    b.add_cone(Vec3::new(0.0, 1.76, -0.02), 0.34, 0.56, 7, Quat::from_rotation_x(-0.14), shroud);
    b.add_sphere(Vec3::new(0.0, 1.62, 0.08), Vec3::splat(0.18), bone);
    b.add_sphere(Vec3::new(-0.08, 1.65, 0.24), Vec3::splat(0.055), crimson_emissive);
    b.add_sphere(Vec3::new(0.08, 1.65, 0.24), Vec3::splat(0.055), crimson_emissive);

    // Giant Soul Scythe shaft + curved blazing crimson reaper blade
    b.add_cylinder(
        Vec3::new(0.48, 1.15, 0.18),
        0.045,
        0.045,
        2.10,
        8,
        Quat::from_euler(glam::EulerRot::XYZ, 0.18, 0.0, -0.18),
        iron,
    );
    b.add_box(
        Vec3::new(0.10, 2.08, 0.36),
        Vec3::new(0.92, 0.18, 0.05),
        Quat::from_euler(glam::EulerRot::XYZ, 0.15, 0.18, 0.22),
        crimson_emissive,
    );
    b.add_cone(
        Vec3::new(-0.42, 1.92, 0.44),
        0.14,
        0.48,
        5,
        Quat::from_euler(glam::EulerRot::XYZ, 0.15, 0.18, 1.15),
        crimson_emissive,
    );
    b.finish()
}

/// Colossal 3D Horned Behemoth / Dreadnought Titan with molten core and sweeping demon horns.
pub fn stylized_beast_behemoth() -> MeshData {
    let mut b = MeshBuilder::new();
    let obsidian = [0.16, 0.13, 0.19, 1.0];
    let crimson = [0.78, 0.14, 0.18, 1.0];
    let magma = [2.95, 0.92, 0.22, 1.0];
    let bone = [0.88, 0.80, 0.64, 1.0];

    b.add_cylinder(Vec3::new(0.0, 0.07, 0.0), 0.64, 0.72, 0.14, 10, Quat::IDENTITY, crimson);
    // Pillar legs
    b.add_box(Vec3::new(-0.32, 0.46, 0.0), Vec3::new(0.32, 0.76, 0.36), Quat::IDENTITY, obsidian);
    b.add_box(Vec3::new(0.32, 0.46, 0.0), Vec3::new(0.32, 0.76, 0.36), Quat::IDENTITY, obsidian);
    // Massive hunched titan torso + glowing molten furnace core
    b.add_box(Vec3::new(0.0, 1.18, 0.02), Vec3::new(1.06, 0.86, 0.66), Quat::IDENTITY, obsidian);
    b.add_sphere(Vec3::new(0.0, 1.18, 0.34), Vec3::new(0.24, 0.24, 0.12), magma);
    // Huge armored fists/arms
    b.add_sphere(Vec3::new(-0.72, 1.46, 0.0), Vec3::splat(0.34), crimson);
    b.add_sphere(Vec3::new(0.72, 1.46, 0.0), Vec3::splat(0.34), crimson);
    b.add_box(Vec3::new(-0.78, 0.88, 0.18), Vec3::new(0.34, 0.72, 0.36), Quat::from_rotation_x(-0.22), obsidian);
    b.add_box(Vec3::new(0.78, 0.88, 0.18), Vec3::new(0.34, 0.72, 0.36), Quat::from_rotation_x(-0.22), obsidian);
    // Armored beast head + blazing eyes + giant sweeping horns
    b.add_box(Vec3::new(0.0, 1.78, 0.12), Vec3::new(0.50, 0.44, 0.48), Quat::IDENTITY, obsidian);
    b.add_box(Vec3::new(-0.12, 1.82, 0.36), Vec3::new(0.11, 0.07, 0.05), Quat::IDENTITY, magma);
    b.add_box(Vec3::new(0.12, 1.82, 0.36), Vec3::new(0.11, 0.07, 0.05), Quat::IDENTITY, magma);
    b.add_cone(
        Vec3::new(-0.44, 2.08, 0.14),
        0.13,
        0.64,
        7,
        Quat::from_euler(glam::EulerRot::XYZ, 0.35, 0.0, 0.68),
        bone,
    );
    b.add_cone(
        Vec3::new(0.44, 2.08, 0.14),
        0.13,
        0.64,
        7,
        Quat::from_euler(glam::EulerRot::XYZ, 0.35, 0.0, -0.68),
        bone,
    );
    b.finish()
}

/// Feral 3D Stalker / Plague Beast / Ghoul crouched low with dorsal spines, claws and sweeping tail.
pub fn stylized_beast_stalker() -> MeshData {
    let mut b = MeshBuilder::new();
    let hide = [0.22, 0.18, 0.28, 1.0];
    let accent = [0.55, 2.65, 0.85, 1.0];
    let bone = [0.85, 0.82, 0.70, 1.0];

    b.add_cylinder(Vec3::new(0.0, 0.05, 0.0), 0.48, 0.54, 0.10, 10, Quat::IDENTITY, accent);
    // Crouched quadruped beast body
    b.add_box(
        Vec3::new(0.0, 0.66, 0.0),
        Vec3::new(0.54, 0.42, 0.96),
        Quat::from_rotation_x(0.14),
        hide,
    );
    // 4 predatory limbs
    for (lx, lz) in [(-0.26, 0.36), (0.26, 0.36), (-0.28, -0.34), (0.28, -0.34)] {
        b.add_box(Vec3::new(lx, 0.34, lz), Vec3::new(0.16, 0.54, 0.18), Quat::IDENTITY, hide);
        b.add_cone(Vec3::new(lx, 0.12, lz + 0.12), 0.08, 0.22, 5, Quat::from_rotation_x(1.3), bone);
    }
    // Snarling beast head + fangs + glowing eyes
    b.add_box(Vec3::new(0.0, 0.94, 0.56), Vec3::new(0.38, 0.32, 0.44), Quat::from_rotation_x(0.12), hide);
    b.add_sphere(Vec3::new(-0.11, 1.00, 0.76), Vec3::splat(0.06), accent);
    b.add_sphere(Vec3::new(0.11, 1.00, 0.76), Vec3::splat(0.06), accent);
    // Dorsal crystal spines + sweeping tail
    for i in 0..3 {
        let z = 0.22 - i as f32 * 0.28;
        b.add_cone(
            Vec3::new(0.0, 1.04 - i as f32 * 0.06, z),
            0.10,
            0.34,
            5,
            Quat::from_rotation_x(-0.35),
            accent,
        );
    }
    b.add_cone(
        Vec3::new(0.0, 0.74, -0.78),
        0.11,
        0.72,
        6,
        Quat::from_rotation_x(-1.15),
        hide,
    );
    b.finish()
}

/// Deterministic procedural heightmap terrain mesh with biome altitude coloring (0 AI tokens).
pub fn procedural_terrain(grid_size: usize, amplitude: f32) -> MeshData {
    let n = grid_size.max(4);
    let mut heights = vec![0.0f32; n * n];

    for z in 0..n {
        for x in 0..n {
            let fx = (x as f32 / (n - 1) as f32) * 2.0 - 1.0;
            let fz = (z as f32 / (n - 1) as f32) * 2.0 - 1.0;
            let dist = (fx * fx + fz * fz).sqrt();
            // Keep central playable valley smooth and raise scenic hills around the perimeter
            let edge_mask = ((dist - 0.34) / 0.66).clamp(0.0, 1.0).powf(1.4);
            let h = ((fx * 4.2).sin() * (fz * 4.2).cos() * 0.58
                + (fx * 8.5 + fz * 5.5).sin() * 0.27
                + (fx * 15.0 - fz * 11.0).cos() * 0.15)
                * amplitude
                * edge_mask
                + edge_mask * amplitude * 0.45;
            heights[z * n + x] = h.max(0.0);
        }
    }

    let mut vertices = Vec::with_capacity(n * n);
    let mut indices = Vec::with_capacity((n - 1) * (n - 1) * 6);

    for z in 0..n {
        for x in 0..n {
            let u = x as f32 / (n - 1) as f32;
            let v = z as f32 / (n - 1) as f32;
            let px = u - 0.5;
            let pz = v - 0.5;
            let py = heights[z * n + x];

            let hl = heights[z * n + x.saturating_sub(1)];
            let hr = heights[z * n + (x + 1).min(n - 1)];
            let hd = heights[z.saturating_sub(1) * n + x];
            let hu = heights[(z + 1).min(n - 1) * n + x];
            let normal = Vec3::new((hl - hr) * (n as f32) * 0.55, 1.0, (hd - hu) * (n as f32) * 0.55)
                .normalize_or_zero()
                .to_array();

            // Biome altitude tinting: lush meadow -> highland rock -> bright peak
            let h_norm = (py / amplitude.max(0.01)).clamp(0.0, 1.0);
            let color = if h_norm < 0.35 {
                [0.68, 0.92, 0.64, 1.0]
            } else if h_norm < 0.72 {
                [0.62, 0.70, 0.58, 1.0]
            } else {
                [0.84, 0.86, 0.90, 1.0]
            };

            vertices.push(Vertex3D {
                position: [px, py, pz],
                normal,
                uv: [u, v],
                color,
            });
        }
    }

    for z in 0..(n - 1) {
        for x in 0..(n - 1) {
            let i0 = (z * n + x) as u32;
            let i1 = i0 + 1;
            let i2 = ((z + 1) * n + x) as u32;
            let i3 = i2 + 1;
            indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
        }
    }

    MeshData { vertices, indices }
}

#[derive(Debug, Clone)]
pub struct GltfTextureRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct LoadedGltfAsset {
    pub mesh: MeshData,
    pub base_color_tex: Option<GltfTextureRgba>,
    pub normal_tex: Option<GltfTextureRgba>,
}

fn gltf_image_to_rgba(img: &gltf::image::Data) -> GltfTextureRgba {
    use gltf::image::Format;
    let pixels = (img.width as usize) * (img.height as usize);
    let mut rgba = Vec::with_capacity(pixels * 4);
    match img.format {
        Format::R8G8B8A8 => rgba.extend_from_slice(&img.pixels),
        Format::R8G8B8 => {
            for chunk in img.pixels.chunks_exact(3) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
        }
        Format::R8 => {
            for &g in &img.pixels {
                rgba.extend_from_slice(&[g, g, g, 255]);
            }
        }
        Format::R8G8 => {
            for chunk in img.pixels.chunks_exact(2) {
                rgba.extend_from_slice(&[chunk[0], chunk[1], 0, 255]);
            }
        }
        Format::R16G16B16A16 => {
            for chunk in img.pixels.chunks_exact(8) {
                rgba.extend_from_slice(&[chunk[1], chunk[3], chunk[5], chunk[7]]);
            }
        }
        Format::R16G16B16 => {
            for chunk in img.pixels.chunks_exact(6) {
                rgba.extend_from_slice(&[chunk[1], chunk[3], chunk[5], 255]);
            }
        }
        _ => {
            rgba.resize(pixels * 4, 255);
        }
    }
    rgba.resize(pixels * 4, 255);
    GltfTextureRgba {
        width: img.width.max(1),
        height: img.height.max(1),
        rgba,
    }
}

fn append_gltf_mesh_transformed(
    mesh: &gltf::Mesh<'_>,
    world_mat: Mat4,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
    vertices: &mut Vec<Vertex3D>,
    indices: &mut Vec<u32>,
    base_color_tex: &mut Option<GltfTextureRgba>,
    normal_tex: &mut Option<GltfTextureRgba>,
) {
    let normal_mat = world_mat.inverse().transpose();
    for primitive in mesh.primitives() {
        let reader = primitive.reader(|b| Some(&buffers[b.index()]));
        let Some(positions) = reader.read_positions() else {
            continue;
        };
        let pos_vec: Vec<[f32; 3]> = positions.collect();
        let norm_vec: Vec<[f32; 3]> = reader
            .read_normals()
            .map(|iter| iter.collect())
            .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; pos_vec.len()]);
        let uv_vec: Vec<[f32; 2]> = reader
            .read_tex_coords(0)
            .map(|tc| tc.into_f32().collect())
            .unwrap_or_else(|| vec![[0.0, 0.0]; pos_vec.len()]);
        let col_vec: Option<Vec<[f32; 4]>> = reader.read_colors(0).map(|c| c.into_rgba_f32().collect());

        let mat = primitive.material();
        let pbr = mat.pbr_metallic_roughness();
        let mat_color = pbr.base_color_factor();

        if base_color_tex.is_none() {
            if let Some(tex_info) = pbr.base_color_texture() {
                let idx = tex_info.texture().source().index();
                if let Some(img) = images.get(idx) {
                    *base_color_tex = Some(gltf_image_to_rgba(img));
                }
            }
        }
        if normal_tex.is_none() {
            if let Some(norm_info) = mat.normal_texture() {
                let idx = norm_info.texture().source().index();
                if let Some(img) = images.get(idx) {
                    *normal_tex = Some(gltf_image_to_rgba(img));
                }
            }
        }

        let base = vertices.len() as u32;
        for i in 0..pos_vec.len() {
            let p = world_mat.transform_point3(Vec3::from_array(pos_vec[i]));
            let n = normal_mat
                .transform_vector3(Vec3::from_array(*norm_vec.get(i).unwrap_or(&[0.0, 1.0, 0.0])))
                .normalize_or_zero();
            let vc = col_vec
                .as_ref()
                .and_then(|v| v.get(i).copied())
                .unwrap_or(WHITE);
            let final_color = [
                vc[0] * mat_color[0],
                vc[1] * mat_color[1],
                vc[2] * mat_color[2],
                vc[3] * mat_color[3],
            ];
            vertices.push(Vertex3D {
                position: p.to_array(),
                normal: if n.length_squared() > 0.001 { n.to_array() } else { [0.0, 1.0, 0.0] },
                uv: *uv_vec.get(i).unwrap_or(&[0.0, 0.0]),
                color: final_color,
            });
        }

        if let Some(read_indices) = reader.read_indices() {
            for idx in read_indices.into_u32() {
                indices.push(base + idx);
            }
        } else {
            for i in 0..pos_vec.len() as u32 {
                indices.push(base + i);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn visit_gltf_node(
    node: &gltf::Node<'_>,
    parent_mat: Mat4,
    buffers: &[gltf::buffer::Data],
    images: &[gltf::image::Data],
    vertices: &mut Vec<Vertex3D>,
    indices: &mut Vec<u32>,
    base_color_tex: &mut Option<GltfTextureRgba>,
    normal_tex: &mut Option<GltfTextureRgba>,
) {
    let local = Mat4::from_cols_array_2d(&node.transform().matrix());
    let world = parent_mat * local;
    if let Some(mesh) = node.mesh() {
        append_gltf_mesh_transformed(
            &mesh,
            world,
            buffers,
            images,
            vertices,
            indices,
            base_color_tex,
            normal_tex,
        );
    }
    for child in node.children() {
        visit_gltf_node(
            &child,
            world,
            buffers,
            images,
            vertices,
            indices,
            base_color_tex,
            normal_tex,
        );
    }
}

/// Real glTF 2.0 / GLB asset loader preserving full scene/node hierarchy transforms,
/// material base colors, vertex colors, and embedded Albedo/Normal PBR textures.
pub fn load_gltf_asset(path: impl AsRef<Path>) -> Result<LoadedGltfAsset, String> {
    let path = path.as_ref();
    let (doc, buffers, images) = import_gltf(path)?;
    loaded_asset(doc, buffers, images)
}

pub(crate) fn import_gltf(path: &Path) -> Result<(gltf::Document, Vec<gltf::buffer::Data>, Vec<gltf::image::Data>), String> {
    let path_str = path.to_string_lossy();
    if let Some(asset) = crate::library::get(&path_str).filter(|a| a.uri == path_str) {
        gltf::import_slice(asset.bytes)
    } else if let Some((bundle, entry)) = path_str
        .strip_prefix("lpak://").and_then(|v| v.rsplit_once('#')) {
        use std::io::Read;
        let file = std::fs::File::open(bundle).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut glb = archive.by_name(entry).map_err(|e| e.to_string())?;
        if glb.size() > 128 * 1024 * 1024 { return Err("Packed GLB exceeds 128 MiB".into()); }
        let mut bytes = Vec::new();
        glb.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        gltf::import_slice(&bytes)
    } else {
        gltf::import(path)
    }.map_err(|e| format!("glTF import failed: {e}"))
}

fn loaded_asset(doc: gltf::Document, buffers: Vec<gltf::buffer::Data>, images: Vec<gltf::image::Data>) -> Result<LoadedGltfAsset, String> {

    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut base_color_tex = None;
    let mut normal_tex = None;

    let mut visited_scene = false;
    if let Some(scene) = doc.default_scene().or_else(|| doc.scenes().next()) {
        visited_scene = true;
        for node in scene.nodes() {
            visit_gltf_node(
                &node,
                Mat4::IDENTITY,
                &buffers,
                &images,
                &mut vertices,
                &mut indices,
                &mut base_color_tex,
                &mut normal_tex,
            );
        }
    }

    if !visited_scene || vertices.is_empty() {
        for mesh in doc.meshes() {
            append_gltf_mesh_transformed(
                &mesh,
                Mat4::IDENTITY,
                &buffers,
                &images,
                &mut vertices,
                &mut indices,
                &mut base_color_tex,
                &mut normal_tex,
            );
        }
    }

    if vertices.is_empty() {
        return Err("glTF file contained no renderable mesh primitives".into());
    }

    Ok(LoadedGltfAsset {
        mesh: MeshData { vertices, indices },
        base_color_tex,
        normal_tex,
    })
}

/// Real glTF 2.0 / GLB mesh loader preserving node hierarchy transforms and material colors.
pub fn load_gltf_mesh(path: impl AsRef<Path>) -> Result<MeshData, String> {
    load_gltf_asset(path).map(|a| a.mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gltf_loader_applies_node_hierarchy_transform_and_material_color() {
        // Minimal valid glTF JSON with embedded base64 buffer (1 triangle) + translated parent/child node
        let verts: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let mut raw_bytes = Vec::with_capacity(36);
        for v in verts {
            for f in v {
                raw_bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
        // Simple RFC 4648 base64 encoder for test buffer
        const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut b64 = String::new();
        for chunk in raw_bytes.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = *chunk.get(1).unwrap_or(&0) as u32;
            let b2 = *chunk.get(2).unwrap_or(&0) as u32;
            let n = (b0 << 16) | (b1 << 8) | b2;
            b64.push(B64[((n >> 18) & 63) as usize] as char);
            b64.push(B64[((n >> 12) & 63) as usize] as char);
            b64.push(if chunk.len() > 1 { B64[((n >> 6) & 63) as usize] as char } else { '=' });
            b64.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
        }

        let gltf_json = format!(
            r#"{{
              "asset": {{"version": "2.0"}},
              "scene": 0,
              "scenes": [{{"nodes": [0]}}],
              "nodes": [
                {{"translation": [2.0, 0.0, 0.0], "children": [1]}},
                {{"translation": [0.0, 3.0, 0.0], "mesh": 0}}
              ],
              "materials": [{{"pbrMetallicRoughness": {{"baseColorFactor": [0.8, 0.4, 0.2, 1.0]}}}}],
              "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
              "buffers": [{{"byteLength": 36, "uri": "data:application/octet-stream;base64,{b64}"}}],
              "bufferViews": [{{"buffer": 0, "byteOffset": 0, "byteLength": 36}}],
              "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]}}]
            }}"#
        );

        let tmp = std::env::temp_dir().join(format!("luro_gltf_test_{}.gltf", std::process::id()));
        std::fs::write(&tmp, gltf_json).unwrap();
        let asset = load_gltf_asset(&tmp).expect("load gltf asset");
        let _ = std::fs::remove_file(&tmp);

        assert_eq!(asset.mesh.vertices.len(), 3);
        let p0 = asset.mesh.vertices[0].position;
        assert!((p0[0] - 2.0).abs() < 1e-4 && (p0[1] - 3.0).abs() < 1e-4);
        assert!((asset.mesh.vertices[0].color[0] - 0.8).abs() < 1e-4);
    }
}
