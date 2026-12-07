//! Procedural Cartoon 2D PNG Sprite & Backdrop Synthesizer for `luro-mcp`.
//!
//! Generates crisp, anti-aliased, dark-outlined 2D game sprites and backgrounds directly
//! to RGBA PNG files using `image::RgbaImage` (zero external assets, 0 AI tokens).

use image::{ImageFormat, Rgba, RgbaImage};
use std::path::Path;

fn blend_px(img: &mut RgbaImage, x: i32, y: i32, src: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 || src[3] == 0 {
        return;
    }
    let dst = img.get_pixel_mut(x as u32, y as u32);
    let sa = src[3] as f32 / 255.0;
    let da = dst[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-4 {
        return;
    }
    for c in 0..3 {
        let v = (src[c] as f32 * sa + dst[c] as f32 * da * (1.0 - sa)) / out_a;
        dst[c] = v.clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).clamp(0.0, 255.0) as u8;
}

fn fill_ellipse(img: &mut RgbaImage, cx: f32, cy: f32, rx: f32, ry: f32, col: [u8; 4]) {
    let x0 = (cx - rx - 1.0).floor() as i32;
    let x1 = (cx + rx + 1.0).ceil() as i32;
    let y0 = (cy - ry - 1.0).floor() as i32;
    let y1 = (cy + ry + 1.0).ceil() as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let nx = (x as f32 - cx) / rx.max(0.5);
            let ny = (y as f32 - cy) / ry.max(0.5);
            let d = (nx * nx + ny * ny).sqrt();
            if d <= 1.0 {
                let aa = ((1.0 - d) * rx.min(ry) * 0.9).clamp(0.0, 1.0);
                let mut c = col;
                c[3] = (col[3] as f32 * aa) as u8;
                blend_px(img, x, y, c);
            }
        }
    }
}

fn fill_outlined_ellipse(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    fill: [u8; 4],
    outline: [u8; 4],
    border: f32,
) {
    fill_ellipse(img, cx, cy, rx + border, ry + border, outline);
    fill_ellipse(img, cx, cy, rx, ry, fill);
}

fn fill_round_rect(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
    r: f32,
    col: [u8; 4],
) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let ix0 = (x0 - 1.0).floor() as i32;
    let ix1 = (x0 + w + 1.0).ceil() as i32;
    let iy0 = (y0 - 1.0).floor() as i32;
    let iy1 = (y0 + h + 1.0).ceil() as i32;
    for y in iy0..=iy1 {
        for x in ix0..=ix1 {
            let px = x as f32;
            let py = y as f32;
            let cx = px.clamp(x0 + r, x0 + w - r);
            let cy = py.clamp(y0 + r, y0 + h - r);
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            if d <= r + 0.5 {
                let aa = ((r + 0.5 - d) * 1.2).clamp(0.0, 1.0);
                let mut c = col;
                c[3] = (col[3] as f32 * aa) as u8;
                blend_px(img, x, y, c);
            }
        }
    }
}

fn fill_triangle(
    img: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    col: [u8; 4],
) {
    let min_x = a.0.min(b.0).min(c.0).floor() as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil() as i32;
    let min_y = a.1.min(b.1).min(c.1).floor() as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil() as i32;
    let edge = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| -> f32 {
        (r.0 - p.0) * (q.1 - p.1) - (r.1 - p.1) * (q.0 - p.0)
    };
    let area = edge(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }
    let sign = area.signum();
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            if edge(a, b, p) * sign >= 0.0
                && edge(b, c, p) * sign >= 0.0
                && edge(c, a, p) * sign >= 0.0
            {
                blend_px(img, x, y, col);
            }
        }
    }
}

fn draw_thick_line(
    img: &mut RgbaImage,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    col: [u8; 4],
) {
    let steps = ((x1 - x0).hypot(y1 - y0) * 2.0).max(4.0) as usize;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = x0 + (x1 - x0) * t;
        let y = y0 + (y1 - y0) * t;
        fill_ellipse(img, x, y, radius, radius, col);
    }
}

/// Generates a named cartoon 2D sprite PNG and saves it to `output_path`.
pub fn generate_sprite_png(kind: &str, output_path: &Path) -> Result<(u32, u32), String> {
    let img = match kind.to_lowercase().as_str() {
        "prehistoric_bg" => build_prehistoric_bg(),
        "flintstone_cart" => build_flintstone_cart(),
        "stone_wheel" => build_stone_wheel(),
        "cannon_barrel" => build_cannon_barrel(),
        "dino_egg" => build_dino_egg(),
        "bomb" => build_bomb(),
        "bird_sheet" => build_bird_sheet(),
        "cloud" => build_cloud(),
        other => {
            return Err(format!(
                "Unknown 2D sprite kind '{other}' (use prehistoric_bg|flintstone_cart|stone_wheel|cannon_barrel|dino_egg|bomb|bird_sheet|cloud)"
            ));
        }
    };
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let dims = img.dimensions();
    img.save_with_format(output_path, ImageFormat::Png)
        .map_err(|e| format!("Failed writing PNG {}: {e}", output_path.display()))?;
    Ok(dims)
}

fn build_prehistoric_bg() -> RgbaImage {
    let (w, h) = (1024u32, 576u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 255]));

    // 1. Warm sunny cartoon sky gradient
    for y in 0..h {
        let t = y as f32 / h as f32;
        let r = (76.0 + t * 145.0).clamp(0.0, 255.0) as u8;
        let g = (178.0 + t * 58.0).clamp(0.0, 255.0) as u8;
        let b = (242.0 - t * 40.0).clamp(0.0, 255.0) as u8;
        for x in 0..w {
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    // Sun glow
    fill_ellipse(&mut img, 845.0, 105.0, 76.0, 76.0, [255, 240, 175, 85]);
    fill_ellipse(&mut img, 845.0, 105.0, 44.0, 44.0, [255, 248, 200, 240]);

    // 2. Distant prehistoric volcano + mesas
    fill_triangle(&mut img, (560.0, 420.0), (725.0, 165.0), (885.0, 420.0), [118, 96, 114, 255]);
    fill_triangle(&mut img, (690.0, 218.0), (725.0, 165.0), (760.0, 218.0), [225, 112, 62, 255]);
    // Volcano smoke puffs
    fill_ellipse(&mut img, 738.0, 140.0, 28.0, 16.0, [235, 228, 224, 155]);
    fill_ellipse(&mut img, 768.0, 115.0, 38.0, 20.0, [235, 228, 224, 115]);

    // Red sandstone canyon mesas (Flintstones Bedrock vibe!)
    fill_round_rect(&mut img, 70.0, 235.0, 220.0, 185.0, 26.0, [188, 122, 92, 255]);
    fill_round_rect(&mut img, 250.0, 285.0, 185.0, 135.0, 22.0, [168, 106, 82, 255]);
    fill_round_rect(&mut img, 860.0, 255.0, 190.0, 165.0, 24.0, [175, 112, 86, 255]);

    // 3. Rolling prehistoric green jungle hills
    fill_ellipse(&mut img, 170.0, 455.0, 280.0, 115.0, [86, 162, 74, 255]);
    fill_ellipse(&mut img, 520.0, 465.0, 340.0, 120.0, [74, 148, 66, 255]);
    fill_ellipse(&mut img, 890.0, 455.0, 280.0, 115.0, [82, 156, 72, 255]);

    // Cartoon prehistoric palm trees on the horizon
    for &(px, py, sc) in &[(135.0_f32, 365.0_f32, 0.9_f32), (430.0, 382.0, 0.75), (925.0, 360.0, 0.95)] {
        draw_thick_line(&mut img, px, py + 72.0 * sc, px - 10.0 * sc, py, 6.0 * sc, [118, 76, 44, 255]);
        for &(dx, dy) in &[(-34.0, -6.0), (34.0, -4.0), (-26.0, -24.0), (26.0, -22.0), (0.0, -30.0)] {
            fill_ellipse(&mut img, px - 10.0 * sc + dx * sc, py + dy * sc, 24.0 * sc, 9.0 * sc, [54, 132, 52, 255]);
        }
    }

    // 4. Foreground stone-age sandy dirt road where the wooden vehicle rolls
    for y in 446..h {
        let t = (y - 446) as f32 / (h - 446) as f32;
        let r = (204.0 - t * 38.0) as u8;
        let g = (156.0 - t * 34.0) as u8;
        let b = (96.0 - t * 24.0) as u8;
        for x in 0..w {
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    // Grass verge strip + scattered stone pebbles
    fill_round_rect(&mut img, 0.0, 434.0, w as f32, 18.0, 4.0, [68, 146, 58, 255]);
    for i in 0..18 {
        let rx = 38.0 + (i as f32) * 57.0;
        let ry = 472.0 + ((i * 29) % 72) as f32;
        fill_ellipse(&mut img, rx, ry, 14.0, 6.0, [156, 122, 82, 210]);
    }
    img
}

fn build_flintstone_cart() -> RgbaImage {
    let (w, h) = (384u32, 256u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ink = [42, 26, 16, 255];
    let wood_dark = [122, 72, 34, 255];
    let wood_mid = [166, 102, 50, 255];
    let wood_hi = [202, 134, 72, 255];

    // 1. Rear wooden canopy posts (left/back & center) + leafy/animal-skin Flintstones awning
    fill_round_rect(&mut img, 174.0, 46.0, 18.0, 128.0, 6.0, ink);
    fill_round_rect(&mut img, 178.0, 50.0, 10.0, 120.0, 4.0, wood_mid);
    fill_round_rect(&mut img, 286.0, 52.0, 18.0, 122.0, 6.0, ink);
    fill_round_rect(&mut img, 290.0, 56.0, 10.0, 114.0, 4.0, wood_mid);

    // Tattered orange/tan Flintstones roof canopy over the driver!
    fill_round_rect(&mut img, 152.0, 26.0, 172.0, 34.0, 14.0, ink);
    fill_round_rect(&mut img, 158.0, 31.0, 160.0, 24.0, 11.0, [238, 152, 52, 255]);
    fill_round_rect(&mut img, 166.0, 35.0, 144.0, 10.0, 5.0, [252, 194, 96, 255]);
    // Dark leopard spots on canopy
    for &(sx, sy) in &[(186.0, 43.0), (222.0, 40.0), (264.0, 44.0), (294.0, 41.0)] {
        fill_ellipse(&mut img, sx, sy, 8.0, 5.0, [102, 54, 22, 230]);
    }

    // 2. Cheerful Prehistoric Caveman Driver sitting in the middle-front
    // Spotted orange caveman tunic torso
    fill_outlined_ellipse(&mut img, 234.0, 142.0, 28.0, 34.0, [238, 126, 36, 255], ink, 4.0);
    fill_ellipse(&mut img, 226.0, 138.0, 6.0, 5.0, [64, 34, 16, 255]);
    fill_ellipse(&mut img, 244.0, 149.0, 5.0, 4.0, [64, 34, 16, 255]);
    // Head + cheerful face + spiky dark caveman hair + blue tie!
    fill_outlined_ellipse(&mut img, 238.0, 96.0, 24.0, 24.0, [246, 196, 152, 255], ink, 4.0);
    fill_ellipse(&mut img, 230.0, 77.0, 24.0, 13.0, [38, 28, 26, 255]);
    fill_triangle(&mut img, (214.0, 74.0), (222.0, 58.0), (234.0, 74.0), [38, 28, 26, 255]);
    fill_triangle(&mut img, (232.0, 74.0), (244.0, 58.0), (254.0, 74.0), [38, 28, 26, 255]);
    // Eye & smile looking right toward incoming birds
    fill_ellipse(&mut img, 248.0, 94.0, 4.5, 5.5, [255, 255, 255, 255]);
    fill_ellipse(&mut img, 250.0, 94.0, 2.3, 3.0, ink);
    draw_thick_line(&mut img, 244.0, 107.0, 254.0, 105.0, 2.2, ink);
    // Blue prehistoric necktie
    fill_triangle(&mut img, (240.0, 118.0), (252.0, 138.0), (234.0, 138.0), [42, 146, 228, 255]);

    // 3. Rear Egg Nest Basket (left side of the cart, holding the 5 large eggs!)
    fill_round_rect(&mut img, 22.0, 128.0, 164.0, 58.0, 12.0, ink);
    fill_round_rect(&mut img, 28.0, 134.0, 152.0, 46.0, 9.0, wood_dark);
    // Straw hay bed inside the rear egg carrier
    for i in 0..8 {
        let sx = 38.0 + (i as f32) * 18.0;
        fill_ellipse(&mut img, sx, 138.0, 14.0, 8.0, [232, 194, 78, 255]);
    }
    // Vertical wooden slats on egg crate
    for i in 0..5 {
        let lx = 36.0 + (i as f32) * 32.0;
        fill_round_rect(&mut img, lx, 136.0, 12.0, 42.0, 4.0, wood_hi);
    }

    // 4. Main Wooden Log Chassis Beams (Flintstones log-car body!)
    fill_round_rect(&mut img, 14.0, 168.0, 352.0, 44.0, 18.0, ink);
    fill_round_rect(&mut img, 20.0, 174.0, 340.0, 32.0, 14.0, wood_mid);
    fill_round_rect(&mut img, 28.0, 178.0, 324.0, 10.0, 5.0, wood_hi);
    // Log cross-section endcap on front & rear
    fill_outlined_ellipse(&mut img, 352.0, 190.0, 13.0, 16.0, [218, 168, 108, 255], ink, 3.5);
    fill_ellipse(&mut img, 352.0, 190.0, 6.0, 8.0, wood_dark);

    // Front cannon wooden pedestal mount
    fill_round_rect(&mut img, 282.0, 138.0, 62.0, 38.0, 10.0, ink);
    fill_round_rect(&mut img, 287.0, 143.0, 52.0, 28.0, 7.0, wood_dark);
    fill_round_rect(&mut img, 292.0, 147.0, 42.0, 9.0, 4.0, wood_hi);

    // Rope lashings tying the wooden logs together
    for &rx in &[176.0, 290.0] {
        fill_round_rect(&mut img, rx, 166.0, 16.0, 48.0, 5.0, [216, 182, 114, 255]);
        draw_thick_line(&mut img, rx + 2.0, 176.0, rx + 14.0, 182.0, 1.8, ink);
        draw_thick_line(&mut img, rx + 2.0, 192.0, rx + 14.0, 198.0, 1.8, ink);
    }

    img
}

fn build_stone_wheel() -> RgbaImage {
    let (w, h) = (128u32, 128u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ink = [38, 36, 40, 255];
    fill_outlined_ellipse(&mut img, 64.0, 64.0, 54.0, 54.0, [142, 146, 152, 255], ink, 5.0);
    fill_ellipse(&mut img, 56.0, 54.0, 40.0, 38.0, [168, 172, 178, 255]);
    // Chiseled stone cracks / bevels so wheel rotation is super visible!
    for i in 0..6 {
        let ang = (i as f32 / 6.0) * std::f32::consts::TAU;
        let x1 = 64.0 + ang.cos() * 24.0;
        let y1 = 64.0 + ang.sin() * 24.0;
        let x2 = 64.0 + ang.cos() * 48.0;
        let y2 = 64.0 + ang.sin() * 48.0;
        draw_thick_line(&mut img, x1, y1, x2, y2, 3.0, [96, 100, 108, 255]);
    }
    // Center wooden axle peg
    fill_outlined_ellipse(&mut img, 64.0, 64.0, 16.0, 16.0, [168, 108, 52, 255], ink, 4.0);
    fill_ellipse(&mut img, 60.0, 60.0, 6.0, 6.0, [212, 154, 92, 255]);
    img
}

fn build_cannon_barrel() -> RgbaImage {
    let (w, h) = (220u32, 96u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ink = [26, 28, 34, 255];
    // Rear breech knob (at center-left so rotating around center aims cleanly!)
    fill_outlined_ellipse(&mut img, 34.0, 48.0, 18.0, 18.0, [74, 80, 92, 255], ink, 4.0);
    // Main tapered iron-stone cannon tube pointing RIGHT (+X)
    fill_round_rect(&mut img, 38.0, 20.0, 152.0, 56.0, 16.0, ink);
    fill_round_rect(&mut img, 44.0, 25.0, 140.0, 46.0, 12.0, [68, 74, 88, 255]);
    // Specular highlight stripe along top of barrel
    fill_round_rect(&mut img, 52.0, 30.0, 124.0, 11.0, 5.0, [122, 132, 152, 255]);
    // Golden/brass decorative reinforcement rings
    fill_round_rect(&mut img, 96.0, 19.0, 14.0, 58.0, 4.0, [224, 172, 54, 255]);
    fill_round_rect(&mut img, 174.0, 15.0, 26.0, 66.0, 8.0, ink);
    fill_round_rect(&mut img, 179.0, 20.0, 16.0, 56.0, 5.0, [236, 186, 62, 255]);
    // Dark muzzle bore on right edge
    fill_ellipse(&mut img, 199.0, 48.0, 8.0, 22.0, [18, 20, 26, 255]);
    img
}

fn build_dino_egg() -> RgbaImage {
    let (w, h) = (128u32, 160u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ink = [52, 40, 32, 255];
    // Egg silhouette (wider at bottom, gently pointed at top)
    fill_outlined_ellipse(&mut img, 64.0, 88.0, 46.0, 56.0, [248, 240, 214, 255], ink, 5.0);
    fill_outlined_ellipse(&mut img, 64.0, 68.0, 36.0, 46.0, [248, 240, 214, 255], ink, 5.0);
    // Clean interior repaint to merge ovals seamlessly
    fill_ellipse(&mut img, 64.0, 88.0, 45.0, 55.0, [248, 240, 214, 255]);
    fill_ellipse(&mut img, 64.0, 68.0, 35.0, 45.0, [248, 240, 214, 255]);
    // Warm underside shadow
    fill_ellipse(&mut img, 72.0, 108.0, 32.0, 28.0, [226, 210, 176, 180]);
    // Classic dinosaur egg spots (teal-green & terracotta)
    fill_ellipse(&mut img, 48.0, 68.0, 10.0, 12.0, [92, 178, 128, 235]);
    fill_ellipse(&mut img, 82.0, 96.0, 13.0, 10.0, [92, 178, 128, 235]);
    fill_ellipse(&mut img, 46.0, 112.0, 9.0, 8.0, [214, 134, 72, 225]);
    fill_ellipse(&mut img, 76.0, 52.0, 7.0, 7.0, [214, 134, 72, 225]);
    // Glossy white cartoon highlight
    fill_ellipse(&mut img, 48.0, 48.0, 8.0, 14.0, [255, 255, 255, 215]);
    img
}

fn build_bomb() -> RgbaImage {
    let (w, h) = (96u32, 96u32);
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
    let ink = [16, 18, 24, 255];
    // Main round black cartoon bomb
    fill_outlined_ellipse(&mut img, 46.0, 56.0, 30.0, 30.0, [38, 42, 54, 255], ink, 4.0);
    fill_ellipse(&mut img, 36.0, 46.0, 10.0, 8.0, [112, 122, 146, 220]);
    fill_ellipse(&mut img, 34.0, 44.0, 4.5, 4.0, [220, 230, 250, 220]);
    // Metal cap + lit spark fuse
    fill_round_rect(&mut img, 38.0, 20.0, 16.0, 10.0, 3.0, [118, 124, 138, 255]);
    draw_thick_line(&mut img, 46.0, 20.0, 64.0, 10.0, 3.0, [196, 152, 92, 255]);
    // Glowing orange & yellow fuse spark star
    fill_ellipse(&mut img, 68.0, 10.0, 11.0, 11.0, [255, 110, 24, 220]);
    fill_ellipse(&mut img, 68.0, 10.0, 6.0, 6.0, [255, 242, 120, 255]);
    img
}

fn draw_bird_frame(img: &mut RgbaImage, ox: f32, wings_up: bool) {
    let ink = [38, 20, 26, 255];
    let body = [214, 68, 76, 255]; // Vibrant crimson prehistoric bird!
    let wing = [168, 42, 62, 255];
    let belly = [248, 176, 104, 255];

    // Tail feathers on right (bird flies RIGHT -> LEFT!)
    fill_triangle(
        img,
        (ox + 132.0, 74.0),
        (ox + 178.0, 54.0),
        (ox + 172.0, 88.0),
        wing,
    );
    // Back wing
    if wings_up {
        fill_triangle(img, (ox + 78.0, 68.0), (ox + 124.0, 12.0), (ox + 138.0, 68.0), wing);
    } else {
        fill_triangle(img, (ox + 78.0, 82.0), (ox + 128.0, 134.0), (ox + 138.0, 80.0), wing);
    }

    // Main plump body + light belly
    fill_outlined_ellipse(img, ox + 96.0, 76.0, 44.0, 24.0, body, ink, 4.0);
    fill_ellipse(img, ox + 92.0, 86.0, 28.0, 11.0, belly);

    // Prehistoric head crest & face on LEFT side
    fill_triangle(img, (ox + 58.0, 56.0), (ox + 92.0, 40.0), (ox + 76.0, 68.0), wing);
    fill_outlined_ellipse(img, ox + 56.0, 68.0, 20.0, 18.0, body, ink, 4.0);
    // Fierce yellow hooked beak pointing LEFT!
    fill_triangle(img, (ox + 40.0, 60.0), (ox + 8.0, 72.0), (ox + 40.0, 80.0), ink);
    fill_triangle(img, (ox + 40.0, 63.0), (ox + 14.0, 72.0), (ox + 40.0, 77.0), [248, 198, 46, 255]);
    // Determined cartoon eye
    fill_ellipse(img, ox + 50.0, 64.0, 6.5, 6.5, [255, 255, 255, 255]);
    fill_ellipse(img, ox + 48.0, 64.0, 3.0, 3.2, ink);
    draw_thick_line(img, ox + 44.0, 56.0, ox + 58.0, 60.0, 2.2, ink);

    // Front flapping wing (clear silhouette contrast between Frame 0 UP & Frame 1 DOWN)
    if wings_up {
        fill_triangle(img, (ox + 72.0, 72.0), (ox + 102.0, 8.0), (ox + 126.0, 68.0), ink);
        fill_triangle(img, (ox + 77.0, 70.0), (ox + 102.0, 16.0), (ox + 120.0, 66.0), body);
    } else {
        fill_triangle(img, (ox + 72.0, 80.0), (ox + 106.0, 138.0), (ox + 126.0, 80.0), ink);
        fill_triangle(img, (ox + 77.0, 82.0), (ox + 106.0, 130.0), (ox + 120.0, 82.0), body);
    }

    // Grabbing yellow talons underneath (for carrying stolen dino eggs!)
    draw_thick_line(img, ox + 86.0, 96.0, ox + 80.0, 114.0, 3.0, [242, 184, 42, 255]);
    draw_thick_line(img, ox + 104.0, 96.0, ox + 98.0, 114.0, 3.0, [242, 184, 42, 255]);
}

fn build_bird_sheet() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(384, 144, Rgba([0, 0, 0, 0]));
    draw_bird_frame(&mut img, 0.0, true);
    draw_bird_frame(&mut img, 192.0, false);
    img
}

fn build_cloud() -> RgbaImage {
    let mut img = RgbaImage::from_pixel(220, 100, Rgba([0, 0, 0, 0]));
    let col = [252, 250, 244, 232];
    fill_ellipse(&mut img, 72.0, 58.0, 46.0, 28.0, col);
    fill_ellipse(&mut img, 114.0, 44.0, 54.0, 34.0, col);
    fill_ellipse(&mut img, 158.0, 60.0, 42.0, 26.0, col);
    fill_round_rect(&mut img, 56.0, 56.0, 112.0, 28.0, 12.0, col);
    img
}
