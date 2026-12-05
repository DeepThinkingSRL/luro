//! Interactive AI Scene Agent — Executes natural-language commands directly inside the live
//! Luro project/scene using deterministic engineering + Luro Vault (0 tokens) first, and
//! falling back to Ollama/BYOK LLMs only when genuinely novel logic is needed.

use crate::{AiDirector, AiProvider, GenerationRequest, ResolutionOutcome, ResolveBeforeGenerate};
use glam::{Quat, Vec3};
use luro_core::{
    AiBudgetMode, ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld,
    MeshComponent, Name, RigidBodyKind, SceneDocument, ScriptAttachment, ScriptList,
    StableId, Tag, Transform3D,
};
use luro_vault::{AssetKind, VaultIndex};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum TerrainAiOp {
    RaiseHill { x: f32, z: f32, radius: f32, strength: f32 },
    CarveValley { x: f32, z: f32, radius: f32, strength: f32 },
    FlattenAll,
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

    pub fn execute_prompt(
        &self,
        prompt: &str,
        world: &mut LuroWorld,
        selected_entity: Option<Uuid>,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
    ) -> AgentReply {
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

        // 2. Atmosphere / Lighting presets
        if lower.contains("noche") || lower.contains("neon") || lower.contains("cyber") || lower.contains("night") {
            world.ambient_color = [0.09, 0.08, 0.24, 1.0];
            for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
                if light.kind == LightKind::Directional {
                    light.color = [0.55, 0.65, 1.0];
                    light.intensity = 1.4;
                }
            }
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Ambiente cambiado a Noche / Neon Cyberpunk".into());
        } else if lower.contains("atardecer") || lower.contains("sunset") || lower.contains("desierto") || lower.contains("desert") {
            world.ambient_color = [0.30, 0.18, 0.12, 1.0];
            for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
                if light.kind == LightKind::Directional {
                    light.color = [1.0, 0.72, 0.42];
                    light.intensity = 2.4;
                }
            }
            vault.record_reuse(350);
            tokens_saved += 350;
            actions.push("Ambiente cambiado a Atardecer Cálido".into());
        } else if lower.contains("dia") || lower.contains("día") || lower.contains("soleado") || lower.contains("day") {
            world.ambient_color = [0.22, 0.25, 0.28, 1.0];
            for (_e, light) in world.ecs.query_mut::<&mut LightComponent>() {
                if light.kind == LightKind::Directional {
                    light.color = [1.0, 0.96, 0.88];
                    light.intensity = 2.2;
                }
            }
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
                    .filter(|(_, (_, n))| n.0.contains("Tree") || n.0.contains("Arbol"))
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

        let mut spawn_batch = |label: &str, mesh_uri: &str, count: usize, radius_min: f32, radius_max: f32, y_pos: f32, tag: Option<&str>, script: Option<ScriptAttachment>| {
            let mut rng = seed.wrapping_add(label.len() as u32 * 13);
            let mut next_f = || -> f32 {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                ((rng >> 8) as f32) / ((1u32 << 24) as f32)
            };
            let mut last_id = None;
            for i in 0..count {
                let angle = (i as f32 / count.max(1) as f32) * std::f32::consts::TAU + next_f() * 0.9;
                let dist = radius_min + next_f() * (radius_max - radius_min).max(0.5);
                let mut bp = EntityBlueprint::new(format!("{label}_{}", world.entity_count() + 1));
                bp.tag = tag.map(ToString::to_string);
                bp.transform = Transform3D::from_xyz(angle.cos() * dist, y_pos, angle.sin() * dist);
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

        if lower.contains("aldea") || lower.contains("pueblo") || lower.contains("village") || lower.contains("casa") || lower.contains("house") {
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
                        message: "No encontré una coincidencia exacta en el Vault local para ese pedido. Prueba comandos como: \"agrega un bosque y rocas\", \"agrega 3 casas y una torre\", \"pon noche neon\", \"agrega 3 enemigos\", \"haz al jugador más rápido\", \"crea un juego 2D de plataformas\", o conecta Ollama/BYOK en Ajustes IA para generar scripts nuevos.".into(),
                        actions_taken: Vec::new(),
                        tokens_used: 0,
                        tokens_saved: 0,
                        replaced_scene: None,
                        focus_entity: None,
                        terrain_ops: Vec::new(),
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
        }
    }
}

fn attach_to_target(world: &mut LuroWorld, selected: Option<Uuid>, asset_id: &str) {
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
                if !scripts.0.iter().any(|s| s.script_uri == asset_id) {
                    scripts.0.push(ScriptAttachment {
                        script_uri: asset_id.to_string(),
                        params: BTreeMap::new(),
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
    use luro_stdlib::procedural;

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
}
