//! Editable Terrain Heightfield with real-time sculpting brushes and height sampling.

use crate::mesh::{MeshData, Vertex3D};
use glam::Vec3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainBrush {
    Raise,
    Lower,
    Smooth,
    Flatten,
    PaintGrass,
    PaintDirt,
    PaintStone,
    PaintSnow,
}

impl TerrainBrush {
    /// Returns an RGBA ring highlight color for the 3D terrain brush overlay.
    pub fn ring_color(self) -> [f32; 4] {
        match self {
            TerrainBrush::Raise | TerrainBrush::Lower | TerrainBrush::Smooth | TerrainBrush::Flatten => {
                [1.0, 0.72, 0.18, 0.95]
            }
            TerrainBrush::PaintGrass => [0.24, 0.92, 0.42, 0.95],
            TerrainBrush::PaintDirt => [0.85, 0.58, 0.32, 0.95],
            TerrainBrush::PaintStone => [0.68, 0.74, 0.84, 0.95],
            TerrainBrush::PaintSnow => [0.92, 0.96, 1.0, 0.95],
        }
    }
}

#[derive(Debug, Clone)]
pub struct EditableTerrain {
    pub grid_size: usize,
    pub world_size: f32,
    pub heights: Vec<f32>,
    /// Per-vertex 4-layer splatmap paint weights: `[grass, dirt_path, stone, snow]`.
    pub splat_weights: Vec<[f32; 4]>,
}

impl EditableTerrain {
    pub fn from_data(data: Option<&luro_core::TerrainHeightData>, fallback_grid: usize) -> Self {
        if let Some(td) = data {
            let n = td.grid_size as usize;
            if n >= 4 && n.checked_mul(n) == Some(td.heights.len())
                && td.world_size.is_finite() && td.world_size > 0.0
            {
                return Self {
                    grid_size: n,
                    world_size: td.world_size,
                    heights: td.heights.clone(),
                    splat_weights: if td.splat_weights.len() == td.heights.len() {
                        td.splat_weights.clone()
                    } else {
                        vec![[0.0; 4]; td.heights.len()]
                    },
                };
            }
        }
        Self::default_valley(fallback_grid, 48.0)
    }

    pub fn default_valley(grid_size: usize, world_size: f32) -> Self {
        let n = grid_size.max(8);
        let mut heights = vec![0.0f32; n * n];
        let amplitude = 3.2;

        for z in 0..n {
            for x in 0..n {
                let fx = (x as f32 / (n - 1) as f32) * 2.0 - 1.0;
                let fz = (z as f32 / (n - 1) as f32) * 2.0 - 1.0;
                let dist = (fx * fx + fz * fz).sqrt();
                let edge_mask = ((dist - 0.36) / 0.64).clamp(0.0, 1.0).powf(1.45);
                let h = ((fx * 4.2).sin() * (fz * 4.2).cos() * 0.58
                    + (fx * 8.5 + fz * 5.5).sin() * 0.27
                    + (fx * 15.0 - fz * 11.0).cos() * 0.15)
                    * amplitude
                    * edge_mask
                    + edge_mask * amplitude * 0.55;
                heights[z * n + x] = h.max(0.0);
            }
        }

        Self {
            grid_size: n,
            world_size,
            heights,
            splat_weights: vec![[0.0; 4]; n * n],
        }
    }

    pub fn clear_splats(&mut self) {
        self.splat_weights.fill([0.0; 4]);
    }

    /// Bilinearly samples the exact terrain world Y height at `(world_x, world_z)`.
    pub fn sample_height(&self, world_x: f32, world_z: f32) -> f32 {
        let n = self.grid_size;
        let u = (world_x / self.world_size + 0.5).clamp(0.0, 1.0);
        let v = (world_z / self.world_size + 0.5).clamp(0.0, 1.0);
        let fx = u * (n - 1) as f32;
        let fz = v * (n - 1) as f32;

        let x0 = (fx.floor() as usize).min(n - 1);
        let z0 = (fz.floor() as usize).min(n - 1);
        let x1 = (x0 + 1).min(n - 1);
        let z1 = (z0 + 1).min(n - 1);
        let tx = fx - x0 as f32;
        let tz = fz - z0 as f32;

        let h00 = self.heights[z0 * n + x0];
        let h10 = self.heights[z0 * n + x1];
        let h01 = self.heights[z1 * n + x0];
        let h11 = self.heights[z1 * n + x1];

        let top = h00 + (h10 - h00) * tx;
        let bot = h01 + (h11 - h01) * tx;
        top + (bot - top) * tz
    }

    /// Applies an interactive sculpting brush at `(world_x, world_z)` in real time.
    pub fn sculpt(&mut self, world_x: f32, world_z: f32, radius: f32, strength: f32, brush: TerrainBrush) {
        let n = self.grid_size;
        if self.splat_weights.len() != n * n {
            self.splat_weights.resize(n * n, [0.0; 4]);
        }
        let target_h = self.sample_height(world_x, world_z);
        let prev = self.heights.clone();

        for z in 0..n {
            let wz = ((z as f32 / (n - 1) as f32) - 0.5) * self.world_size;
            for x in 0..n {
                let wx = ((x as f32 / (n - 1) as f32) - 0.5) * self.world_size;
                let dist = ((wx - world_x).powi(2) + (wz - world_z).powi(2)).sqrt();
                if dist >= radius {
                    continue;
                }
                let falloff = (1.0 - dist / radius).powf(1.8);
                let idx = z * n + x;
                match brush {
                    TerrainBrush::Raise => {
                        self.heights[idx] = (self.heights[idx] + strength * falloff).clamp(-4.0, 14.0);
                    }
                    TerrainBrush::Lower => {
                        self.heights[idx] = (self.heights[idx] - strength * falloff).clamp(-4.0, 14.0);
                    }
                    TerrainBrush::Flatten => {
                        let cur = self.heights[idx];
                        self.heights[idx] = cur + (target_h - cur) * (falloff * strength.min(1.0));
                    }
                    TerrainBrush::Smooth => {
                        let xm = x.saturating_sub(1);
                        let xp = (x + 1).min(n - 1);
                        let zm = z.saturating_sub(1);
                        let zp = (z + 1).min(n - 1);
                        let avg = (prev[z * n + xm]
                            + prev[z * n + xp]
                            + prev[zm * n + x]
                            + prev[zp * n + x]
                            + prev[idx])
                            / 5.0;
                        self.heights[idx] = prev[idx] + (avg - prev[idx]) * (falloff * 0.65);
                    }
                    TerrainBrush::PaintGrass
                    | TerrainBrush::PaintDirt
                    | TerrainBrush::PaintStone
                    | TerrainBrush::PaintSnow => {
                        let ch = match brush {
                            TerrainBrush::PaintGrass => 0,
                            TerrainBrush::PaintDirt => 1,
                            TerrainBrush::PaintStone => 2,
                            TerrainBrush::PaintSnow => 3,
                            _ => 0,
                        };
                        let alpha = (falloff * (strength * 2.2).clamp(0.12, 1.0)).clamp(0.0, 0.92);
                        let w = &mut self.splat_weights[idx];
                        for (c, val) in w.iter_mut().enumerate() {
                            let target = if c == ch { 1.0 } else { 0.0 };
                            *val = (*val + (target - *val) * alpha).clamp(0.0, 1.0);
                        }
                    }
                }
            }
        }
    }

    /// Generates GPU-ready `MeshData` normalized to `[-0.5..0.5]` XZ (scaled by entity transform).
    pub fn build_mesh(&self) -> MeshData {
        let n = self.grid_size;
        let mut vertices = Vec::with_capacity(n * n);
        let mut indices = Vec::with_capacity((n - 1) * (n - 1) * 6);
        let cell = self.world_size / (n - 1) as f32;

        for z in 0..n {
            for x in 0..n {
                let u = x as f32 / (n - 1) as f32;
                let v = z as f32 / (n - 1) as f32;
                let px = u - 0.5;
                let pz = v - 0.5;
                let py = self.heights[z * n + x];

                let hl = self.heights[z * n + x.saturating_sub(1)];
                let hr = self.heights[z * n + (x + 1).min(n - 1)];
                let hd = self.heights[z.saturating_sub(1) * n + x];
                let hu = self.heights[(z + 1).min(n - 1) * n + x];
                let normal = Vec3::new((hl - hr) / (2.0 * cell), 1.0, (hd - hu) / (2.0 * cell))
                    .normalize_or_zero();

                // Smooth organic biome blending (sand shore -> lush meadow -> earthy hills -> rocky cliffs -> snow peaks)
                let smooth = |edge0: f32, edge1: f32, val: f32| -> f32 {
                    let t = ((val - edge0) / (edge1 - edge0).max(1e-4)).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                };
                let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
                    [
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        a[2] + (b[2] - a[2]) * t,
                    ]
                };

                let slope = 1.0 - normal.y;
                let patch = ((px * 19.0).sin() * (pz * 17.0).cos() * 0.5 + 0.5) * 0.12 - 0.06;
                let meadow_a = [0.44 + patch, 0.72 + patch * 0.8, 0.36];
                let meadow_b = [0.56 + patch, 0.76 + patch * 0.6, 0.40];
                let sand = [0.80, 0.73, 0.56];
                let cliff = [0.46, 0.48, 0.52];
                let snow = [0.92, 0.94, 0.98];

                let mut rgb = lerp3(meadow_a, meadow_b, smooth(0.3, 2.2, py));
                // Shore sand blend near water level
                let sand_w = 1.0 - smooth(-0.08, 0.38, py);
                rgb = lerp3(rgb, sand, sand_w * 0.85);
                // Rocky cliff blend on steep slopes
                let cliff_w = smooth(0.14, 0.34, slope);
                rgb = lerp3(rgb, cliff, cliff_w);
                // Highland snow on high non-vertical peaks
                let snow_w = smooth(2.8, 4.3, py) * (1.0 - smooth(0.32, 0.55, slope));
                rgb = lerp3(rgb, snow, snow_w);

                // Artist-painted 4-layer splatmap override ([grass, dirt_path, stone, snow])
                if let Some(&w) = self.splat_weights.get(z * n + x) {
                    let sum = w[0] + w[1] + w[2] + w[3];
                    if sum > 0.001 {
                        let inv = 1.0 / sum;
                        let g_col = [0.32 + patch, 0.68 + patch * 0.7, 0.26];
                        let d_col = [0.60 + patch * 0.4, 0.44 + patch * 0.3, 0.27];
                        let s_col = [0.46 + patch * 0.4, 0.48 + patch * 0.4, 0.53];
                        let n_col = [0.94, 0.96, 1.00];
                        let painted = [
                            (g_col[0] * w[0] + d_col[0] * w[1] + s_col[0] * w[2] + n_col[0] * w[3]) * inv,
                            (g_col[1] * w[0] + d_col[1] * w[1] + s_col[1] * w[2] + n_col[1] * w[3]) * inv,
                            (g_col[2] * w[0] + d_col[2] * w[1] + s_col[2] * w[2] + n_col[2] * w[3]) * inv,
                        ];
                        rgb = lerp3(rgb, painted, sum.clamp(0.0, 1.0));
                    }
                }
                let color = [rgb[0], rgb[1], rgb[2], 1.0];

                vertices.push(Vertex3D {
                    position: [px, py, pz],
                    normal: normal.to_array(),
                    uv: [u * 18.0, v * 18.0], // High-density tiled UVs for crisp 256px normal map detail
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_sculpt_raises_height_at_brush_center() {
        let mut t = EditableTerrain::default_valley(32, 48.0);
        let before = t.sample_height(0.0, 0.0);
        t.sculpt(0.0, 0.0, 6.0, 3.0, TerrainBrush::Raise);
        let after = t.sample_height(0.0, 0.0);
        assert!(after > before + 2.0, "Expected sculpted hill > {}, got {}", before + 2.0, after);
    }

    #[test]
    fn terrain_splat_paint_modifies_weights_and_mesh_colors() {
        let mut t = EditableTerrain::default_valley(32, 48.0);
        let mesh_before = t.build_mesh();
        t.sculpt(0.0, 0.0, 5.0, 0.4, TerrainBrush::PaintDirt);
        let center_idx = 16 * 32 + 16;
        assert!(
            t.splat_weights[center_idx][1] > 0.35,
            "Dirt splat channel should increase at brush center, got {:?}",
            t.splat_weights[center_idx]
        );
        let mesh_after = t.build_mesh();
        assert_ne!(
            mesh_before.vertices[center_idx].color,
            mesh_after.vertices[center_idx].color,
            "Painted dirt path must update terrain vertex color"
        );
    }
}
