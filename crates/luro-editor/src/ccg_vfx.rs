//! Reusable Living 3D Card Artwork Synthesizer & 60–144 FPS Combat VFX Engine (`luro_editor::ccg_vfx`).
//!
//! Designed as a generic visual layer for any CCG / turn-based strategy game built on Luro Engine:
//! - Procedural dark-fantasy portrait synthesis (with automatic override from `assets/cards/<id>.png`)
//! - Physics particle bursts (gravity, drag, glowing additive core + halo)
//! - Expanding impact shockwave rings
//! - Physical combat embestidas (`ActiveLunge`: anticipation -> smash impact -> elastic return)
//! - Curved Bézier spell projectiles (`SpellBolt`) with live particle trails
//! - Flying card animations (`Draw`, `Summon`, `EnemyReveal`)
//! - Animated holographic Foil shimmer & marching Bézier targeting arrow

use egui::{Color32, ColorImage, Context, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions, Vec2};
use glam::Vec3;
use image::{ImageBuffer, Rgba};
use luro_rules::{CardDefinition, CardType, EntityInstanceId, Keyword, Rarity, TargetRef};
use luro_stdlib::tabletop::{Easing, QuadraticBezier};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Cached GPU textures for cards and Sovereigns (loads custom PNG if present, else synthesizes rich dark-fantasy art).
pub struct CardArtAtlas {
    project_dir: PathBuf,
    textures: HashMap<String, TextureHandle>,
}

impl CardArtAtlas {
    pub fn new(project_dir: PathBuf) -> Self {
        Self {
            project_dir,
            textures: HashMap::new(),
        }
    }

    pub fn card_texture(&mut self, ctx: &Context, def: &CardDefinition) -> &TextureHandle {
        if !self.textures.contains_key(&def.id) {
            let img = load_custom_png(&self.project_dir, &def.id)
                .unwrap_or_else(|| synthesize_card_portrait(def));
            let tex = ctx.load_texture(format!("card_art_{}", def.id), img, TextureOptions::LINEAR);
            self.textures.insert(def.id.clone(), tex);
        }
        &self.textures[&def.id]
    }

    pub fn sovereign_texture(
        &mut self,
        ctx: &Context,
        sovereign_id: &str,
        faction: &str,
    ) -> &TextureHandle {
        if !self.textures.contains_key(sovereign_id) {
            let img = load_custom_png(&self.project_dir, sovereign_id)
                .unwrap_or_else(|| synthesize_sovereign_portrait(sovereign_id, faction));
            let tex = ctx.load_texture(
                format!("sov_art_{sovereign_id}"),
                img,
                TextureOptions::LINEAR,
            );
            self.textures.insert(sovereign_id.to_string(), tex);
        }
        &self.textures[sovereign_id]
    }

    /// Composes a framed 256x256 RGBA8 card texture ready to bind directly onto a 3D board card pedestal.
    pub fn card_rgba_for_3d(&self, def: &CardDefinition) -> (u32, u32, Vec<u8>) {
        let src = load_custom_png(&self.project_dir, &def.id)
            .unwrap_or_else(|| synthesize_card_portrait(def));
        let sw = src.size[0].max(1);
        let sh = src.size[1].max(1);
        let dim = 256u32;
        let mut out = vec![0u8; (dim * dim * 4) as usize];
        let rim = match def.rarity {
            Rarity::Legendary => [248u8, 206, 78],
            Rarity::Epic => [196u8, 128, 252],
            Rarity::Rare => [96u8, 188, 255],
            _ => [175u8, 152, 108],
        };
        let border = 18u32;
        for y in 0..dim {
            for x in 0..dim {
                let idx = ((y * dim + x) * 4) as usize;
                let on_rim = x < border || x >= dim - border || y < border || y >= dim - border;
                if on_rim {
                    let inner_edge = x == border - 1 || x == dim - border || y == border - 1 || y == dim - border;
                    let shade = if inner_edge { 1.15_f32 } else { 0.82_f32 };
                    out[idx] = (rim[0] as f32 * shade).min(255.0) as u8;
                    out[idx + 1] = (rim[1] as f32 * shade).min(255.0) as u8;
                    out[idx + 2] = (rim[2] as f32 * shade).min(255.0) as u8;
                    out[idx + 3] = 255;
                } else {
                    let u = (x - border) as f32 / (dim - border * 2) as f32;
                    let v = (y - border) as f32 / (dim - border * 2) as f32;
                    let sx = ((u * sw as f32) as usize).min(sw - 1);
                    let sy = ((v * sh as f32) as usize).min(sh - 1);
                    let px = src.pixels[sy * sw + sx];
                    out[idx] = px.r();
                    out[idx + 1] = px.g();
                    out[idx + 2] = px.b();
                    out[idx + 3] = 255;
                }
            }
        }
        (dim, dim, out)
    }
}

fn load_custom_png(project_dir: &Path, id: &str) -> Option<ColorImage> {
    let p = project_dir.join("assets/cards").join(format!("{id}.png"));
    let bytes = std::fs::read(p).ok()?;
    let dyn_img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [dyn_img.width() as usize, dyn_img.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, dyn_img.as_raw()))
}

#[derive(Clone, Copy)]
enum SilhouetteArchetype {
    AngelWings,
    PaladinShield,
    ReaperHood,
    BehemothHorns,
    ArcaneVortex,
    RunicBarrier,
    ForgedWeapon,
}

fn pick_archetype(def: &CardDefinition) -> SilhouetteArchetype {
    let id = def.id.to_lowercase();
    if def.card_type == CardType::Reaction {
        return SilhouetteArchetype::RunicBarrier;
    }
    if def.card_type == CardType::Spell {
        if id.contains("weapon") || id.contains("arsenal") || id.contains("scythe") {
            return SilhouetteArchetype::ForgedWeapon;
        }
        return SilhouetteArchetype::ArcaneVortex;
    }
    if id.contains("seraph")
        || id.contains("valkyrie")
        || id.contains("winged")
        || id.contains("solaris")
        || id.contains("aurelius")
        || id.contains("archon")
    {
        return SilhouetteArchetype::AngelWings;
    }
    if id.contains("reaper")
        || id.contains("vaelgor")
        || id.contains("necro")
        || id.contains("wraith")
        || id.contains("stalker")
        || id.contains("undying")
        || id.contains("ghoul")
    {
        return SilhouetteArchetype::ReaperHood;
    }
    if id.contains("colossus")
        || id.contains("behemoth")
        || id.contains("overlord")
        || id.contains("dreadnought")
        || id.contains("morgath")
    {
        return SilhouetteArchetype::BehemothHorns;
    }
    SilhouetteArchetype::PaladinShield
}

fn simple_hash(s: &str) -> u32 {
    let mut h: u32 = 2166136261;
    for b in s.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn add_rgb(a: [f32; 3], b: [f32; 3], amt: f32) -> [f32; 3] {
    [
        (a[0] + b[0] * amt).clamp(0.0, 1.0),
        (a[1] + b[1] * amt).clamp(0.0, 1.0),
        (a[2] + b[2] * amt).clamp(0.0, 1.0),
    ]
}

fn synthesize_card_portrait(def: &CardDefinition) -> ColorImage {
    let w = 160usize;
    let h = 116usize;
    let mut pixels = vec![0u8; w * h * 4];
    let seed = simple_hash(&def.id);
    let is_celestial = def.faction.to_lowercase().contains("celest");
    let arch = pick_archetype(def);

    // Rich dark-fantasy faction + rarity palette
    let (sky_top, sky_bot, glow_col, rim_col) = if is_celestial {
        if def.card_type == CardType::Reaction || def.keywords.contains(&Keyword::Shield) {
            ([0.07, 0.13, 0.28], [0.16, 0.30, 0.48], [0.35, 0.80, 1.0], [1.0, 0.88, 0.42])
        } else if def.rarity == Rarity::Legendary {
            ([0.16, 0.10, 0.04], [0.42, 0.27, 0.08], [1.0, 0.86, 0.35], [1.0, 0.96, 0.72])
        } else {
            ([0.10, 0.10, 0.18], [0.28, 0.21, 0.11], [0.95, 0.76, 0.28], [1.0, 0.90, 0.55])
        }
    } else if def.keywords.contains(&Keyword::Poison) {
        ([0.04, 0.12, 0.08], [0.12, 0.28, 0.14], [0.25, 0.95, 0.42], [0.65, 1.0, 0.45])
    } else if def.id.contains("frost") {
        ([0.04, 0.10, 0.22], [0.10, 0.28, 0.48], [0.40, 0.85, 1.0], [0.85, 0.96, 1.0])
    } else if def.rarity == Rarity::Legendary {
        ([0.16, 0.03, 0.07], [0.40, 0.06, 0.10], [1.0, 0.24, 0.28], [1.0, 0.72, 0.32])
    } else {
        ([0.10, 0.04, 0.09], [0.28, 0.06, 0.11], [0.92, 0.20, 0.26], [1.0, 0.52, 0.35])
    };

    let phase = (seed % 360) as f32 * 0.01745;

    for y in 0..h {
        let ny = (y as f32 / (h - 1) as f32) * 2.0 - 1.0; // -1 top .. +1 bottom
        for x in 0..w {
            let nx = (x as f32 / (w - 1) as f32) * 2.0 - 1.0; // -1 left .. +1 right
            let aspect_x = nx * (w as f32 / h as f32);

            // Base dramatic sky gradient
            let mut col = lerp_rgb(sky_top, sky_bot, (ny + 1.0) * 0.5);

            // Volumetric god-rays from center-top halo
            let dx = aspect_x;
            let dy = ny + 0.15;
            let dist = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx);
            let rays = ((angle * 7.0 + phase).sin() * 0.5 + 0.5).powf(2.2);
            let halo = (-dist * 1.9).exp();
            col = add_rgb(col, glow_col, halo * (0.55 + 0.35 * rays));

            // Painted Silhouette SDF + Rim Light
            let mut in_sil = false;
            let mut energy_accent = 0.0_f32;

            match arch {
                SilhouetteArchetype::AngelWings => {
                    // Sweeping wings + radiant sun halo + central torso
                    let wing_x = aspect_x.abs();
                    let wing_arc = -0.35 + (wing_x - 0.15).powf(1.4).min(1.2) * 0.65;
                    let in_wing = wing_x > 0.14
                        && wing_x < 1.18
                        && ny > wing_arc - 0.32 * (1.2 - wing_x).max(0.0)
                        && ny < wing_arc + 0.28 + ((wing_x * 14.0).sin() * 0.08);
                    let head = ((aspect_x * aspect_x) + (ny + 0.36).powi(2)).sqrt() < 0.16;
                    let body = aspect_x.abs() < 0.22 * (1.0 + (ny + 0.2) * 0.35) && ny > -0.22;
                    in_sil = in_wing || head || body;
                    let halo_ring = (((aspect_x * aspect_x) + (ny + 0.36).powi(2)).sqrt() - 0.26).abs();
                    if halo_ring < 0.032 {
                        energy_accent = 1.0 - halo_ring / 0.032;
                    }
                }
                SilhouetteArchetype::PaladinShield => {
                    let head = ((aspect_x * aspect_x) + (ny + 0.42).powi(2)).sqrt() < 0.17;
                    let shoulders = aspect_x.abs() < 0.52 && ny > -0.24 && ny < 0.95;
                    let shield = (aspect_x - 0.24).abs() < 0.30 && ny > -0.18 && ny < 0.62;
                    let blade = (aspect_x + 0.36).abs() < 0.055 && ny > -0.78 && ny < 0.45;
                    in_sil = head || shoulders || shield || blade;
                    if blade {
                        energy_accent = 0.85;
                    }
                    // Glowing emblem cross on shield
                    let cross = shield
                        && (((aspect_x - 0.24).abs() < 0.045 && (ny - 0.18).abs() < 0.24)
                            || ((aspect_x - 0.24).abs() < 0.16 && (ny - 0.12).abs() < 0.045));
                    if cross {
                        energy_accent = 0.95;
                    }
                }
                SilhouetteArchetype::ReaperHood => {
                    // Pointed dark hood + sweeping cloak + glowing eyes + curved scythe
                    let hood_w = ((ny + 0.72) * 0.58).max(0.0);
                    let in_hood = ny > -0.72 && ny < -0.10 && aspect_x.abs() < hood_w;
                    let in_cloak = ny >= -0.10 && aspect_x.abs() < (0.36 + (ny + 0.1) * 0.45);
                    let scythe_dist = (((aspect_x - 0.15).powi(2) + (ny + 0.15).powi(2)).sqrt() - 0.72).abs();
                    let in_scythe = scythe_dist < 0.065 && aspect_x > -0.1 && ny < 0.25;
                    in_sil = in_hood || in_cloak || in_scythe;
                    if in_scythe {
                        energy_accent = 0.8;
                    }
                    // Glowing crimson eyes inside hood
                    let eye_l = ((aspect_x + 0.08).powi(2) + (ny + 0.32).powi(2)).sqrt();
                    let eye_r = ((aspect_x - 0.08).powi(2) + (ny + 0.32).powi(2)).sqrt();
                    if eye_l < 0.045 || eye_r < 0.045 {
                        energy_accent = 1.2;
                    }
                }
                SilhouetteArchetype::BehemothHorns => {
                    let torso = aspect_x.abs() < 0.68 && ny > -0.25;
                    let head = ((aspect_x * aspect_x) + (ny + 0.34).powi(2)).sqrt() < 0.28;
                    let horn_x = aspect_x.abs();
                    let horn_y = -0.35 - (horn_x - 0.20).max(0.0) * 1.15;
                    let in_horn = horn_x > 0.18 && horn_x < 0.75 && (ny - horn_y).abs() < 0.10;
                    in_sil = torso || head || in_horn;
                    let core = (aspect_x * aspect_x + (ny - 0.12).powi(2)).sqrt();
                    if core < 0.20 {
                        energy_accent = (1.0 - core / 0.20) * 1.1;
                    }
                }
                SilhouetteArchetype::ArcaneVortex => {
                    let spiral = ((angle * 3.0 - dist * 8.0 + phase).sin() * 0.5 + 0.5).powf(2.5);
                    energy_accent = spiral * (-dist * 1.15).exp() * 1.35;
                    if dist < 0.22 {
                        energy_accent = energy_accent.max(1.2 - dist * 2.5);
                    }
                }
                SilhouetteArchetype::RunicBarrier => {
                    let ring1 = (dist - 0.55).abs();
                    let ring2 = (dist - 0.32).abs();
                    let spokes = ((angle * 6.0).cos().abs() > 0.94) && dist < 0.55;
                    if ring1 < 0.045 || ring2 < 0.035 || spokes {
                        energy_accent = 1.05;
                    }
                }
                SilhouetteArchetype::ForgedWeapon => {
                    let diag1 = (aspect_x * 0.72 - ny * 0.72).abs();
                    let diag2 = (aspect_x * 0.72 + ny * 0.72).abs();
                    let blade = diag1 < 0.08 && dist < 0.85;
                    let guard = diag2 < 0.07 && dist < 0.36;
                    in_sil = blade || guard;
                    if blade && diag1 < 0.035 {
                        energy_accent = 1.0;
                    }
                }
            }

            if in_sil {
                let sil_base = if is_celestial {
                    [0.09, 0.09, 0.14]
                } else {
                    [0.08, 0.04, 0.07]
                };
                // Rim lighting based on distance from center
                let rim = (1.0 - (dist * 0.85).clamp(0.0, 1.0)).powf(1.5) * 0.38;
                col = add_rgb(sil_base, rim_col, rim);
            }
            if energy_accent > 0.01 {
                col = add_rgb(col, rim_col, energy_accent);
            }

            // Painted floating sparks/stars
            let cell_x = ((x as u32).wrapping_mul(37) ^ (y as u32).wrapping_mul(17) ^ seed) % 389;
            if cell_x == 0 {
                col = add_rgb(col, [1.0, 0.96, 0.85], 0.85);
            }

            // Cinematic edge vignette
            let vig = (1.0 - (nx * nx * 0.42 + ny * ny * 0.48)).clamp(0.22, 1.0);
            let idx = (y * w + x) * 4;
            pixels[idx] = (col[0] * vig * 255.0) as u8;
            pixels[idx + 1] = (col[1] * vig * 255.0) as u8;
            pixels[idx + 2] = (col[2] * vig * 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }

    ColorImage::from_rgba_unmultiplied([w, h], &pixels)
}

fn synthesize_sovereign_portrait(sovereign_id: &str, faction: &str) -> ColorImage {
    let dim = 160usize;
    let mut pixels = vec![0u8; dim * dim * 4];
    let is_aurelia =
        sovereign_id.to_lowercase().contains("aurel") || faction.to_lowercase().contains("celest");

    let (bg_in, bg_out, aura, accent) = if is_aurelia {
        ([0.46, 0.34, 0.10], [0.09, 0.10, 0.20], [1.0, 0.88, 0.36], [1.0, 0.96, 0.72])
    } else {
        ([0.46, 0.06, 0.12], [0.09, 0.03, 0.08], [1.0, 0.22, 0.26], [1.0, 0.62, 0.28])
    };

    for y in 0..dim {
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        for x in 0..dim {
            let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
            let r = (nx * nx + ny * ny).sqrt();
            let idx = (y * dim + x) * 4;
            if r > 1.0 {
                pixels[idx + 3] = 0;
                continue;
            }
            let mut col = lerp_rgb(bg_in, bg_out, r.powf(0.85));
            let angle = ny.atan2(nx);
            let rays = ((angle * 8.0).sin() * 0.5 + 0.5).powf(2.0);
            col = add_rgb(col, aura, (1.0 - r).powf(1.6) * (0.45 + 0.35 * rays));

            // Crowned Sovereign bust silhouette
            let head = ((nx * nx) + (ny + 0.12).powi(2)).sqrt() < 0.28;
            let shoulders = nx.abs() < (0.42 + (ny - 0.12).max(0.0) * 0.65) && ny > 0.14;
            let crown = if is_aurelia {
                ny < -0.32 && ny > -0.70 && nx.abs() < 0.36 && ((nx * 14.0).cos() > -0.15)
            } else {
                let hx = nx.abs();
                hx > 0.18 && hx < 0.62 && (ny + 0.34 + (hx - 0.20) * 0.9).abs() < 0.09
            };
            if head || shoulders || crown {
                let base = if is_aurelia { [0.14, 0.12, 0.18] } else { [0.10, 0.04, 0.08] };
                col = add_rgb(base, aura, if crown { 0.72 } else { 0.24 });
            }
            // Glowing sovereign eyes
            let eye_l = ((nx + 0.10).powi(2) + (ny + 0.12).powi(2)).sqrt();
            let eye_r = ((nx - 0.10).powi(2) + (ny + 0.12).powi(2)).sqrt();
            if eye_l < 0.055 || eye_r < 0.055 {
                col = accent;
            }

            let alpha = ((1.0 - r) * 18.0).clamp(0.0, 1.0);
            pixels[idx] = (col[0] * 255.0) as u8;
            pixels[idx + 1] = (col[1] * 255.0) as u8;
            pixels[idx + 2] = (col[2] * 255.0) as u8;
            pixels[idx + 3] = (alpha * 255.0) as u8;
        }
    }
    ColorImage::from_rgba_unmultiplied([dim, dim], &pixels)
}

// ============================================================================
// REUSABLE ADDITIVE VFX SPRITE ATLAS (`assets/vfx/*.png`, artist-overridable!)
// ============================================================================

/// Visual sprite class for particles in `CcgVfxEngine`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleSpriteKind {
    Spark,
    Smoke,
    Shard,
    Flash,
}

/// GPU texture atlas for additive/sculpted combat VFX sprites (`assets/vfx/`).
/// Non-destructively synthesizes crisp PNGs on disk if missing so artists can override any file.
pub struct VfxSpriteAtlas {
    project_dir: PathBuf,
    bootstrapped: bool,
    spark: Option<TextureHandle>,
    smoke: Option<TextureHandle>,
    rune_ring: Option<TextureHandle>,
    flash: Option<TextureHandle>,
    shard: Option<TextureHandle>,
}

impl VfxSpriteAtlas {
    pub fn new(project_dir: PathBuf) -> Self {
        Self {
            project_dir,
            bootstrapped: false,
            spark: None,
            smoke: None,
            rune_ring: None,
            flash: None,
            shard: None,
        }
    }

    pub fn ensure_loaded(&mut self, ctx: &Context) {
        if !self.bootstrapped {
            let _ = ensure_vfx_sprite_assets(&self.project_dir);
            self.bootstrapped = true;
        }
        let dir = self.project_dir.join("assets/vfx");
        if self.spark.is_none() {
            self.spark = load_vfx_tex(ctx, &dir.join("vfx_spark.png"), "vfx_spark");
        }
        if self.smoke.is_none() {
            self.smoke = load_vfx_tex(ctx, &dir.join("vfx_smoke.png"), "vfx_smoke");
        }
        if self.rune_ring.is_none() {
            self.rune_ring = load_vfx_tex(ctx, &dir.join("vfx_rune_ring.png"), "vfx_rune_ring");
        }
        if self.flash.is_none() {
            self.flash = load_vfx_tex(ctx, &dir.join("vfx_flash.png"), "vfx_flash");
        }
        if self.shard.is_none() {
            self.shard = load_vfx_tex(ctx, &dir.join("vfx_shard.png"), "vfx_shard");
        }
    }

    pub fn sprite_id(&self, kind: ParticleSpriteKind) -> Option<egui::TextureId> {
        match kind {
            ParticleSpriteKind::Spark => self.spark.as_ref().map(|t| t.id()),
            ParticleSpriteKind::Smoke => self.smoke.as_ref().map(|t| t.id()),
            ParticleSpriteKind::Shard => self.shard.as_ref().map(|t| t.id()),
            ParticleSpriteKind::Flash => self.flash.as_ref().map(|t| t.id()),
        }
    }

    pub fn rune_ring_id(&self) -> Option<egui::TextureId> {
        self.rune_ring.as_ref().map(|t| t.id())
    }
}

fn load_vfx_tex(ctx: &Context, path: &Path, name: &str) -> Option<TextureHandle> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let cimg = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture(name, cimg, TextureOptions::LINEAR))
}

/// Non-destructively ensures the 5 reusable additive VFX PNG sprites exist in `project_dir/assets/vfx/`.
pub fn ensure_vfx_sprite_assets(project_dir: &Path) -> std::io::Result<usize> {
    let dir = project_dir.join("assets/vfx");
    std::fs::create_dir_all(&dir)?;
    let mut created = 0usize;

    let spark_p = dir.join("vfx_spark.png");
    if !spark_p.exists() {
        synth_vfx_spark(128).save(&spark_p).map_err(std::io::Error::other)?;
        created += 1;
    }
    let smoke_p = dir.join("vfx_smoke.png");
    if !smoke_p.exists() {
        synth_vfx_smoke(128).save(&smoke_p).map_err(std::io::Error::other)?;
        created += 1;
    }
    let rune_p = dir.join("vfx_rune_ring.png");
    if !rune_p.exists() {
        synth_vfx_rune_ring(256).save(&rune_p).map_err(std::io::Error::other)?;
        created += 1;
    }
    let flash_p = dir.join("vfx_flash.png");
    if !flash_p.exists() {
        synth_vfx_flash(128).save(&flash_p).map_err(std::io::Error::other)?;
        created += 1;
    }
    let shard_p = dir.join("vfx_shard.png");
    if !shard_p.exists() {
        synth_vfx_shard(64).save(&shard_p).map_err(std::io::Error::other)?;
        created += 1;
    }
    Ok(created)
}

/// Returns the synthesized or custom RGBA8 buffer of `vfx_rune_ring.png` for 3D PBR summon seal discs!
pub fn rune_ring_rgba_for_3d(project_dir: &Path) -> (u32, u32, Vec<u8>) {
    let _ = ensure_vfx_sprite_assets(project_dir);
    let p = project_dir.join("assets/vfx/vfx_rune_ring.png");
    if let Ok(bytes) = std::fs::read(&p) {
        if let Ok(img) = image::load_from_memory(&bytes) {
            let rgba = img.to_rgba8();
            return (rgba.width(), rgba.height(), rgba.into_raw());
        }
    }
    let fallback = synth_vfx_rune_ring(256);
    (fallback.width(), fallback.height(), fallback.into_raw())
}

fn synth_vfx_spark(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    ImageBuffer::from_fn(dim, dim, |x, y| {
        let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let r = (nx * nx + ny * ny).sqrt();
        let halo = (-r * r * 5.2).exp();
        let core = (-r * r * 26.0).exp();
        let ray_h = (-ny.abs() * 14.0).exp() * (-nx.abs() * 2.8).exp();
        let ray_v = (-nx.abs() * 14.0).exp() * (-ny.abs() * 2.8).exp();
        let intensity = (halo * 0.72 + core * 0.95 + (ray_h + ray_v) * 0.65).clamp(0.0, 1.0);
        let edge_fade = (1.0 - r).clamp(0.0, 1.0).powf(0.45);
        let a = (intensity * edge_fade * 255.0) as u8;
        let hot = (core * 0.85 + 0.15).clamp(0.0, 1.0);
        let rgb = (205.0 + hot * 50.0).min(255.0) as u8;
        Rgba([rgb, rgb, rgb, a])
    })
}

fn synth_vfx_smoke(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    ImageBuffer::from_fn(dim, dim, |x, y| {
        let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let r = (nx * nx + ny * ny).sqrt();
        let radial = (1.0 - r).clamp(0.0, 1.0).powf(1.85);
        let n1 = ((nx * 4.2 + ny * 2.7).sin() * (ny * 4.6 - nx * 2.1).cos()) * 0.5 + 0.5;
        let n2 = ((nx * 9.5 - ny * 7.8 + 1.3).sin() * (nx * 6.4 + ny * 8.2).cos()) * 0.5 + 0.5;
        let cloud = (n1 * 0.65 + n2 * 0.35).clamp(0.15, 1.0);
        let alpha = (radial * cloud * 195.0).clamp(0.0, 255.0) as u8;
        let shade = (185.0 + cloud * 65.0).min(255.0) as u8;
        Rgba([shade, shade, shade, alpha])
    })
}

fn synth_vfx_rune_ring(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    ImageBuffer::from_fn(dim, dim, |x, y| {
        let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let r = (nx * nx + ny * ny).sqrt();
        let a = ny.atan2(nx);
        // Outer and inner concentric arcane rings
        let ring_outer = (-((r - 0.84) / 0.032).powi(2)).exp();
        let ring_mid = (-((r - 0.64) / 0.024).powi(2)).exp();
        let ring_inner = (-((r - 0.38) / 0.022).powi(2)).exp();
        // 12 radial runic glyph ticks between mid & outer rings
        let rune_band = if (0.66..=0.82).contains(&r) {
            let sector = ((a * 12.0).sin().abs()).powf(5.0);
            let bar = ((a * 6.0 + r * 24.0).cos().abs()).powf(6.0);
            (sector * 0.85 + bar * 0.45).clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Hexagram star spokes inside middle ring
        let star = if (0.38..=0.64).contains(&r) {
            let tri1 = (r * (a * 3.0).cos() - 0.30).abs();
            let tri2 = (r * (a * 3.0 + std::f32::consts::PI).cos() - 0.30).abs();
            ((-((tri1 / 0.024).powi(2))).exp() + (-((tri2 / 0.024).powi(2))).exp()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let glow = (ring_outer * 1.15 + ring_mid * 0.95 + ring_inner * 0.72 + rune_band * 0.95 + star * 0.85)
            .clamp(0.0, 1.0);
        let soft_aura = (-((r - 0.74) / 0.22).powi(2)).exp() * 0.22;
        let total = (glow + soft_aura).clamp(0.0, 1.0) * if r > 0.98 { 0.0 } else { 1.0 };
        let rgb = (225.0 + glow * 30.0).min(255.0) as u8;
        Rgba([rgb, rgb, rgb, (total * 255.0) as u8])
    })
}

fn synth_vfx_flash(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    ImageBuffer::from_fn(dim, dim, |x, y| {
        let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let r = (nx * nx + ny * ny).sqrt();
        let core = (-r * r * 14.0).exp();
        let d1 = (nx + ny).abs() * 0.707;
        let d2 = (nx - ny).abs() * 0.707;
        let cross = (-ny.abs() * 18.0).exp() * (-nx.abs() * 2.0).exp()
            + (-nx.abs() * 18.0).exp() * (-ny.abs() * 2.0).exp();
        let diag = ((-d1 * 22.0).exp() + (-d2 * 22.0).exp()) * (-r * 3.0).exp() * 0.6;
        let val = (core + cross * 0.85 + diag).clamp(0.0, 1.0) * (1.0 - r).clamp(0.0, 1.0).powf(0.35);
        Rgba([255, 255, 255, (val * 255.0) as u8])
    })
}

fn synth_vfx_shard(dim: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    ImageBuffer::from_fn(dim, dim, |x, y| {
        let nx = (x as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        let ny = (y as f32 / (dim - 1) as f32) * 2.0 - 1.0;
        // Elongated crystal diamond polygon (|nx|*1.9 + |ny|*1.05 < 0.92)
        let d = nx.abs() * 1.9 + ny.abs() * 1.05;
        if d > 0.92 {
            return Rgba([0, 0, 0, 0]);
        }
        let edge_aa = ((0.92 - d) * 14.0).clamp(0.0, 1.0);
        let facet = if nx > 0.0 && ny < 0.1 {
            1.0
        } else if nx < 0.0 && ny > -0.1 {
            0.70
        } else {
            0.84
        };
        let rim = ((d - 0.74) * 5.0).clamp(0.0, 1.0) * 0.45;
        let r = ((165.0 * facet + rim * 90.0).min(255.0)) as u8;
        let g = ((232.0 * facet + rim * 25.0).min(255.0)) as u8;
        let b = 255u8;
        let a = (edge_aa * (205.0 + rim * 50.0).min(255.0)) as u8;
        Rgba([r, g, b, a])
    })
}

fn paint_rotated_sprite(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    center: Pos2,
    size: Vec2,
    angle: f32,
    tint: Color32,
) {
    let hw = size.x * 0.5;
    let hh = size.y * 0.5;
    let (s, c) = angle.sin_cos();
    let rot = |dx: f32, dy: f32| Pos2::new(center.x + dx * c - dy * s, center.y + dx * s + dy * c);
    let mut mesh = egui::Mesh::with_texture(tex_id);
    mesh.vertices = vec![
        egui::epaint::Vertex { pos: rot(-hw, -hh), uv: Pos2::new(0.0, 0.0), color: tint },
        egui::epaint::Vertex { pos: rot(hw, -hh), uv: Pos2::new(1.0, 0.0), color: tint },
        egui::epaint::Vertex { pos: rot(hw, hh), uv: Pos2::new(1.0, 1.0), color: tint },
        egui::epaint::Vertex { pos: rot(-hw, hh), uv: Pos2::new(0.0, 1.0), color: tint },
    ];
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    painter.add(Shape::mesh(mesh));
}

// ============================================================================
// 60–144 FPS COMBAT VFX ENGINE (Particles, Shockwaves, Lunges, Bolts, Flyers)
// ============================================================================

#[derive(Debug, Clone)]
pub struct VfxParticle {
    pub pos: Pos2,
    pub vel: Vec2,
    pub gravity: f32,
    pub drag: f32,
    pub size: f32,
    pub color: Color32,
    pub kind: ParticleSpriteKind,
    pub rotation: f32,
    pub ang_vel: f32,
    pub elapsed: f32,
    pub lifetime: f32,
}

#[derive(Debug, Clone)]
pub struct ShockwaveRing {
    pub center: Pos2,
    pub max_radius: f32,
    pub color: Color32,
    pub elapsed: f32,
    pub duration: f32,
}

#[derive(Debug, Clone)]
pub struct ActiveLunge {
    pub attacker: TargetRef,
    pub target: TargetRef,
    pub start_pos: Pos2,
    pub target_pos: Pos2,
    pub elapsed: f32,
    pub duration: f32,
    pub impact_fired: bool,
    pub impact_color: Color32,
}

#[derive(Debug, Clone)]
pub struct SpellBolt {
    pub start: Pos2,
    pub end: Pos2,
    pub control: Pos2,
    pub color: Color32,
    pub elapsed: f32,
    pub duration: f32,
    pub trail_accum: f32,
}

#[derive(Debug, Clone)]
pub struct FlyingCardAnim {
    pub title: String,
    pub cost: u32,
    pub rarity: Rarity,
    pub is_card_back: bool,
    pub start: Pos2,
    pub end: Pos2,
    pub elapsed: f32,
    pub duration: f32,
    pub hold_center: bool,
    pub burst_color: Option<Color32>,
    pub burst_done: bool,
}

#[derive(Debug, Clone)]
pub struct FloatingPopup {
    pub text: String,
    pub color: Color32,
    pub anchor: Pos2,
    pub elapsed: f32,
    pub duration: f32,
    pub big: bool,
}

#[derive(Debug, Clone)]
pub struct ActionToast {
    pub text: String,
    pub is_enemy: bool,
    pub elapsed: f32,
    pub lifetime: f32,
}

#[derive(Debug, Clone)]
pub struct SummonRitualVfx {
    pub center: Pos2,
    pub color: Color32,
    pub is_legendary: bool,
    pub elapsed: f32,
    pub duration: f32,
}

#[derive(Debug, Clone)]
pub struct CameraPushIn {
    pub world_target: Vec3,
    pub intensity: f32,
    pub elapsed: f32,
    pub duration: f32,
}

pub struct CcgVfxEngine {
    pub particles: Vec<VfxParticle>,
    pub shockwaves: Vec<ShockwaveRing>,
    pub summon_rituals: Vec<SummonRitualVfx>,
    pub lunges: Vec<ActiveLunge>,
    pub bolts: Vec<SpellBolt>,
    pub flying_cards: Vec<FlyingCardAnim>,
    pub popups: Vec<FloatingPopup>,
    pub floating_log: Vec<ActionToast>,
    pub entity_hit_flash: HashMap<EntityInstanceId, f32>,
    pub sovereign_hit_flash: [f32; 2],
    pub camera_trauma: f32,
    pub hit_stop_timer: f32,
    pub camera_focus: Option<CameraPushIn>,
    rng_state: u64,
}

impl Default for CcgVfxEngine {
    fn default() -> Self {
        Self {
            particles: Vec::with_capacity(320),
            shockwaves: Vec::new(),
            summon_rituals: Vec::new(),
            lunges: Vec::new(),
            bolts: Vec::new(),
            flying_cards: Vec::new(),
            popups: Vec::new(),
            floating_log: Vec::new(),
            entity_hit_flash: HashMap::new(),
            sovereign_hit_flash: [0.0, 0.0],
            camera_trauma: 0.0,
            hit_stop_timer: 0.0,
            camera_focus: None,
            rng_state: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl CcgVfxEngine {
    fn next_f32(&mut self) -> f32 {
        self.rng_state ^= self.rng_state << 13;
        self.rng_state ^= self.rng_state >> 7;
        self.rng_state ^= self.rng_state << 17;
        ((self.rng_state & 0x00FF_FFFF) as f32) / 16_777_216.0
    }

    /// Triggers a brief 40–60ms combat Hit-Stop freeze frame for visceral heavy-hit weight!
    pub fn trigger_hit_stop(&mut self, seconds: f32) {
        self.hit_stop_timer = self.hit_stop_timer.max(seconds.clamp(0.0, 0.09));
    }

    pub fn is_hit_stopped(&self) -> bool {
        self.hit_stop_timer > 0.001
    }

    /// Triggers a smooth cinematic 3D camera push-in toward a world point (Legendaries & lethal hits).
    pub fn trigger_camera_push_in(&mut self, world_target: Vec3, intensity: f32, duration: f32) {
        self.camera_focus = Some(CameraPushIn {
            world_target,
            intensity: intensity.clamp(0.0, 1.0),
            elapsed: 0.0,
            duration: duration.max(0.25),
        });
    }

    /// Returns `(world_target, blend_weight 0..1)` for the active dynamic camera push-in.
    pub fn sample_camera_push_in(&self) -> Option<(Vec3, f32)> {
        let cf = self.camera_focus.as_ref()?;
        let t = (cf.elapsed / cf.duration.max(0.01)).clamp(0.0, 1.0);
        let env = if t < 0.24 {
            Easing::EaseOutCubic.sample(t / 0.24)
        } else {
            1.0 - Easing::EaseInOutCubic.sample(((t - 0.24) / 0.76).clamp(0.0, 1.0))
        };
        Some((cf.world_target, env * cf.intensity))
    }

    pub fn spawn_burst(&mut self, center: Pos2, color: Color32, count: usize, speed_scale: f32) {
        for i in 0..count {
            let base_angle = (std::f32::consts::TAU * i as f32) / (count.max(1) as f32);
            let angle = base_angle + (self.next_f32() - 0.5) * 0.45;
            let spd = (95.0 + self.next_f32() * 240.0) * speed_scale;
            let size = 3.0 + self.next_f32() * 5.0;
            let lifetime = 0.45 + self.next_f32() * 0.45;
            let rot = self.next_f32() * std::f32::consts::TAU;
            let ang_vel = (self.next_f32() - 0.5) * 7.5;
            self.particles.push(VfxParticle {
                pos: center,
                vel: Vec2::new(angle.cos() * spd, angle.sin() * spd - 55.0),
                gravity: 260.0,
                drag: 0.96,
                size,
                color,
                kind: ParticleSpriteKind::Spark,
                rotation: rot,
                ang_vel,
                elapsed: 0.0,
                lifetime,
            });
        }
    }

    /// Spawns a blinding starburst impact flash sprite at the point of contact.
    pub fn spawn_impact_flash(&mut self, center: Pos2, color: Color32, size: f32) {
        let rot = self.next_f32() * std::f32::consts::TAU;
        self.particles.push(VfxParticle {
            pos: center,
            vel: Vec2::ZERO,
            gravity: 0.0,
            drag: 1.0,
            size,
            color,
            kind: ParticleSpriteKind::Flash,
            rotation: rot,
            ang_vel: 1.8,
            elapsed: 0.0,
            lifetime: 0.22,
        });
    }

    /// Shatters a creature's Shield into 22 tumbling cyan crystal shards + diamond flash + double ring!
    pub fn spawn_shield_shatter(&mut self, center: Pos2) {
        let cyan = Color32::from_rgb(72, 206, 255);
        let ice = Color32::from_rgb(205, 244, 255);
        self.spawn_impact_flash(center, ice, 42.0);
        self.spawn_shockwave(center, 96.0, cyan);
        self.spawn_shockwave(center, 58.0, ice);
        let count = 22usize;
        for i in 0..count {
            let a = (std::f32::consts::TAU * i as f32) / count as f32 + (self.next_f32() - 0.5) * 0.28;
            let spd = 140.0 + self.next_f32() * 240.0;
            let sz = 5.5 + self.next_f32() * 6.0;
            let rot = self.next_f32() * std::f32::consts::TAU;
            let ang_vel = (self.next_f32() - 0.5) * 14.0;
            let lifetime = 0.55 + self.next_f32() * 0.42;
            self.particles.push(VfxParticle {
                pos: center + Vec2::new(a.cos() * 14.0, a.sin() * 14.0),
                vel: Vec2::new(a.cos() * spd, a.sin() * spd - 95.0),
                gravity: 420.0,
                drag: 0.97,
                size: sz,
                color: if i % 3 == 0 { ice } else { cyan },
                kind: ParticleSpriteKind::Shard,
                rotation: rot,
                ang_vel,
                elapsed: 0.0,
                lifetime,
            });
        }
    }

    /// Spawns differentiated VFX clouds/flashes/sparks tailored to creature archetype or ability tag.
    pub fn spawn_archetype_impact(&mut self, center: Pos2, archetype: &str, color: Color32) {
        self.spawn_impact_flash(center, color, 34.0);
        match archetype {
            "seraph" | "radiant" => {
                self.spawn_shockwave(center, 94.0, Color32::from_rgb(255, 228, 118));
                self.spawn_burst(center, Color32::from_rgb(255, 236, 150), 22, 1.15);
            }
            "reaper" | "shadow" | "death" => {
                for i in 0..14 {
                    let a = (std::f32::consts::TAU * i as f32) / 14.0;
                    let spd = 45.0 + self.next_f32() * 95.0;
                    let sz = 14.0 + self.next_f32() * 14.0;
                    let rot = self.next_f32() * std::f32::consts::TAU;
                    let ang_vel = (self.next_f32() - 0.5) * 2.4;
                    let lifetime = 0.65 + self.next_f32() * 0.45;
                    self.particles.push(VfxParticle {
                        pos: center,
                        vel: Vec2::new(a.cos() * spd, a.sin() * spd - 40.0),
                        gravity: -35.0,
                        drag: 0.95,
                        size: sz,
                        color: Color32::from_rgb(138, 32, 86),
                        kind: ParticleSpriteKind::Smoke,
                        rotation: rot,
                        ang_vel,
                        elapsed: 0.0,
                        lifetime,
                    });
                }
                self.spawn_burst(center, color, 20, 0.95);
            }
            "behemoth" | "heavy" => {
                self.spawn_shockwave(center, 125.0, color);
                for i in 0..12 {
                    let a = (std::f32::consts::TAU * i as f32) / 12.0;
                    let spd = 65.0 + self.next_f32() * 120.0;
                    let sz = 16.0 + self.next_f32() * 14.0;
                    let rot = self.next_f32() * std::f32::consts::TAU;
                    let ang_vel = (self.next_f32() - 0.5) * 3.0;
                    let lifetime = 0.60 + self.next_f32() * 0.40;
                    self.particles.push(VfxParticle {
                        pos: center,
                        vel: Vec2::new(a.cos() * spd, a.sin() * spd * 0.55 - 25.0),
                        gravity: 40.0,
                        drag: 0.93,
                        size: sz,
                        color: Color32::from_rgb(180, 120, 92),
                        kind: ParticleSpriteKind::Smoke,
                        rotation: rot,
                        ang_vel,
                        elapsed: 0.0,
                        lifetime,
                    });
                }
                self.spawn_burst(center, color, 28, 1.25);
            }
            "poison" => {
                let green = Color32::from_rgb(68, 232, 102);
                for i in 0..10 {
                    let a = (std::f32::consts::TAU * i as f32) / 10.0;
                    let spd = 40.0 + self.next_f32() * 80.0;
                    let sz = 12.0 + self.next_f32() * 10.0;
                    let rot = self.next_f32() * std::f32::consts::TAU;
                    let ang_vel = (self.next_f32() - 0.5) * 2.5;
                    let lifetime = 0.62 + self.next_f32() * 0.35;
                    self.particles.push(VfxParticle {
                        pos: center,
                        vel: Vec2::new(a.cos() * spd, a.sin() * spd - 35.0),
                        gravity: -28.0,
                        drag: 0.96,
                        size: sz,
                        color: green,
                        kind: ParticleSpriteKind::Smoke,
                        rotation: rot,
                        ang_vel,
                        elapsed: 0.0,
                        lifetime,
                    });
                }
                self.spawn_burst(center, green, 18, 0.85);
            }
            _ => {
                self.spawn_burst(center, color, 18, 1.0);
            }
        }
    }

    pub fn spawn_shockwave(&mut self, center: Pos2, max_radius: f32, color: Color32) {
        self.shockwaves.push(ShockwaveRing {
            center,
            max_radius,
            color,
            elapsed: 0.0,
            duration: 0.42,
        });
    }

    /// Triggers an epic vertical light-pillar summoning ritual with rising runic rings & vortex sparks!
    pub fn spawn_summon_ritual(&mut self, center: Pos2, color: Color32, is_legendary: bool) {
        self.summon_rituals.push(SummonRitualVfx {
            center,
            color,
            is_legendary,
            elapsed: 0.0,
            duration: if is_legendary { 1.15 } else { 0.82 },
        });
        self.spawn_impact_flash(center, color, if is_legendary { 56.0 } else { 36.0 });
        let count = if is_legendary { 48 } else { 32 };
        for i in 0..count {
            let a = (std::f32::consts::TAU * i as f32) / count as f32;
            let radius = 14.0 + self.next_f32() * 44.0;
            let start = Pos2::new(center.x + a.cos() * radius, center.y + a.sin() * radius * 0.36);
            let up = -140.0 - self.next_f32() * (if is_legendary { 240.0 } else { 150.0 });
            let size = 2.8 + self.next_f32() * (if is_legendary { 5.2 } else { 3.8 });
            let lifetime = 0.55 + self.next_f32() * 0.55;
            let rot = self.next_f32() * std::f32::consts::TAU;
            let ang_vel = (self.next_f32() - 0.5) * 6.0;
            self.particles.push(VfxParticle {
                pos: start,
                vel: Vec2::new(a.cos() * 32.0, up),
                gravity: -25.0,
                drag: 0.97,
                size,
                color: if i % 4 == 0 { Color32::WHITE } else { color },
                kind: if i % 7 == 0 { ParticleSpriteKind::Smoke } else { ParticleSpriteKind::Spark },
                rotation: rot,
                ang_vel,
                elapsed: 0.0,
                lifetime,
            });
        }
        self.spawn_shockwave(center, if is_legendary { 135.0 } else { 92.0 }, color);
        if is_legendary {
            self.camera_trauma = (self.camera_trauma + 0.45).min(1.0);
        }
    }

    pub fn trigger_lunge(
        &mut self,
        attacker: TargetRef,
        target: TargetRef,
        start_pos: Pos2,
        target_pos: Pos2,
        impact_color: Color32,
        speed_mult: f32,
    ) {
        self.lunges.push(ActiveLunge {
            attacker,
            target,
            start_pos,
            target_pos,
            elapsed: 0.0,
            duration: (0.62 / speed_mult.max(0.4)).clamp(0.24, 0.72),
            impact_fired: false,
            impact_color,
        });
    }

    pub fn spawn_spell_bolt(&mut self, start: Pos2, end: Pos2, color: Color32) {
        let mid = Pos2::new((start.x + end.x) * 0.5 + 60.0, (start.y + end.y) * 0.5 - 80.0);
        self.bolts.push(SpellBolt {
            start,
            end,
            control: mid,
            color,
            elapsed: 0.0,
            duration: 0.36,
            trail_accum: 0.0,
        });
    }

    pub fn spawn_flying_card(&mut self, anim: FlyingCardAnim) {
        self.flying_cards.push(anim);
    }

    pub fn spawn_popup(&mut self, anchor: Pos2, text: String, color: Color32, big: bool) {
        self.popups.push(FloatingPopup {
            text,
            color,
            anchor,
            elapsed: 0.0,
            duration: if big { 1.35 } else { 1.05 },
            big,
        });
    }

    pub fn push_floating_log(&mut self, text: impl Into<String>, is_enemy: bool) {
        self.floating_log.push(ActionToast {
            text: text.into(),
            is_enemy,
            elapsed: 0.0,
            lifetime: 7.5,
        });
        while self.floating_log.len() > 8 {
            self.floating_log.remove(0);
        }
    }

    pub fn trigger_hit_flash(&mut self, target: TargetRef, strength: f32) {
        match target {
            TargetRef::Entity(id) => {
                self.entity_hit_flash.insert(id, 1.0);
            }
            TargetRef::Sovereign(pid) => {
                if (pid as usize) < 2 {
                    self.sovereign_hit_flash[pid as usize] = 1.0;
                }
            }
        }
        self.camera_trauma = (self.camera_trauma + strength).min(1.0);
    }

    /// Computes live lunge displacement `(offset_vec, scale_mult)` for an entity or Sovereign currently attacking!
    pub fn lunge_transform_for(&self, who: TargetRef) -> (Vec2, f32) {
        for l in &self.lunges {
            if l.attacker == who {
                let t = (l.elapsed / l.duration.max(0.01)).clamp(0.0, 1.0);
                let delta = l.target_pos - l.start_pos;
                if t < 0.28 {
                    let u = Easing::EaseOutCubic.sample(t / 0.28);
                    return (delta * (-0.14 * u), 1.0 + 0.08 * u);
                } else if t < 0.52 {
                    let u = ((t - 0.28) / 0.24).powi(2);
                    let f = -0.14 + 0.99 * u;
                    return (delta * f, 1.08 + 0.26 * u);
                } else {
                    let u = Easing::EaseOutBack.sample(((t - 0.52) / 0.48).clamp(0.0, 1.0));
                    let f = 0.85 * (1.0 - u);
                    return (delta * f, 1.34 - 0.34 * u);
                }
            }
        }
        (Vec2::ZERO, 1.0)
    }

    pub fn hit_flash_for(&self, who: TargetRef) -> f32 {
        match who {
            TargetRef::Entity(id) => self.entity_hit_flash.get(&id).copied().unwrap_or(0.0),
            TargetRef::Sovereign(pid) => self.sovereign_hit_flash.get(pid as usize).copied().unwrap_or(0.0),
        }
    }

    pub fn tick(&mut self, dt: f32, viewport: Rect, reduced_motion: bool) {
        if self.camera_trauma > 0.0 {
            self.camera_trauma = (self.camera_trauma - dt * 2.2).max(0.0);
        }
        if let Some(cf) = &mut self.camera_focus {
            cf.elapsed += dt;
            if cf.elapsed >= cf.duration {
                self.camera_focus = None;
            }
        }
        // Hit-Stop (40–60ms): pause physics/combat simulation right on impact while keeping camera shake active!
        if self.hit_stop_timer > 0.0 {
            self.hit_stop_timer = (self.hit_stop_timer - dt).max(0.0);
            if !reduced_motion {
                return;
            }
        }

        // Ambient floating golden/crimson arena embers
        if !reduced_motion && self.particles.len() < 140 && self.next_f32() < dt * 14.0 {
            let x = viewport.min.x + self.next_f32() * viewport.width();
            let y = viewport.max.y - self.next_f32() * 60.0;
            let gold = self.next_f32() > 0.45;
            let vx = (self.next_f32() - 0.5) * 28.0;
            let vy = -30.0 - self.next_f32() * 42.0;
            let size = 1.8 + self.next_f32() * 2.6;
            let lifetime = 2.2 + self.next_f32() * 2.0;
            let rot = self.next_f32() * std::f32::consts::TAU;
            let ang_vel = (self.next_f32() - 0.5) * 3.0;
            self.particles.push(VfxParticle {
                pos: Pos2::new(x, y),
                vel: Vec2::new(vx, vy),
                gravity: -8.0,
                drag: 0.995,
                size,
                color: if gold {
                    Color32::from_rgb(255, 210, 95)
                } else {
                    Color32::from_rgb(248, 92, 92)
                },
                kind: ParticleSpriteKind::Spark,
                rotation: rot,
                ang_vel,
                elapsed: 0.0,
                lifetime,
            });
        }

        for p in &mut self.particles {
            p.elapsed += dt;
            p.vel.y += p.gravity * dt;
            p.vel *= p.drag;
            p.pos += p.vel * dt;
            p.rotation += p.ang_vel * dt;
        }
        self.particles.retain(|p| p.elapsed < p.lifetime);

        for sw in &mut self.shockwaves {
            sw.elapsed += dt;
        }
        self.shockwaves.retain(|sw| sw.elapsed < sw.duration);

        for sr in &mut self.summon_rituals {
            sr.elapsed += dt;
        }
        self.summon_rituals.retain(|sr| sr.elapsed < sr.duration);

        let mut impact_events: Vec<(TargetRef, Pos2, Color32)> = Vec::new();
        for l in &mut self.lunges {
            l.elapsed += dt;
            if !l.impact_fired && l.elapsed >= l.duration * 0.52 {
                l.impact_fired = true;
                impact_events.push((l.target, l.target_pos, l.impact_color));
            }
        }
        self.lunges.retain(|l| l.elapsed < l.duration);
        for (tgt, pos, col) in impact_events {
            self.trigger_hit_flash(tgt, 0.65);
            self.spawn_impact_flash(pos, col, 36.0);
            self.spawn_shockwave(pos, 92.0, col);
            self.spawn_burst(pos, col, 30, 1.1);
        }

        let mut bolt_impacts: Vec<(Pos2, Color32)> = Vec::new();
        let mut bolt_trails: Vec<(Pos2, Color32)> = Vec::new();
        for b in &mut self.bolts {
            b.elapsed += dt;
            b.trail_accum += dt;
            let t = (b.elapsed / b.duration.max(0.01)).clamp(0.0, 1.0);
            let curve = QuadraticBezier {
                p0: Vec3::new(b.start.x, b.start.y, 0.0),
                control: Vec3::new(b.control.x, b.control.y, 0.0),
                p2: Vec3::new(b.end.x, b.end.y, 0.0),
            };
            let pt = curve.sample(t);
            if b.trail_accum >= 0.018 {
                b.trail_accum = 0.0;
                bolt_trails.push((Pos2::new(pt.x, pt.y), b.color));
            }
            if b.elapsed >= b.duration {
                bolt_impacts.push((b.end, b.color));
            }
        }
        self.bolts.retain(|b| b.elapsed < b.duration);
        for (pt, col) in bolt_trails {
            self.spawn_burst(pt, col, 2, 0.25);
        }
        for (end, col) in bolt_impacts {
            self.spawn_shockwave(end, 84.0, col);
            self.spawn_burst(end, col, 28, 1.05);
            self.camera_trauma = (self.camera_trauma + 0.35).min(1.0);
        }

        let mut card_bursts: Vec<(Pos2, Color32)> = Vec::new();
        for fc in &mut self.flying_cards {
            fc.elapsed += dt;
            if !fc.burst_done && fc.elapsed >= fc.duration * 0.85 {
                fc.burst_done = true;
                if let Some(col) = fc.burst_color {
                    card_bursts.push((fc.end, col));
                }
            }
        }
        self.flying_cards.retain(|fc| fc.elapsed < fc.duration);
        for (pos, col) in card_bursts {
            self.spawn_shockwave(pos, 72.0, col);
            self.spawn_burst(pos, col, 24, 0.85);
        }

        for pop in &mut self.popups {
            pop.elapsed += dt;
        }
        self.popups.retain(|p| p.elapsed < p.duration);

        for fl in &mut self.floating_log {
            fl.elapsed += dt;
        }
        self.floating_log.retain(|fl| fl.elapsed < fl.lifetime);

        for v in self.entity_hit_flash.values_mut() {
            *v = (*v - dt * 3.8).max(0.0);
        }
        self.entity_hit_flash.retain(|_, v| *v > 0.01);
        for s in &mut self.sovereign_hit_flash {
            *s = (*s - dt * 3.4).max(0.0);
        }
    }

    pub fn paint_overlays(&self, ctx: &Context, viewport: Rect) {
        self.paint_overlays_with_sprites(ctx, viewport, None);
    }

    pub fn paint_overlays_with_sprites(
        &self,
        ctx: &Context,
        viewport: Rect,
        mut sprites: Option<&mut VfxSpriteAtlas>,
    ) {
        if let Some(atlas) = sprites.as_deref_mut() {
            atlas.ensure_loaded(ctx);
        }
        let rune_tex = sprites.as_deref().and_then(|a| a.rune_ring_id());
        let spark_tex = sprites.as_deref().and_then(|a| a.sprite_id(ParticleSpriteKind::Spark));
        let smoke_tex = sprites.as_deref().and_then(|a| a.sprite_id(ParticleSpriteKind::Smoke));
        let shard_tex = sprites.as_deref().and_then(|a| a.sprite_id(ParticleSpriteKind::Shard));
        let flash_tex = sprites.as_deref().and_then(|a| a.sprite_id(ParticleSpriteKind::Flash));

        let fg = ctx
            .layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("luro_ccg_vfx_layer"),
            ))
            .with_clip_rect(viewport);

        // 1. Epic Vertical Summon Pillars & Rising Rotating Runic Portals
        for sr in &self.summon_rituals {
            let t = (sr.elapsed / sr.duration.max(0.01)).clamp(0.0, 1.0);
            let fade = if t < 0.2 {
                t / 0.2
            } else {
                (1.0 - (t - 0.2) / 0.8).clamp(0.0, 1.0)
            };
            // Ground rotating runic seal sprite under the beam!
            if let Some(rid) = rune_tex {
                let seal_d = (if sr.is_legendary { 188.0 } else { 132.0 }) * (0.45 + 0.65 * Easing::EaseOutCubic.sample(t.min(0.6) / 0.6));
                let sa = (fade * 215.0) as u8;
                let stint = Color32::from_rgba_unmultiplied(sr.color.r(), sr.color.g(), sr.color.b(), sa);
                paint_rotated_sprite(
                    &fg,
                    rid,
                    sr.center + Vec2::new(0.0, 4.0),
                    Vec2::new(seal_d, seal_d * 0.42),
                    sr.elapsed * (if sr.is_legendary { 3.2 } else { 2.1 }),
                    stint,
                );
            }
            let beam_w = (if sr.is_legendary { 86.0 } else { 58.0 }) * (1.0 - t * 0.55);
            let beam_h = if sr.is_legendary { 380.0 } else { 260.0 };
            let beam_rect = Rect::from_min_max(
                Pos2::new(sr.center.x - beam_w * 0.5, sr.center.y - beam_h),
                Pos2::new(sr.center.x + beam_w * 0.5, sr.center.y + 8.0),
            );
            let outer_a = (fade * 82.0) as u8;
            let inner_a = (fade * 145.0) as u8;
            fg.rect_filled(
                beam_rect,
                16.0,
                Color32::from_rgba_unmultiplied(sr.color.r(), sr.color.g(), sr.color.b(), outer_a),
            );
            let core_rect = Rect::from_min_max(
                Pos2::new(sr.center.x - beam_w * 0.22, sr.center.y - beam_h * 0.92),
                Pos2::new(sr.center.x + beam_w * 0.22, sr.center.y + 4.0),
            );
            fg.rect_filled(
                core_rect,
                8.0,
                Color32::from_rgba_unmultiplied(255, 250, 230, inner_a),
            );

            // 3 rising concentric perspective runic portal rings
            for ring_i in 0..3 {
                let rt = (t * 1.35 - ring_i as f32 * 0.18).clamp(0.0, 1.0);
                if rt <= 0.01 || rt >= 0.99 {
                    continue;
                }
                let rx = (34.0 + rt * (if sr.is_legendary { 78.0 } else { 52.0 })) * (1.0 - rt * 0.2);
                let ry = rx * 0.34;
                let cy = sr.center.y - rt * (if sr.is_legendary { 185.0 } else { 125.0 });
                let ra = ((1.0 - rt) * 235.0) as u8;
                let rcol = Color32::from_rgba_unmultiplied(sr.color.r(), sr.color.g(), sr.color.b(), ra);
                let segs = 24usize;
                let mut pts = Vec::with_capacity(segs + 1);
                for k in 0..=segs {
                    let a = (k as f32 / segs as f32) * std::f32::consts::TAU;
                    pts.push(Pos2::new(sr.center.x + a.cos() * rx, cy + a.sin() * ry));
                }
                for pair in pts.windows(2) {
                    fg.line_segment([pair[0], pair[1]], Stroke::new(2.6_f32, rcol));
                }
            }
        }

        // 2. Shockwave rings (with subtle runic ring texture overlay)
        for sw in &self.shockwaves {
            let t = (sw.elapsed / sw.duration.max(0.01)).clamp(0.0, 1.0);
            let rad = Easing::EaseOutCubic.sample(t) * sw.max_radius;
            let alpha = ((1.0 - t) * 230.0) as u8;
            let col = Color32::from_rgba_unmultiplied(sw.color.r(), sw.color.g(), sw.color.b(), alpha);
            if let Some(rid) = rune_tex {
                let r_tint = Color32::from_rgba_unmultiplied(sw.color.r(), sw.color.g(), sw.color.b(), alpha / 2);
                paint_rotated_sprite(
                    &fg,
                    rid,
                    sw.center,
                    Vec2::splat(rad * 2.15),
                    sw.elapsed * 2.8,
                    r_tint,
                );
            }
            fg.circle_stroke(sw.center, rad, Stroke::new((1.0 - t) * 5.0 + 1.0, col));
        }

        // 3. Textured Additive Particles (Spark / Smoke / Crystal Shard / Starburst Flash)
        for p in &self.particles {
            let t = (p.elapsed / p.lifetime.max(0.01)).clamp(0.0, 1.0);
            let alpha = match p.kind {
                ParticleSpriteKind::Smoke => ((1.0 - t).powf(1.35) * 165.0) as u8,
                ParticleSpriteKind::Flash => ((1.0 - t).powf(1.6) * 255.0) as u8,
                _ => ((1.0 - t) * 245.0) as u8,
            };
            let tint = Color32::from_rgba_unmultiplied(p.color.r(), p.color.g(), p.color.b(), alpha);
            let tex_opt = match p.kind {
                ParticleSpriteKind::Spark => spark_tex,
                ParticleSpriteKind::Smoke => smoke_tex,
                ParticleSpriteKind::Shard => shard_tex,
                ParticleSpriteKind::Flash => flash_tex,
            };
            if let Some(tid) = tex_opt {
                let quad_sz = match p.kind {
                    ParticleSpriteKind::Spark => p.size * (4.4 - t * 1.6),
                    ParticleSpriteKind::Smoke => p.size * (2.0 + t * 1.9),
                    ParticleSpriteKind::Shard => p.size * (2.6 - t * 0.4),
                    ParticleSpriteKind::Flash => p.size * (2.2 + t * 2.4),
                };
                paint_rotated_sprite(&fg, tid, p.pos, Vec2::splat(quad_sz), p.rotation, tint);
                if matches!(p.kind, ParticleSpriteKind::Spark | ParticleSpriteKind::Flash) {
                    let hot = Color32::from_rgba_unmultiplied(255, 255, 255, (alpha as f32 * 0.72) as u8);
                    paint_rotated_sprite(&fg, tid, p.pos, Vec2::splat(quad_sz * 0.52), p.rotation, hot);
                }
            } else {
                let halo = Color32::from_rgba_unmultiplied(p.color.r(), p.color.g(), p.color.b(), alpha / 3);
                let sz = p.size * (1.0 - t * 0.45);
                fg.circle_filled(p.pos, sz * 2.1, halo);
                fg.circle_filled(p.pos, sz, tint);
            }
        }

        // 4. Active curved SpellBolts (with starburst flare sprite!)
        for b in &self.bolts {
            let t = (b.elapsed / b.duration.max(0.01)).clamp(0.0, 1.0);
            let curve = QuadraticBezier {
                p0: Vec3::new(b.start.x, b.start.y, 0.0),
                control: Vec3::new(b.control.x, b.control.y, 0.0),
                p2: Vec3::new(b.end.x, b.end.y, 0.0),
            };
            let pt = curve.sample(t);
            let center = Pos2::new(pt.x, pt.y);
            if let Some(fid) = flash_tex {
                paint_rotated_sprite(&fg, fid, center, Vec2::splat(56.0), b.elapsed * 9.0, b.color);
                paint_rotated_sprite(&fg, fid, center, Vec2::splat(28.0), -b.elapsed * 12.0, Color32::WHITE);
            } else {
                fg.circle_filled(
                    center,
                    24.0,
                    Color32::from_rgba_unmultiplied(b.color.r(), b.color.g(), b.color.b(), 75),
                );
                fg.circle_filled(center, 11.0, b.color);
                fg.circle_filled(center, 5.5, Color32::WHITE);
            }
        }

        // 4. Flying Cards (Draw / Summon / Enemy Showcase)
        for fc in &self.flying_cards {
            let t = (fc.elapsed / fc.duration.max(0.01)).clamp(0.0, 1.0);
            let (pos, scale, alpha) = if fc.hold_center {
                let mid = viewport.center();
                if t < 0.25 {
                    let u = Easing::EaseOutBack.sample(t / 0.25);
                    (fc.start.lerp(mid, u), 0.75 + 0.55 * u, 255u8)
                } else if t < 0.72 {
                    (mid, 1.30, 255u8)
                } else {
                    let u = Easing::EaseInOutCubic.sample((t - 0.72) / 0.28);
                    (mid.lerp(fc.end, u), 1.30 - 0.55 * u, ((1.0 - u * 0.85) * 255.0) as u8)
                }
            } else {
                let u = Easing::EaseOutCubic.sample(t);
                (fc.start.lerp(fc.end, u), 0.85 + 0.25 * (1.0 - (u - 0.5).abs() * 2.0), ((1.0 - t * 0.25) * 255.0) as u8)
            };
            let rect = Rect::from_center_size(pos, Vec2::new(112.0 * scale, 152.0 * scale));
            if fc.is_card_back {
                fg.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(28, 22, 68, alpha));
                fg.rect_stroke(
                    rect,
                    10.0,
                    Stroke::new(2.5_f32, Color32::from_rgba_unmultiplied(212, 168, 67, alpha)),
                );
            } else {
                let border = match fc.rarity {
                    Rarity::Legendary => Color32::from_rgba_unmultiplied(255, 206, 64, alpha),
                    Rarity::Epic => Color32::from_rgba_unmultiplied(192, 132, 252, alpha),
                    _ => Color32::from_rgba_unmultiplied(223, 185, 92, alpha),
                };
                fg.rect_filled(rect.expand(4.0), 12.0, Color32::from_rgba_unmultiplied(border.r(), border.g(), border.b(), alpha / 4));
                fg.rect_filled(rect, 10.0, Color32::from_rgba_unmultiplied(20, 22, 34, alpha));
                fg.rect_stroke(rect, 10.0, Stroke::new(2.5_f32, border));
                fg.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("[{}⚡]\n{}", fc.cost, fc.title),
                    egui::FontId::proportional(13.5 * scale.min(1.25)),
                    Color32::from_rgba_unmultiplied(255, 245, 220, alpha),
                );
            }
        }

        // 5. Floating Action History Rail on LEFT Edge Center (Hearthstone-style Auto-Fade!)
        let log_x = viewport.min.x + 16.0;
        let mut log_y = viewport.center().y - (self.floating_log.len() as f32 * 16.5);
        for item in &self.floating_log {
            let fade_in = (item.elapsed / 0.25).clamp(0.0, 1.0);
            let fade_out = ((item.lifetime - item.elapsed) / 0.8).clamp(0.0, 1.0);
            let alpha = (fade_in.min(fade_out) * 232.0) as u8;
            let slide = (1.0 - fade_in) * 26.0;
            let r = Rect::from_min_size(Pos2::new(log_x - slide, log_y), Vec2::new(214.0, 28.0));
            let stripe = if item.is_enemy {
                Color32::from_rgba_unmultiplied(239, 68, 68, alpha)
            } else {
                Color32::from_rgba_unmultiplied(235, 192, 84, alpha)
            };
            fg.rect_filled(
                r,
                7.0,
                Color32::from_rgba_unmultiplied(10, 14, 24, (alpha as f32 * 0.84) as u8),
            );
            fg.rect_stroke(
                r,
                7.0,
                Stroke::new(
                    1.0_f32,
                    Color32::from_rgba_unmultiplied(
                        stripe.r(),
                        stripe.g(),
                        stripe.b(),
                        (alpha as f32 * 0.45) as u8,
                    ),
                ),
            );
            fg.rect_filled(
                Rect::from_min_size(r.min, Vec2::new(4.0, r.height())),
                3.0,
                stripe,
            );
            fg.circle_filled(Pos2::new(r.min.x + 13.0, r.center().y), 3.2, stripe);
            fg.text(
                r.min + Vec2::new(22.0, r.height() * 0.5),
                egui::Align2::LEFT_CENTER,
                &item.text,
                egui::FontId::proportional(12.0),
                Color32::from_rgba_unmultiplied(240, 234, 218, alpha),
            );
            log_y += 32.0;
        }

        // 6. Floating Damage/Heal/Shield Popups with Thick Outline
        for pop in &self.popups {
            let t = (pop.elapsed / pop.duration.max(0.01)).clamp(0.0, 1.0);
            let rise = Easing::EaseOutCubic.sample(t) * 58.0;
            let pop_scale = if t < 0.15 {
                0.7 + 0.5 * Easing::EaseOutBack.sample(t / 0.15)
            } else {
                1.05 - 0.15 * t
            };
            let alpha = ((1.0 - t.powf(1.8)) * 255.0).clamp(0.0, 255.0) as u8;
            let font_sz = (if pop.big { 28.0 } else { 19.0 }) * pop_scale;
            let pos = pop.anchor - Vec2::new(0.0, rise);
            let outline = Color32::from_rgba_unmultiplied(0, 0, 0, alpha);
            let col = Color32::from_rgba_unmultiplied(pop.color.r(), pop.color.g(), pop.color.b(), alpha);
            for off in [Vec2::new(-1.8, 0.0), Vec2::new(1.8, 0.0), Vec2::new(0.0, -1.8), Vec2::new(0.0, 1.8)] {
                fg.text(pos + off, egui::Align2::CENTER_CENTER, &pop.text, egui::FontId::proportional(font_sz), outline);
            }
            fg.text(pos, egui::Align2::CENTER_CENTER, &pop.text, egui::FontId::proportional(font_sz), col);
        }
    }
}

/// Paints a sweeping diagonal holographic Foil shimmer reactive to cursor tilt (`cursor_tilt` in `-1..=1`).
pub fn paint_foil_shimmer(
    painter: &egui::Painter,
    rect: Rect,
    rarity: Rarity,
    time_s: f64,
    cursor_tilt: Vec2,
    hovered: bool,
) {
    let show = matches!(rarity, Rarity::Epic | Rarity::Legendary)
        || (hovered && matches!(rarity, Rarity::Rare));
    if !show {
        return;
    }
    let tilt_x = cursor_tilt.x.clamp(-1.0, 1.0);
    let tilt_y = cursor_tilt.y.clamp(-1.0, 1.0);
    let sweep = if hovered {
        0.5 + tilt_x * 0.62 + tilt_y * 0.24
    } else {
        (((time_s as f32 * 0.42).fract()) * 2.2) - 0.6
    };
    let x0 = rect.min.x + sweep * rect.width();
    let band_w = rect.width() * (if hovered { 0.30 } else { 0.22 });
    let skew = rect.height() * (0.34 + tilt_y * 0.16);

    let (col_primary, col_prism) = match rarity {
        Rarity::Legendary => (
            Color32::from_rgba_unmultiplied(255, 236, 138, if hovered { 76 } else { 52 }),
            Color32::from_rgba_unmultiplied(152, 232, 255, if hovered { 48 } else { 26 }),
        ),
        Rarity::Epic => (
            Color32::from_rgba_unmultiplied(214, 146, 255, if hovered { 68 } else { 44 }),
            Color32::from_rgba_unmultiplied(120, 224, 255, if hovered { 42 } else { 22 }),
        ),
        _ => (
            Color32::from_rgba_unmultiplied(145, 212, 255, 42),
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
        ),
    };
    let make_band = |offset: f32, width: f32| {
        vec![
            Pos2::new((x0 + offset).clamp(rect.min.x, rect.max.x), rect.min.y),
            Pos2::new((x0 + offset + width).clamp(rect.min.x, rect.max.x), rect.min.y),
            Pos2::new((x0 + offset + width - skew).clamp(rect.min.x, rect.max.x), rect.max.y),
            Pos2::new((x0 + offset - skew).clamp(rect.min.x, rect.max.x), rect.max.y),
        ]
    };
    painter.add(Shape::convex_polygon(make_band(0.0, band_w), col_primary, Stroke::NONE));
    painter.add(Shape::convex_polygon(
        make_band(band_w * 0.62, band_w * 0.42),
        col_prism,
        Stroke::NONE,
    ));
    if hovered {
        // Cursor-tracked specular glint spot on the card glass
        let glint_pos = rect.center() + Vec2::new(tilt_x * rect.width() * 0.34, tilt_y * rect.height() * 0.32);
        painter.circle_filled(
            glint_pos,
            rect.width() * 0.24,
            Color32::from_rgba_unmultiplied(255, 252, 238, 22),
        );
    }
}

/// Paints an animated marching dashed Bézier targeting arrow with glowing halo + target crosshair ring.
pub fn paint_animated_bezier_arrow(
    ctx: &Context,
    start: Pos2,
    end: Pos2,
    color: Color32,
    time_s: f64,
) {
    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("luro_ccg_bezier_arrow"),
    ));
    let mid = Pos2::new((start.x + end.x) * 0.5, start.y.min(end.y) - 95.0);
    let curve = QuadraticBezier {
        p0: Vec3::new(start.x, start.y, 0.0),
        control: Vec3::new(mid.x, mid.y, 0.0),
        p2: Vec3::new(end.x, end.y, 0.0),
    };
    let pts: Vec<Pos2> = curve
        .sample_polyline(32)
        .into_iter()
        .map(|v| Pos2::new(v.x, v.y))
        .collect();

    let glow = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 65);
    for pair in pts.windows(2) {
        fg.line_segment([pair[0], pair[1]], Stroke::new(11.0_f32, glow));
    }

    // Marching energy dashes along curve
    let phase = (time_s * 14.0) as usize;
    for (i, pair) in pts.windows(2).enumerate() {
        if (i + phase) % 3 != 0 {
            fg.line_segment([pair[0], pair[1]], Stroke::new(4.5_f32, color));
        }
    }

    // Arrowhead + pulsing target reticle
    let tang = curve.tangent(1.0);
    let dir = Vec2::new(tang.x, tang.y);
    let perp = Vec2::new(-dir.y, dir.x);
    let left = end - dir * 20.0 + perp * 11.0;
    let right = end - dir * 20.0 - perp * 11.0;
    fg.add(Shape::convex_polygon(vec![end, left, right], color, Stroke::new(1.5_f32, Color32::WHITE)));

    let pulse = 18.0 + ((time_s * 6.0).sin() as f32) * 4.0;
    fg.circle_stroke(end, pulse, Stroke::new(2.2_f32, color));
}

/// Paints a sculpted Hearthstone-style Pointed Gothic Arch Sovereign/Hero Portrait frame
/// integrated cleanly into the top/bottom border of the battlefield!
#[allow(clippy::too_many_arguments)]
pub fn paint_gothic_hero_frame(
    p: &egui::Painter,
    rect: Rect,
    portrait_tex: egui::TextureId,
    frame_sprite: Option<egui::TextureId>,
    hp_orb_sprite: Option<egui::TextureId>,
    is_human: bool,
    is_legal_target: bool,
    armed_ready: bool,
    hit_flash: f32,
    hp: i32,
    armor: i32,
    time_s: f64,
) {
    let arch_pts = |r: Rect| -> Vec<Pos2> {
        let cx = r.center().x;
        let shoulder_y = r.min.y + r.height() * 0.42;
        vec![
            Pos2::new(r.min.x, r.max.y),
            Pos2::new(r.min.x, shoulder_y),
            Pos2::new(r.min.x + r.width() * 0.14, r.min.y + r.height() * 0.18),
            Pos2::new(cx, r.min.y),
            Pos2::new(r.max.x - r.width() * 0.14, r.min.y + r.height() * 0.18),
            Pos2::new(r.max.x, shoulder_y),
            Pos2::new(r.max.x, r.max.y),
        ]
    };

    // Deep sculpted stone & gold outer housing shadow
    let outer = rect.expand(6.0);
    p.add(Shape::convex_polygon(
        arch_pts(outer.translate(Vec2::new(0.0, 5.0))),
        Color32::from_rgba_unmultiplied(0, 0, 0, 175),
        Stroke::NONE,
    ));

    // Pulsing targetable or armed glow around the Gothic arch
    if is_legal_target {
        let pulse = 4.0 + ((time_s * 7.5).sin() as f32) * 2.5;
        p.add(Shape::convex_polygon(
            arch_pts(outer.expand(pulse)),
            Color32::from_rgba_unmultiplied(255, 62, 62, 70),
            Stroke::new(3.2_f32, Color32::from_rgb(255, 72, 72)),
        ));
    } else if armed_ready {
        let pulse = 3.0 + ((time_s * 4.5).sin() as f32) * 2.0;
        p.add(Shape::convex_polygon(
            arch_pts(outer.expand(pulse)),
            Color32::from_rgba_unmultiplied(52, 211, 153, 55),
            Stroke::new(2.8_f32, Color32::from_rgb(64, 245, 130)),
        ));
    }

    // Ornate metallic stone-and-gold outer bevel
    let stone_bevel = if is_human {
        Color32::from_rgb(168, 174, 192)
    } else {
        Color32::from_rgb(154, 148, 166)
    };
    let gold_trim = if is_human {
        Color32::from_rgb(235, 192, 84)
    } else {
        Color32::from_rgb(212, 162, 72)
    };
    p.add(Shape::convex_polygon(
        arch_pts(outer),
        stone_bevel,
        Stroke::new(2.2_f32, Color32::from_rgb(38, 34, 46)),
    ));

    // Inner dark recessed frame + Sovereign portrait image
    let inner = rect.shrink(2.0);
    p.add(Shape::convex_polygon(
        arch_pts(rect),
        Color32::from_rgb(18, 16, 26),
        Stroke::new(2.4_f32, gold_trim),
    ));
    let img_rect = Rect::from_min_max(
        Pos2::new(inner.min.x + 2.0, inner.min.y + inner.height() * 0.14),
        Pos2::new(inner.max.x - 2.0, inner.max.y - 2.0),
    );
    p.image(
        portrait_tex,
        img_rect,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );

    // Re-stroke inner Gothic gold arch or overlay sculpted PNG arch housing cleanly over portrait edges
    if let Some(frame_id) = frame_sprite {
        p.image(
            frame_id,
            outer.expand(2.0),
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        p.add(Shape::convex_polygon(
            arch_pts(rect),
            Color32::TRANSPARENT,
            Stroke::new(2.6_f32, gold_trim),
        ));
    }

    // White impact Hit-Flash
    if hit_flash > 0.05 {
        p.add(Shape::convex_polygon(
            arch_pts(rect),
            Color32::from_rgba_unmultiplied(255, 255, 255, (hit_flash * 195.0) as u8),
            Stroke::NONE,
        ));
    }

    // Iconic Hearthstone Crimson Teardrop Health Badge at bottom-right of the Gothic arch!
    let hp_center = Pos2::new(rect.max.x + 3.0, rect.max.y - 12.0);
    if let Some(orb_id) = hp_orb_sprite {
        let orb_r = Rect::from_center_size(hp_center + Vec2::new(0.0, -4.0), Vec2::new(46.0, 46.0));
        p.image(
            orb_id,
            orb_r,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        for off in [Vec2::new(-1.4, 0.0), Vec2::new(1.4, 0.0), Vec2::new(0.0, -1.4), Vec2::new(0.0, 1.4)] {
            p.text(
                hp_center + off,
                egui::Align2::CENTER_CENTER,
                format!("{hp}"),
                egui::FontId::proportional(17.5),
                Color32::BLACK,
            );
        }
        p.text(
            hp_center,
            egui::Align2::CENTER_CENTER,
            format!("{hp}"),
            egui::FontId::proportional(17.5),
            Color32::WHITE,
        );
    } else {
        paint_teardrop_hp_orb(p, hp_center, 18.5, hp);
    }

    // Armored Shield Badge sitting cleanly above the HP teardrop when armor > 0
    if armor > 0 {
        let arm_c = hp_center + Vec2::new(4.0, -30.0);
        let shield_r = Rect::from_center_size(arm_c, Vec2::new(28.0, 28.0));
        p.rect_filled(shield_r, 7.0, Color32::from_rgb(64, 134, 224));
        p.rect_stroke(shield_r, 7.0, Stroke::new(2.0_f32, Color32::from_rgb(220, 232, 248)));
        p.text(
            arm_c,
            egui::Align2::CENTER_CENTER,
            format!("{armor}"),
            egui::FontId::proportional(13.5),
            Color32::WHITE,
        );
    }
}

/// Paints the classic red teardrop Health orb (`30`) from the Hearthstone reference.
pub fn paint_teardrop_hp_orb(p: &egui::Painter, center: Pos2, radius: f32, hp: i32) {
    let tip = center + Vec2::new(0.0, -radius * 1.42);
    let left = center + Vec2::new(-radius * 0.92, -radius * 0.18);
    let right = center + Vec2::new(radius * 0.92, -radius * 0.18);
    // Drop shadow
    p.circle_filled(
        center + Vec2::new(0.0, 3.0),
        radius,
        Color32::from_rgba_unmultiplied(0, 0, 0, 165),
    );
    // Red teardrop cone + base sphere
    let red = Color32::from_rgb(208, 22, 28);
    let gold = Color32::from_rgb(235, 192, 84);
    p.add(Shape::convex_polygon(vec![tip, left, right], red, Stroke::new(1.8_f32, gold)));
    p.circle_filled(center, radius, red);
    p.circle_filled(
        center + Vec2::new(-radius * 0.28, -radius * 0.28),
        radius * 0.34,
        Color32::from_rgba_unmultiplied(255, 160, 160, 95),
    );
    p.circle_stroke(center, radius, Stroke::new(2.0_f32, gold));
    // Crisp white number with black shadow
    p.text(
        center + Vec2::new(1.2, 1.2),
        egui::Align2::CENTER_CENTER,
        format!("{hp}"),
        egui::FontId::proportional(17.5),
        Color32::BLACK,
    );
    p.text(
        center,
        egui::Align2::CENTER_CENTER,
        format!("{hp}"),
        egui::FontId::proportional(17.5),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vfx_sprite_atlas_hit_stop_shield_shatter_and_camera_push_in_work() {
        let tmp = std::env::temp_dir().join(format!(
            "luro_vfx_sprite_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let created = ensure_vfx_sprite_assets(&tmp).expect("create vfx sprites");
        assert_eq!(created, 5);
        for name in [
            "vfx_spark.png",
            "vfx_smoke.png",
            "vfx_rune_ring.png",
            "vfx_flash.png",
            "vfx_shard.png",
        ] {
            let p = tmp.join("assets/vfx").join(name);
            assert!(p.is_file(), "Missing VFX sprite {name}");
            let img = image::open(&p).expect("valid PNG").to_rgba8();
            assert!(img.width() >= 64 && img.height() >= 64);
        }
        // Non-destructive second call creates 0 files
        assert_eq!(ensure_vfx_sprite_assets(&tmp).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&tmp);

        let mut vfx = CcgVfxEngine::default();
        vfx.spawn_shield_shatter(Pos2::new(200.0, 200.0));
        assert!(vfx.particles.iter().any(|p| p.kind == ParticleSpriteKind::Shard));
        assert!(vfx.particles.iter().any(|p| p.kind == ParticleSpriteKind::Flash));

        vfx.trigger_hit_stop(0.05);
        assert!(vfx.is_hit_stopped());
        let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        vfx.tick(0.02, vp, false);
        assert!(vfx.is_hit_stopped());
        vfx.tick(0.04, vp, false);
        assert!(!vfx.is_hit_stopped());

        vfx.trigger_camera_push_in(Vec3::new(1.0, 0.5, 2.0), 0.8, 0.8);
        vfx.tick(0.15, vp, false);
        let (tgt, blend) = vfx.sample_camera_push_in().expect("active push-in");
        assert_eq!(tgt, Vec3::new(1.0, 0.5, 2.0));
        assert!(blend > 0.2 && blend <= 0.85);
    }
}
