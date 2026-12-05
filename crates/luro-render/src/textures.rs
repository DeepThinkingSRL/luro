//! Deterministic Procedural PBR Texture Synthesizer (Albedo + Normal Map pairs, 0 AI tokens).

#[derive(Debug, Clone)]
pub struct ProceduralPbrTexture {
    pub width: u32,
    pub height: u32,
    pub albedo_rgba: Vec<u8>,
    pub normal_rgba: Vec<u8>,
}

fn hash2(x: i32, y: i32, seed: u32) -> f32 {
    let mut n = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) as u32 ^ seed;
    n = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((n ^ (n >> 16)) as f32) / (u32::MAX as f32)
}

fn value_noise_tile(u: f32, v: f32, period: i32, seed: u32) -> f32 {
    let fx = u * period as f32;
    let fy = v * period as f32;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let sx = tx * tx * (3.0 - 2.0 * tx);
    let sy = ty * ty * (3.0 - 2.0 * ty);

    let x0w = x0.rem_euclid(period);
    let x1w = (x0 + 1).rem_euclid(period);
    let y0w = y0.rem_euclid(period);
    let y1w = (y0 + 1).rem_euclid(period);

    let a = hash2(x0w, y0w, seed);
    let b = hash2(x1w, y0w, seed);
    let c = hash2(x0w, y1w, seed);
    let d = hash2(x1w, y1w, seed);

    let top = a + (b - a) * sx;
    let bot = c + (d - c) * sx;
    top + (bot - top) * sy
}

fn fbm_tile(u: f32, v: f32, base_period: i32, seed: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.55;
    let mut p = base_period;
    for oct in 0..4 {
        sum += value_noise_tile(u, v, p, seed.wrapping_add(oct * 101)) * amp;
        p *= 2;
        amp *= 0.5;
    }
    sum
}

fn height_to_normal(heights: &[f32], w: usize, h: usize, strength: f32) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        let ym = (y + h - 1) % h;
        let yp = (y + 1) % h;
        for x in 0..w {
            let xm = (x + w - 1) % w;
            let xp = (x + 1) % w;

            let hl = heights[y * w + xm];
            let hr = heights[y * w + xp];
            let hd = heights[ym * w + x];
            let hu = heights[yp * w + x];

            let dx = (hl - hr) * strength;
            let dy = (hd - hu) * strength;
            let n = glam::Vec3::new(dx, dy, 1.0).normalize();

            let idx = (y * w + x) * 4;
            out[idx] = ((n.x * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            out[idx + 1] = ((n.y * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            out[idx + 2] = ((n.z * 0.5 + 0.5) * 255.0).clamp(0.0, 255.0) as u8;
            out[idx + 3] = 255;
        }
    }
    out
}

pub fn generate_pbr_texture(kind: &str) -> ProceduralPbrTexture {
    let size = 256usize;
    let mut albedo = vec![255u8; size * size * 4];
    let mut heights = vec![0.5f32; size * size];
    let normal_strength: f32;

    match kind {
        "tex://grass" => {
            normal_strength = 3.8;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let macro_n = fbm_tile(u, v, 6, 11);
                    let mid_n = fbm_tile(u, v, 16, 29);
                    let blades = value_noise_tile(u, v, 64, 37);
                    let h = macro_n * 0.45 + mid_n * 0.30 + blades * 0.25;
                    heights[y * size + x] = h;

                    let idx = (y * size + x) * 4;
                    albedo[idx] = ((0.60 + h * 0.24) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = ((0.74 + h * 0.22) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = ((0.55 + macro_n * 0.16) * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://stone" => {
            normal_strength = 6.2;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let row = (v * 6.0).floor() as i32;
                    let col = (u * 4.0 + if row % 2 == 0 { 0.0 } else { 0.5 }).floor() as i32;
                    let u_off = (u * 4.0 + if row % 2 == 0 { 0.0 } else { 0.5 }).fract();
                    let v_off = (v * 6.0).fract();
                    // Smooth bevel edge into mortar joints
                    let edge_x = (u_off.min(1.0 - u_off) / 0.075).clamp(0.0, 1.0);
                    let edge_y = (v_off.min(1.0 - v_off) / 0.10).clamp(0.0, 1.0);
                    let bevel = edge_x.min(edge_y);
                    let mortar = 0.14 + 0.86 * bevel * bevel * (3.0 - 2.0 * bevel);
                    let block_tint = 0.88 + hash2(col.rem_euclid(4), row.rem_euclid(6), 99) * 0.22;
                    let grain = fbm_tile(u, v, 16, 73);
                    let h = mortar * (0.62 + grain * 0.38);
                    heights[y * size + x] = h;

                    let tone = (0.50 + h * 0.45) * block_tint;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = (tone * 238.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = (tone * 242.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = (tone * 250.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://wood" => {
            normal_strength = 4.6;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let plank_id = (v * 5.0).floor() as i32;
                    let v_off = (v * 5.0).fract();
                    let seam_t = (v_off.min(1.0 - v_off) / 0.06).clamp(0.0, 1.0);
                    let plank_seam = 0.18 + 0.82 * seam_t;
                    let plank_tint = 0.88 + hash2(plank_id, 3, 141) * 0.22;
                    let warp = fbm_tile(u, v, 6, 91) * 5.5;
                    let grain = ((u * 26.0 + warp).sin() * 0.5 + 0.5) * 0.32 + 0.68;
                    let fine = value_noise_tile(u, v * 0.25, 48, 211) * 0.12 + 0.88;
                    let h = plank_seam * grain * fine;
                    heights[y * size + x] = h;

                    let idx = (y * size + x) * 4;
                    albedo[idx] = ((0.64 + h * 0.32) * plank_tint * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = ((0.55 + h * 0.29) * plank_tint * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = ((0.44 + h * 0.24) * plank_tint * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://metal" => {
            normal_strength = 4.2;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let brushed = value_noise_tile(u * 0.20, v, 64, 131) * 0.14 + 0.86;
                    let edge = (u.min(1.0 - u).min(v.min(1.0 - v)) / 0.04).clamp(0.0, 1.0);
                    let border = 0.45 + 0.55 * edge;
                    let h = brushed * border;
                    heights[y * size + x] = h;

                    let c = (h * 246.0).clamp(0.0, 255.0) as u8;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = c;
                    albedo[idx + 1] = (c as f32 * 1.01).min(255.0) as u8;
                    albedo[idx + 2] = (c as f32 * 1.04).min(255.0) as u8;
                }
            }
        }
        "tex://crystal" => {
            normal_strength = 6.0;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let facet = ((u * 8.0 + v * 5.0).sin().abs() * 0.5 + fbm_tile(u, v, 8, 211) * 0.5).clamp(0.0, 1.0);
                    heights[y * size + x] = facet;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = ((0.72 + facet * 0.28) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = ((0.88 + facet * 0.12) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = 255;
                }
            }
        }
        _ => {
            normal_strength = 2.0;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let h = fbm_tile(u, v, 8, 5);
                    heights[y * size + x] = h;
                    let c = ((0.86 + h * 0.14) * 255.0).clamp(0.0, 255.0) as u8;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = c;
                    albedo[idx + 1] = c;
                    albedo[idx + 2] = c;
                }
            }
        }
    }

    let normal_rgba = height_to_normal(&heights, size, size, normal_strength);
    ProceduralPbrTexture {
        width: size as u32,
        height: size as u32,
        albedo_rgba: albedo,
        normal_rgba,
    }
}
