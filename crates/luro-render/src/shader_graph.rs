//! Visual Material / Shader Graph → Live WGSL Compiler with `naga` GPU Validation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ShaderNodeKind {
    Time,
    Uv,
    WorldPos,
    ColorConst([f32; 3]),
    FloatConst(f32),
    SinWave { frequency: f32, speed: f32 },
    Fresnel { power: f32 },
    Mix { factor: f32 },
    EmissiveBoost { strength: f32 },
    PbrOutput { metallic: f32, roughness: f32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderNode {
    pub id: u32,
    pub title: String,
    pub pos: [f32; 2],
    pub kind: ShaderNodeKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderLink {
    pub from_node: u32,
    pub to_node: u32,
    pub to_slot: String,
}

/// Visual Material Node Graph compiled to GPU-validated WGSL and storable in Luro Vault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaderGraph {
    pub name: String,
    pub nodes: Vec<ShaderNode>,
    pub links: Vec<ShaderLink>,
}

impl ShaderGraph {
    pub fn preset_lava() -> Self {
        Self {
            name: "VolcanicLava".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "SinWave Magma".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 4.5, speed: 2.2 } },
                ShaderNode { id: 3, title: "Dark Basalt".into(), pos: [24.0, 118.0], kind: ShaderNodeKind::ColorConst([0.16, 0.06, 0.04]) },
                ShaderNode { id: 4, title: "Molten Core".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([1.0, 0.34, 0.04]) },
                ShaderNode { id: 5, title: "Mix Magma".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Mix { factor: 0.65 } },
                ShaderNode { id: 6, title: "HDR Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 2.2 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.1, roughness: 0.35 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "a".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "b".into() },
                ShaderLink { from_node: 2, to_node: 5, to_slot: "t".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    pub fn preset_hologram() -> Self {
        Self {
            name: "SciFiHologram".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Scanline Pulse".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 14.0, speed: 5.0 } },
                ShaderNode { id: 3, title: "Deep Cyan".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.06, 0.32, 0.58]) },
                ShaderNode { id: 4, title: "Neon Rim".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([0.32, 0.96, 1.0]) },
                ShaderNode { id: 5, title: "Fresnel Rim".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 2.6 } },
                ShaderNode { id: 6, title: "HDR Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 1.9 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.75, roughness: 0.18 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    pub fn preset_emerald_crystal() -> Self {
        Self {
            name: "MagicCrystal".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Crystal Wave".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 6.0, speed: 3.0 } },
                ShaderNode { id: 3, title: "Emerald".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.08, 0.72, 0.44]) },
                ShaderNode { id: 4, title: "Gold Spark".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([0.82, 1.0, 0.55]) },
                ShaderNode { id: 5, title: "Fresnel Edge".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 2.2 } },
                ShaderNode { id: 6, title: "HDR Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 1.6 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.85, roughness: 0.14 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// Card Cosmetic Shader: Animated metallic antique gold foil (Golden & Legendary variants).
    pub fn preset_card_golden_foil() -> Self {
        Self {
            name: "CardGoldenFoil".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Foil Sweep".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 8.5, speed: 2.4 } },
                ShaderNode { id: 3, title: "Antique Gold".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.725, 0.604, 0.369]) },
                ShaderNode { id: 4, title: "Sun Glint".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([1.0, 0.92, 0.62]) },
                ShaderNode { id: 5, title: "Angle Glint".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 2.0 } },
                ShaderNode { id: 6, title: "Foil Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 1.45 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.95, roughness: 0.16 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// Card Cosmetic Shader: Iridescent prismatic holographic sheen driven by view angle Fresnel.
    pub fn preset_card_prismatic_holo() -> Self {
        Self {
            name: "CardPrismaticHolo".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Prism Wave".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 11.0, speed: 3.6 } },
                ShaderNode { id: 3, title: "Arcane Violet".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.388, 0.231, 0.541]) },
                ShaderNode { id: 4, title: "Prism Cyan".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([0.35, 0.95, 1.0]) },
                ShaderNode { id: 5, title: "Fresnel Prism".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 1.8 } },
                ShaderNode { id: 6, title: "Prism Boost".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 2.1 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.92, roughness: 0.10 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// Card Status Overlay: Crystalline Shield barrier shimmer.
    pub fn preset_card_shield_aura() -> Self {
        Self {
            name: "CardShieldAura".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Pulse".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 5.0, speed: 3.2 } },
                ShaderNode { id: 3, title: "Holy Gold".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.96, 0.84, 0.36]) },
                ShaderNode { id: 4, title: "White Rim".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([1.0, 0.98, 0.88]) },
                ShaderNode { id: 5, title: "Rim Shield".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 2.6 } },
                ShaderNode { id: 6, title: "Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 1.9 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.35, roughness: 0.12 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// Card Status Overlay: Frozen ice crystal sheen.
    pub fn preset_card_frozen_ice() -> Self {
        Self {
            name: "CardFrozenIce".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Frost Spark".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 7.0, speed: 1.2 } },
                ShaderNode { id: 3, title: "Glacier Blue".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.28, 0.72, 0.96]) },
                ShaderNode { id: 4, title: "Ice Edge".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([0.85, 0.96, 1.0]) },
                ShaderNode { id: 5, title: "Ice Fresnel".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 2.3 } },
                ShaderNode { id: 6, title: "Frost Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 1.3 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.15, roughness: 0.08 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// Card Status Overlay: Burning crimson embers.
    pub fn preset_card_burn_embers() -> Self {
        Self {
            name: "CardBurnEmbers".into(),
            nodes: vec![
                ShaderNode { id: 1, title: "Time".into(), pos: [24.0, 24.0], kind: ShaderNodeKind::Time },
                ShaderNode { id: 2, title: "Flame Pulse".into(), pos: [175.0, 24.0], kind: ShaderNodeKind::SinWave { frequency: 9.0, speed: 5.5 } },
                ShaderNode { id: 3, title: "Crimson Char".into(), pos: [24.0, 120.0], kind: ShaderNodeKind::ColorConst([0.55, 0.12, 0.16]) },
                ShaderNode { id: 4, title: "Ember Orange".into(), pos: [24.0, 200.0], kind: ShaderNodeKind::ColorConst([1.0, 0.45, 0.12]) },
                ShaderNode { id: 5, title: "Ember Rim".into(), pos: [350.0, 100.0], kind: ShaderNodeKind::Fresnel { power: 1.9 } },
                ShaderNode { id: 6, title: "Heat Glow".into(), pos: [515.0, 100.0], kind: ShaderNodeKind::EmissiveBoost { strength: 2.3 } },
                ShaderNode { id: 7, title: "PBR Output".into(), pos: [685.0, 100.0], kind: ShaderNodeKind::PbrOutput { metallic: 0.1, roughness: 0.45 } },
            ],
            links: vec![
                ShaderLink { from_node: 1, to_node: 2, to_slot: "time".into() },
                ShaderLink { from_node: 3, to_node: 5, to_slot: "base".into() },
                ShaderLink { from_node: 4, to_node: 5, to_slot: "rim".into() },
                ShaderLink { from_node: 5, to_node: 6, to_slot: "in".into() },
                ShaderLink { from_node: 6, to_node: 7, to_slot: "albedo".into() },
            ],
        }
    }

    /// AI Shader Copilot helper: builds a valid ShaderGraph directly from a natural prompt (0 tokens!).
    pub fn from_prompt(prompt: &str) -> Self {
        let l = prompt.to_lowercase();
        if l.contains("dorad") || l.contains("gold") || l.contains("foil") {
            Self::preset_card_golden_foil()
        } else if l.contains("prism") || l.contains("irid") {
            Self::preset_card_prismatic_holo()
        } else if l.contains("hielo") || l.contains("froz") || l.contains("ice") {
            Self::preset_card_frozen_ice()
        } else if l.contains("quem") || l.contains("burn") || l.contains("brasa") {
            Self::preset_card_burn_embers()
        } else if l.contains("lava") || l.contains("fuego") || l.contains("magma") || l.contains("volcan") {
            Self::preset_lava()
        } else if l.contains("holo") || l.contains("escudo") || l.contains("neon") || l.contains("cyber") {
            Self::preset_hologram()
        } else {
            Self::preset_emerald_crystal()
        }
    }

    /// Extracts primary preview color, metallic, and roughness to apply directly to an entity in real time!
    pub fn extract_material_preview(&self) -> ([f32; 4], f32, f32) {
        let mut color = [0.4, 0.85, 1.0, 1.0];
        let mut metallic = 0.5;
        let mut roughness = 0.25;
        for n in &self.nodes {
            match n.kind {
                ShaderNodeKind::ColorConst(rgb) => color = [rgb[0], rgb[1], rgb[2], 1.0],
                ShaderNodeKind::PbrOutput { metallic: m, roughness: r } => {
                    metallic = m;
                    roughness = r;
                }
                _ => {}
            }
        }
        (color, metallic, roughness)
    }

    /// Canonical live shader URI used on `MeshComponent::material_uri` (e.g. `"shader://VolcanicLava"`).
    pub fn shader_uri(&self) -> String {
        format!("shader://{}", self.name)
    }

    /// Compiles this visual node graph into a full 3D Vertex + Fragment WGSL module compatible
    /// with `WgpuSceneRenderer`'s HDR + MSAA + GPU-Instancing pipeline (`vs_custom` / `fs_custom`).
    pub fn compile_live_scene_wgsl(&self) -> String {
        let mut c_a = [0.2f32, 0.4, 0.6];
        let mut c_b = [0.8f32, 0.9, 1.0];
        let mut saw_first_color = false;
        let mut freq = 5.0f32;
        let mut speed = 2.0f32;
        let mut fresnel_pow = 2.5f32;
        let mut use_fresnel = false;
        let mut emissive = 1.0f32;
        let mut metallic = 0.2f32;
        let mut roughness = 0.35f32;
        let mut mix_bias = 0.5f32;

        for node in &self.nodes {
            match node.kind {
                ShaderNodeKind::ColorConst(rgb) => {
                    if !saw_first_color {
                        c_a = rgb;
                        saw_first_color = true;
                    } else {
                        c_b = rgb;
                    }
                }
                ShaderNodeKind::SinWave { frequency, speed: spd } => {
                    freq = frequency;
                    speed = spd;
                }
                ShaderNodeKind::Fresnel { power } => {
                    fresnel_pow = power;
                    use_fresnel = true;
                }
                ShaderNodeKind::Mix { factor } => {
                    mix_bias = factor.clamp(0.0, 1.0);
                }
                ShaderNodeKind::EmissiveBoost { strength } => {
                    emissive = strength.clamp(0.0, 8.0);
                }
                ShaderNodeKind::PbrOutput { metallic: m, roughness: r } => {
                    metallic = m.clamp(0.0, 1.0);
                    roughness = r.clamp(0.05, 1.0);
                }
                _ => {}
            }
        }

        let blend_expr = if use_fresnel {
            format!(
                "let fresnel = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), {fresnel_pow:.3});\n    let factor = clamp(fresnel * 0.72 + wave * 0.28, 0.0, 1.0);"
            )
        } else {
            format!(
                "let factor = clamp(mix(wave, wave * wave, {mix_bias:.3}), 0.0, 1.0);"
            )
        };

        format!(
            "// Luro Live GPU ShaderGraph: {name}\n\
             struct FrameUniforms {{\n\
                 view_proj: mat4x4<f32>,\n\
                 inv_view_proj: mat4x4<f32>,\n\
                 light_view_proj_0: mat4x4<f32>,\n\
                 light_view_proj_1: mat4x4<f32>,\n\
                 light_view_proj_2: mat4x4<f32>,\n\
                 camera_pos: vec4<f32>,\n\
                 light_dir: vec4<f32>,\n\
                 light_color: vec4<f32>,\n\
                 ambient_color: vec4<f32>,\n\
                 fog_params: vec4<f32>,\n\
                 sky_params: vec4<f32>,\n\
                 render_flags: vec4<f32>,\n\
                 hdri_params: vec4<f32>,\n\
             }};\n\n\
             @group(0) @binding(0)\n\
             var<uniform> frame: FrameUniforms;\n\n\
             struct MeshVertexIn {{\n\
                 @location(0) position: vec3<f32>,\n\
                 @location(1) normal: vec3<f32>,\n\
                 @location(2) uv: vec2<f32>,\n\
                 @location(3) color: vec4<f32>,\n\
             }};\n\n\
             struct InstanceIn {{\n\
                 @location(4) model_c0: vec4<f32>,\n\
                 @location(5) model_c1: vec4<f32>,\n\
                 @location(6) model_c2: vec4<f32>,\n\
                 @location(7) model_c3: vec4<f32>,\n\
                 @location(8) base_color: vec4<f32>,\n\
                 @location(9) material_flags: vec4<f32>,\n\
             }};\n\n\
             struct CustomOut {{\n\
                 @builtin(position) clip_position: vec4<f32>,\n\
                 @location(0) world_pos: vec3<f32>,\n\
                 @location(1) world_normal: vec3<f32>,\n\
                 @location(2) uv: vec2<f32>,\n\
                 @location(3) selected: f32,\n\
             }};\n\n\
             @vertex\n\
             fn vs_custom(in: MeshVertexIn, inst: InstanceIn) -> CustomOut {{\n\
                 let model = mat4x4<f32>(inst.model_c0, inst.model_c1, inst.model_c2, inst.model_c3);\n\
                 let world = model * vec4<f32>(in.position, 1.0);\n\
                 var out: CustomOut;\n\
                 out.clip_position = frame.view_proj * world;\n\
                 out.world_pos = world.xyz;\n\
                 out.world_normal = normalize((model * vec4<f32>(in.normal, 0.0)).xyz);\n\
                 out.uv = in.uv;\n\
                 out.selected = inst.material_flags.z;\n\
                 return out;\n\
             }}\n\n\
             @fragment\n\
             fn fs_custom(in: CustomOut) -> @location(0) vec4<f32> {{\n\
                 let t = frame.sky_params.w;\n\
                 let n = normalize(in.world_normal);\n\
                 let v = normalize(frame.camera_pos.xyz - in.world_pos);\n\
                 let wave1 = sin(in.world_pos.x * {freq:.3} + in.world_pos.y * ({freq:.3} * 0.7) + t * {speed:.3});\n\
                 let wave2 = cos(in.world_pos.z * ({freq:.3} * 1.15) - t * ({speed:.3} * 0.85));\n\
                 let wave = 0.5 + 0.28 * wave1 + 0.22 * wave2;\n\
                 {blend_expr}\n\
                 let col_a = vec3<f32>({:.3}, {:.3}, {:.3});\n\
                 let col_b = vec3<f32>({:.3}, {:.3}, {:.3});\n\
                 let base = mix(col_a, col_b, factor);\n\
                 let l = normalize(-frame.light_dir.xyz);\n\
                 let ndotl = max(dot(n, l), 0.14);\n\
                 let h = normalize(l + v);\n\
                 let spec_pow = mix(128.0, 12.0, {roughness:.3});\n\
                 let spec = pow(max(dot(n, h), 0.0), spec_pow) * (0.25 + 0.75 * {metallic:.3});\n\
                 var hdr_rgb = base * (frame.ambient_color.rgb * 0.65 + frame.light_color.rgb * ndotl) + frame.light_color.rgb * spec;\n\
                 hdr_rgb += base * (0.25 + 0.75 * factor) * {emissive:.3};\n\
                 if (in.selected > 0.5) {{\n\
                     let rim = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 2.1);\n\
                     let pulse = 0.86 + 0.14 * sin(t * 5.0);\n\
                     hdr_rgb = mix(hdr_rgb, vec3<f32>(1.35, 0.72, 0.14), (0.10 + 0.68 * rim) * pulse);\n\
                 }}\n\
                 return vec4<f32>(hdr_rgb, 1.0);\n\
             }}\n",
            c_a[0], c_a[1], c_a[2],
            c_b[0], c_b[1], c_b[2],
            name = self.name,
        )
    }

    /// Compiles this visual node graph into a standalone, GPU-ready WGSL shader module.
    pub fn compile_to_wgsl(&self) -> String {
        let mut c_a = [0.2f32, 0.4, 0.6];
        let mut c_b = [0.8f32, 0.9, 1.0];
        let mut saw_first_color = false;
        let mut freq = 5.0f32;
        let mut speed = 2.0f32;
        let mut fresnel_pow = 2.5f32;
        let mut use_fresnel = false;
        let mut emissive = 1.0f32;
        let mut metallic = 0.2f32;
        let mut roughness = 0.35f32;

        for node in &self.nodes {
            match node.kind {
                ShaderNodeKind::ColorConst(rgb) => {
                    if !saw_first_color {
                        c_a = rgb;
                        saw_first_color = true;
                    } else {
                        c_b = rgb;
                    }
                }
                ShaderNodeKind::SinWave { frequency, speed: spd } => {
                    freq = frequency;
                    speed = spd;
                }
                ShaderNodeKind::Fresnel { power } => {
                    fresnel_pow = power;
                    use_fresnel = true;
                }
                ShaderNodeKind::EmissiveBoost { strength } => {
                    emissive = strength;
                }
                ShaderNodeKind::PbrOutput { metallic: m, roughness: r } => {
                    metallic = m;
                    roughness = r;
                }
                _ => {}
            }
        }

        let blend_expr = if use_fresnel {
            format!(
                "let fresnel = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), {:.3});\n    let factor = clamp(fresnel * 0.75 + wave * 0.25, 0.0, 1.0);",
                fresnel_pow
            )
        } else {
            "let factor = wave;".to_string()
        };

        format!(
            "// Generated by Luro Shader Graph: {name}\n\
             struct MaterialUniforms {{\n\
                 time: f32,\n\
                 _pad0: f32,\n\
                 _pad1: f32,\n\
                 _pad2: f32,\n\
                 camera_pos: vec4<f32>,\n\
             }};\n\
             @group(0) @binding(0)\n\
             var<uniform> mat_u: MaterialUniforms;\n\n\
             struct FragIn {{\n\
                 @location(0) world_pos: vec3<f32>,\n\
                 @location(1) world_normal: vec3<f32>,\n\
                 @location(2) uv: vec2<f32>,\n\
             }};\n\n\
             @fragment\n\
             fn fs_material(in: FragIn) -> @location(0) vec4<f32> {{\n\
                 let n = normalize(in.world_normal);\n\
                 let v = normalize(mat_u.camera_pos.xyz - in.world_pos);\n\
                 let wave = 0.5 + 0.5 * sin(in.world_pos.x * {freq:.3} + in.world_pos.z * {freq:.3} + mat_u.time * {speed:.3});\n\
                 {blend_expr}\n\
                 let col_a = vec3<f32>({:.3}, {:.3}, {:.3});\n\
                 let col_b = vec3<f32>({:.3}, {:.3}, {:.3});\n\
                 let base = mix(col_a, col_b, factor);\n\
                 let l = normalize(vec3<f32>(0.5, 0.85, 0.4));\n\
                 let ndotl = max(dot(n, l), 0.15);\n\
                 let h = normalize(l + v);\n\
                 let spec = pow(max(dot(n, h), 0.0), mix(128.0, 12.0, {roughness:.3})) * (0.25 + 0.75 * {metallic:.3});\n\
                 let hdr_rgb = base * ndotl + vec3<f32>(spec) + base * factor * {emissive:.3};\n\
                 return vec4<f32>(hdr_rgb, 1.0);\n\
             }}\n",
            c_a[0], c_a[1], c_a[2],
            c_b[0], c_b[1], c_b[2],
            name = self.name,
        )
    }
}

/// Validates any WGSL shader string using `naga` (wgpu's official shader compiler & validator!).
pub fn validate_wgsl_with_naga(source: &str) -> Result<String, String> {
    let module = naga::front::wgsl::parse_str(source)
        .map_err(|e| format!("WGSL parse error: {}", e.emit_to_string(source)))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    );
    validator
        .validate(&module)
        .map_err(|e| format!("WGSL validation error: {e}"))?;
    Ok(format!(
        "WGSL válido ({} entry points, {} tipos verificados con naga)",
        module.entry_points.len(),
        module.types.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_shader_graph_presets_compile_and_pass_naga_validation() {
        for graph in [
            ShaderGraph::preset_lava(),
            ShaderGraph::preset_hologram(),
            ShaderGraph::preset_emerald_crystal(),
            ShaderGraph::preset_card_golden_foil(),
            ShaderGraph::preset_card_prismatic_holo(),
            ShaderGraph::preset_card_shield_aura(),
            ShaderGraph::preset_card_frozen_ice(),
            ShaderGraph::preset_card_burn_embers(),
        ] {
            let wgsl = graph.compile_to_wgsl();
            let report = validate_wgsl_with_naga(&wgsl).expect("valid WGSL");
            assert!(report.contains("WGSL válido"));
            let live_wgsl = graph.compile_live_scene_wgsl();
            let live_report = validate_wgsl_with_naga(&live_wgsl).expect("valid live scene WGSL");
            assert!(live_report.contains("2 entry points"));
        }
    }
}
