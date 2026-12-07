//! Reusable AAA Sculpted UI Sprite Atlas ("Obsidian & Sacred Gold"), Keyword Icons,
//! and 512x512 PBR Arena Texture Synthesizer (Albedo + Normal Maps) for Luro Engine games.
//!
//! All PNG sprites live in `<project_dir>/assets/ui/` and PBR maps in `<project_dir>/assets/textures/`.
//! Missing files are synthesized deterministically once on disk so artists can replace any PNG
//! without modifying a single line of Rust.

use egui::{Color32, ColorImage, Context, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use image::{ImageBuffer, Rgba};
use luro_render::WgpuSceneRenderer;
use luro_rules::{Keyword, Rarity};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Cached high-resolution sculpted UI sprites (`assets/ui/*.png`) loaded into egui GPU textures.
pub struct UiSpriteAtlas {
    project_dir: PathBuf,
    textures: HashMap<String, TextureHandle>,
}

impl UiSpriteAtlas {
    pub fn new(project_dir: PathBuf) -> Self {
        ensure_sculpted_assets_on_disk(&project_dir);
        Self {
            project_dir,
            textures: HashMap::new(),
        }
    }

    fn load_or_get(&mut self, ctx: &Context, key: &str) -> Option<egui::TextureId> {
        if !self.textures.contains_key(key) {
            let p = self.project_dir.join("assets/ui").join(format!("{key}.png"));
            let bytes = std::fs::read(&p).ok()?;
            let rgba = image::load_from_memory(&bytes).ok()?.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            let tex = ctx.load_texture(format!("ui_sprite_{key}"), img, TextureOptions::LINEAR);
            self.textures.insert(key.to_string(), tex);
        }
        self.textures.get(key).map(|t| t.id())
    }

    pub fn card_frame(&mut self, ctx: &Context, rarity: Rarity) -> Option<egui::TextureId> {
        let key = match rarity {
            Rarity::Common | Rarity::Uncommon => "frame_common",
            Rarity::Rare => "frame_rare",
            Rarity::Epic => "frame_epic",
            Rarity::Legendary => "frame_legendary",
        };
        self.load_or_get(ctx, key)
    }

    pub fn card_back(&mut self, ctx: &Context) -> Option<egui::TextureId> {
        self.load_or_get(ctx, "card_back")
    }

    pub fn sovereign_frame(&mut self, ctx: &Context, is_human: bool) -> Option<egui::TextureId> {
        let key = if is_human {
            "sovereign_frame_celestial"
        } else {
            "sovereign_frame_legion"
        };
        self.load_or_get(ctx, key)
    }

    pub fn hp_orb(&mut self, ctx: &Context) -> Option<egui::TextureId> {
        self.load_or_get(ctx, "hp_orb")
    }

    pub fn end_turn_plate(&mut self, ctx: &Context, has_playable: bool) -> Option<egui::TextureId> {
        let key = if has_playable {
            "end_turn_amber"
        } else {
            "end_turn_green"
        };
        self.load_or_get(ctx, key)
    }

    pub fn mana_gem(&mut self, ctx: &Context, filled: bool) -> Option<egui::TextureId> {
        let key = if filled {
            "mana_gem_full"
        } else {
            "mana_gem_empty"
        };
        self.load_or_get(ctx, key)
    }

    pub fn reaction_gem(&mut self, ctx: &Context) -> Option<egui::TextureId> {
        self.load_or_get(ctx, "reaction_gem")
    }
}

/// Uploads the sculpted 512x512 PBR Albedo + Normal Map textures for the 3D arena slabs & plinths.
pub fn upload_arena_pbr_textures(
    renderer: &mut WgpuSceneRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    project_dir: &Path,
) {
    ensure_sculpted_assets_on_disk(project_dir);
    let tex_dir = project_dir.join("assets/textures");
    let pairs = [
        ("pbr://obsidian_board", "obsidian_board_albedo.png", "obsidian_board_normal.png"),
        ("pbr://sacred_gold", "sacred_gold_albedo.png", "sacred_gold_normal.png"),
        ("pbr://arcane_rift", "arcane_rift_albedo.png", "arcane_rift_normal.png"),
        ("pbr://plinth_celestial", "plinth_celestial_albedo.png", "plinth_celestial_normal.png"),
        ("pbr://plinth_legion", "plinth_legion_albedo.png", "plinth_legion_normal.png"),
        ("pbr://plinth_active", "plinth_active_albedo.png", "plinth_active_normal.png"),
    ];
    for (key, alb, norm) in pairs {
        let _ = renderer.load_pbr_pair(device, queue, key, tex_dir.join(alb), tex_dir.join(norm));
    }
}

/// Generates all missing sculpted UI PNG frames and PBR arena textures on disk (non-destructive).
pub fn ensure_sculpted_assets_on_disk(project_dir: &Path) {
    let ui_dir = project_dir.join("assets/ui");
    let tex_dir = project_dir.join("assets/textures");
    let _ = std::fs::create_dir_all(&ui_dir);
    let _ = std::fs::create_dir_all(&tex_dir);

    // 1. Sculpted Card Frames per Rarity (256x360 with crystal-clear alpha window for portrait!)
    let frames: [(&str, [f32; 3], [f32; 3], [f32; 3], bool, bool); 4] = [
        // Forged Iron (Common)
        ("frame_common.png", [0.34, 0.37, 0.43], [0.58, 0.62, 0.70], [0.18, 0.20, 0.26], false, false),
        // Chiseled Sapphire (Rare)
        ("frame_rare.png", [0.16, 0.42, 0.78], [0.55, 0.84, 1.0], [0.10, 0.16, 0.28], false, true),
        // Runic Amethyst (Epic)
        ("frame_epic.png", [0.46, 0.20, 0.72], [0.85, 0.56, 1.0], [0.22, 0.10, 0.30], false, true),
        // Sacred Gold Filigree + Crown/Wings (Legendary)
        ("frame_legendary.png", [0.82, 0.62, 0.18], [1.0, 0.92, 0.56], [0.32, 0.22, 0.08], true, true),
    ];
    for (fname, metal_base, metal_hi, recess_col, crown_wings, gem_crest) in frames {
        let p = ui_dir.join(fname);
        if !p.exists() {
            let img = synth_card_frame(256, 360, metal_base, metal_hi, recess_col, crown_wings, gem_crest);
            let _ = img.save(&p);
        }
    }

    // 2. Sculpted Gothic Arch Sovereign Frames (256x280 with transparent arch interior)
    let sov_cel = ui_dir.join("sovereign_frame_celestial.png");
    if !sov_cel.exists() {
        let img = synth_sovereign_arch_frame(256, 280, [0.86, 0.68, 0.24], [1.0, 0.94, 0.62], [0.26, 0.56, 0.92]);
        let _ = img.save(&sov_cel);
    }
    let sov_leg = ui_dir.join("sovereign_frame_legion.png");
    if !sov_leg.exists() {
        let img = synth_sovereign_arch_frame(256, 280, [0.52, 0.14, 0.18], [0.95, 0.45, 0.34], [0.96, 0.20, 0.24]);
        let _ = img.save(&sov_leg);
    }

    // 3. Sculpted Crimson Crystal HP Orb (128x128)
    let hp_p = ui_dir.join("hp_orb.png");
    if !hp_p.exists() {
        let _ = synth_hp_orb(128).save(&hp_p);
    }

    // 4. Sculpted Mechanical END TURN Button Plates (256x104)
    let et_amber = ui_dir.join("end_turn_amber.png");
    if !et_amber.exists() {
        let _ = synth_end_turn_plate(256, 104, [0.88, 0.64, 0.14], [1.0, 0.90, 0.48]).save(&et_amber);
    }
    let et_green = ui_dir.join("end_turn_green.png");
    if !et_green.exists() {
        let _ = synth_end_turn_plate(256, 104, [0.10, 0.62, 0.36], [0.36, 0.96, 0.66]).save(&et_green);
    }

    // 5. Faceted Energy & Reaction Reserve Crystal Gems (64x64)
    let mg_full = ui_dir.join("mana_gem_full.png");
    if !mg_full.exists() {
        let _ = synth_crystal_gem(64, [0.16, 0.68, 1.0], [0.75, 0.95, 1.0], true).save(&mg_full);
    }
    let mg_empty = ui_dir.join("mana_gem_empty.png");
    if !mg_empty.exists() {
        let _ = synth_crystal_gem(64, [0.14, 0.17, 0.26], [0.30, 0.36, 0.50], false).save(&mg_empty);
    }
    let rg_full = ui_dir.join("reaction_gem.png");
    if !rg_full.exists() {
        let _ = synth_crystal_gem(64, [0.68, 0.28, 0.98], [0.92, 0.72, 1.0], true).save(&rg_full);
    }

    // 6. 512x512 PBR Arena Slabs & Etched Rune Plinths (Albedo + Tangent-Space Normal Map)
    let pbr_jobs: [(&str, fn(u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>)); 6] = [
        ("obsidian_board", synth_pbr_obsidian_board),
        ("sacred_gold", synth_pbr_sacred_gold),
        ("arcane_rift", synth_pbr_arcane_rift),
        ("plinth_celestial", synth_pbr_plinth_celestial),
        ("plinth_legion", synth_pbr_plinth_legion),
        ("plinth_active", synth_pbr_plinth_active),
    ];
    for (stem, gen_fn) in pbr_jobs {
        let alb_p = tex_dir.join(format!("{stem}_albedo.png"));
        let norm_p = tex_dir.join(format!("{stem}_normal.png"));
        if !alb_p.exists() || !norm_p.exists() {
            let (alb, norm) = gen_fn(256);
            let _ = alb.save(&alb_p);
            let _ = norm.save(&norm_p);
        }
    }
}

// ============================================================================
// High-Resolution Sculpted UI Sprite Synthesizers (Alpha-Accurate PNGs)
// ============================================================================

fn hash2d(x: i32, y: i32) -> f32 {
    let n = (x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) as u32;
    let m = (n ^ (n >> 13)).wrapping_mul(1274126177);
    ((m ^ (m >> 16)) & 0xFFFF) as f32 / 65535.0
}

fn value_noise(x: f32, y: f32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let xf = x - x.floor();
    let yf = y - y.floor();
    let u = xf * xf * (3.0 - 2.0 * xf);
    let v = yf * yf * (3.0 - 2.0 * yf);
    let a = hash2d(xi, yi);
    let b = hash2d(xi + 1, yi);
    let c = hash2d(xi, yi + 1);
    let d = hash2d(xi + 1, yi + 1);
    let ab = a + (b - a) * u;
    let cd = c + (d - c) * u;
    ab + (cd - ab) * v
}

fn fbm(x: f32, y: f32) -> f32 {
    value_noise(x, y) * 0.55
        + value_noise(x * 2.03 + 11.7, y * 2.07 + 3.1) * 0.30
        + value_noise(x * 4.11 + 5.3, y * 4.19 + 17.9) * 0.15
}

fn clamp_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0) as u8
}

fn synth_card_frame(
    w: u32,
    h: u32,
    base: [f32; 3],
    hi: [f32; 3],
    recess: [f32; 3],
    crown_wings: bool,
    gem_crest: bool,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut img = ImageBuffer::new(w, h);
    let wf = w as f32;
    let hf = h as f32;

    // Portrait window: matches paint_living_hand_card art_r (transparent interior!)
    let win_x0 = wf * 0.055;
    let win_x1 = wf * 0.945;
    let win_y0 = hf * 0.048;
    let win_y1 = hf * 0.545;

    for y in 0..h {
        let yf = y as f32;
        let ny = yf / hf;
        for x in 0..w {
            let xf = x as f32;
            let nx = xf / wf;

            // Outer rounded card silhouette
            let rad = 18.0_f32;
            let dx = (rad - xf).max(0.0).max(xf - (wf - 1.0 - rad));
            let dy = (rad - yf).max(0.0).max(yf - (hf - 1.0 - rad));
            let corner_dist = (dx * dx + dy * dy).sqrt();
            if corner_dist > rad {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }
            let edge_alpha = ((rad - corner_dist) * 1.4).clamp(0.0, 1.0);

            // Check transparent artwork window (keep a crisp chiseled inner bezel!)
            let in_art_x = xf > win_x0 && xf < win_x1;
            let in_art_y = yf > win_y0 && yf < win_y1;
            if in_art_x && in_art_y {
                let d_win = (xf - win_x0)
                    .min(win_x1 - xf)
                    .min(yf - win_y0)
                    .min(win_y1 - yf);
                if d_win > 6.5 {
                    // Pure transparent window so high-res dark-fantasy artwork shines cleanly!
                    img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                    continue;
                }
                // Inner beveled gold/metallic rim right around the artwork
                let bevel = 1.0 - (d_win / 6.5);
                let c = [
                    base[0] * (0.55 + 0.5 * bevel) + hi[0] * 0.35 * bevel,
                    base[1] * (0.55 + 0.5 * bevel) + hi[1] * 0.35 * bevel,
                    base[2] * (0.55 + 0.5 * bevel) + hi[2] * 0.35 * bevel,
                ];
                img.put_pixel(x, y, Rgba([clamp_u8(c[0]), clamp_u8(c[1]), clamp_u8(c[2]), 255]));
                continue;
            }

            // Distance from outer border for sculpted 3D bevel highlight
            let d_outer = xf.min(wf - 1.0 - xf).min(yf).min(hf - 1.0 - yf);
            let grain = fbm(nx * 18.0, ny * 26.0);

            // Lower parchment/obsidian text plaque region
            let in_text_box = xf > wf * 0.085 && xf < wf * 0.915 && yf > hf * 0.585 && yf < hf * 0.925;

            let mut col = if in_text_box {
                let dark = 0.72 + 0.28 * grain;
                let sep_line = (yf - hf * 0.655).abs();
                let mut c = [recess[0] * dark, recess[1] * dark, recess[2] * dark];
                if sep_line < 1.6 {
                    for i in 0..3 {
                        c[i] = c[i] * 0.3 + hi[i] * 0.7;
                    }
                }
                c
            } else {
                // Sculpted forged metallic frame with directional lighting + filigree ribs
                let light = (1.0 - nx * 0.45 - ny * 0.35).clamp(0.25, 1.15);
                let ridge = if d_outer < 10.0 {
                    (1.0 - ((d_outer - 5.0).abs() / 5.0)).clamp(0.0, 1.0)
                } else {
                    0.25
                };
                let filigree = ((nx * 24.0).sin() * (ny * 36.0).cos()).abs().powf(3.0) * 0.22;
                [
                    base[0] * (0.55 + 0.45 * light) + hi[0] * (ridge * 0.52 + filigree) + (grain - 0.5) * 0.08,
                    base[1] * (0.55 + 0.45 * light) + hi[1] * (ridge * 0.52 + filigree) + (grain - 0.5) * 0.08,
                    base[2] * (0.55 + 0.45 * light) + hi[2] * (ridge * 0.52 + filigree) + (grain - 0.5) * 0.08,
                ]
            };

            // Carved nameplate banner right under the portrait
            let in_banner = xf > wf * 0.06 && xf < wf * 0.94 && (yf - hf * 0.565).abs() < 12.0;
            if in_banner {
                let by = ((yf - hf * 0.565).abs() / 12.0).clamp(0.0, 1.0);
                let rim = if by > 0.78 { 0.85 } else { 0.0 };
                for i in 0..3 {
                    col[i] = recess[i] * 0.75 + base[i] * 0.25 + hi[i] * rim;
                }
            }

            // Legendary sculpted golden crown & filigree wings crest on top edge
            if crown_wings && ny < 0.085 {
                let cx = (nx - 0.5).abs();
                let wing = ((cx * 18.0).sin() * 0.5 + 0.5) * (1.0 - cx * 1.9).max(0.0);
                if cx < 0.44 {
                    for i in 0..3 {
                        col[i] = (col[i] * 0.4 + hi[i] * (0.75 + 0.45 * wing)).min(1.0);
                    }
                }
            }

            // Center rarity gem embedded below portrait / top crest
            if gem_crest {
                let gx = (xf - wf * 0.5) / 10.0;
                let gy = (yf - hf * 0.565) / 6.5;
                let gd = gx.abs() + gy.abs();
                if gd < 1.0 {
                    let shine = (1.0 - gd).powf(0.6);
                    for i in 0..3 {
                        col[i] = (hi[i] * (0.7 + 0.55 * shine)).min(1.0);
                    }
                }
            }

            // Corner metallic rivets
            for (rx, ry) in [(12.0, 12.0), (wf - 12.0, 12.0), (12.0, hf - 12.0), (wf - 12.0, hf - 12.0)] {
                let rd = ((xf - rx).powi(2) + (yf - ry).powi(2)).sqrt();
                if rd < 5.0 {
                    let b = 1.0 - rd / 5.0;
                    for i in 0..3 {
                        col[i] = (col[i] * 0.35 + hi[i] * (0.55 + 0.5 * b)).min(1.0);
                    }
                }
            }

            img.put_pixel(
                x,
                y,
                Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), clamp_u8(edge_alpha)]),
            );
        }
    }
    img
}

fn synth_sovereign_arch_frame(
    w: u32,
    h: u32,
    metal: [f32; 3],
    hi: [f32; 3],
    gem: [f32; 3],
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut img = ImageBuffer::new(w, h);
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        let ny = y as f32 / hf;
        for x in 0..w {
            let nx = (x as f32 / wf) * 2.0 - 1.0; // -1..1
            // Gothic pointed arch half-width as a function of ny
            let outer_hw = if ny < 0.44 {
                ((ny / 0.44).clamp(0.0, 1.0)).powf(0.62) * 0.96
            } else {
                0.96
            };
            let inner_hw = if ny < 0.44 {
                (((ny - 0.11) / 0.33).clamp(0.0, 1.0)).powf(0.66) * 0.78
            } else if ny < 0.91 {
                0.78
            } else {
                0.0
            };

            let ax = nx.abs();
            if ax > outer_hw || ny < 0.02 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }
            if ny > 0.11 && ny < 0.90 && ax < inner_hw {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }

            let border_dist = (outer_hw - ax).min((ax - inner_hw).abs()).min((ny - 0.02).abs());
            let bevel = (1.0 - (border_dist * 10.0).clamp(0.0, 1.0)) * 0.55;
            let grain = fbm(nx * 9.0 + 4.0, ny * 11.0);
            let light = (0.95 - ny * 0.38 - nx * 0.22).clamp(0.3, 1.1);
            let mut col = [
                metal[0] * light + hi[0] * bevel + (grain - 0.5) * 0.09,
                metal[1] * light + hi[1] * bevel + (grain - 0.5) * 0.09,
                metal[2] * light + hi[2] * bevel + (grain - 0.5) * 0.09,
            ];

            // Crown keystone gem at top apex
            let gd = (nx * 6.5).powi(2) + ((ny - 0.068) * 14.0).powi(2);
            if gd < 1.0 {
                let s = (1.0 - gd).sqrt();
                for i in 0..3 {
                    col[i] = (gem[i] * (0.65 + 0.65 * s) + 0.2 * s).min(1.0);
                }
            }

            img.put_pixel(x, y, Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), 255]));
        }
    }
    img
}

fn synth_hp_orb(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut img = ImageBuffer::new(dim, dim);
    let df = dim as f32;
    for y in 0..dim {
        let ny = (y as f32 / df) * 2.0 - 1.0;
        for x in 0..dim {
            let nx = (x as f32 / df) * 2.0 - 1.0;
            // Teardrop crystal silhouette (pointed top + round crimson base)
            let cy = ny - 0.16;
            let r_base = (nx * nx + cy * cy).sqrt();
            let in_cone = ny < 0.16 && ny > -0.92 && nx.abs() < ((ny + 0.92) / 1.08) * 0.76;
            let d = if in_cone { r_base.min(0.68) } else { r_base };
            if d > 0.78 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }
            let rim = d > 0.67;
            let col = if rim {
                let g = 0.75 + 0.25 * (1.0 - ny);
                [0.92 * g, 0.72 * g, 0.24 * g]
            } else {
                let spec = (-(nx + 0.24).powi(2) * 10.0 - (cy + 0.22).powi(2) * 10.0).exp();
                let depth = (1.0 - d * 0.85).clamp(0.25, 1.0);
                [
                    (0.88 * depth + 0.85 * spec).min(1.0),
                    (0.08 * depth + 0.72 * spec).min(1.0),
                    (0.12 * depth + 0.72 * spec).min(1.0),
                ]
            };
            let a = ((0.78 - d) * 18.0).clamp(0.0, 1.0);
            img.put_pixel(x, y, Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), clamp_u8(a)]));
        }
    }
    img
}

fn synth_end_turn_plate(w: u32, h: u32, base: [f32; 3], hi: [f32; 3]) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut img = ImageBuffer::new(w, h);
    let wf = w as f32;
    let hf = h as f32;
    for y in 0..h {
        let ny = (y as f32 / hf) * 2.0 - 1.0;
        for x in 0..w {
            let nx = (x as f32 / wf) * 2.0 - 1.0;
            // Pill-shaped chiseled stone & gold mechanical button
            let px = (nx.abs() - 0.56).max(0.0) / 0.42;
            let py = ny / 0.92;
            let d = (px * px + py * py).sqrt();
            if d > 1.0 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }
            let grain = fbm(nx * 7.0 + 3.0, ny * 7.0);
            let outer_stone = d > 0.84;
            let col = if outer_stone {
                let b = 0.55 + 0.35 * (1.0 - ny * 0.5);
                [0.24 * b + grain * 0.08, 0.22 * b + grain * 0.08, 0.28 * b + grain * 0.08]
            } else {
                let gloss = (1.0 - ny * 0.45).clamp(0.4, 1.15);
                let rim = if d > 0.74 { 0.42 } else { 0.0 };
                [
                    (base[0] * gloss + hi[0] * rim + (grain - 0.5) * 0.06).min(1.0),
                    (base[1] * gloss + hi[1] * rim + (grain - 0.5) * 0.06).min(1.0),
                    (base[2] * gloss + hi[2] * rim + (grain - 0.5) * 0.06).min(1.0),
                ]
            };
            let a = ((1.0 - d) * 16.0).clamp(0.0, 1.0);
            img.put_pixel(x, y, Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), clamp_u8(a)]));
        }
    }
    img
}

fn synth_crystal_gem(dim: u32, base: [f32; 3], hi: [f32; 3], lit: bool) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut img = ImageBuffer::new(dim, dim);
    let df = dim as f32;
    for y in 0..dim {
        let ny = (y as f32 / df) * 2.0 - 1.0;
        for x in 0..dim {
            let nx = (x as f32 / df) * 2.0 - 1.0;
            // Hexagonal faceted crystal
            let ax = nx.abs();
            let ay = ny.abs();
            let hex = (ax * 0.866 + ay * 0.5).max(ay);
            if hex > 0.88 {
                img.put_pixel(x, y, Rgba([0, 0, 0, 0]));
                continue;
            }
            let facet = if nx < 0.0 && ny < 0.0 {
                1.25
            } else if ny < 0.0 {
                0.98
            } else if nx < 0.0 {
                0.78
            } else {
                0.62
            };
            let core = (1.0 - hex * 1.15).clamp(0.0, 1.0);
            let boost = if lit { 0.45 * core } else { 0.0 };
            let col = [
                (base[0] * facet + hi[0] * boost).min(1.0),
                (base[1] * facet + hi[1] * boost).min(1.0),
                (base[2] * facet + hi[2] * boost).min(1.0),
            ];
            let a = ((0.88 - hex) * 16.0).clamp(0.0, 1.0);
            img.put_pixel(x, y, Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), clamp_u8(a)]));
        }
    }
    img
}

// ============================================================================
// PBR Arena Slabs & Etched Rune Plinth Synthesizers (Albedo + Normal Map)
// ============================================================================

fn height_to_normal_map(size: u32, heights: &[f32], strength: f32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut norm = ImageBuffer::new(size, size);
    let s = size as i32;
    let at = |x: i32, y: i32| -> f32 {
        let wx = x.rem_euclid(s) as usize;
        let wy = y.rem_euclid(s) as usize;
        heights[wy * size as usize + wx]
    };
    for y in 0..s {
        for x in 0..s {
            let dx = (at(x + 1, y) - at(x - 1, y)) * strength;
            let dy = (at(x, y + 1) - at(x, y - 1)) * strength;
            let len = (dx * dx + dy * dy + 1.0).sqrt();
            let nx = (-dx / len) * 0.5 + 0.5;
            let ny = (-dy / len) * 0.5 + 0.5;
            let nz = (1.0 / len) * 0.5 + 0.5;
            norm.put_pixel(
                x as u32,
                y as u32,
                Rgba([clamp_u8(nx), clamp_u8(ny), clamp_u8(nz), 255]),
            );
        }
    }
    norm
}

fn synth_pbr_obsidian_board(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    let mut alb = ImageBuffer::new(size, size);
    let mut heights = vec![0.5f32; (size * size) as usize];
    let sf = size as f32;
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / sf;
            let v = y as f32 / sf;
            let n = fbm(u * 10.0, v * 10.0);
            let vein = ((u * 9.0 + v * 6.0 + n * 4.5).sin().abs()).powf(8.0);
            // Subtle flagstone grid seams
            let gx = (u * 4.0).fract();
            let gy = (v * 4.0).fract();
            let seam = gx < 0.025 || gx > 0.975 || gy < 0.025 || gy > 0.975;
            let h = if seam { 0.15 } else { 0.62 + n * 0.25 - vein * 0.12 };
            heights[(y * size + x) as usize] = h;
            let base = if seam { 0.05 } else { 0.09 + n * 0.07 };
            let gold_vein = vein * 0.16;
            alb.put_pixel(
                x,
                y,
                Rgba([
                    clamp_u8(base + gold_vein * 0.85),
                    clamp_u8(base * 1.05 + gold_vein * 0.68),
                    clamp_u8(base * 1.32 + gold_vein * 0.35),
                    255,
                ]),
            );
        }
    }
    let norm = height_to_normal_map(size, &heights, 4.5);
    (alb, norm)
}

fn synth_pbr_sacred_gold(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    let mut alb = ImageBuffer::new(size, size);
    let mut heights = vec![0.5f32; (size * size) as usize];
    let sf = size as f32;
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / sf;
            let v = y as f32 / sf;
            let n = fbm(u * 14.0, v * 14.0);
            let trim = ((u * 8.0 * std::f32::consts::TAU).sin() * (v * 8.0 * std::f32::consts::TAU).cos()).abs();
            let h = 0.5 + n * 0.22 + trim * 0.28;
            heights[(y * size + x) as usize] = h;
            let patina = 0.72 + 0.28 * n + 0.14 * trim;
            alb.put_pixel(
                x,
                y,
                Rgba([
                    clamp_u8(0.84 * patina),
                    clamp_u8(0.64 * patina),
                    clamp_u8(0.22 * patina),
                    255,
                ]),
            );
        }
    }
    let norm = height_to_normal_map(size, &heights, 5.2);
    (alb, norm)
}

fn synth_pbr_arcane_rift(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    let mut alb = ImageBuffer::new(size, size);
    let mut heights = vec![0.5f32; (size * size) as usize];
    let sf = size as f32;
    for y in 0..size {
        for x in 0..size {
            let u = x as f32 / sf;
            let v = y as f32 / sf;
            let n = fbm(u * 12.0, v * 12.0);
            let center_band = (1.0 - ((v - 0.5).abs() * 3.8)).clamp(0.0, 1.0);
            let pulse = ((u * 16.0 + n * 5.0).sin() * 0.5 + 0.5).powf(2.0);
            let energy = (center_band * (0.55 + 0.45 * pulse)).clamp(0.0, 1.0);
            heights[(y * size + x) as usize] = 0.8 - center_band * 0.65 + n * 0.15;
            alb.put_pixel(
                x,
                y,
                Rgba([
                    clamp_u8(0.14 + energy * 0.72),
                    clamp_u8(0.10 + energy * 0.46),
                    clamp_u8(0.24 + energy * 0.76),
                    255,
                ]),
            );
        }
    }
    let norm = height_to_normal_map(size, &heights, 6.0);
    (alb, norm)
}

fn synth_pbr_plinth(
    size: u32,
    stone: [f32; 3],
    rune: [f32; 3],
    rune_glow: f32,
) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    let mut alb = ImageBuffer::new(size, size);
    let mut heights = vec![0.5f32; (size * size) as usize];
    let sf = size as f32;
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 / sf) * 2.0 - 1.0;
            let ny = (y as f32 / sf) * 2.0 - 1.0;
            let n = fbm(nx * 6.0 + 4.0, ny * 6.0 + 4.0);
            let r = (nx * nx + ny * ny).sqrt();
            let angle = ny.atan2(nx);

            // Chiseled beveled outer frame + carved concentric runic summoning circle
            let edge_frame = nx.abs() > 0.84 || ny.abs() > 0.84;
            let ring_outer = (r - 0.64).abs() < 0.036;
            let ring_inner = (r - 0.36).abs() < 0.028;
            let diamond = (nx.abs() + ny.abs() - 0.62).abs() < 0.032;
            let spokes = r > 0.36 && r < 0.64 && ((angle * 4.0).cos().abs() > 0.96);
            let is_rune = ring_outer || ring_inner || diamond || spokes;

            let h = if edge_frame {
                0.88 + n * 0.08
            } else if is_rune {
                0.22 // carved recessed rune channel!
            } else {
                0.56 + n * 0.16
            };
            heights[(y * size + x) as usize] = h;

            let col = if is_rune {
                [
                    (stone[0] * 0.3 + rune[0] * rune_glow).min(1.0),
                    (stone[1] * 0.3 + rune[1] * rune_glow).min(1.0),
                    (stone[2] * 0.3 + rune[2] * rune_glow).min(1.0),
                ]
            } else if edge_frame {
                [
                    (stone[0] * 1.15 + rune[0] * 0.25).min(1.0),
                    (stone[1] * 1.15 + rune[1] * 0.25).min(1.0),
                    (stone[2] * 1.15 + rune[2] * 0.25).min(1.0),
                ]
            } else {
                let s = 0.78 + 0.35 * n;
                [stone[0] * s, stone[1] * s, stone[2] * s]
            };
            alb.put_pixel(x, y, Rgba([clamp_u8(col[0]), clamp_u8(col[1]), clamp_u8(col[2]), 255]));
        }
    }
    let norm = height_to_normal_map(size, &heights, 5.5);
    (alb, norm)
}

fn synth_pbr_plinth_celestial(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    synth_pbr_plinth(size, [0.16, 0.17, 0.24], [0.95, 0.78, 0.28], 0.92)
}

fn synth_pbr_plinth_legion(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    synth_pbr_plinth(size, [0.18, 0.12, 0.16], [0.95, 0.24, 0.28], 0.90)
}

fn synth_pbr_plinth_active(size: u32) -> (ImageBuffer<Rgba<u8>, Vec<u8>>, ImageBuffer<Rgba<u8>, Vec<u8>>) {
    synth_pbr_plinth(size, [0.16, 0.30, 0.42], [0.42, 0.98, 1.0], 1.15)
}

// ============================================================================
// Crisp Graphical Keyword Badges (Reusable across Hand, Board & Tooltips)
// ============================================================================

/// Paints a crisp sculpted vector icon badge for any CCG [`Keyword`].
pub fn paint_keyword_icon(p: &egui::Painter, center: Pos2, radius: f32, kw: Keyword) {
    let (bg, fg, rim) = match kw {
        Keyword::Guard => (Color32::from_rgb(138, 96, 22), Color32::from_rgb(255, 226, 118), Color32::from_rgb(235, 192, 84)),
        Keyword::Shield => (Color32::from_rgb(20, 108, 168), Color32::from_rgb(165, 238, 255), Color32::from_rgb(100, 218, 255)),
        Keyword::Drain => (Color32::from_rgb(138, 20, 42), Color32::from_rgb(255, 118, 148), Color32::from_rgb(245, 86, 112)),
        Keyword::Poison => (Color32::from_rgb(22, 112, 46), Color32::from_rgb(148, 255, 118), Color32::from_rgb(74, 222, 128)),
        Keyword::Charge => (Color32::from_rgb(168, 102, 14), Color32::from_rgb(255, 240, 118), Color32::from_rgb(250, 204, 21)),
        Keyword::Assault => (Color32::from_rgb(154, 42, 22), Color32::from_rgb(255, 186, 118), Color32::from_rgb(249, 115, 22)),
        Keyword::Stealth => (Color32::from_rgb(48, 38, 86), Color32::from_rgb(196, 181, 253), Color32::from_rgb(139, 92, 246)),
        Keyword::DoubleAttack => (Color32::from_rgb(136, 36, 112), Color32::from_rgb(255, 178, 238), Color32::from_rgb(232, 121, 249)),
        _ => (Color32::from_rgb(42, 52, 72), Color32::from_rgb(218, 228, 242), Color32::from_rgb(148, 163, 184)),
    };

    // Drop shadow + metallic badge disc
    p.circle_filled(center + Vec2::new(0.0, 1.5), radius, Color32::from_rgba_unmultiplied(0, 0, 0, 165));
    p.circle_filled(center, radius, bg);
    p.circle_stroke(center, radius, Stroke::new(1.4_f32, rim));

    let r = radius * 0.56;
    match kw {
        Keyword::Guard => {
            // Heraldic shield silhouette
            let pts = vec![
                center + Vec2::new(-r * 0.85, -r * 0.8),
                center + Vec2::new(r * 0.85, -r * 0.8),
                center + Vec2::new(r * 0.78, r * 0.15),
                center + Vec2::new(0.0, r * 1.05),
                center + Vec2::new(-r * 0.78, r * 0.15),
            ];
            p.add(Shape::convex_polygon(pts, fg, Stroke::NONE));
        }
        Keyword::Shield => {
            // Radiant hexagonal barrier
            let pts: Vec<Pos2> = (0..6)
                .map(|i| {
                    let a = (i as f32) * std::f32::consts::TAU / 6.0 - std::f32::consts::FRAC_PI_2;
                    center + Vec2::new(a.cos() * r * 1.05, a.sin() * r * 1.05)
                })
                .collect();
            p.add(Shape::convex_polygon(pts, Color32::from_rgba_unmultiplied(165, 238, 255, 90), Stroke::new(1.6_f32, fg)));
        }
        Keyword::Drain => {
            // Crimson soul droplet
            let pts = vec![
                center + Vec2::new(0.0, -r * 1.1),
                center + Vec2::new(r * 0.75, r * 0.35),
                center + Vec2::new(0.0, r * 1.0),
                center + Vec2::new(-r * 0.75, r * 0.35),
            ];
            p.add(Shape::convex_polygon(pts, fg, Stroke::NONE));
        }
        Keyword::Poison => {
            // Toxic bio-flask + bubble
            p.circle_filled(center + Vec2::new(0.0, r * 0.25), r * 0.65, fg);
            p.rect_filled(Rect::from_center_size(center + Vec2::new(0.0, -r * 0.55), Vec2::new(r * 0.55, r * 0.65)), 1.0, fg);
        }
        Keyword::Charge => {
            // Lightning bolt
            p.line_segment([center + Vec2::new(r * 0.3, -r), center + Vec2::new(-r * 0.45, 0.0)], Stroke::new(2.0_f32, fg));
            p.line_segment([center + Vec2::new(-r * 0.45, 0.0), center + Vec2::new(r * 0.35, 0.0)], Stroke::new(2.0_f32, fg));
            p.line_segment([center + Vec2::new(r * 0.35, 0.0), center + Vec2::new(-r * 0.25, r)], Stroke::new(2.0_f32, fg));
        }
        Keyword::Assault | Keyword::DoubleAttack => {
            // Crossed glowing blades
            p.line_segment([center + Vec2::new(-r * 0.8, r * 0.8), center + Vec2::new(r * 0.8, -r * 0.8)], Stroke::new(1.9_f32, fg));
            p.line_segment([center + Vec2::new(r * 0.8, r * 0.8), center + Vec2::new(-r * 0.8, -r * 0.8)], Stroke::new(1.9_f32, fg));
        }
        Keyword::Stealth => {
            // Shadow eye
            let pts = vec![
                center + Vec2::new(-r, 0.0),
                center + Vec2::new(0.0, -r * 0.65),
                center + Vec2::new(r, 0.0),
                center + Vec2::new(0.0, r * 0.65),
            ];
            p.add(Shape::convex_polygon(pts, fg, Stroke::NONE));
            p.circle_filled(center, r * 0.3, bg);
        }
        _ => {
            p.circle_filled(center, r * 0.55, fg);
        }
    }
}

/// Paints a centered row of Keyword icon badges (up to 4 icons).
pub fn paint_keyword_badges_row(p: &egui::Painter, center: Pos2, radius: f32, keywords: &[Keyword]) {
    let count = keywords.len().min(4);
    if count == 0 {
        return;
    }
    let spacing = radius * 2.35;
    let start_x = center.x - (count as f32 - 1.0) * spacing * 0.5;
    for (i, &kw) in keywords.iter().take(count).enumerate() {
        paint_keyword_icon(p, Pos2::new(start_x + i as f32 * spacing, center.y), radius, kw);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sculpted_ui_and_pbr_png_synthesizer_generates_valid_assets() {
        let tmp = std::env::temp_dir().join(format!("luro_v6_ui_assets_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        ensure_sculpted_assets_on_disk(&tmp);

        for name in [
            "frame_common.png",
            "frame_rare.png",
            "frame_epic.png",
            "frame_legendary.png",
            "sovereign_frame_celestial.png",
            "sovereign_frame_legion.png",
            "hp_orb.png",
            "end_turn_amber.png",
            "end_turn_green.png",
            "mana_gem_full.png",
            "mana_gem_empty.png",
            "reaction_gem.png",
        ] {
            let path = tmp.join("assets/ui").join(name);
            assert!(path.exists(), "Missing UI sprite {name}");
            let img = image::open(&path).expect("valid UI PNG").to_rgba8();
            assert!(img.width() >= 64 && img.height() >= 64);
        }

        // Verify transparent artwork window in frame_legendary.png
        let leg = image::open(tmp.join("assets/ui/frame_legendary.png"))
            .expect("open legendary frame")
            .to_rgba8();
        assert_eq!(leg.get_pixel(128, 100)[3], 0, "Portrait window must be transparent");
        assert_eq!(leg.get_pixel(4, 180)[3], 255, "Outer golden rim must be opaque");

        for stem in ["obsidian_board", "sacred_gold", "arcane_rift", "plinth_celestial", "plinth_legion", "plinth_active"] {
            assert!(tmp.join("assets/textures").join(format!("{stem}_albedo.png")).exists());
            assert!(tmp.join("assets/textures").join(format!("{stem}_normal.png")).exists());
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
