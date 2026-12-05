use bytemuck::{Pod, Zeroable};
use std::f32::consts::PI;
use std::path::Path;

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

pub fn cube() -> MeshData {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        // +Z
        ([0.0, 0.0, 1.0], [[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]]),
        // -Z
        ([0.0, 0.0, -1.0], [[0.5, -0.5, -0.5], [-0.5, -0.5, -0.5], [-0.5, 0.5, -0.5], [0.5, 0.5, -0.5]]),
        // +X
        ([1.0, 0.0, 0.0], [[0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]]),
        // -X
        ([-1.0, 0.0, 0.0], [[-0.5, -0.5, -0.5], [-0.5, -0.5, 0.5], [-0.5, 0.5, 0.5], [-0.5, 0.5, -0.5]]),
        // +Y
        ([0.0, 1.0, 0.0], [[-0.5, 0.5, 0.5], [0.5, 0.5, 0.5], [0.5, 0.5, -0.5], [-0.5, 0.5, -0.5]]),
        // -Y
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

pub fn sphere(segments: u32, rings: u32) -> MeshData {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let phi = v * PI;
        for s in 0..=segments {
            let u = s as f32 / segments as f32;
            let theta = u * 2.0 * PI;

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
            let theta = u * 2.0 * PI;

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
    let apex = [0.0, 0.5, 0.0];
    let b0 = [-0.5, -0.5, 0.5];
    let b1 = [0.5, -0.5, 0.5];
    let b2 = [0.5, -0.5, -0.5];
    let b3 = [-0.5, -0.5, -0.5];

    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    let mut push_tri = |a: [f32; 3], b: [f32; 3], c: [f32; 3]| {
        let va = glam::Vec3::from_array(a);
        let vb = glam::Vec3::from_array(b);
        let vc = glam::Vec3::from_array(c);
        let n = (vb - va).cross(vc - va).normalize_or_zero().to_array();
        let base = vertices.len() as u32;
        vertices.push(Vertex3D { position: a, normal: n, uv: [0.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: b, normal: n, uv: [1.0, 1.0], color: WHITE });
        vertices.push(Vertex3D { position: c, normal: n, uv: [0.5, 0.0], color: WHITE });
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    };

    push_tri(b0, b1, apex);
    push_tri(b1, b2, apex);
    push_tri(b2, b3, apex);
    push_tri(b3, b0, apex);
    // Base
    push_tri(b0, b3, b2);
    push_tri(b0, b2, b1);

    MeshData { vertices, indices }
}

/// Deterministic procedural heightmap terrain mesh (0 AI tokens!).
pub fn procedural_terrain(grid_size: usize, amplitude: f32) -> MeshData {
    let n = grid_size.max(4);
    let mut heights = vec![0.0f32; n * n];

    for z in 0..n {
        for x in 0..n {
            let fx = (x as f32 / (n - 1) as f32) * 2.0 - 1.0;
            let fz = (z as f32 / (n - 1) as f32) * 2.0 - 1.0;
            // Deterministic layered trigonometric fBm hills (flat center for spawning)
            let dist = (fx * fx + fz * fz).sqrt();
            let edge_mask = ((dist - 0.25) / 0.75).clamp(0.0, 1.0);
            let h = ((fx * 4.5).sin() * (fz * 4.5).cos() * 0.6
                + (fx * 9.0 + fz * 6.0).sin() * 0.25
                + (fx * 17.0 - fz * 13.0).cos() * 0.15)
                * amplitude
                * edge_mask;
            heights[z * n + x] = h;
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
            let normal = glam::Vec3::new((hl - hr) * (n as f32) * 0.5, 1.0, (hd - hu) * (n as f32) * 0.5)
                .normalize_or_zero()
                .to_array();

            // Subtle altitude tinting (valley grass -> highland stone)
            let shade = ((py / amplitude.max(0.01)) * 0.5 + 0.5).clamp(0.0, 1.0);
            let color = [
                0.75 + shade * 0.25,
                0.85 + shade * 0.15,
                0.75 + shade * 0.20,
                1.0,
            ];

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

/// Real glTF 2.0 / GLB mesh loader combining all primitives into a single GPU-ready `MeshData`.
pub fn load_gltf_mesh(path: impl AsRef<Path>) -> Result<MeshData, String> {
    let (doc, buffers, _images) =
        gltf::import(path.as_ref()).map_err(|e| format!("glTF import failed: {e}"))?;

    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    for mesh in doc.meshes() {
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

            let base = vertices.len() as u32;
            for i in 0..pos_vec.len() {
                vertices.push(Vertex3D {
                    position: pos_vec[i],
                    normal: *norm_vec.get(i).unwrap_or(&[0.0, 1.0, 0.0]),
                    uv: *uv_vec.get(i).unwrap_or(&[0.0, 0.0]),
                    color: WHITE,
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

    if vertices.is_empty() {
        return Err("glTF file contained no renderable mesh primitives".into());
    }

    Ok(MeshData { vertices, indices })
}
