//! HDRI Equirectangular Skybox & IBL Loader (`.hdr` Radiance RGBE + `.png`/`.jpg` + Studio Presets).
//!
//! Zero external crate dependencies: decodes Radiance RGBE `.hdr` (standard & RLE scanlines)
//! and converts linear HDR RGB values to IEEE-754 half-float (`Rgba16Float`) for `wgpu`.

use glam::Vec3;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdriPreset {
    ProceduralSky,
    StudioSoftbox,
    GoldenCanyon,
    CyberNeonDome,
}

impl HdriPreset {
    pub fn label(&self) -> &'static str {
        match self {
            HdriPreset::ProceduralSky => "Cielo Fisico 3D (Nubes)",
            HdriPreset::StudioSoftbox => "HDRI Studio Softbox",
            HdriPreset::GoldenCanyon => "HDRI Golden Sunset",
            HdriPreset::CyberNeonDome => "HDRI Cyber Neon",
        }
    }

    pub fn all() -> &'static [HdriPreset] {
        &[
            HdriPreset::ProceduralSky,
            HdriPreset::StudioSoftbox,
            HdriPreset::GoldenCanyon,
            HdriPreset::CyberNeonDome,
        ]
    }
}

#[derive(Debug, Clone)]
pub struct HdriImage {
    pub width: u32,
    pub height: u32,
    /// Linear HDR RGBA values encoded as IEEE-754 `f16` (`u16` per channel, 8 bytes/pixel) for `Rgba16Float`.
    pub rgba16f: Vec<u16>,
}

/// Converts an `f32` to IEEE-754 binary16 (`f16`) bits cleanly without external crates.
pub fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;

    if exp == 255 {
        return sign | 0x7c00 | if mant != 0 { 0x0200 } else { 0 };
    }
    let new_exp = exp - 127 + 15;
    if new_exp >= 31 {
        return sign | 0x7c00;
    }
    if new_exp <= 0 {
        if new_exp < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (1 - new_exp + 13);
        return sign | (m as u16);
    }
    sign | ((new_exp as u16) << 10) | ((mant >> 13) as u16)
}

fn rgbe_to_linear(r: u8, g: u8, b: u8, e: u8) -> [f32; 3] {
    if e == 0 {
        return [0.0, 0.0, 0.0];
    }
    let scale = 2.0_f32.powi((e as i32) - 128 - 8);
    [
        (r as f32 + 0.5) * scale,
        (g as f32 + 0.5) * scale,
        (b as f32 + 0.5) * scale,
    ]
}

/// Decodes a Radiance `.hdr` (RGBE) byte buffer supporting both uncompressed and adaptive RLE scanlines.
pub fn decode_radiance_hdr(bytes: &[u8]) -> Result<HdriImage, String> {
    let mut pos = 0usize;
    let mut read_line = || -> Option<String> {
        if pos >= bytes.len() {
            return None;
        }
        let start = pos;
        while pos < bytes.len() && bytes[pos] != b'\n' {
            pos += 1;
        }
        let line = String::from_utf8_lossy(&bytes[start..pos]).trim_end_matches('\r').to_string();
        if pos < bytes.len() {
            pos += 1;
        }
        Some(line)
    };

    let first = read_line().ok_or_else(|| "Empty .hdr file".to_string())?;
    if !first.starts_with("#?RADIANCE") && !first.starts_with("#?RGBE") {
        return Err(format!("Unsupported HDR header: {first}"));
    }

    // Skip metadata lines until blank line
    while let Some(line) = read_line() {
        if line.is_empty() {
            break;
        }
    }

    // Parse resolution line e.g. `-Y 512 +X 1024`
    let res_line = read_line().ok_or_else(|| "Missing HDR resolution line".to_string())?;
    let tokens: Vec<&str> = res_line.split_whitespace().collect();
    if tokens.len() < 4 {
        return Err(format!("Malformed HDR resolution line: {res_line}"));
    }
    let height: usize = tokens[1].parse().map_err(|_| "Invalid HDR height".to_string())?;
    let width: usize = tokens[3].parse().map_err(|_| "Invalid HDR width".to_string())?;
    if width == 0 || height == 0 || width > 8192 || height > 4096 {
        return Err(format!("Unsupported HDR dimensions: {width}x{height}"));
    }

    let mut rgba16f = Vec::with_capacity(width * height * 4);
    let mut scanline = vec![0u8; width * 4];

    for _y in 0..height {
        if pos + 4 > bytes.len() {
            return Err("Unexpected EOF in HDR pixel data".into());
        }
        let b0 = bytes[pos];
        let b1 = bytes[pos + 1];
        let b2 = bytes[pos + 2];
        let b3 = bytes[pos + 3];

        let is_new_rle = b0 == 2 && b1 == 2 && (b2 & 0x80) == 0 && (((b2 as usize) << 8) | b3 as usize) == width;
        if is_new_rle {
            pos += 4;
            for ch in 0..4 {
                let mut x = 0usize;
                while x < width {
                    if pos >= bytes.len() {
                        return Err("Truncated HDR RLE stream".into());
                    }
                    let count = bytes[pos] as usize;
                    pos += 1;
                    if count > 128 {
                        let run = count - 128;
                        if pos >= bytes.len() || x + run > width {
                            return Err("Invalid HDR RLE run".into());
                        }
                        let val = bytes[pos];
                        pos += 1;
                        for _ in 0..run {
                            scanline[x * 4 + ch] = val;
                            x += 1;
                        }
                    } else {
                        if pos + count > bytes.len() || x + count > width {
                            return Err("Invalid HDR RLE literal".into());
                        }
                        for _ in 0..count {
                            scanline[x * 4 + ch] = bytes[pos];
                            pos += 1;
                            x += 1;
                        }
                    }
                }
            }
        } else {
            let needed = width * 4;
            if pos + needed > bytes.len() {
                return Err("Truncated uncompressed HDR scanline".into());
            }
            scanline.copy_from_slice(&bytes[pos..pos + needed]);
            pos += needed;
        }

        for x in 0..width {
            let rgb = rgbe_to_linear(
                scanline[x * 4],
                scanline[x * 4 + 1],
                scanline[x * 4 + 2],
                scanline[x * 4 + 3],
            );
            rgba16f.push(f32_to_f16(rgb[0].clamp(0.0, 64.0)));
            rgba16f.push(f32_to_f16(rgb[1].clamp(0.0, 64.0)));
            rgba16f.push(f32_to_f16(rgb[2].clamp(0.0, 64.0)));
            rgba16f.push(f32_to_f16(1.0));
        }
    }

    Ok(HdriImage {
        width: width as u32,
        height: height as u32,
        rgba16f,
    })
}

/// Loads either a Radiance `.hdr` panorama or a standard equirectangular `.png`/`.jpg` skybox.
pub fn load_hdri_from_file(path: impl AsRef<Path>) -> Result<HdriImage, String> {
    let p = path.as_ref();
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if ext == "hdr" {
        let bytes = std::fs::read(p).map_err(|e| format!("Failed to read HDRI '{}': {e}", p.display()))?;
        return decode_radiance_hdr(&bytes);
    }
    let img = image::open(p).map_err(|e| format!("Failed to open skybox image '{}': {e}", p.display()))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgba16f = Vec::with_capacity((w * h * 4) as usize);
    for px in rgba.pixels() {
        // Approximate sRGB -> linear with subtle HDR highlight lift
        for c in 0..3 {
            let s = px[c] as f32 / 255.0;
            let lin = s.powf(2.2) * if s > 0.92 { 2.4 } else { 1.0 };
            rgba16f.push(f32_to_f16(lin));
        }
        rgba16f.push(f32_to_f16(1.0));
    }
    Ok(HdriImage {
        width: w,
        height: h,
        rgba16f,
    })
}

/// Generates a rich synthetic 360° equirectangular HDR environment map (`256×128`, `Rgba16Float`)
/// with true HDR (> 1.0) studio softboxes / sunset sun / neon rings for crisp PBR IBL reflections.
pub fn generate_studio_hdri(preset: HdriPreset) -> HdriImage {
    let width = 256u32;
    let height = 128u32;
    let mut rgba16f = Vec::with_capacity((width * height * 4) as usize);

    for y in 0..height {
        let v = (y as f32 + 0.5) / height as f32;
        let phi = (0.5 - v) * std::f32::consts::PI; // +PI/2 zenith -> -PI/2 nadir
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();

        for x in 0..width {
            let u = (x as f32 + 0.5) / width as f32;
            let theta = (u - 0.5) * std::f32::consts::TAU;
            let dir = Vec3::new(cos_phi * theta.sin(), sin_phi, cos_phi * theta.cos()).normalize();

            let rgb = match preset {
                HdriPreset::StudioSoftbox => {
                    // Clean dark-slate studio cyclorama + 3 bright HDR overhead/side softboxes (like Unreal/Blender LookDev!)
                    let base = if dir.y >= 0.0 {
                        Vec3::new(0.14, 0.17, 0.23).lerp(Vec3::new(0.08, 0.10, 0.14), dir.y.powf(0.6))
                    } else {
                        Vec3::new(0.11, 0.13, 0.17).lerp(Vec3::new(0.04, 0.045, 0.06), (-dir.y).powf(0.7))
                    };
                    let key = Vec3::new(0.62, 0.65, 0.44).normalize();
                    let fill = Vec3::new(-0.70, 0.42, 0.58).normalize();
                    let rim = Vec3::new(-0.15, 0.52, -0.84).normalize();
                    let softbox_key = ((dir.dot(key) - 0.86) / 0.10).clamp(0.0, 1.0).powf(2.0) * 6.5;
                    let softbox_fill = ((dir.dot(fill) - 0.84) / 0.12).clamp(0.0, 1.0).powf(2.0) * 3.2;
                    let softbox_rim = ((dir.dot(rim) - 0.88) / 0.08).clamp(0.0, 1.0).powf(2.0) * 4.5;
                    let horizon_strip = (-dir.y.abs() * 14.0).exp() * 0.35;
                    base + Vec3::new(1.0, 0.96, 0.90) * softbox_key
                        + Vec3::new(0.62, 0.82, 1.0) * softbox_fill
                        + Vec3::new(1.0, 0.78, 0.52) * softbox_rim
                        + Vec3::splat(horizon_strip)
                }
                HdriPreset::GoldenCanyon => {
                    let sun_dir = Vec3::new(0.72, 0.22, -0.66).normalize();
                    let sun_dot = dir.dot(sun_dir).max(0.0);
                    let mut col = if dir.y >= 0.0 {
                        let horizon = Vec3::new(1.18, 0.54, 0.26);
                        let zenith = Vec3::new(0.10, 0.16, 0.36);
                        horizon.lerp(zenith, dir.y.powf(0.45))
                    } else {
                        Vec3::new(0.42, 0.24, 0.16).lerp(Vec3::new(0.08, 0.05, 0.04), (-dir.y).powf(0.6))
                    };
                    let sun_halo = sun_dot.powf(16.0) * 1.8 + sun_dot.powf(220.0) * 14.0;
                    col += Vec3::new(1.0, 0.76, 0.42) * sun_halo;
                    col
                }
                HdriPreset::CyberNeonDome => {
                    let base = if dir.y >= 0.0 {
                        Vec3::new(0.09, 0.06, 0.20).lerp(Vec3::new(0.015, 0.02, 0.06), dir.y.powf(0.5))
                    } else {
                        Vec3::new(0.04, 0.03, 0.08)
                    };
                    let ring_cyan = (-(dir.y - 0.18).abs() * 24.0).exp() * (0.5 + 0.5 * (theta * 3.0).sin()) * 3.8;
                    let ring_magenta = (-(dir.y - 0.05).abs() * 28.0).exp() * (0.5 + 0.5 * (theta * 2.0 + 1.5).cos()) * 3.4;
                    let overhead = ((dir.y - 0.82) / 0.16).clamp(0.0, 1.0).powf(2.0) * 2.2;
                    base + Vec3::new(0.14, 0.92, 1.0) * ring_cyan
                        + Vec3::new(1.0, 0.18, 0.78) * ring_magenta
                        + Vec3::new(0.35, 0.55, 1.0) * overhead
                }
                HdriPreset::ProceduralSky => Vec3::new(0.2, 0.35, 0.55),
            };

            rgba16f.push(f32_to_f16(rgb.x));
            rgba16f.push(f32_to_f16(rgb.y));
            rgba16f.push(f32_to_f16(rgb.z));
            rgba16f.push(f32_to_f16(1.0));
        }
    }

    HdriImage {
        width,
        height,
        rgba16f,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radiance_hdr_decoder_parses_uncompressed_rgbe_image() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n");
        // 4 white pixels at exposure 128 (~0.5..1.0)
        for _ in 0..4 {
            buf.extend_from_slice(&[200, 180, 160, 129]);
        }
        let img = decode_radiance_hdr(&buf).expect("valid RGBE .hdr must decode");
        assert_eq!(img.width, 2);
        assert_eq!(img.height, 2);
        assert_eq!(img.rgba16f.len(), 2 * 2 * 4);
    }

    #[test]
    fn studio_hdri_presets_generate_rgba16f_maps() {
        let img = generate_studio_hdri(HdriPreset::StudioSoftbox);
        assert_eq!(img.width, 256);
        assert_eq!(img.height, 128);
        assert_eq!(img.rgba16f.len(), 256 * 128 * 4);
    }
}
