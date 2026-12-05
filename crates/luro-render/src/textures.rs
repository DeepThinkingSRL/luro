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
    let size = 128usize;
    let mut albedo = vec![255u8; size * size * 4];
    let mut heights = vec![0.5f32; size * size];
    let normal_strength: f32;

    match kind {
        "tex://grass" => {
            normal_strength = 3.2;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let n1 = fbm_tile(u, v, 8, 11);
                    let blades = value_noise_tile(u, v, 32, 37);
                    let h = n1 * 0.65 + blades * 0.35;
                    heights[y * size + x] = h;

                    let idx = (y * size + x) * 4;
                    albedo[idx] = ((0.64 + h * 0.24) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = ((0.76 + h * 0.22) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = ((0.60 + n1 * 0.18) * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://stone" => {
            normal_strength = 5.5;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let row = (v * 6.0).floor() as i32;
                    let u_off = (u * 4.0 + if row % 2 == 0 { 0.0 } else { 0.5 }).fract();
                    let v_off = (v * 6.0).fract();
                    let mortar = if u_off < 0.05 || u_off > 0.95 || v_off < 0.07 || v_off > 0.93 {
                        0.15
                    } else {
                        1.0
                    };
                    let grain = fbm_tile(u, v, 12, 73);
                    let h = mortar * (0.65 + grain * 0.35);
                    heights[y * size + x] = h;

                    let tone = 0.55 + h * 0.42;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = (tone * 245.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = (tone * 248.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = (tone * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://wood" => {
            normal_strength = 4.0;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let plank_seam = if (v * 5.0).fract() < 0.04 { 0.2 } else { 1.0 };
                    let grain = ((u * 22.0 + fbm_tile(u, v, 6, 91) * 5.0).sin() * 0.5 + 0.5) * 0.35 + 0.65;
                    let h = plank_seam * grain;
                    heights[y * size + x] = h;

                    let idx = (y * size + x) * 4;
                    albedo[idx] = ((0.68 + h * 0.30) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 1] = ((0.60 + h * 0.28) * 255.0).clamp(0.0, 255.0) as u8;
                    albedo[idx + 2] = ((0.50 + h * 0.24) * 255.0).clamp(0.0, 255.0) as u8;
                }
            }
        }
        "tex://metal" => {
            normal_strength = 3.8;
            for y in 0..size {
                for x in 0..size {
                    let u = x as f32 / size as f32;
                    let v = y as f32 / size as f32;
                    let brushed = value_noise_tile(u * 0.25, v, 32, 131) * 0.16 + 0.84;
                    let border = if u < 0.03 || u > 0.97 || v < 0.03 || v > 0.97 { 0.55 } else { 1.0 };
                    let h = brushed * border;
                    heights[y * size + x] = h;

                    let c = (h * 250.0).clamp(0.0, 255.0) as u8;
                    let idx = (y * size + x) * 4;
                    albedo[idx] = c;
                    albedo[idx + 1] = c;
                    albedo[idx + 2] = (c as f32 * 1.02).min(255.0) as u8;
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
