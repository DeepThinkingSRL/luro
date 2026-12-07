//! Interactive AI Scene Agent — Typed JSON Tool-Calling Engine + Deterministic World Dressing
//! + 0-token Local-First Copilot.
//!
//! Execution priority:
//! 1. If an allowed LLM provider (local Ollama or BYOK OpenAI-compatible/Gemini) is active,
//!    request a compact typed JSON `ToolCallPlan` and execute every atomic tool on the live world.
//! 2. If the LLM is offline, blocked by `ZeroCostLocal`, or returns invalid JSON, fall back
//!    automatically to 0-token deterministic World Dressing, scene commands, and Luro Vault RBG.

use crate::{
    AiDirector, AiError, AiProvider, GenerationRequest, ResolutionOutcome, ResolveBeforeGenerate,
};
use glam::{Quat, Vec3};
use luro_core::{
    AiBudgetMode, ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld,
    MeshComponent, Name, ParticleEmitterComponent, RigidBodyKind, SceneDocument, ScriptAttachment,
    ScriptList, StableId, Tag, Transform3D, WeatherKind,
};
use luro_vault::{AssetKind, VaultIndex};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TerrainAiOp {
    RaiseHill {
        x: f32,
        z: f32,
        radius: f32,
        strength: f32,
    },
    CarveValley {
        x: f32,
        z: f32,
        radius: f32,
        strength: f32,
    },
    FlattenAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BiomeKind {
    #[default]
    Forest,
    DesertRuins,
    Volcanic,
    CyberNeon,
    Village,
}

fn default_biome_radius() -> f32 {
    16.0
}
fn default_biome_density() -> f32 {
    1.0
}
fn default_min_spacing() -> f32 {
    2.6
}
fn default_max_slope() -> f32 {
    0.55
}
fn default_path_clear_width() -> f32 {
    2.8
}
fn default_seed() -> u32 {
    42
}
fn default_true() -> bool {
    true
}
fn default_one() -> f32 {
    1.0
}
fn default_light_intensity() -> f32 {
    3.0
}
fn default_water_size() -> f32 {
    8.0
}

/// Compact Biome Specification generated either by an LLM (~150 tokens) or by a 0-token local preset.
/// Rust executes deterministic Poisson-spacing placement, slope filtering, and path clearing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiomeSpec {
    #[serde(default)]
    pub biome: BiomeKind,
    #[serde(default)]
    pub center_x: f32,
    #[serde(default)]
    pub center_z: f32,
    #[serde(default = "default_biome_radius")]
    pub radius: f32,
    #[serde(default = "default_biome_density")]
    pub density: f32,
    #[serde(default = "default_min_spacing")]
    pub min_spacing: f32,
    #[serde(default = "default_max_slope")]
    pub max_slope: f32,
    #[serde(default = "default_path_clear_width")]
    pub path_clear_width: f32,
    #[serde(default = "default_seed")]
    pub seed: u32,
    #[serde(default = "default_true")]
    pub include_hills: bool,
    #[serde(default)]
    pub include_water: bool,
    #[serde(default = "default_true")]
    pub include_enemies: bool,
    #[serde(default = "default_true")]
    pub include_collectibles: bool,
}

impl BiomeSpec {
    pub fn preset(biome: BiomeKind, seed: u32) -> Self {
        match biome {
            BiomeKind::Forest => Self {
                biome,
                center_x: 0.0,
                center_z: 0.0,
                radius: 16.5,
                density: 1.1,
                min_spacing: 2.6,
                max_slope: 0.55,
                path_clear_width: 3.0,
                seed,
                include_hills: true,
                include_water: true,
                include_enemies: true,
                include_collectibles: true,
            },
            BiomeKind::DesertRuins => Self {
                biome,
                center_x: 0.0,
                center_z: 0.0,
                radius: 17.0,
                density: 0.9,
                min_spacing: 3.0,
                max_slope: 0.60,
                path_clear_width: 3.2,
                seed,
                include_hills: true,
                include_water: false,
                include_enemies: true,
                include_collectibles: true,
            },
            BiomeKind::Volcanic => Self {
                biome,
                center_x: 0.0,
                center_z: 0.0,
                radius: 17.0,
                density: 1.0,
                min_spacing: 2.8,
                max_slope: 0.75,
                path_clear_width: 3.0,
                seed,
                include_hills: true,
                include_water: true,
                include_enemies: true,
                include_collectibles: true,
            },
            BiomeKind::CyberNeon => Self {
                biome,
                center_x: 0.0,
                center_z: 0.0,
                radius: 16.0,
                density: 1.0,
                min_spacing: 2.8,
                max_slope: 0.45,
                path_clear_width: 3.4,
                seed,
                include_hills: false,
                include_water: false,
                include_enemies: true,
                include_collectibles: true,
            },
            BiomeKind::Village => Self {
                biome,
                center_x: 0.0,
                center_z: 0.0,
                radius: 15.5,
                density: 1.0,
                min_spacing: 3.2,
                max_slope: 0.40,
                path_clear_width: 3.6,
                seed,
                include_hills: true,
                include_water: true,
                include_enemies: false,
                include_collectibles: true,
            },
        }
    }
}

/// Result of deterministic AI World Dressing, directly compatible with `LiveAiSession`.
#[derive(Debug, Clone)]
pub struct WorldDressingResult {
    pub spawned_ids: Vec<Uuid>,
    pub terrain_ops: Vec<TerrainAiOp>,
    pub rejected_slope: usize,
    pub rejected_spacing: usize,
    pub rejected_path: usize,
    pub summary: String,
}

/// Typed atomic engine tool calls that LLMs (Ollama / OpenAI / Gemini) emit as compact JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum AiToolCall {
    SpawnEntity {
        name: String,
        #[serde(default = "default_mesh_uri")]
        mesh_uri: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        y: f32,
        #[serde(default)]
        z: f32,
        #[serde(default = "default_one")]
        scale: f32,
        #[serde(default)]
        yaw_deg: f32,
        #[serde(default)]
        color: Option<[f32; 4]>,
        #[serde(default)]
        tag: Option<String>,
        #[serde(default)]
        rigid_body: Option<RigidBodyKind>,
        #[serde(default)]
        script_uri: Option<String>,
    },
    SculptTerrain {
        /// `"raise"`, `"valley"` / `"lower"`, or `"flatten"`.
        op: String,
        #[serde(default)]
        x: f32,
        #[serde(default)]
        z: f32,
        #[serde(default = "default_water_size")]
        radius: f32,
        #[serde(default = "default_light_intensity")]
        strength: f32,
    },
    DressBiome {
        #[serde(flatten)]
        spec: BiomeSpec,
    },
    SetAtmosphere {
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        ambient_color: Option<[f32; 4]>,
        #[serde(default)]
        sun_color: Option<[f32; 3]>,
        #[serde(default)]
        sun_intensity: Option<f32>,
        #[serde(default)]
        weather: Option<String>,
        #[serde(default)]
        cycle_speed: Option<f32>,
    },
    SpawnWater {
        #[serde(default = "default_water_name")]
        name: String,
        #[serde(default)]
        x: f32,
        #[serde(default = "default_water_y")]
        y: f32,
        #[serde(default)]
        z: f32,
        #[serde(default = "default_water_size")]
        width: f32,
        #[serde(default = "default_water_size")]
        depth: f32,
    },
    SpawnLight {
        #[serde(default = "default_light_name")]
        name: String,
        #[serde(default)]
        x: f32,
        #[serde(default = "default_light_y")]
        y: f32,
        #[serde(default)]
        z: f32,
        #[serde(default = "default_light_color")]
        color: [f32; 3],
        #[serde(default = "default_light_intensity")]
        intensity: f32,
    },
    TunePlayer {
        #[serde(default)]
        walk_speed: Option<f32>,
        #[serde(default)]
        jump_force: Option<f32>,
    },
    AttachScript {
        #[serde(default)]
        entity_name: Option<String>,
        script_uri: String,
        #[serde(default)]
        params: BTreeMap<String, String>,
    },
    DeleteEntities {
        #[serde(default)]
        tag: Option<String>,
        #[serde(default)]
        name_contains: Option<String>,
    },
}

fn default_mesh_uri() -> String {
    "builtin://cube".into()
}
fn default_water_name() -> String {
    "WaterLagoon".into()
}
fn default_water_y() -> f32 {
    0.10
}
fn default_light_name() -> String {
    "PointLight".into()
}
fn default_light_y() -> f32 {
    2.8
}
fn default_light_color() -> [f32; 3] {
    [1.0, 0.78, 0.36]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallPlan {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<AiToolCall>,
}

/// System prompt instructing Ollama or BYOK LLMs to emit compact, typed Luro Engine JSON tool calls.
pub fn tool_schema_prompt() -> &'static str {
    r#"You are Luro Engine's AI Copilot. Reply ONLY with valid JSON matching:
{"summary":"short message","tool_calls":[ ... ]}

Available atomic tools (use exact "tool" names):
1. {"tool":"spawn_entity","name":"Pine_1","mesh_uri":"builtin://pine_tree|rock|house|tower|ruin_arch|crystal|chest|crate_wood|sentinel|hero|cube|sphere|capsule","x":4.0,"y":0.0,"z":-3.0,"scale":1.0,"yaw_deg":0.0,"tag":null,"script_uri":null}
2. {"tool":"sculpt_terrain","op":"raise|valley|flatten","x":8.0,"z":-6.0,"radius":7.5,"strength":4.0}
3. {"tool":"dress_biome","biome":"forest|desert_ruins|volcanic|cyber_neon|village","center_x":0.0,"center_z":0.0,"radius":16.0,"density":1.0,"min_spacing":2.6,"max_slope":0.55,"path_clear_width":2.8,"include_hills":true,"include_water":true,"include_enemies":true,"include_collectibles":true}
4. {"tool":"set_atmosphere","preset":"day|sunset|night|neon|volcanic|desert","ambient_color":[0.1,0.1,0.2,1.0],"sun_color":[1.0,0.9,0.8],"sun_intensity":2.0}
5. {"tool":"spawn_water","name":"CrystalLake","x":0.0,"y":0.1,"z":4.0,"width":10.0,"depth":8.0}
6. {"tool":"spawn_light","name":"Torch_1","x":2.0,"y":2.8,"z":-2.0,"color":[1.0,0.75,0.35],"intensity":3.2}
7. {"tool":"tune_player","walk_speed":12.0,"jump_force":14.0}
8. {"tool":"attach_script","entity_name":"HeroPlayer","script_uri":"luro.movement.tps_3d","params":{}}
9. {"tool":"delete_entities","tag":"Enemy","name_contains":null}

Prefer `dress_biome` for whole-environment requests instead of emitting dozens of `spawn_entity` calls. Output ONLY JSON, no markdown prose."#
}

/// Builds a compact scene snapshot (< 250 tokens) to give LLMs spatial context without wasting tokens.
pub fn summarize_scene_for_llm(world: &LuroWorld, selected_entity: Option<Uuid>) -> String {
    let mut lines = vec![format!(
        "Scene '{}' | mode={:?} | entities={} | ambient=[{:.2},{:.2},{:.2}]",
        world.scene_name,
        world.mode,
        world.entity_count(),
        world.ambient_color[0],
        world.ambient_color[1],
        world.ambient_color[2]
    )];
    if let Some(sel) = selected_entity {
        if let Some(e) = world.entity_by_uuid(sel) {
            if let Ok(name) = world.ecs.get::<&Name>(e) {
                lines.push(format!("Selected: {}", name.0));
            }
        }
    }
    let mut listed = 0usize;
    for (_e, (name, transform)) in world.ecs.query::<(&Name, &Transform3D)>().iter() {
        if listed >= 18 {
            lines.push(format!("... (+{} more)", world.entity_count().saturating_sub(listed)));
            break;
        }
        lines.push(format!(
            "- {} @ ({:.1}, {:.1}, {:.1})",
            name.0, transform.position.x, transform.position.y, transform.position.z
        ));
        listed += 1;
    }
    lines.join("\n")
}

/// Parses a `ToolCallPlan` from raw LLM output (supports raw JSON, ```json fences, or bare arrays).
pub fn parse_tool_calls_json(raw: &str) -> Result<ToolCallPlan, AiError> {
    let trimmed = raw.trim();
    let candidate = extract_json_block(trimmed).unwrap_or(trimmed);

    if let Ok(plan) = serde_json::from_str::<ToolCallPlan>(candidate) {
        return Ok(plan);
    }
    if let Ok(calls) = serde_json::from_str::<Vec<AiToolCall>>(candidate) {
        return Ok(ToolCallPlan {
            summary: None,
            tool_calls: calls,
        });
    }
    if let Ok(single) = serde_json::from_str::<AiToolCall>(candidate) {
        return Ok(ToolCallPlan {
            summary: None,
            tool_calls: vec![single],
        });
    }

    Err(AiError::Provider(format!(
        "Could not parse tool-calling JSON from LLM response: {}",
        candidate.chars().take(180).collect::<String>()
    )))
}

fn extract_json_block(s: &str) -> Option<&str> {
    if let Some(start) = s.find("```json") {
        let rest = &s[start + 7..];
        if let Some(end) = rest.find("```") {
            return Some(rest[..end].trim());
        }
    }
    if let Some(start) = s.find("```") {
        let rest = &s[start + 3..];
        if let Some(end) = rest.find("```") {
            return Some(rest[..end].trim());
        }
    }
    let obj_start = s.find('{');
    let obj_end = s.rfind('}');
    if let (Some(a), Some(b)) = (obj_start, obj_end) {
        if b > a {
            return Some(&s[a..=b]);
        }
    }
    let arr_start = s.find('[');
    let arr_end = s.rfind(']');
    if let (Some(a), Some(b)) = (arr_start, arr_end) {
        if b > a {
            return Some(&s[a..=b]);
        }
    }
    None
}

/// Deterministic AI World Dressing:
/// Given a compact `BiomeSpec`, distributes props, landmarks, collectibles, enemies, hills, and water
/// with Poisson-style minimum spacing, terrain slope filtering, and clear walkable pathways (0 tokens).
pub fn dress_biome_deterministic<F>(
    spec: &BiomeSpec,
    world: &mut LuroWorld,
    height_sampler: F,
) -> WorldDressingResult
where
    F: Fn(f32, f32) -> f32,
{
    let radius = spec.radius.clamp(6.0, 22.0);
    let density = spec.density.clamp(0.25, 2.5);
    let min_spacing = spec.min_spacing.clamp(1.2, 8.0);
    let max_slope = spec.max_slope.clamp(0.1, 2.5);
    let path_half = (spec.path_clear_width * 0.5).clamp(0.0, 6.0);

    let mut rng = spec.seed.max(1).wrapping_mul(747796405).wrapping_add(2891336453);
    let mut next_f = || -> f32 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        ((rng >> 8) as f32) / ((1u32 << 24) as f32)
    };

    // Collect existing prop positions so newly dressed objects never overlap existing landmarks or player.
    let mut occupied: Vec<(f32, f32, f32)> = Vec::new();
    for (_e, (name, transform)) in world.ecs.query::<(&Name, &Transform3D)>().iter() {
        let lower_n = name.0.to_lowercase();
        if lower_n.contains("terrain")
            || lower_n.contains("ground")
            || lower_n.contains("sun")
            || lower_n.contains("camera")
            || lower_n.contains("water")
            || lower_n.contains("lagoon")
        {
            continue;
        }
        occupied.push((transform.position.x, transform.position.z, 1.8));
    }

    let mut spawned_ids = Vec::new();
    let mut terrain_ops = Vec::new();
    let mut rejected_slope = 0usize;
    let mut rejected_spacing = 0usize;
    let mut rejected_path = 0usize;

    // 1. Apply biome atmosphere
    match spec.biome {
        BiomeKind::Forest => apply_atmosphere_preset(world, "day"),
        BiomeKind::DesertRuins => apply_atmosphere_preset(world, "desert"),
        BiomeKind::Volcanic => apply_atmosphere_preset(world, "volcanic"),
        BiomeKind::CyberNeon => apply_atmosphere_preset(world, "neon"),
        BiomeKind::Village => apply_atmosphere_preset(world, "sunset"),
    }

    // 2. Emit optional terrain relief compatible with `LiveAiSession`
    if spec.include_hills {
        let hill_count = match spec.biome {
            BiomeKind::Volcanic => 3,
            BiomeKind::Forest | BiomeKind::DesertRuins => 2,
            BiomeKind::Village => 1,
            BiomeKind::CyberNeon => 0,
        };
        for i in 0..hill_count {
            let angle = (i as f32 / hill_count.max(1) as f32) * std::f32::consts::TAU + 0.65;
            let dist = (radius * 0.72).min(15.0);
            let hx = spec.center_x + angle.cos() * dist;
            let hz = spec.center_z + angle.sin() * dist;
            let strength = if spec.biome == BiomeKind::Volcanic { 5.2 } else { 3.4 };
            terrain_ops.push(TerrainAiOp::RaiseHill {
                x: hx,
                z: hz,
                radius: 7.5,
                strength,
            });
        }
    }

    // Helper: estimate local terrain slope using central finite differences
    let sample_slope = |x: f32, z: f32| -> f32 {
        let eps = 0.75;
        let dx = (height_sampler(x + eps, z) - height_sampler(x - eps, z)) / (2.0 * eps);
        let dz = (height_sampler(x, z + eps) - height_sampler(x, z - eps)) / (2.0 * eps);
        (dx * dx + dz * dz).sqrt()
    };

    // Helper: Poisson-spacing candidate sampler respecting slope and central road clearance
    let mut try_place = |min_r: f32,
                         max_r: f32,
                         item_spacing: f32,
                         slope_limit: f32,
                         attempts: usize|
     -> Option<(f32, f32, f32, f32, f32)> {
        for _ in 0..attempts {
            let angle = next_f() * std::f32::consts::TAU;
            let t = next_f().sqrt();
            let dist = min_r + t * (max_r - min_r).max(0.5);
            let x = (spec.center_x + angle.cos() * dist).clamp(-21.0, 21.0);
            let z = (spec.center_z + angle.sin() * dist).clamp(-21.0, 21.0);

            // Keep central walkable path clear (along Z corridor through center)
            let on_central_path = (x - spec.center_x).abs() < path_half
                && (z - spec.center_z).abs() < radius * 0.78;
            if on_central_path {
                rejected_path += 1;
                continue;
            }

            // Respect terrain slope
            if sample_slope(x, z) > slope_limit {
                rejected_slope += 1;
                continue;
            }

            // Enforce Poisson minimum distance against occupied points
            let too_close = occupied.iter().any(|&(ox, oz, orad)| {
                let req = item_spacing.max(orad);
                let dx = x - ox;
                let dz = z - oz;
                dx * dx + dz * dz < req * req
            });
            if too_close {
                rejected_spacing += 1;
                continue;
            }

            let y = height_sampler(x, z);
            occupied.push((x, z, item_spacing));
            let yaw_rand = next_f();
            let scale_rand = next_f();
            return Some((x, y, z, yaw_rand, scale_rand));
        }
        None
    };

    // Biome prop recipe: (label_prefix, mesh_uri, base_count, min_r, max_r, spacing_mult, slope_mult, color, y_offset, collider)
    struct PropLayer<'a> {
        prefix: &'a str,
        mesh_uri: &'a str,
        count: usize,
        min_r: f32,
        max_r: f32,
        spacing_mult: f32,
        slope_mult: f32,
        color: [f32; 4],
        y_offset: f32,
        collider: Option<ColliderShape>,
    }

    let layers: Vec<PropLayer<'_>> = match spec.biome {
        BiomeKind::Forest => vec![
            PropLayer {
                prefix: "BiomeCottage",
                mesh_uri: "builtin://house",
                count: 1,
                min_r: 5.5,
                max_r: radius * 0.7,
                spacing_mult: 1.5,
                slope_mult: 0.7,
                color: [1.0, 1.0, 1.0, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.6, 1.5, 1.6] }),
            },
            PropLayer {
                prefix: "BiomePine",
                mesh_uri: "builtin://pine_tree",
                count: (10.0 * density).round() as usize,
                min_r: 3.5,
                max_r: radius,
                spacing_mult: 1.0,
                slope_mult: 1.0,
                color: [1.0, 1.0, 1.0, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Capsule { half_height: 1.2, radius: 0.45 }),
            },
            PropLayer {
                prefix: "BiomeBoulder",
                mesh_uri: "builtin://rock",
                count: (5.0 * density).round() as usize,
                min_r: 3.0,
                max_r: radius * 0.95,
                spacing_mult: 0.85,
                slope_mult: 1.6,
                color: [0.85, 0.86, 0.88, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Sphere { radius: 0.8 }),
            },
        ],
        BiomeKind::DesertRuins => vec![
            PropLayer {
                prefix: "DesertArch",
                mesh_uri: "builtin://ruin_arch",
                count: 2,
                min_r: 5.0,
                max_r: radius * 0.78,
                spacing_mult: 1.5,
                slope_mult: 0.75,
                color: [0.95, 0.82, 0.62, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.4, 2.0, 0.7] }),
            },
            PropLayer {
                prefix: "DesertTower",
                mesh_uri: "builtin://tower",
                count: 1,
                min_r: 6.5,
                max_r: radius * 0.85,
                spacing_mult: 1.6,
                slope_mult: 0.75,
                color: [0.92, 0.76, 0.56, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.3, 2.5, 1.3] }),
            },
            PropLayer {
                prefix: "SandstoneRock",
                mesh_uri: "builtin://rock",
                count: (8.0 * density).round() as usize,
                min_r: 3.5,
                max_r: radius,
                spacing_mult: 0.95,
                slope_mult: 1.8,
                color: [0.88, 0.68, 0.44, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Sphere { radius: 0.85 }),
            },
        ],
        BiomeKind::Volcanic => vec![
            PropLayer {
                prefix: "ObsidianTower",
                mesh_uri: "builtin://tower",
                count: 2,
                min_r: 6.0,
                max_r: radius * 0.85,
                spacing_mult: 1.5,
                slope_mult: 0.85,
                color: [0.30, 0.24, 0.28, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.3, 2.5, 1.3] }),
            },
            PropLayer {
                prefix: "VolcanicArch",
                mesh_uri: "builtin://ruin_arch",
                count: 1,
                min_r: 5.0,
                max_r: radius * 0.75,
                spacing_mult: 1.5,
                slope_mult: 0.8,
                color: [0.42, 0.24, 0.22, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.4, 2.0, 0.7] }),
            },
            PropLayer {
                prefix: "BasaltRock",
                mesh_uri: "builtin://rock",
                count: (9.0 * density).round() as usize,
                min_r: 3.2,
                max_r: radius,
                spacing_mult: 0.9,
                slope_mult: 1.9,
                color: [0.24, 0.22, 0.26, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Sphere { radius: 0.85 }),
            },
        ],
        BiomeKind::CyberNeon => vec![
            PropLayer {
                prefix: "NeonSpire",
                mesh_uri: "builtin://tower",
                count: (3.0 * density).round() as usize,
                min_r: 5.5,
                max_r: radius * 0.9,
                spacing_mult: 1.5,
                slope_mult: 0.7,
                color: [0.25, 0.75, 0.98, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.3, 2.5, 1.3] }),
            },
            PropLayer {
                prefix: "CyberGate",
                mesh_uri: "builtin://ruin_arch",
                count: 2,
                min_r: 5.0,
                max_r: radius * 0.8,
                spacing_mult: 1.4,
                slope_mult: 0.7,
                color: [0.78, 0.28, 0.98, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.4, 2.0, 0.7] }),
            },
            PropLayer {
                prefix: "DataCrate",
                mesh_uri: "builtin://crate_wood",
                count: (5.0 * density).round() as usize,
                min_r: 3.5,
                max_r: radius * 0.85,
                spacing_mult: 0.85,
                slope_mult: 0.9,
                color: [0.22, 0.88, 0.95, 1.0],
                y_offset: 0.5,
                collider: Some(ColliderShape::Box { half_extents: [0.5, 0.5, 0.5] }),
            },
        ],
        BiomeKind::Village => vec![
            PropLayer {
                prefix: "VillageHouse",
                mesh_uri: "builtin://house",
                count: (4.0 * density).round() as usize,
                min_r: 5.5,
                max_r: radius * 0.85,
                spacing_mult: 1.6,
                slope_mult: 0.65,
                color: [1.0, 1.0, 1.0, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.6, 1.5, 1.6] }),
            },
            PropLayer {
                prefix: "VillageTower",
                mesh_uri: "builtin://tower",
                count: 1,
                min_r: 7.5,
                max_r: radius * 0.9,
                spacing_mult: 1.6,
                slope_mult: 0.65,
                color: [1.0, 1.0, 1.0, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Box { half_extents: [1.3, 2.5, 1.3] }),
            },
            PropLayer {
                prefix: "GardenPine",
                mesh_uri: "builtin://pine_tree",
                count: (6.0 * density).round() as usize,
                min_r: 4.5,
                max_r: radius,
                spacing_mult: 1.0,
                slope_mult: 1.0,
                color: [1.0, 1.0, 1.0, 1.0],
                y_offset: 0.0,
                collider: Some(ColliderShape::Capsule { half_height: 1.2, radius: 0.45 }),
            },
        ],
    };

    for layer in &layers {
        for _ in 0..layer.count.clamp(1, 24) {
            if let Some((x, y, z, yaw_rand, scale_rand)) = try_place(
                layer.min_r,
                layer.max_r,
                min_spacing * layer.spacing_mult,
                max_slope * layer.slope_mult,
                28,
            ) {
                let mut bp = EntityBlueprint::new(format!(
                    "{}_{}",
                    layer.prefix,
                    world.entity_count() + 1
                ));
                bp.transform = Transform3D::from_xyz(x, y + layer.y_offset, z);
                bp.transform.rotation = Quat::from_rotation_y(yaw_rand * std::f32::consts::TAU);
                if layer.mesh_uri == "builtin://pine_tree" || layer.mesh_uri == "builtin://rock" {
                    bp.transform.scale = Vec3::splat(0.82 + scale_rand * 0.58);
                }
                bp.mesh = Some(MeshComponent::primitive(layer.mesh_uri, layer.color));
                if let Some(col) = &layer.collider {
                    bp.rigid_body = Some(RigidBodyKind::Static);
                    bp.collider = Some(col.clone());
                }
                spawned_ids.push(bp.uuid);
                world.spawn_blueprint(&bp);
            }
        }
    }

    // 3. Optional biome water / lava pool
    if spec.include_water {
        let mut water = EntityBlueprint::new(format!(
            "{}_{}",
            if spec.biome == BiomeKind::Volcanic {
                "LavaPool"
            } else {
                "BiomeLagoon"
            },
            world.entity_count() + 1
        ));
        let wx = spec.center_x + (path_half + 4.2);
        let wz = spec.center_z + 2.5;
        water.transform = Transform3D::from_xyz(wx.clamp(-14.0, 14.0), 0.10, wz.clamp(-14.0, 14.0));
        water.transform.scale = Vec3::new(7.5, 1.0, 6.5);
        water.mesh = Some(MeshComponent {
            mesh_uri: "builtin://water".into(),
            material_uri: None,
            base_color: if spec.biome == BiomeKind::Volcanic {
                [0.98, 0.34, 0.10, 0.92]
            } else {
                [0.18, 0.72, 0.90, 0.86]
            },
            metallic: 0.25,
            roughness: 0.12,
            cast_shadows: false,
        });
        spawned_ids.push(water.uuid);
        world.spawn_blueprint(&water);
    }

    // 4. Optional collectibles
    if spec.include_collectibles {
        let n_crystals = (3.0 * density).round().clamp(1.0, 8.0) as usize;
        for _ in 0..n_crystals {
            if let Some((x, y, z, _, _)) = try_place(3.2, radius * 0.75, min_spacing * 0.8, max_slope, 20) {
                let mut crystal = EntityBlueprint::new(format!(
                    "BiomeCrystal_{}",
                    world.entity_count() + 1
                ));
                crystal.tag = Some("Collectible".into());
                crystal.transform = Transform3D::from_xyz(x, y + 0.45, z);
                crystal.transform.scale = Vec3::splat(0.78);
                let color = match spec.biome {
                    BiomeKind::Volcanic => [1.0, 0.42, 0.16, 1.0],
                    BiomeKind::CyberNeon => [0.20, 0.95, 0.98, 1.0],
                    _ => [0.98, 0.84, 0.28, 1.0],
                };
                crystal.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://crystal".into(),
                    material_uri: None,
                    base_color: color,
                    metallic: 0.85,
                    roughness: 0.16,
                    cast_shadows: true,
                });
                crystal.scripts.push(ScriptAttachment {
                    script_uri: "luro.gameplay.collectible".into(),
                    params: BTreeMap::from([("points".into(), "25".into())]),
                });
                spawned_ids.push(crystal.uuid);
                world.spawn_blueprint(&crystal);
            }
        }
    }

    // 5. Optional patrol enemies
    if spec.include_enemies {
        let n_enemies = (2.0 * density).round().clamp(1.0, 5.0) as usize;
        for _ in 0..n_enemies {
            if let Some((x, y, z, _, _)) = try_place(4.5, radius * 0.8, min_spacing, max_slope, 20) {
                let mut enemy = EntityBlueprint::new(format!(
                    "BiomeSentinel_{}",
                    world.entity_count() + 1
                ));
                enemy.tag = Some("Enemy".into());
                enemy.transform = Transform3D::from_xyz(x, y + 1.25, z);
                enemy.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://sentinel".into(),
                    material_uri: None,
                    base_color: [1.0, 1.0, 1.0, 1.0],
                    metallic: 0.65,
                    roughness: 0.30,
                    cast_shadows: true,
                });
                enemy.scripts.push(ScriptAttachment {
                    script_uri: "luro.ai.patrol_enemy".into(),
                    params: BTreeMap::from([
                        ("patrol_speed".into(), "2.2".into()),
                        ("patrol_radius".into(), "3.2".into()),
                    ]),
                });
                spawned_ids.push(enemy.uuid);
                world.spawn_blueprint(&enemy);
            }
        }
    }

    world.propagate_transforms();

    let summary = format!(
        "Bioma {:?} vestido deterministamente: {} entidades colocadas, {} colinas (Poisson ≥ {:.1}m, pendiente ≤ {:.2}, camino despejado {:.1}m)",
        spec.biome,
        spawned_ids.len(),
        terrain_ops.len(),
        min_spacing,
        max_slope,
        spec.path_clear_width
    );

    WorldDressingResult {
        spawned_ids,
        terrain_ops,
        rejected_slope,
        rejected_spacing,
        rejected_path,
        summary,
    }
}

#[derive(Debug, Clone)]
pub struct AgentReply {
    pub message: String,
    pub actions_taken: Vec<String>,
    pub tokens_used: u32,
    pub tokens_saved: u32,
    pub replaced_scene: Option<SceneDocument>,
    pub focus_entity: Option<Uuid>,
    pub terrain_ops: Vec<TerrainAiOp>,
    pub used_llm_tool_calling: bool,
    pub tool_calls_executed: usize,
}

/// Interactive Copilot that edits the live ECS world, materials, lighting, gameplay parameters,
/// and Vault scripts directly from natural-language prompts in Spanish or English.
pub struct AiSceneAgent {
    pub budget_mode: AiBudgetMode,
}

impl AiSceneAgent {
    pub fn new(budget_mode: AiBudgetMode) -> Self {
        Self { budget_mode }
    }

    /// Executes a user prompt against a flat terrain sampler (backward-compatible entry point).
    pub fn execute_prompt(
        &self,
        prompt: &str,
        world: &mut LuroWorld,
        selected_entity: Option<Uuid>,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
    ) -> AgentReply {
        self.execute_prompt_with_terrain(prompt, world, selected_entity, vault, provider, |_, _| 0.0)
    }

    /// Executes a user prompt with real terrain height sampling.
    /// When an allowed LLM provider is configured, invokes the typed JSON tool-calling engine first
    /// and automatically falls back to the 0-token deterministic copilot if the LLM is unavailable.
    pub fn execute_prompt_with_terrain<F>(
        &self,
        prompt: &str,
        world: &mut LuroWorld,
        selected_entity: Option<Uuid>,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
        height_sampler: F,
    ) -> AgentReply
    where
        F: Fn(f32, f32) -> f32,
    {
        let mut fallback_note: Option<String> = None;

        // 0. Real LLM JSON Tool-Calling path (when Ollama local or allowed BYOK provider is active)
        if let Some(ai) = provider {
            let allowed = ai.is_local() || self.budget_mode != AiBudgetMode::ZeroCostLocal;
            if allowed {
                let summary = summarize_scene_for_llm(world, selected_entity);
                match ai.plan_tool_calls(prompt, &summary) {
                    Ok((raw_json, tokens_used)) => match parse_tool_calls_json(&raw_json) {
                        Ok(plan) if !plan.tool_calls.is_empty() => {
                            let mut reply = self.execute_tool_calls(
                                &plan.tool_calls,
                                world,
                                selected_entity,
                                vault,
                                &height_sampler,
                            );
                            reply.tokens_used = tokens_used;
                            reply.used_llm_tool_calling = true;
                            if let Some(s) = plan.summary {
                                if !s.trim().is_empty() {
                                    reply.message = format!(
                                        "{} ({} herramientas vía {}, {} tokens | ~{} ahorrados)",
                                        s.trim(),
                                        reply.tool_calls_executed,
                                        ai.provider_name(),
                                        tokens_used,
                                        reply.tokens_saved
                                    );
                                }
                            }
                            return reply;
                        }
                        Ok(_) => {
                            fallback_note = Some(format!(
                                "{} no devolvió herramientas; usando motor determinista local (0 tokens)",
                                ai.provider_name()
                            ));
                        }
                        Err(_) => {
                            fallback_note = Some(format!(
                                "Respuesta JSON no válida de {}; fallback automático local (0 tokens)",
                                ai.provider_name()
                            ));
                        }
                    },
                    Err(_) => {
                        fallback_note = Some(format!(
                            "{} sin respuesta; fallback automático local (0 tokens)",
                            ai.provider_name()
                        ));
                    }
                }
            }
        }

        let mut reply = self.execute_deterministic(
            prompt,
            world,
            selected_entity,
            vault,
            provider,
            &height_sampler,
        );
        if let Some(note) = fallback_note {
            reply.message = format!("{} [{}]", reply.message, note);
        }
        reply
    }

    /// Executes a typed list of atomic `AiToolCall`s on `world` and returns an `AgentReply`
    /// whose entities & `terrain_ops` stream step-by-step in `LiveAiSession`.
    pub fn execute_tool_calls<F>(
        &self,
        calls: &[AiToolCall],
        world: &mut LuroWorld,
        selected_entity: Option<Uuid>,
        vault: &mut VaultIndex,
        height_sampler: &F,
    ) -> AgentReply
    where
        F: Fn(f32, f32) -> f32,
    {
        let mut actions = Vec::new();
        let mut terrain_ops = Vec::new();
        let mut focus_entity = None;
        let mut tokens_saved = 0u32;

        for call in calls {
            match call {
                AiToolCall::SpawnEntity {
                    name,
                    mesh_uri,
                    x,
                    y,
                    z,
                    scale,
                    yaw_deg,
                    color,
                    tag,
                    rigid_body,
                    script_uri,
                } => {
                    let mut bp = EntityBlueprint::new(name.clone());
                    let ground_y = height_sampler(*x, *z);
                    let final_y = if *y == 0.0 { ground_y } else { *y };
                    bp.transform = Transform3D::from_xyz(*x, final_y, *z);
                    bp.transform.scale = Vec3::splat(scale.clamp(0.1, 20.0));
                    bp.transform.rotation = Quat::from_rotation_y(yaw_deg.to_radians());
                    bp.tag = tag.clone();
                    let mut mesh = MeshComponent::primitive(
                        mesh_uri.clone(),
                        color.unwrap_or([1.0, 1.0, 1.0, 1.0]),
                    );
                    if mesh_uri == "builtin://crystal" {
                        mesh.metallic = 0.85;
                        mesh.roughness = 0.16;
                    }
                    bp.mesh = Some(mesh);
                    if let Some(rb) = rigid_body {
                        bp.rigid_body = Some(*rb);
                        bp.collider = Some(ColliderShape::Box {
                            half_extents: [0.5 * bp.transform.scale.x, 0.5 * bp.transform.scale.y, 0.5 * bp.transform.scale.z],
                        });
                    }
                    if let Some(uri) = script_uri {
                        bp.scripts.push(ScriptAttachment {
                            script_uri: uri.clone(),
                            params: BTreeMap::new(),
                        });
                    }
                    focus_entity = Some(bp.uuid);
                    world.spawn_blueprint(&bp);
                    actions.push(format!("spawn_entity '{}' ({})", name, mesh_uri));
                }
                AiToolCall::SculptTerrain {
                    op,
                    x,
                    z,
                    radius,
                    strength,
                } => {
                    let op_lower = op.to_lowercase();
                    if op_lower.contains("flat") {
                        terrain_ops.push(TerrainAiOp::FlattenAll);
                        actions.push("sculpt_terrain(flatten)".into());
                    } else if op_lower.contains("valley") || op_lower.contains("lower") || op_lower.contains("carve") {
                        terrain_ops.push(TerrainAiOp::CarveValley {
                            x: *x,
                            z: *z,
                            radius: radius.clamp(1.5, 20.0),
                            strength: strength.clamp(0.5, 10.0),
                        });
                        actions.push(format!("sculpt_terrain(valley @ {x:.1},{z:.1})"));
                    } else {
                        terrain_ops.push(TerrainAiOp::RaiseHill {
                            x: *x,
                            z: *z,
                            radius: radius.clamp(1.5, 20.0),
                            strength: strength.clamp(0.5, 10.0),
                        });
                        actions.push(format!("sculpt_terrain(raise @ {x:.1},{z:.1})"));
                    }
                }
                AiToolCall::DressBiome { spec } => {
                    let res = dress_biome_deterministic(spec, world, height_sampler);
                    if let Some(&last) = res.spawned_ids.last() {
                        focus_entity = Some(last);
                    }
                    terrain_ops.extend(res.terrain_ops);
                    vault.record_reuse(1200);
                    tokens_saved += 1200;
                    actions.push(res.summary);
                }
                AiToolCall::SetAtmosphere {
                    preset,
                    ambient_color,
                    sun_color,
                    sun_intensity,
                    weather,
                    cycle_speed,
                } => {
                    if let Some(p) = preset {
                        apply_atmosphere_preset(world, p);
                    }
                    if let Some(amb) = ambient_color {
                        world.ambient_color = *amb;
                    }
                    if let Some(w) = weather {
                        world.environment.weather = match w.to_lowercase().as_str() {
                            "rain" | "lluvia" => WeatherKind::Rain,
                            "snow" | "nieve" => WeatherKind::Snow,
                            "embers" | "brasas" | "volcan" => WeatherKind::Embers,
                            _ => WeatherKind::Clear,
                        };
                    }
                    if let Some(cs) = cycle_speed {
                        world.environment.cycle_speed = cs.clamp(0.0, 4.0);
                    }
                    if sun_color.is_some() || sun_intensity.is_some() {
                        for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
                            if light.kind == LightKind::Directional {
                                if let Some(sc) = sun_color {
                                    light.color = *sc;
                                }
                                if let Some(si) = sun_intensity {
                                    light.intensity = si.clamp(0.1, 10.0);
                                }
                            }
                        }
                    }
                    actions.push(format!(
                        "set_atmosphere({})",
                        preset.as_deref().unwrap_or("custom")
                    ));
                }
                AiToolCall::SpawnWater {
                    name,
                    x,
                    y,
                    z,
                    width,
                    depth,
                } => {
                    let mut water = EntityBlueprint::new(name.clone());
                    water.transform = Transform3D::from_xyz(*x, *y, *z);
                    water.transform.scale = Vec3::new(width.clamp(1.0, 40.0), 1.0, depth.clamp(1.0, 40.0));
                    water.mesh = Some(MeshComponent {
                        mesh_uri: "builtin://water".into(),
                        material_uri: None,
                        base_color: [0.18, 0.72, 0.90, 0.86],
                        metallic: 0.2,
                        roughness: 0.1,
                        cast_shadows: false,
                    });
                    focus_entity = Some(water.uuid);
                    world.spawn_blueprint(&water);
                    actions.push(format!("spawn_water '{}' ({width:.1}x{depth:.1})", name));
                }
                AiToolCall::SpawnLight {
                    name,
                    x,
                    y,
                    z,
                    color,
                    intensity,
                } => {
                    let mut pl = EntityBlueprint::new(name.clone());
                    pl.transform = Transform3D::from_xyz(*x, *y, *z);
                    pl.transform.scale = Vec3::splat(0.32);
                    pl.light = Some(LightComponent {
                        kind: LightKind::Point,
                        color: *color,
                        intensity: intensity.clamp(0.2, 12.0),
                        shadows: false,
                    });
                    pl.mesh = Some(MeshComponent {
                        mesh_uri: "builtin://sphere".into(),
                        material_uri: None,
                        base_color: [color[0], color[1], color[2], 1.0],
                        metallic: 0.9,
                        roughness: 0.15,
                        cast_shadows: false,
                    });
                    focus_entity = Some(pl.uuid);
                    world.spawn_blueprint(&pl);
                    actions.push(format!("spawn_light '{}' @ ({x:.1},{y:.1},{z:.1})", name));
                }
                AiToolCall::TunePlayer {
                    walk_speed,
                    jump_force,
                } => {
                    for (_e, scripts) in world.ecs.query_mut::<&mut ScriptList>() {
                        for s in &mut scripts.0 {
                            if s.script_uri.contains("movement") {
                                if let Some(spd) = walk_speed {
                                    let clamped = spd.clamp(2.0, 40.0);
                                    s.params.insert("walk_speed".into(), format!("{clamped:.1}"));
                                    s.params.insert("move_speed".into(), format!("{clamped:.1}"));
                                    s.params.insert("speed".into(), format!("{clamped:.1}"));
                                }
                                if let Some(jmp) = jump_force {
                                    let clamped = jmp.clamp(4.0, 35.0);
                                    s.params.insert("jump_force".into(), format!("{clamped:.1}"));
                                }
                            }
                        }
                    }
                    actions.push("tune_player".into());
                }
                AiToolCall::AttachScript {
                    entity_name,
                    script_uri,
                    params,
                } => {
                    let target_uuid = entity_name
                        .as_ref()
                        .and_then(|needle| {
                            let nl = needle.to_lowercase();
                            world
                                .ecs
                                .query::<(&StableId, &Name)>()
                                .iter()
                                .find(|(_, (_, n))| n.0.to_lowercase().contains(&nl))
                                .map(|(_, (s, _))| s.0)
                        })
                        .or(selected_entity);
                    attach_to_target_with_params(world, target_uuid, script_uri, params);
                    actions.push(format!("attach_script '{}'", script_uri));
                }
                AiToolCall::DeleteEntities { tag, name_contains } => {
                    let mut ids: Vec<Uuid> = Vec::new();
                    if let Some(t_filter) = tag {
                        let tl = t_filter.to_lowercase();
                        for (_e, (stable, t)) in world.ecs.query::<(&StableId, &Tag)>().iter() {
                            if t.0.to_lowercase() == tl {
                                ids.push(stable.0);
                            }
                        }
                    }
                    if let Some(n_filter) = name_contains {
                        let nl = n_filter.to_lowercase();
                        for (_e, (stable, n)) in world.ecs.query::<(&StableId, &Name)>().iter() {
                            if n.0.to_lowercase().contains(&nl) && !ids.contains(&stable.0) {
                                ids.push(stable.0);
                            }
                        }
                    }
                    let count = ids.len();
                    for id in ids {
                        world.despawn_by_uuid(id);
                    }
                    actions.push(format!("delete_entities ({count} removed)"));
                }
            }
        }

        world.propagate_transforms();

        let summary = format!(
            "Ejecutadas {} herramienta(s): {}.",
            calls.len(),
            actions.join(" · ")
        );

        AgentReply {
            message: summary,
            actions_taken: actions,
            tokens_used: 0,
            tokens_saved,
            replaced_scene: None,
            focus_entity,
            terrain_ops,
            used_llm_tool_calling: false,
            tool_calls_executed: calls.len(),
        }
    }

    fn execute_deterministic<F>(
        &self,
        prompt: &str,
        world: &mut LuroWorld,
        selected_entity: Option<Uuid>,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
        height_sampler: &F,
    ) -> AgentReply
    where
        F: Fn(f32, f32) -> f32,
    {
        let lower = prompt.to_lowercase();
        let mut actions = Vec::new();
        let mut focus_entity = None;
        let mut tokens_used = 0u32;
        let mut tokens_saved = 0u32;
        let mut terrain_ops = Vec::new();

        // 1. Full world / game regeneration commands ("crea un juego...", "genera un mundo...")
        if (lower.contains("crea un juego")
            || lower.contains("genera un juego")
            || lower.contains("crea un mundo")
            || lower.contains("nuevo juego")
            || lower.contains("create a game")
            || lower.contains("generate a game")
            || lower.contains("zero to 100"))
            && !lower.contains("agrega")
            && !lower.contains("añade")
        {
            let director = AiDirector::new(self.budget_mode);
            let res = director.build_game_from_prompt(prompt, vault, provider);
            let msg = format!(
                "Creé el proyecto '{}' ({}) con {} entidades. Reutilización: {:.0}% (0 IA en sistemas base, ~{} tokens ahorrados). ¡Pulsa ▶ Play para jugarlo o sigue editándolo por chat!",
                res.spec.title,
                res.spec.genre,
                res.scene.entities.len(),
                res.reuse_percentage,
                res.total_tokens_saved
            );
            return AgentReply {
                message: msg,
                actions_taken: vec![format!("Generated complete {:?} scene '{}'", res.spec.mode, res.spec.title)],
                tokens_used: res.total_tokens_used,
                tokens_saved: res.total_tokens_saved,
                replaced_scene: Some(res.scene),
                focus_entity: None,
                terrain_ops: Vec::new(),
                used_llm_tool_calling: false,
                tool_calls_executed: 1,
            };
        }

        // 1A. Deterministic World Dressing commands ("viste el mundo", "bioma volcánico", "dress biome")
        if lower.contains("bioma")
            || lower.contains("biome")
            || lower.contains("viste el mundo")
            || lower.contains("viste la escena")
            || lower.contains("world dressing")
            || lower.contains("isla volcan")
            || lower.contains("isla volcán")
        {
            let biome = if lower.contains("volcan") || lower.contains("volcán") || lower.contains("lava") {
                BiomeKind::Volcanic
            } else if lower.contains("desierto") || lower.contains("desert") || lower.contains("arena") {
                BiomeKind::DesertRuins
            } else if lower.contains("cyber") || lower.contains("neon") || lower.contains("futur") {
                BiomeKind::CyberNeon
            } else if (lower.contains("aldea") && !lower.contains("aldeano")) || lower.contains("village") || lower.contains("pueblo") {
                BiomeKind::Village
            } else {
                BiomeKind::Forest
            };
            let seed = (world.entity_count() as u32)
                .wrapping_mul(97)
                .wrapping_add(prompt.len() as u32 * 31)
                .max(7);
            let spec = BiomeSpec::preset(biome, seed);
            let res = dress_biome_deterministic(&spec, world, height_sampler);
            if let Some(&last) = res.spawned_ids.last() {
                focus_entity = Some(last);
            }
            terrain_ops.extend(res.terrain_ops);
            vault.record_reuse(1200);
            tokens_saved += 1200;
            actions.push(res.summary);

            let summary = format!(
                "Listo: {}. (IA usada: 0 tokens | Ahorrados por World Dressing/Vault: ~{} tokens)",
                actions.join(" · "),
                tokens_saved
            );
            return AgentReply {
                message: summary,
                actions_taken: actions,
                tokens_used: 0,
                tokens_saved,
                replaced_scene: None,
                focus_entity,
                terrain_ops,
                used_llm_tool_calling: false,
                tool_calls_executed: 1,
            };
        }

        // 1B. Live Terrain Sculpting via AI prompt ("crea una montaña", "haz un valle", "aplana el terreno")
        if lower.contains("montaña") || lower.contains("montana") || lower.contains("colina") || lower.contains("mountain") || lower.contains("hill") {
            let n = extract_count_near(&lower, &["montaña", "montana", "colina", "mountain", "hill"]).unwrap_or(2).clamp(1, 5);
            for i in 0..n {
                let angle = (i as f32 / n as f32) * std::f32::consts::TAU + 0.7;
                terrain_ops.push(TerrainAiOp::RaiseHill {
                    x: angle.cos() * 11.0,
                    z: angle.sin() * 11.0,
                    radius: 8.5,
                    strength: 4.5,
                });
            }
            vault.record_reuse(500);
            tokens_saved += 500;
            actions.push(format!("Esculpida(s) {n} montaña(s) en el terreno heightfield (0 tokens)"));
        } else if lower.contains("valle") || lower.contains("valley") || lower.contains("crater") || lower.contains("cráter") {
            terrain_ops.push(TerrainAiOp::CarveValley {
                x: 0.0,
                z: -4.0,
                radius: 7.5,
                strength: 3.5,
            });
            vault.record_reuse(450);
            tokens_saved += 450;
            actions.push("Tallado valle en el terreno heightfield (0 tokens)".into());
        } else if lower.contains("aplana") || lower.contains("flatten") {
            terrain_ops.push(TerrainAiOp::FlattenAll);
            actions.push("Terreno aplanado a nivel 0".into());
            tokens_saved += 250;
        }

        // 1C. Animated Water Lagoon / River
        if lower.contains("agua") || lower.contains("lago") || lower.contains("rio") || lower.contains("río") || lower.contains("water") || lower.contains("lake") {
            let mut water = EntityBlueprint::new(format!("WaterLagoon_{}", world.entity_count() + 1));
            water.transform = Transform3D::from_xyz(0.0, 0.10, 4.0);
            water.transform.scale = Vec3::new(10.0, 1.0, 8.0);
            water.mesh = Some(MeshComponent {
                mesh_uri: "builtin://water".into(),
                material_uri: None,
                base_color: [0.18, 0.72, 0.90, 0.86],
                metallic: 0.2,
                roughness: 0.1,
                cast_shadows: false,
            });
            focus_entity = Some(water.uuid);
            world.spawn_blueprint(&water);
            vault.record_reuse(500);
            tokens_saved += 500;
            actions.push("Añadido lago de agua animada con reflejos Fresnel (0 tokens)".into());
        }

        // 1D. Dynamic Point Lights ("agrega luz azul/roja/dorada", "pon antorcha")
        if lower.contains("luz") || lower.contains("antorcha") || lower.contains("farol") || lower.contains("light") {
            let (col_name, rgba) = parse_color_keyword(&lower).unwrap_or(("Cálida", [1.0, 0.78, 0.36, 1.0]));
            let mut pl = EntityBlueprint::new(format!("PointLight_{}", world.entity_count() + 1));
            pl.transform = Transform3D::from_xyz(0.0, 2.8, 0.0);
            pl.light = Some(LightComponent {
                kind: LightKind::Point,
                color: [rgba[0], rgba[1], rgba[2]],
                intensity: 3.0,
                shadows: false,
            });
            pl.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sphere".into(),
                material_uri: None,
                base_color: rgba,
                metallic: 0.9,
                roughness: 0.15,
                cast_shadows: false,
            });
            pl.transform.scale = Vec3::splat(0.32);
            focus_entity = Some(pl.uuid);
            world.spawn_blueprint(&pl);
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push(format!("Añadida luz dinámica puntual ({col_name}) con brillo HDR Bloom"));
        }

        // 1E. GPU Particle Emitters ("agrega fuego", "pon hoguera", "lluvia", "partículas mágicas", "humo")
        if lower.contains("fuego")
            || lower.contains("hoguera")
            || lower.contains("lluvia")
            || lower.contains("humo")
            || lower.contains("chispas")
            || lower.contains("magia")
            || lower.contains("particula")
            || lower.contains("partícula")
            || lower.contains("fire")
            || lower.contains("rain")
            || lower.contains("smoke")
            || lower.contains("sparks")
        {
            let (label, emitter, light_col) = if lower.contains("lluvia") || lower.contains("rain") {
                ("RainWeather", ParticleEmitterComponent::rain(), None)
            } else if lower.contains("humo") || lower.contains("smoke") {
                ("SmokeEmitter", ParticleEmitterComponent::smoke(), None)
            } else if lower.contains("magia") || lower.contains("magic") {
                ("MagicAura", ParticleEmitterComponent::magic(), Some([0.32, 0.85, 1.0]))
            } else if lower.contains("chispas") || lower.contains("sparks") {
                ("SparkFountain", ParticleEmitterComponent::sparks(), Some([1.0, 0.86, 0.28]))
            } else {
                ("CampfireVFX", ParticleEmitterComponent::fire(), Some([1.0, 0.56, 0.18]))
            };
            let mut fx = EntityBlueprint::new(format!("{label}_{}", world.entity_count() + 1));
            let y = height_sampler(2.5, -1.5);
            fx.transform = Transform3D::from_xyz(2.5, y + 0.35, -1.5);
            fx.mesh = Some(MeshComponent::primitive("builtin://rock", [0.35, 0.32, 0.30, 1.0]));
            fx.transform.scale = Vec3::splat(0.45);
            if let Some(col) = light_col {
                fx.light = Some(LightComponent {
                    kind: LightKind::Point,
                    color: col,
                    intensity: 3.2,
                    shadows: false,
                });
            }
            let preset_name = emitter.preset.label();
            fx.particle_emitter = Some(emitter);
            focus_entity = Some(fx.uuid);
            world.spawn_blueprint(&fx);
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push(format!("Añadido emisor GPU de partículas ({preset_name}) (0 tokens)"));
        }

        // 1F. Multi-Phase Behavior Tree Boss Guardian ("agrega jefe", "boss", "titan")
        if lower.contains("jefe") || lower.contains("boss") || lower.contains("titan") || lower.contains("titán") {
            let mut boss = EntityBlueprint::new(format!("TitanBoss_{}", world.entity_count() + 1));
            boss.tag = Some("Enemy".into());
            let y = height_sampler(0.0, -4.5);
            boss.transform = Transform3D::from_xyz(0.0, y + 1.55, -4.5);
            boss.transform.scale = Vec3::splat(1.75);
            boss.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sentinel".into(),
                material_uri: Some("tex://metal".into()),
                base_color: [1.0, 0.32, 0.24, 1.0],
                metallic: 0.78,
                roughness: 0.24,
                cast_shadows: true,
            });
            boss.particle_emitter = Some(ParticleEmitterComponent::sparks());
            boss.scripts.push(ScriptAttachment {
                script_uri: "luro.ai.boss_guardian".into(),
                params: BTreeMap::from([("max_hp".into(), "180".into())]),
            });
            focus_entity = Some(boss.uuid);
            world.spawn_blueprint(&boss);
            vault.record_reuse(600);
            tokens_saved += 600;
            actions.push("Añadido Jefe Guardián con Behavior Tree multifase (Embestida + Nova Radial + A*)".into());
        }

        // 1G. Interactive Quest NPC ("agrega aldeano", "npc", "mision", "dialogo")
        if lower.contains("aldeano")
            || lower.contains("npc")
            || lower.contains("mision")
            || lower.contains("misión")
            || lower.contains("dialogo")
            || lower.contains("diálogo")
        {
            let mut npc = EntityBlueprint::new(format!("QuestNpc_{}", world.entity_count() + 1));
            npc.tag = Some("Npc".into());
            let y = height_sampler(-2.6, 0.5);
            npc.transform = Transform3D::from_xyz(-2.6, y + 0.75, 0.5);
            npc.mesh = Some(MeshComponent::primitive("builtin://hero", [0.80, 0.94, 1.0, 1.0]));
            npc.scripts.push(ScriptAttachment {
                script_uri: "luro.npc.dialogue".into(),
                params: BTreeMap::from([(
                    "dialogue".into(),
                    "Hola viajero! Explora el valle, vence a los enemigos con [F] y cura tu vida con [Q]!".into(),
                )]),
            });
            focus_entity = Some(npc.uuid);
            world.spawn_blueprint(&npc);
            vault.record_reuse(400);
            tokens_saved += 400;
            actions.push("Añadido NPC interactivo con misión y diálogo ([E] en Play Mode)".into());
        }

        // 1H. Dynamic GPU Weather & Day-Night Cycle ("pon nieve", "pon lluvia", "pon brasas", "ciclo dia noche")
        if lower.contains("nieve") || lower.contains("snow") {
            world.environment.weather = WeatherKind::Snow;
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push("Clima GPU cambiado a Nieve en vivo (0 tokens)".into());
        } else if lower.contains("brasas") || lower.contains("embers") {
            world.environment.weather = WeatherKind::Embers;
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push("Clima GPU cambiado a Brasas Volcánicas en vivo (0 tokens)".into());
        } else if lower.contains("despejado") || lower.contains("sin lluvia") || lower.contains("clear weather") {
            world.environment.weather = WeatherKind::Clear;
            vault.record_reuse(200);
            tokens_saved += 200;
            actions.push("Clima despejado (0 tokens)".into());
        } else if lower.contains("lluvia") || lower.contains("rain") {
            world.environment.weather = WeatherKind::Rain;
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push("Clima GPU cambiado a Lluvia en vivo (0 tokens)".into());
        }
        if lower.contains("ciclo") || lower.contains("day night") || lower.contains("dia y noche") || lower.contains("día y noche") {
            world.environment.cycle_speed = 1.2;
            vault.record_reuse(250);
            tokens_saved += 250;
            actions.push("Ciclo Día/Noche animado activado (1.2x, 0 tokens)".into());
        }

        // 1I. Checkpoint / Portal / Jump Pad / Moving Platform / Destructible Crates
        if lower.contains("checkpoint") {
            let mut cp = EntityBlueprint::new(format!("Checkpoint_{}", world.entity_count() + 1));
            let y = height_sampler(0.0, 4.0);
            cp.transform = Transform3D::from_xyz(0.0, y + 0.35, 4.0);
            cp.mesh = Some(MeshComponent::primitive("builtin://crystal", [0.22, 0.88, 1.0, 1.0]));
            cp.light = Some(LightComponent { kind: LightKind::Point, color: [0.22, 0.88, 1.0], intensity: 2.6, shadows: false });
            cp.particle_emitter = Some(ParticleEmitterComponent::magic());
            cp.scripts.push(ScriptAttachment { script_uri: "luro.gameplay.checkpoint".into(), params: BTreeMap::new() });
            focus_entity = Some(cp.uuid);
            world.spawn_blueprint(&cp);
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Añadido Checkpoint Respawn con aura mágica (0 tokens)".into());
        }
        if lower.contains("trampolin") || lower.contains("trampolín") || lower.contains("jump pad") || lower.contains("salto") && lower.contains("pad") {
            let mut jp = EntityBlueprint::new(format!("JumpPad_{}", world.entity_count() + 1));
            let y = height_sampler(2.8, 1.8);
            jp.transform = Transform3D::from_xyz(2.8, y + 0.12, 1.8);
            jp.transform.scale = Vec3::new(1.6, 0.22, 1.6);
            jp.mesh = Some(MeshComponent::primitive("builtin://cube", [0.16, 0.96, 0.62, 1.0]));
            jp.light = Some(LightComponent { kind: LightKind::Point, color: [0.16, 0.96, 0.62], intensity: 2.8, shadows: false });
            jp.scripts.push(ScriptAttachment {
                script_uri: "luro.gameplay.jump_pad".into(),
                params: BTreeMap::from([("launch_force".into(), "19.0".into())]),
            });
            focus_entity = Some(jp.uuid);
            world.spawn_blueprint(&jp);
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Añadido Trampolín / Jump Pad interactivo (0 tokens)".into());
        }
        if lower.contains("plataforma movil") || lower.contains("plataforma móvil") || lower.contains("moving platform") {
            let mut mp = EntityBlueprint::new(format!("MovingPlatform_{}", world.entity_count() + 1));
            let y = height_sampler(-2.5, 2.5);
            mp.transform = Transform3D::from_xyz(-2.5, y + 1.1, 2.5);
            mp.transform.scale = Vec3::new(3.0, 0.35, 3.0);
            mp.mesh = Some(MeshComponent::primitive("builtin://cube", [0.35, 0.72, 0.96, 1.0]));
            mp.rigid_body = Some(RigidBodyKind::Static);
            mp.collider = Some(ColliderShape::Box { half_extents: [1.5, 0.18, 1.5] });
            mp.scripts.push(ScriptAttachment {
                script_uri: "luro.gameplay.moving_platform".into(),
                params: BTreeMap::from([
                    ("axis".into(), "x".into()),
                    ("distance".into(), "3.5".into()),
                    ("speed".into(), "1.6".into()),
                ]),
            });
            focus_entity = Some(mp.uuid);
            world.spawn_blueprint(&mp);
            vault.record_reuse(400);
            tokens_saved += 400;
            actions.push("Añadida Plataforma Móvil 3D/2D (0 tokens)".into());
        }

        // 2. Atmosphere / Lighting presets
        if lower.contains("noche") || lower.contains("neon") || lower.contains("cyber") || lower.contains("night") {
            apply_atmosphere_preset(world, "night");
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Ambiente cambiado a Noche / Neon Cyberpunk".into());
        } else if lower.contains("atardecer") || lower.contains("sunset") || lower.contains("desierto") || lower.contains("desert") {
            apply_atmosphere_preset(world, "sunset");
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Ambiente cambiado a Atardecer Cálido".into());
        } else if lower.contains("dia") || lower.contains("día") || lower.contains("soleado") || lower.contains("day") {
            apply_atmosphere_preset(world, "day");
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Ambiente cambiado a Día Soleado".into());
        }

        // 3. Delete commands
        if lower.contains("borra") || lower.contains("elimina") || lower.contains("delete") || lower.contains("remove") {
            if lower.contains("enemig") || lower.contains("sentinel") || lower.contains("enemy") {
                let ids: Vec<Uuid> = world
                    .ecs
                    .query::<(&StableId, &Tag)>()
                    .iter()
                    .filter(|(_, (_, t))| t.0 == "Enemy")
                    .map(|(_, (s, _))| s.0)
                    .collect();
                let count = ids.len();
                for id in ids {
                    world.despawn_by_uuid(id);
                }
                actions.push(format!("Eliminados {count} enemigos de la escena"));
                tokens_saved += 200;
            } else if lower.contains("arbol") || lower.contains("árbol") || lower.contains("tree") {
                let ids: Vec<Uuid> = world
                    .ecs
                    .query::<(&StableId, &Name)>()
                    .iter()
                    .filter(|(_, (_, n))| n.0.contains("Tree") || n.0.contains("Arbol") || n.0.contains("Pine"))
                    .map(|(_, (s, _))| s.0)
                    .collect();
                let count = ids.len();
                for id in ids {
                    world.despawn_by_uuid(id);
                }
                actions.push(format!("Eliminados {count} árboles"));
                tokens_saved += 200;
            } else if let Some(sel) = selected_entity {
                world.despawn_by_uuid(sel);
                actions.push("Entidad seleccionada eliminada".into());
                tokens_saved += 150;
            }
        }

        // 4. Player tuning (speed, jump)
        if lower.contains("rapido") || lower.contains("rápido") || lower.contains("velocidad") || lower.contains("faster") || lower.contains("speed") {
            let new_speed = extract_number(&lower).unwrap_or(14.5).clamp(2.0, 40.0);
            for (_e, scripts) in world.ecs.query_mut::<&mut ScriptList>() {
                for s in &mut scripts.0 {
                    if s.script_uri.contains("movement") {
                        s.params.insert("walk_speed".into(), format!("{new_speed:.1}"));
                        s.params.insert("move_speed".into(), format!("{new_speed:.1}"));
                        s.params.insert("speed".into(), format!("{new_speed:.1}"));
                    }
                }
            }
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push(format!("Velocidad del jugador ajustada a {new_speed:.1} m/s (0 tokens)"));
        }

        if lower.contains("salto") || lower.contains("saltar") || lower.contains("jump") {
            let new_jump = extract_number(&lower).unwrap_or(16.0).clamp(4.0, 35.0);
            for (_e, scripts) in world.ecs.query_mut::<&mut ScriptList>() {
                for s in &mut scripts.0 {
                    if s.script_uri.contains("movement") {
                        s.params.insert("jump_force".into(), format!("{new_jump:.1}"));
                    }
                }
            }
            vault.record_reuse(300);
            tokens_saved += 300;
            actions.push(format!("Fuerza de salto ajustada a {new_jump:.1} (0 tokens)"));
        }

        // 5. Modify selected entity (scale / color)
        if let Some(sel_uuid) = selected_entity {
            if let Some(entity) = world.entity_by_uuid(sel_uuid) {
                if lower.contains("mas grande") || lower.contains("más grande") || lower.contains("bigger") || lower.contains("gigante") {
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.scale *= 1.65;
                    }
                    actions.push("Escala de entidad seleccionada aumentada x1.65".into());
                    tokens_saved += 150;
                } else if lower.contains("mas pequeno") || lower.contains("más pequeño") || lower.contains("smaller") {
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.scale *= 0.65;
                    }
                    actions.push("Escala de entidad seleccionada reducida x0.65".into());
                    tokens_saved += 150;
                }

                if let Some((col_name, rgba)) = parse_color_keyword(&lower) {
                    if let Ok(mut mesh) = world.ecs.get::<&mut MeshComponent>(entity) {
                        mesh.base_color = rgba;
                        actions.push(format!("Color PBR de la entidad cambiado a {col_name}"));
                        tokens_saved += 150;
                    }
                }
            }
        }

        // 6. Spawn stylized 3D environments & props directly into the live scene!
        let seed = (world.entity_count() as u32)
            .wrapping_mul(97)
            .wrapping_add(prompt.len() as u32 * 31)
            .max(7);

        let mut spawn_batch = |label: &str, mesh_uri: &str, count: usize, radius_min: f32, radius_max: f32, y_offset: f32, tag: Option<&str>, script: Option<ScriptAttachment>| {
            let mut rng = seed.wrapping_add(label.len() as u32 * 13);
            let mut next_f = || -> f32 {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                ((rng >> 8) as f32) / ((1u32 << 24) as f32)
            };
            let mut last_id = None;
            for i in 0..count {
                let angle = (i as f32 / count.max(1) as f32) * std::f32::consts::TAU + next_f() * 0.9;
                let dist = radius_min + next_f() * (radius_max - radius_min).max(0.5);
                let x = angle.cos() * dist;
                let z = angle.sin() * dist;
                let y = height_sampler(x, z) + y_offset;
                let mut bp = EntityBlueprint::new(format!("{label}_{}", world.entity_count() + 1));
                bp.tag = tag.map(ToString::to_string);
                bp.transform = Transform3D::from_xyz(x, y, z);
                bp.transform.rotation = Quat::from_rotation_y(next_f() * std::f32::consts::TAU);
                if mesh_uri == "builtin://pine_tree" || mesh_uri == "builtin://rock" {
                    bp.transform.scale = Vec3::splat(0.8 + next_f() * 0.7);
                }
                let mut mesh = MeshComponent::primitive(mesh_uri, [1.0, 1.0, 1.0, 1.0]);
                if mesh_uri == "builtin://crystal" {
                    mesh.metallic = 0.85;
                    mesh.roughness = 0.16;
                }
                bp.mesh = Some(mesh);
                if mesh_uri == "builtin://crate_wood" {
                    bp.rigid_body = Some(RigidBodyKind::Dynamic);
                    bp.collider = Some(ColliderShape::Box { half_extents: [0.5, 0.5, 0.5] });
                }
                if let Some(ref s) = script {
                    bp.scripts.push(s.clone());
                }
                last_id = Some(bp.uuid);
                world.spawn_blueprint(&bp);
            }
            last_id
        };

        if lower.contains("bosque") || lower.contains("forest") || lower.contains("arbol") || lower.contains("árbol") || lower.contains("tree") {
            let n = extract_count_near(&lower, &["arbol", "árbol", "tree", "bosque", "forest"])
                .unwrap_or(if lower.contains("bosque") || lower.contains("forest") { 8 } else { 3 })
                .clamp(1, 24);
            focus_entity = spawn_batch("PineTree", "builtin://pine_tree", n, 6.0, 16.0, 0.0, None, None);
            vault.record_reuse(500);
            tokens_saved += 500;
            actions.push(format!("Añadidos {n} árboles estilizados al mundo (0 tokens)"));
        }

        if (lower.contains("aldea") && !lower.contains("aldeano")) || lower.contains("pueblo") || lower.contains("village") || lower.contains("casa") || lower.contains("house") {
            let n = extract_count_near(&lower, &["casa", "house", "aldea", "village"])
                .unwrap_or(if lower.contains("aldea") || lower.contains("village") { 3 } else { 1 })
                .clamp(1, 8);
            focus_entity = spawn_batch("Cottage", "builtin://house", n, 5.5, 11.0, 0.0, None, None);
            vault.record_reuse(600);
            tokens_saved += 600;
            actions.push(format!("Añadidas {n} casas estilizadas al mapa (0 tokens)"));
        }

        if lower.contains("torre") || lower.contains("tower") || lower.contains("castillo") {
            let n = extract_count_near(&lower, &["torre", "tower", "castillo"])
                .unwrap_or(1)
                .clamp(1, 6);
            focus_entity = spawn_batch("WatchTower", "builtin://tower", n, 6.5, 12.0, 0.0, None, None);
            vault.record_reuse(550);
            tokens_saved += 550;
            actions.push(format!("Añadida(s) {n} torre(s) vigía con baliza luminosa"));
        }

        if lower.contains("portal") || lower.contains("ruina") || lower.contains("arco") || lower.contains("arch") {
            let n = extract_count_near(&lower, &["portal", "ruina", "arco", "arch"])
                .unwrap_or(1)
                .clamp(1, 4);
            focus_entity = spawn_batch("RuinPortal", "builtin://ruin_arch", n, 5.0, 10.0, 0.0, None, None);
            vault.record_reuse(500);
            tokens_saved += 500;
            actions.push(format!("Añadido(s) {n} portal(es) de ruinas antiguas"));
        }

        if lower.contains("cristal") || lower.contains("crystal") || lower.contains("moneda") || lower.contains("gema") {
            let n = extract_count_near(&lower, &["cristal", "crystal", "moneda", "gema"])
                .unwrap_or(4)
                .clamp(1, 15);
            let script = ScriptAttachment {
                script_uri: "luro.gameplay.collectible".into(),
                params: BTreeMap::from([("points".into(), "25".into())]),
            };
            focus_entity = spawn_batch("EnergyCrystal", "builtin://crystal", n, 3.0, 9.0, 0.45, Some("Collectible"), Some(script));
            vault.record_reuse(450);
            tokens_saved += 450;
            actions.push(format!("Añadidos {n} cristales coleccionables luminosos"));
        }

        if lower.contains("cofre") || lower.contains("chest") || lower.contains("tesoro") {
            let n = extract_count_near(&lower, &["cofre", "chest", "tesoro"])
                .unwrap_or(1)
                .clamp(1, 6);
            let script = ScriptAttachment {
                script_uri: "luro.gameplay.collectible".into(),
                params: BTreeMap::from([("points".into(), "100".into())]),
            };
            focus_entity = spawn_batch("TreasureChest", "builtin://chest", n, 3.0, 7.5, 0.0, Some("Collectible"), Some(script));
            vault.record_reuse(400);
            tokens_saved += 400;
            actions.push(format!("Añadido(s) {n} cofre(s) del tesoro"));
        }

        if lower.contains("roca") || lower.contains("piedra") || lower.contains("rock") {
            let n = extract_count_near(&lower, &["roca", "piedra", "rock"])
                .unwrap_or(4)
                .clamp(1, 16);
            focus_entity = spawn_batch("Boulder", "builtin://rock", n, 4.5, 13.0, 0.0, None, None);
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push(format!("Añadidas {n} rocas de granito"));
        }

        if lower.contains("caja") || lower.contains("crate") {
            let n = extract_count_near(&lower, &["caja", "crate"])
                .unwrap_or(3)
                .clamp(1, 12);
            focus_entity = spawn_batch("WoodenCrate", "builtin://crate_wood", n, 2.5, 6.5, 0.8, None, None);
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push(format!("Añadidas {n} cajas físicas de madera"));
        }

        if (lower.contains("enemig") || lower.contains("sentinel") || lower.contains("guardia") || lower.contains("enemy"))
            && !lower.contains("borra")
            && !lower.contains("elimina")
        {
            let n = extract_count_near(&lower, &["enemig", "sentinel", "guardia", "enemy"])
                .unwrap_or(2)
                .clamp(1, 10);
            let script = ScriptAttachment {
                script_uri: "luro.ai.patrol_enemy".into(),
                params: BTreeMap::from([
                    ("patrol_speed".into(), "2.2".into()),
                    ("patrol_radius".into(), "3.2".into()),
                ]),
            };
            focus_entity = spawn_batch("GuardianSentinel", "builtin://sentinel", n, 4.0, 9.5, 1.25, Some("Enemy"), Some(script));
            vault.record_reuse(650);
            tokens_saved += 650;
            actions.push(format!("Añadidos {n} centinelas enemigos con IA de patrulla (0 tokens)"));
        }

        world.propagate_transforms();

        // 7. If no direct scene edit matched, run Resolve-Before-Generate for script/mechanic requests!
        if actions.is_empty() {
            let rbg = ResolveBeforeGenerate::new(self.budget_mode);
            let req = GenerationRequest {
                prompt: prompt.to_string(),
                scene_mode: world.mode,
                kind: AssetKind::Script,
                required_capabilities: Vec::new(),
            };
            match rbg.resolve(vault, provider, &req) {
                Ok(outcome) => match outcome {
                    ResolutionOutcome::ReusedStdlib { asset_id, tokens_saved: saved, .. } => {
                        attach_to_target(world, selected_entity, &asset_id);
                        tokens_saved += saved;
                        actions.push(format!("Reutilizado '{asset_id}' de luro-stdlib (0 tokens)"));
                    }
                    ResolutionOutcome::ReusedVault { asset_id, tokens_saved: saved, .. } => {
                        attach_to_target(world, selected_entity, &asset_id);
                        tokens_saved += saved;
                        actions.push(format!("Reutilizado '{asset_id}' del Luro Vault (0 tokens)"));
                    }
                    ResolutionOutcome::AdaptedAndPromoted { base_asset_id, new_asset_id, tokens_used: used } => {
                        attach_to_target(world, selected_entity, &new_asset_id);
                        tokens_used += used;
                        actions.push(format!("Adaptado '{base_asset_id}' -> '{new_asset_id}' ({used} tokens) y guardado en Vault"));
                    }
                    ResolutionOutcome::GeneratedAndPromoted { new_asset_id, tokens_used: used } => {
                        attach_to_target(world, selected_entity, &new_asset_id);
                        tokens_used += used;
                        actions.push(format!("Generado una vez '{new_asset_id}' ({used} tokens) y promovido al Vault"));
                    }
                },
                Err(_) => {
                    return AgentReply {
                        message: "No encontré una coincidencia exacta en el Vault local para ese pedido. Prueba comandos como: \"viste un bioma volcánico\", \"agrega un bosque y rocas\", \"agrega 3 casas y una torre\", \"pon noche neon\", \"agrega 3 enemigos\", \"haz al jugador más rápido\", \"crea un juego 2D de plataformas\", o conecta Ollama/BYOK en Ajustes IA.".into(),
                        actions_taken: Vec::new(),
                        tokens_used: 0,
                        tokens_saved: 0,
                        replaced_scene: None,
                        focus_entity: None,
                        terrain_ops: Vec::new(),
                        used_llm_tool_calling: false,
                        tool_calls_executed: 0,
                    };
                }
            }
        }

        let summary = format!(
            "Listo: {}. (IA usada: {} tokens | Ahorrados por Vault/Stdlib: ~{} tokens)",
            actions.join(" · "),
            tokens_used,
            tokens_saved
        );

        AgentReply {
            message: summary,
            actions_taken: actions,
            tokens_used,
            tokens_saved,
            replaced_scene: None,
            focus_entity,
            terrain_ops,
            used_llm_tool_calling: false,
            tool_calls_executed: 0,
        }
    }
}

fn apply_atmosphere_preset(world: &mut LuroWorld, preset: &str) {
    let p = preset.to_lowercase();
    if p.contains("night") || p.contains("noche") || p.contains("neon") || p.contains("cyber") {
        world.ambient_color = [0.09, 0.08, 0.24, 1.0];
        for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
            if light.kind == LightKind::Directional {
                light.color = [0.55, 0.65, 1.0];
                light.intensity = 1.4;
            }
        }
    } else if p.contains("volcan") || p.contains("lava") {
        world.ambient_color = [0.28, 0.11, 0.08, 1.0];
        for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
            if light.kind == LightKind::Directional {
                light.color = [1.0, 0.56, 0.30];
                light.intensity = 2.3;
            }
        }
    } else if p.contains("sunset") || p.contains("atardecer") || p.contains("desert") || p.contains("desierto") {
        world.ambient_color = [0.30, 0.18, 0.12, 1.0];
        for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
            if light.kind == LightKind::Directional {
                light.color = [1.0, 0.72, 0.42];
                light.intensity = 2.4;
            }
        }
    } else {
        world.ambient_color = [0.22, 0.25, 0.28, 1.0];
        for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
            if light.kind == LightKind::Directional {
                light.color = [1.0, 0.96, 0.88];
                light.intensity = 2.2;
            }
        }
    }
}

fn attach_to_target(world: &mut LuroWorld, selected: Option<Uuid>, asset_id: &str) {
    attach_to_target_with_params(world, selected, asset_id, &BTreeMap::new());
}

fn attach_to_target_with_params(
    world: &mut LuroWorld,
    selected: Option<Uuid>,
    asset_id: &str,
    params: &BTreeMap<String, String>,
) {
    let target_uuid = selected.or_else(|| {
        world
            .ecs
            .query::<(&StableId, &Tag)>()
            .iter()
            .find(|(_, (_, t))| t.0 == "Player")
            .map(|(_, (s, _))| s.0)
    });
    if let Some(uuid) = target_uuid {
        if let Some(entity) = world.entity_by_uuid(uuid) {
            if let Ok(mut scripts) = world.ecs.get::<&mut ScriptList>(entity) {
                if let Some(existing) = scripts.0.iter_mut().find(|s| s.script_uri == asset_id) {
                    for (k, v) in params {
                        existing.params.insert(k.clone(), v.clone());
                    }
                } else {
                    scripts.0.push(ScriptAttachment {
                        script_uri: asset_id.to_string(),
                        params: params.clone(),
                    });
                }
            }
        }
    }
}

fn extract_count_near(text: &str, keywords: &[&str]) -> Option<usize> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    for (idx, word) in words.iter().enumerate() {
        if keywords.iter().any(|kw| word.contains(kw)) {
            for back in 1..=3 {
                if idx >= back {
                    if let Ok(n) = words[idx - back].parse::<usize>() {
                        if (1..=50).contains(&n) {
                            return Some(n);
                        }
                    }
                }
            }
        }
    }
    None
}

fn extract_number(text: &str) -> Option<f32> {
    for word in text.split(|c: char| !c.is_numeric() && c != '.') {
        if let Ok(n) = word.parse::<f32>() {
            if n > 0.0 && n < 1000.0 {
                return Some(n);
            }
        }
    }
    None
}

fn parse_color_keyword(text: &str) -> Option<(&'static str, [f32; 4])> {
    if text.contains("rojo") || text.contains("red") {
        Some(("Rojo", [0.95, 0.25, 0.28, 1.0]))
    } else if text.contains("azul") || text.contains("blue") || text.contains("cyan") {
        Some(("Azul", [0.22, 0.65, 0.98, 1.0]))
    } else if text.contains("verde") || text.contains("green") {
        Some(("Verde", [0.24, 0.85, 0.42, 1.0]))
    } else if text.contains("dorado") || text.contains("oro") || text.contains("gold") || text.contains("amarillo") {
        Some(("Dorado", [0.98, 0.82, 0.24, 1.0]))
    } else if text.contains("morado") || text.contains("violeta") || text.contains("purple") {
        Some(("Morado", [0.72, 0.34, 0.96, 1.0]))
    } else if text.contains("blanco") || text.contains("white") {
        Some(("Blanco", [0.96, 0.97, 0.99, 1.0]))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GeneratedArtifact;
    use luro_stdlib::procedural;
    use luro_vault::AssetManifest;

    struct MockToolCallingProvider {
        json_response: Result<String, String>,
    }

    impl AiProvider for MockToolCallingProvider {
        fn provider_name(&self) -> &str {
            "mock-tool-ollama"
        }

        fn is_local(&self) -> bool {
            true
        }

        fn adapt_existing(
            &self,
            _base: &AssetManifest,
            _request: &GenerationRequest,
        ) -> Result<GeneratedArtifact, AiError> {
            Err(AiError::Provider("unused".into()))
        }

        fn generate_new(&self, _request: &GenerationRequest) -> Result<GeneratedArtifact, AiError> {
            Err(AiError::Provider("unused".into()))
        }

        fn plan_tool_calls(
            &self,
            _prompt: &str,
            _scene_summary: &str,
        ) -> Result<(String, u32), AiError> {
            match &self.json_response {
                Ok(s) => Ok((s.clone(), 145)),
                Err(e) => Err(AiError::Provider(e.clone())),
            }
        }
    }

    #[test]
    fn ai_scene_agent_spawns_forest_and_switches_atmosphere_with_zero_tokens() {
        let doc = procedural::generate_3d_adventure_scene("AgentTest", 1);
        let mut world = LuroWorld::from_scene(&doc);
        let initial_count = world.entity_count();
        let mut vault = VaultIndex::with_stdlib();

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_prompt(
            "Agrega un bosque de 6 arboles, 2 torres y cambia el ambiente a noche neon",
            &mut world,
            None,
            &mut vault,
            None,
        );

        assert_eq!(reply.tokens_used, 0);
        assert!(reply.tokens_saved >= 1000);
        assert_eq!(world.entity_count(), initial_count + 8);
        assert!(world.ambient_color[2] > world.ambient_color[0]);
    }

    #[test]
    fn llm_json_tool_calling_executes_atomic_tools_and_world_dressing() {
        let doc = procedural::generate_3d_adventure_scene("ToolCallTest", 7);
        let mut world = LuroWorld::from_scene(&doc);
        let mut vault = VaultIndex::with_stdlib();

        let provider = MockToolCallingProvider {
            json_response: Ok(r#"```json
{
  "summary": "Esculpí una isla volcánica con farol y biome dressing",
  "tool_calls": [
    {"tool": "sculpt_terrain", "op": "raise", "x": 9.0, "z": -7.0, "radius": 6.5, "strength": 4.2},
    {"tool": "dress_biome", "biome": "volcanic", "radius": 14.0, "density": 0.8, "min_spacing": 2.8, "path_clear_width": 3.0, "include_water": true},
    {"tool": "spawn_light", "name": "VolcanoBeacon", "x": 0.0, "y": 4.0, "z": -5.0, "color": [1.0, 0.4, 0.15], "intensity": 4.0},
    {"tool": "tune_player", "walk_speed": 13.0, "jump_force": 15.0}
  ]
}
```"#.into()),
        };

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_prompt(
            "Crea una isla volcánica con baliza y acelera al héroe",
            &mut world,
            None,
            &mut vault,
            Some(&provider),
        );

        assert!(reply.used_llm_tool_calling);
        assert_eq!(reply.tool_calls_executed, 4);
        assert_eq!(reply.tokens_used, 145);
        assert!(!reply.terrain_ops.is_empty());
        assert!(world
            .list_entities()
            .iter()
            .any(|(_, n, _)| n == "VolcanoBeacon"));
    }

    #[test]
    fn llm_failure_falls_back_cleanly_to_zero_token_local_engine() {
        let doc = procedural::generate_3d_adventure_scene("FallbackTest", 3);
        let mut world = LuroWorld::from_scene(&doc);
        let before = world.entity_count();
        let mut vault = VaultIndex::with_stdlib();

        let provider = MockToolCallingProvider {
            json_response: Err("Connection refused".into()),
        };

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_prompt(
            "Agrega 3 torres y pon atardecer",
            &mut world,
            None,
            &mut vault,
            Some(&provider),
        );

        assert!(!reply.used_llm_tool_calling);
        assert_eq!(reply.tokens_used, 0);
        assert_eq!(world.entity_count(), before + 3);
        assert!(reply.message.contains("fallback"));
    }

    #[test]
    fn deterministic_world_dressing_respects_spacing_slope_and_central_path() {
        let doc = SceneDocument::new("EmptyDressing", luro_core::SceneMode::D3);
        let mut world = LuroWorld::from_scene(&doc);

        // Steep cliff on the +X half (x > 6.0 has slope = 2.0 > max_slope 0.5)
        let height_fn = |x: f32, _z: f32| -> f32 {
            if x > 6.0 {
                (x - 6.0) * 2.0
            } else {
                0.0
            }
        };

        let mut spec = BiomeSpec::preset(BiomeKind::Forest, 99);
        spec.min_spacing = 2.8;
        spec.max_slope = 0.5;
        spec.path_clear_width = 3.2;
        spec.include_water = false;

        let res = dress_biome_deterministic(&spec, &mut world, height_fn);
        assert!(res.spawned_ids.len() >= 8);
        assert!(res.rejected_slope > 0);
        assert!(res.rejected_path > 0);

        // Verify central walkway clearance for all placed biome props
        for id in &res.spawned_ids {
            let e = world.entity_by_uuid(*id).unwrap();
            let t = world.ecs.get::<&Transform3D>(e).unwrap();
            let on_path = t.position.x.abs() < 1.55 && t.position.z.abs() < spec.radius * 0.75;
            assert!(
                !on_path,
                "Prop placed inside cleared central path at {:?}",
                t.position
            );
        }
    }

    #[test]
    fn copilot_spawns_particles_boss_and_quest_npc_with_zero_tokens() {
        let doc = luro_stdlib::procedural::generate_3d_adventure_scene("VfxBossTest", 7);
        let mut world = LuroWorld::from_scene(&doc);
        let initial = world.entity_count();
        let mut vault = VaultIndex::with_stdlib();

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_prompt(
            "Agrega una hoguera con fuego, un jefe titan y un aldeano npc con mision",
            &mut world,
            None,
            &mut vault,
            None,
        );

        assert_eq!(reply.tokens_used, 0);
        assert_eq!(world.entity_count(), initial + 3);
        let has_fire_emitter = world
            .ecs
            .query::<&ParticleEmitterComponent>()
            .iter()
            .count()
            >= 2;
        assert!(has_fire_emitter, "Should have spawned GPU particle emitters");
    }

    #[test]
    fn copilot_controls_weather_day_night_checkpoint_and_jump_pad() {
        let doc = luro_stdlib::procedural::generate_3d_adventure_scene("WeatherCopilot", 12);
        let mut world = LuroWorld::from_scene(&doc);
        let initial = world.entity_count();
        let mut vault = VaultIndex::with_stdlib();

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_prompt(
            "Pon nieve con ciclo dia y noche, agrega un checkpoint y un trampolin",
            &mut world,
            None,
            &mut vault,
            None,
        );

        assert_eq!(reply.tokens_used, 0);
        assert_eq!(world.environment.weather, WeatherKind::Snow);
        assert!(world.environment.cycle_speed > 0.5);
        assert_eq!(world.entity_count(), initial + 2);
    }
}
