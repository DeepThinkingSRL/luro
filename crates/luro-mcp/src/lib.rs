#![recursion_limit = "256"]
//! Luro Engine Model Context Protocol (MCP) Server (`luro-mcp`).
//!
//! Exposes 34 game, film, rules and UI tools, 6 resources, real GPU offscreen
//! PNG screenshots (`luro_render_screenshot`), and automatic Editor Live-Link sync (`127.0.0.1:7799`).

use glam::{EulerRot, Quat, Vec3};
use luro_ai::{run_qa_audit, AiSceneAgent, AiToolCall, TerrainAiOp};
use luro_core::{
    AiBudgetMode, ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld,
    MaterialDocument, MeshComponent, ParticleEmitterComponent, ProjectManifest, RigidBodyKind,
    SceneDocument, SceneMode, ScriptAttachment, SpriteComponent, TerrainHeightData,
    Transform3D, WeatherKind,
};
use luro_render::{
    render_world_to_png_bytes, validate_wgsl_with_naga, EditableTerrain, ShaderGraph, TerrainBrush,
    ViewportCamera,
};
use luro_runtime::{cook_and_export, ExportTarget, LuroRuntime};
use luro_scripting::{BehaviorGraph, SandboxPolicy, ScriptHost};
use luro_stdlib::procedural::{self, GameTemplateKind};
use luro_stdlib::{apply_day_night_lighting, builtin_capabilities};
use luro_vault::{VaultIndex, VaultQuery};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub mod rules_ui_tools;
pub mod sprites2d;
mod world3d;
mod models;
mod animation;
mod acting;
mod contact;
mod choreo;
mod motion_audit;
mod motion_quality;
mod surface_audit;
mod pose_audit;
mod gait_audit;
mod garment;
mod presence;
mod reach_fix;
mod preflight;
mod continuity;
mod editorial;
mod camera_move;
mod dialogue;
mod director;
mod stage;
mod atmosphere;
mod materials;
mod finish;
mod film;
mod visibility;
mod studio;
mod assets;
mod production;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const DEFAULT_LIVE_LINK_ADDR: &str = "127.0.0.1:7799";

pub struct McpServer {
    pub vault: VaultIndex,
    pub live_link_addr: String,
}

impl Default for McpServer {
    fn default() -> Self {
        Self::new()
    }
}

impl McpServer {
    pub fn new() -> Self {
        let vault = VaultIndex::load_or_init(".luro/vault")
            .unwrap_or_else(|_| VaultIndex::with_stdlib());
        Self {
            vault,
            live_link_addr: DEFAULT_LIVE_LINK_ADDR.to_string(),
        }
    }

    /// Processes a single JSON-RPC 2.0 request line and returns an optional JSON response string.
    /// Notifications (requests without `id`) return `None`.
    pub fn handle_json_line(&mut self, line: &str) -> Option<String> {
        let req: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(
                    json!({
                        "jsonrpc": "2.0",
                        "id": Value::Null,
                        "error": { "code": -32700, "message": format!("Parse error: {e}") }
                    })
                    .to_string(),
                );
            }
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        if method == "notifications/initialized" || id.is_none() {
            return None;
        }
        let id = id.unwrap();

        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": {
                    "name": "luro-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": "Luro Engine MCP server. Search luro_library_3d before creating assets. For films read luro://studio/guide and luro://studio/shot (editable JSON). Preview luro_direct_3d with times, save to a working copy, use luro_score_3d for sound, then luro_export_video. Match format (horizontal, vertical, both) and framing between preview and export. Use luro_playtest_3d for game inputs. For new 3D games use luro_preview_3d then luro_create_game_3d. For an animated adventure use character kaze or luro_set_character_3d then luro_preview_animation_3d. For custom art use luro_model_3d then luro_place_model_3d. Check luro_review_3d for model errors and compare grading before persisting via luro_set_environment. For empty projects use blank_2d/blank_3d (never mix 2D and 3D assets). For fixed-screen 2D games, fit art inside the 16:9 orthographic world x=[-7.11..+7.11], y=[-4.0..+4.0], set explicit sorting_layer values, and tag FixedCamera (or use luro.arcade.cannon_defense_2d) so Play Mode keeps the camera centered at (0,0) with automatic 16:9 fit. Always inspect luro_render_screenshot visually and run luro_run_qa_and_smoke before calling luro_export_game."
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                Ok(self.call_tool(name, &args))
            }
            "resources/list" => Ok(json!({ "resources": resource_definitions() })),
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                self.read_resource(uri)
            }
            other => Err((-32601, format!("Method not found: {other}"))),
        };

        let payload = match result {
            Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": code, "message": message }
            }),
        };
        Some(payload.to_string())
    }

    fn read_resource(&self, uri: &str) -> Result<Value, (i32, String)> {
        let text = match uri {
            "luro://studio/guide" => include_str!("../studio/README.md").to_owned(),
            "luro://studio/shot" => include_str!("../studio/shot.json").to_owned(),
            "luro://stdlib/capabilities" => serde_json::to_string_pretty(&builtin_capabilities())
                .unwrap_or_else(|_| "[]".into()),
            "luro://vault/catalog" => {
                let cat = self.vault.export_community_catalog("Luro Local Vault");
                serde_json::to_string_pretty(&cat).unwrap_or_else(|_| "{}".into())
            }
            "luro://templates/list" => serde_json::to_string_pretty(&json!([
                { "id": "adventure_3d", "mode": "D3", "summary": "3D Action RPG with terrain, hero, enemies, shop NPC, portal & quests" },
                { "id": "fps_neon_3d", "mode": "D3", "summary": "3D Neon Arena Shooter with plasma projectiles & enemies" },
                { "id": "boss_citadel_3d", "mode": "D3", "summary": "3D Boss Citadel with Titan Guardian Behavior Tree & BossTitanReveal cinematic" },
                { "id": "platformer_2d", "mode": "D2", "summary": "2D Side-Scrolling Platformer with coyote time & elevated platforms" },
                { "id": "topdown_dungeon_2d", "mode": "D2", "summary": "2D Top-Down Dungeon with solid walls & collectibles" },
                { "id": "blank_3d", "mode": "D3", "summary": "Clean 3D starter scene with sun, terrain & mobile-ready HUD" },
                { "id": "blank_2d", "mode": "D2", "summary": "Clean 2D starter scene with mobile-ready HUD" }
            ]))
            .unwrap_or_else(|_| "[]".into()),
            "luro://editor/status" => {
                let live = self.query_editor_live_link(json!({ "op": "get_status" }));
                serde_json::to_string_pretty(&json!({
                    "live_link_addr": self.live_link_addr,
                    "editor_connected": live.is_some(),
                    "editor_status": live.unwrap_or(Value::Null),
                }))
                .unwrap_or_else(|_| "{}".into())
            }
            _ => return Err((-32602, format!("Unknown resource URI: {uri}"))),
        };
        Ok(json!({
            "contents": [{
                "uri": uri,
                "mimeType": if uri == "luro://studio/guide" { "text/markdown" } else { "application/json" },
                "text": text
            }]
        }))
    }

    pub fn call_tool(&mut self, name: &str, args: &Value) -> Value {
        let outcome = match name {
            "luro_review_3d" => match world3d::review(args) {
                Ok(response) => return response,
                Err(error) => Err(error),
            },
            "luro_library_3d" if args["op"].as_str().is_some_and(|op| op.starts_with("assets_")) => self.assets_3d(args),
            "luro_library_3d" => self.library_tool(args),
            "luro_score_3d" => self.score_3d(args),
            "luro_export_video" if args.get("op").is_some() => match production::edit_3d(args) {
                Ok(response) => return response,
                Err(error) => Err(error),
            },
            "luro_export_video" => studio::export_video(args),
            "luro_direct_3d" | "luro_playtest_3d" => match if name=="luro_direct_3d"{self.direct(args)}else{studio::playtest(args)} {
                Ok(response)=>return response,
                Err(error)=>Err(error),
            },
            "luro_set_character_3d" => self.set_character(args),
            "luro_preview_animation_3d" => match animation::preview(args) {
                Ok(response) => return response,
                Err(error) => Err(error),
            },
            "luro_model_3d" => models::make(args),
            "luro_place_model_3d" => self.place_model(args),
            "luro_preview_3d" => match self.preview_3d(args) {
                Ok(response) => return response,
                Err(error) => Err(error),
            },
            "luro_create_game_3d" => self.create_game_3d(args),
            "luro_new_project" => self.tool_new_project(args),
            "luro_inspect_scene" => self.tool_inspect_scene(args),
            "luro_spawn_entity" => self.tool_spawn_entity(args),
            "luro_edit_entity" => self.tool_edit_entity(args),
            "luro_delete_entities" => self.tool_delete_entities(args),
            "luro_apply_ai_tools" => self.tool_apply_ai_tools(args),
            "luro_sculpt_or_paint_terrain" => self.tool_sculpt_or_paint_terrain(args),
            "luro_set_environment" => self.tool_set_environment(args),
            "luro_create_material" => self.tool_create_material(args),
            "luro_create_blueprint" => self.tool_create_blueprint(args),
            "luro_write_luau_script" => self.tool_write_luau_script(args),
            "luro_validate_wgsl" => self.tool_validate_wgsl(args),
            "luro_search_vault_and_stdlib" => self.tool_search_vault_and_stdlib(args),
            "luro_render_screenshot" => return self.tool_render_screenshot(args),
            "luro_generate_2d_sprite" => self.tool_generate_2d_sprite(args),
            "luro_run_qa_and_smoke" => self.tool_run_qa_and_smoke(args),
            "luro_export_game" => self.tool_export_game(args),
            "luro_rules_define_card" => rules_ui_tools::tool_rules_define_card(args),
            "luro_rules_validate_catalog" => rules_ui_tools::tool_rules_validate_catalog(args),
            "luro_rules_simulate_matches" => rules_ui_tools::tool_rules_simulate_matches(args),
            "luro_rules_inspect_replay" => rules_ui_tools::tool_rules_inspect_replay(args),
            "luro_ui_generate_screen" => rules_ui_tools::tool_ui_generate_screen(args),
            _ => Err(format!("Unknown MCP tool '{name}'")),
        };

        match outcome {
            Ok(data) => json!({
                "content": [{
                    "type": "text",
                    "text": serde_json::to_string_pretty(&data).unwrap_or_else(|_| data.to_string())
                }],
                "isError": false
            }),
            Err(msg) => json!({
                "content": [{ "type": "text", "text": msg }],
                "isError": true
            }),
        }
    }

    // ------------------------------------------------------------------------
    // Live-Link TCP Bridge to open `luro-editor` (`127.0.0.1:7799`)
    // ------------------------------------------------------------------------

    fn query_editor_live_link(&self, payload: Value) -> Option<Value> {
        let addr: SocketAddr = self.live_link_addr.parse().ok()?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(75)).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
        let line = format!("{}\n", payload);
        stream.write_all(line.as_bytes()).ok()?;
        let mut reader = BufReader::new(stream);
        let mut reply = String::new();
        reader.read_line(&mut reply).ok()?;
        serde_json::from_str(reply.trim()).ok()
    }

    fn notify_editor_scene_saved(&self, scene_path: &Path, label: &str) -> bool {
        let canonical = std::path::absolute(scene_path)
            .unwrap_or_else(|_| scene_path.to_path_buf())
            .to_string_lossy()
            .replace('\\', "/");
        self.query_editor_live_link(json!({
            "op": "reload_scene",
            "path": canonical,
            "label": label,
        }))
        .is_some_and(|reply| reply["queued"] == true)
    }

    // ------------------------------------------------------------------------
    // Tool Implementations
    // ------------------------------------------------------------------------

    fn tool_new_project(&self, args: &Value) -> Result<Value, String> {
        let project_dir = req_str(args, "project_dir")?;
        let name = args.get("name").and_then(Value::as_str).unwrap_or("LuroGame");
        let template = args
            .get("template")
            .and_then(Value::as_str)
            .unwrap_or("adventure_3d");
        let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(42) as u32;

        let doc = match template.to_lowercase().as_str() {
            "adventure_3d" | "adventure3d" | "rpg3d" => {
                procedural::generate_template(GameTemplateKind::Adventure3D, name, seed)
            }
            "fps_neon_3d" | "fps" | "shooter" => {
                procedural::generate_template(GameTemplateKind::FpsNeonArena3D, name, seed)
            }
            "boss_citadel_3d" | "citadel" => {
                procedural::generate_boss_citadel_scene(name, "scenes/main.lscene")
            }
            "platformer_2d" | "platformer" => {
                procedural::generate_template(GameTemplateKind::Platformer2D, name, seed)
            }
            "topdown_dungeon_2d" | "topdown" | "dungeon2d" => {
                procedural::generate_template(GameTemplateKind::TopDownDungeon2D, name, seed)
            }
            "blank_2d" => SceneDocument::default_starter(SceneMode::D2),
            _ => SceneDocument::default_starter(SceneMode::D3),
        };

        self.save_project(Path::new(project_dir), name, &doc)
    }

    fn save_project(&self, root: &Path, name: &str, doc: &SceneDocument) -> Result<Value, String> {
        std::fs::create_dir_all(root.join("scenes")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("scripts")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("assets/materials")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("assets/prefabs")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(root.join("blueprints")).map_err(|e| e.to_string())?;

        let manifest = ProjectManifest::new(name, doc.mode);
        let manifest_path = root.join("luro.toml");
        manifest
            .save_to_file(&manifest_path)
            .map_err(|e| format!("Failed saving luro.toml: {e}"))?;

        let scene_path = root.join("scenes/main.lscene");
        doc.save_to_file(&scene_path)
            .map_err(|e| format!("Failed saving main.lscene: {e}"))?;

        let editor_synced = self.notify_editor_scene_saved(&scene_path, &format!("MCP New Project: {name}"));

        Ok(json!({
            "project_dir": root.to_string_lossy(),
            "manifest_path": manifest_path.to_string_lossy(),
            "scene_path": scene_path.to_string_lossy(),
            "mode": format!("{:?}", doc.mode),
            "entity_count": doc.entities.len(),
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_inspect_scene(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let entities: Vec<Value> = doc
            .entities
            .iter()
            .map(|e| {
                json!({
                    "uuid": e.uuid.to_string(),
                    "name": e.name,
                    "tag": e.tag,
                    "position": e.transform.position.to_array(),
                    "scale": e.transform.scale.to_array(),
                    "mesh_uri": e.mesh.as_ref().map(|m| m.mesh_uri.as_str()),
                    "base_color": e.mesh.as_ref().map(|m| m.base_color),
                    "has_sprite": e.sprite.is_some(),
                    "has_light": e.light.is_some(),
                    "has_particles": e.particle_emitter.is_some(),
                    "rigid_body": e.rigid_body.map(|r| format!("{r:?}")),
                    "scripts": e.scripts.iter().map(|s| json!({ "uri": s.script_uri, "params": s.params })).collect::<Vec<_>>(),
                })
            })
            .collect();

        Ok(json!({
            "scene_path": scene_path,
            "name": doc.name,
            "mode": format!("{:?}", doc.mode),
            "entity_count": doc.entities.len(),
            "ambient_color": doc.ambient_color,
            "post_process": doc.post_process,
            "environment": {
                "time_of_day": doc.environment.time_of_day,
                "weather": format!("{:?}", doc.environment.weather),
                "cycle_speed": doc.environment.cycle_speed,
            },
            "has_terrain_data": doc.terrain_data.is_some(),
            "has_cinematic_track": doc.cinematic_track.is_some(),
            "ui_widgets": doc.ui_canvas.widgets.len(),
            "entities": entities,
        }))
    }

    fn tool_spawn_entity(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let name = req_str(args, "name")?;

        let mut bp = EntityBlueprint::new(name);
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            bp.tag = Some(tag.to_string());
        }
        let pos = opt_vec3(args, "position", [0.0, 0.0, 0.0]);
        let rot_deg = opt_vec3(args, "rotation_deg", [0.0, 0.0, 0.0]);
        let scale = opt_vec3(args, "scale", [1.0, 1.0, 1.0]);
        bp.transform = Transform3D {
            position: Vec3::from_array(pos),
            rotation: Quat::from_euler(
                EulerRot::XYZ,
                rot_deg[0].to_radians(),
                rot_deg[1].to_radians(),
                rot_deg[2].to_radians(),
            ),
            scale: Vec3::from_array(scale),
        };

        if let Some(mesh_uri) = args.get("mesh_uri").and_then(Value::as_str) {
            let color = opt_vec4(args, "base_color", [1.0, 1.0, 1.0, 1.0]);
            bp.mesh = Some(MeshComponent {
                mesh_uri: mesh_uri.to_string(),
                material_uri: args
                    .get("material_uri")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                base_color: color,
                metallic: args.get("metallic").and_then(Value::as_f64).unwrap_or(0.1) as f32,
                roughness: args.get("roughness").and_then(Value::as_f64).unwrap_or(0.55) as f32,
                cast_shadows: args
                    .get("cast_shadows")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
            });
        } else if doc.mode == SceneMode::D2 {
            let color = opt_vec4(args, "base_color", [1.0, 1.0, 1.0, 1.0]);
            bp.sprite = Some(SpriteComponent {
                texture_path: args
                    .get("sprite_texture")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                color,
                flip_x: args.get("flip_x").and_then(Value::as_bool).unwrap_or(false),
                flip_y: args.get("flip_y").and_then(Value::as_bool).unwrap_or(false),
                sorting_layer: args
                    .get("sorting_layer")
                    .and_then(Value::as_i64)
                    .unwrap_or(1) as i32,
                sheet_cols: args
                    .get("sheet_cols")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u32,
                sheet_rows: args
                    .get("sheet_rows")
                    .and_then(Value::as_u64)
                    .unwrap_or(1) as u32,
                frame_index: args
                    .get("frame_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32,
                anim_fps: args
                    .get("anim_fps")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32,
            });
        }

        if let Some(rb) = args.get("rigid_body").and_then(Value::as_str) {
            bp.rigid_body = match rb.to_lowercase().as_str() {
                "static" => Some(RigidBodyKind::Static),
                "dynamic" => Some(RigidBodyKind::Dynamic),
                "kinematic" => Some(RigidBodyKind::Kinematic),
                _ => None,
            };
            if bp.rigid_body.is_some() {
                bp.collider = Some(ColliderShape::Box {
                    half_extents: [
                        (scale[0] * 0.5).max(0.25),
                        (scale[1] * 0.5).max(0.25),
                        (scale[2] * 0.5).max(0.25),
                    ],
                });
            }
        }

        if let Some(light_kind) = args.get("light_kind").and_then(Value::as_str) {
            let kind = match light_kind.to_lowercase().as_str() {
                "directional" | "sun" => LightKind::Directional,
                "spot" => LightKind::Spot,
                _ => LightKind::Point,
            };
            bp.light = Some(LightComponent {
                kind,
                color: opt_vec3(args, "light_color", [1.0, 0.85, 0.55]),
                intensity: args
                    .get("light_intensity")
                    .and_then(Value::as_f64)
                    .unwrap_or(3.0) as f32,
                shadows: false,
            });
        }

        if let Some(p_preset) = args.get("particles").and_then(Value::as_str) {
            bp.particle_emitter = Some(match p_preset.to_lowercase().as_str() {
                "fire" | "fuego" => ParticleEmitterComponent::fire(),
                "magic" | "magia" => ParticleEmitterComponent::magic(),
                "smoke" | "humo" => ParticleEmitterComponent::smoke(),
                "rain" | "lluvia" => ParticleEmitterComponent::rain(),
                _ => ParticleEmitterComponent::sparks(),
            });
        }

        if let Some(script_uri) = args.get("script_uri").and_then(Value::as_str) {
            let mut params = BTreeMap::new();
            if let Some(obj) = args.get("script_params").and_then(Value::as_object) {
                for (k, v) in obj {
                    params.insert(k.clone(), json_val_to_param_string(v));
                }
            }
            bp.scripts.push(ScriptAttachment {
                script_uri: script_uri.to_string(),
                params,
            });
        }

        let created_id = bp.uuid.to_string();
        doc.entities.push(bp);
        doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), &format!("MCP Spawn {name}"));

        Ok(json!({
            "uuid": created_id,
            "name": name,
            "entity_count": doc.entities.len(),
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_edit_entity(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let target = req_str(args, "target_name")?;
        let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;

        let entity = doc
            .entities
            .iter_mut()
            .find(|e| e.name.eq_ignore_ascii_case(target) || e.uuid.to_string() == target)
            .ok_or_else(|| format!("Entity '{target}' not found in {scene_path}"))?;

        if let Some(new_name) = args.get("new_name").and_then(Value::as_str) {
            entity.name = new_name.to_string();
        }
        if let Some(tag) = args.get("tag").and_then(Value::as_str) {
            entity.tag = Some(tag.to_string());
        }
        if args.get("position").is_some() {
            entity.transform.position = Vec3::from_array(opt_vec3(args, "position", entity.transform.position.to_array()));
        }
        if args.get("scale").is_some() {
            entity.transform.scale = Vec3::from_array(opt_vec3(args, "scale", entity.transform.scale.to_array()));
        }
        if args.get("rotation_deg").is_some() {
            let r = opt_vec3(args, "rotation_deg", [0.0, 0.0, 0.0]);
            entity.transform.rotation = Quat::from_euler(
                EulerRot::XYZ,
                r[0].to_radians(),
                r[1].to_radians(),
                r[2].to_radians(),
            );
        }
        if let Some(mesh) = &mut entity.mesh {
            if let Some(uri) = args.get("mesh_uri").and_then(Value::as_str) {
                mesh.mesh_uri = uri.to_string();
            }
            if let Some(mat) = args.get("material_uri").and_then(Value::as_str) {
                mesh.material_uri = Some(mat.to_string());
            }
            if args.get("base_color").is_some() {
                mesh.base_color = opt_vec4(args, "base_color", mesh.base_color);
            }
            if let Some(m) = args.get("metallic").and_then(Value::as_f64) {
                mesh.metallic = (m as f32).clamp(0.0, 1.0);
            }
            if let Some(r) = args.get("roughness").and_then(Value::as_f64) {
                mesh.roughness = (r as f32).clamp(0.04, 1.0);
            }
        }
        if let Some(script_uri) = args.get("attach_script").and_then(Value::as_str) {
            let mut params = BTreeMap::new();
            if let Some(obj) = args.get("script_params").and_then(Value::as_object) {
                for (k, v) in obj {
                    params.insert(k.clone(), json_val_to_param_string(v));
                }
            }
            if let Some(existing) = entity.scripts.iter_mut().find(|s| s.script_uri == script_uri) {
                for (k, v) in params {
                    existing.params.insert(k, v);
                }
            } else {
                entity.scripts.push(ScriptAttachment {
                    script_uri: script_uri.to_string(),
                    params,
                });
            }
        }

        let updated_name = entity.name.clone();
        doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), &format!("MCP Edit {updated_name}"));

        Ok(json!({
            "updated": updated_name,
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_delete_entities(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let exact_name = args.get("name").and_then(Value::as_str);
        let tag_filter = args.get("tag").and_then(Value::as_str);
        let contains = args.get("name_contains").and_then(Value::as_str);

        if exact_name.is_none() && tag_filter.is_none() && contains.is_none() {
            return Err("Provide at least one filter: `name`, `tag`, or `name_contains`".into());
        }

        let before = doc.entities.len();
        doc.entities.retain(|e| {
            let match_name = exact_name.is_some_and(|n| e.name.eq_ignore_ascii_case(n));
            let match_tag = tag_filter.is_some_and(|t| e.tag.as_deref() == Some(t));
            let match_sub = contains.is_some_and(|s| e.name.to_lowercase().contains(&s.to_lowercase()));
            !(match_name || match_tag || match_sub)
        });
        let removed = before.saturating_sub(doc.entities.len());
        doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), "MCP Delete Entities");

        Ok(json!({
            "removed": removed,
            "remaining_entities": doc.entities.len(),
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_apply_ai_tools(&mut self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let calls_val = args
            .get("tool_calls")
            .ok_or_else(|| "Missing `tool_calls` array".to_string())?;
        let calls: Vec<AiToolCall> = serde_json::from_value(calls_val.clone())
            .map_err(|e| format!("Invalid `tool_calls` JSON: {e}"))?;

        let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let mut terrain = terrain_from_scene(&doc);
        let mut world = LuroWorld::from_scene(&doc);

        let agent = AiSceneAgent::new(AiBudgetMode::ZeroCostLocal);
        let reply = agent.execute_tool_calls(
            &calls,
            &mut world,
            None,
            &mut self.vault,
            &|x, z| terrain.sample_height(x, z),
        );

        for op in &reply.terrain_ops {
            match *op {
                TerrainAiOp::RaiseHill { x, z, radius, strength } => {
                    terrain.sculpt(x, z, radius, strength, TerrainBrush::Raise);
                }
                TerrainAiOp::CarveValley { x, z, radius, strength } => {
                    terrain.sculpt(x, z, radius, strength, TerrainBrush::Lower);
                }
                TerrainAiOp::FlattenAll => {
                    terrain.heights.fill(0.0);
                }
            }
        }
        if world.mode == SceneMode::D3 {
            world.terrain_data = Some(TerrainHeightData {
                grid_size: terrain.grid_size as u32,
                world_size: terrain.world_size,
                heights: terrain.heights.clone(),
                splat_weights: terrain.splat_weights.clone(),
            });
        }

        let updated_doc = world.to_scene_document();
        updated_doc
            .save_to_file(scene_path)
            .map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), "MCP Apply AI Tools");

        Ok(json!({
            "summary": reply.message,
            "actions": reply.actions_taken,
            "terrain_ops_applied": reply.terrain_ops.len(),
            "entity_count": updated_doc.entities.len(),
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_sculpt_or_paint_terrain(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let mut terrain = terrain_from_scene(&doc);

        let ops = args
            .get("ops")
            .and_then(Value::as_array)
            .ok_or_else(|| "Missing `ops` array".to_string())?;

        for op in ops {
            let brush_str = op.get("brush").and_then(Value::as_str).unwrap_or("raise");
            let brush = match brush_str.to_lowercase().as_str() {
                "raise" | "elevar" => TerrainBrush::Raise,
                "lower" | "bajar" => TerrainBrush::Lower,
                "smooth" | "suavizar" => TerrainBrush::Smooth,
                "flatten" | "aplanar" => TerrainBrush::Flatten,
                "paint_grass" | "grass" | "pasto" => TerrainBrush::PaintGrass,
                "paint_dirt" | "dirt" | "camino" => TerrainBrush::PaintDirt,
                "paint_stone" | "stone" | "piedra" => TerrainBrush::PaintStone,
                "paint_snow" | "snow" | "nieve" => TerrainBrush::PaintSnow,
                other => return Err(format!("Unknown terrain brush '{other}'")),
            };
            let x = op.get("x").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let z = op.get("z").and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let radius = op.get("radius").and_then(Value::as_f64).unwrap_or(5.0) as f32;
            let strength = op.get("strength").and_then(Value::as_f64).unwrap_or(0.8) as f32;
            terrain.sculpt(x, z, radius, strength, brush);
        }

        doc.terrain_data = Some(TerrainHeightData {
            grid_size: terrain.grid_size as u32,
            world_size: terrain.world_size,
            heights: terrain.heights,
            splat_weights: terrain.splat_weights,
        });
        doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), "MCP Terrain Sculpt/Paint");

        Ok(json!({
            "ops_applied": ops.len(),
            "grid_size": terrain.grid_size,
            "world_size": terrain.world_size,
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_set_environment(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let mut world = LuroWorld::from_scene(&doc);

        world3d::grade(&mut world, args)?;
        if let Some(hour) = args.get("time_of_day").and_then(Value::as_f64) {
            let tod = (hour as f32).rem_euclid(24.0);
            world.environment.time_of_day = tod;
            apply_day_night_lighting(&mut world, tod);
        }
        if let Some(weather) = args.get("weather").and_then(Value::as_str) {
            world.environment.weather = match weather.to_lowercase().as_str() {
                "rain" | "lluvia" => WeatherKind::Rain,
                "snow" | "nieve" => WeatherKind::Snow,
                "embers" | "brasas" | "volcanic" => WeatherKind::Embers,
                _ => WeatherKind::Clear,
            };
        }
        if let Some(spd) = args.get("cycle_speed").and_then(Value::as_f64) {
            world.environment.cycle_speed = (spd as f32).clamp(0.0, 5.0);
        }
        if args.get("ambient_color").is_some() {
            world.ambient_color = opt_vec4(args, "ambient_color", world.ambient_color);
        }

        let updated = world.to_scene_document();
        updated.save_to_file(scene_path).map_err(|e| e.to_string())?;
        let editor_synced = self.notify_editor_scene_saved(Path::new(scene_path), "MCP Environment");

        Ok(json!({
            "time_of_day": updated.environment.time_of_day,
            "weather": format!("{:?}", updated.environment.weather),
            "cycle_speed": updated.environment.cycle_speed,
            "ambient_color": updated.ambient_color,
            "post_process": updated.post_process,
            "editor_live_synced": editor_synced,
        }))
    }

    fn tool_create_material(&self, args: &Value) -> Result<Value, String> {
        let output_path = req_str(args, "output_path")?;
        let name = req_str(args, "name")?;
        let mat = MaterialDocument {
            name: name.to_string(),
            version: "1.0".into(),
            albedo_texture: args
                .get("albedo_texture")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            base_color: opt_vec4(args, "base_color", [0.85, 0.85, 0.9, 1.0]),
            metallic: args.get("metallic").and_then(Value::as_f64).unwrap_or(0.2) as f32,
            roughness: args.get("roughness").and_then(Value::as_f64).unwrap_or(0.45) as f32,
            emissive_color: opt_vec3(args, "emissive_color", [0.0, 0.0, 0.0]),
            emissive_strength: args
                .get("emissive_strength")
                .and_then(Value::as_f64)
                .unwrap_or(0.0) as f32,
            cast_shadows: args
                .get("cast_shadows")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        };
        mat.save_to_file(output_path).map_err(|e| e.to_string())?;

        let mut applied_to = 0usize;
        if let (Some(scene_path), Some(target)) = (
            args.get("apply_to_scene").and_then(Value::as_str),
            args.get("apply_to_entity").and_then(Value::as_str),
        ) {
            let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
            for e in &mut doc.entities {
                if e.name.eq_ignore_ascii_case(target) {
                    if let Some(mesh) = &mut e.mesh {
                        mat.apply_to_mesh(mesh, mat.albedo_texture.clone().or_else(|| mesh.material_uri.clone()));
                        applied_to += 1;
                    }
                }
            }
            if applied_to > 0 {
                doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
                self.notify_editor_scene_saved(Path::new(scene_path), &format!("MCP Material {name}"));
            }
        }

        Ok(json!({
            "material_path": output_path,
            "name": mat.name,
            "applied_to_entities": applied_to,
        }))
    }

    fn tool_create_blueprint(&self, args: &Value) -> Result<Value, String> {
        let output_dir = req_str(args, "output_dir")?;
        let preset = args
            .get("preset")
            .and_then(Value::as_str)
            .unwrap_or("orbital_patrol");
        let mut graph = match preset.to_lowercase().as_str() {
            "jump_booster" => BehaviorGraph::preset_jump_booster(),
            "turret_spawner" => BehaviorGraph::preset_turret_spawner(),
            "rainbow_crystal" => BehaviorGraph::preset_rainbow_crystal(),
            _ => BehaviorGraph::preset_orbital_patrol(),
        };
        if let Some(custom_name) = args.get("name").and_then(Value::as_str) {
            graph.name = custom_name.to_string();
        }

        let luau_code = graph.compile_to_luau();
        let host = ScriptHost::new(SandboxPolicy::default());
        host.validate_luau_source(&luau_code)
            .map_err(|e| format!("Blueprint Luau validation failed: {e}"))?;

        let dir = PathBuf::from(output_dir);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bp_path = dir.join(format!("{}.lblueprint", graph.name));
        let luau_path = dir.join(format!("{}.luau", graph.name));
        graph.save_to_file(&bp_path).map_err(|e| e.to_string())?;
        std::fs::write(&luau_path, &luau_code).map_err(|e| e.to_string())?;

        let mut attached = false;
        if let (Some(scene_path), Some(target)) = (
            args.get("attach_to_scene").and_then(Value::as_str),
            args.get("attach_to_entity").and_then(Value::as_str),
        ) {
            let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
            let script_uri = luau_path.to_string_lossy().replace('\\', "/");
            if let Some(e) = doc.entities.iter_mut().find(|e| e.name.eq_ignore_ascii_case(target)) {
                e.scripts.push(ScriptAttachment {
                    script_uri,
                    params: BTreeMap::new(),
                });
                doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
                self.notify_editor_scene_saved(Path::new(scene_path), &format!("MCP Blueprint {}", graph.name));
                attached = true;
            }
        }

        Ok(json!({
            "blueprint_path": bp_path.to_string_lossy(),
            "luau_path": luau_path.to_string_lossy(),
            "validated": true,
            "attached": attached,
            "luau_preview": luau_code,
        }))
    }

    fn tool_write_luau_script(&self, args: &Value) -> Result<Value, String> {
        let script_path = req_str(args, "script_path")?;
        let source = req_str(args, "source")?;
        let host = ScriptHost::new(SandboxPolicy::default());
        host.validate_luau_source(source)
            .map_err(|e| format!("Luau sandbox/strict validation failed: {e}"))?;

        let p = PathBuf::from(script_path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        std::fs::write(&p, source).map_err(|e| e.to_string())?;

        let mut attached = false;
        if let (Some(scene_path), Some(target)) = (
            args.get("attach_to_scene").and_then(Value::as_str),
            args.get("attach_to_entity").and_then(Value::as_str),
        ) {
            let mut doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
            let uri = script_path.replace('\\', "/");
            if let Some(e) = doc.entities.iter_mut().find(|e| e.name.eq_ignore_ascii_case(target)) {
                let mut params = BTreeMap::new();
                if let Some(obj) = args.get("params").and_then(Value::as_object) {
                    for (k, v) in obj {
                        params.insert(k.clone(), json_val_to_param_string(v));
                    }
                }
                e.scripts.push(ScriptAttachment { script_uri: uri, params });
                doc.save_to_file(scene_path).map_err(|e| e.to_string())?;
                self.notify_editor_scene_saved(Path::new(scene_path), "MCP Attach Luau Script");
                attached = true;
            }
        }

        Ok(json!({
            "script_path": script_path,
            "validated": true,
            "attached": attached,
        }))
    }

    fn tool_validate_wgsl(&self, args: &Value) -> Result<Value, String> {
        let source = if let Some(preset) = args.get("preset").and_then(Value::as_str) {
            let graph = match preset.to_lowercase().as_str() {
                "hologram" | "scifi" => ShaderGraph::preset_hologram(),
                "crystal" | "magic" => ShaderGraph::preset_emerald_crystal(),
                _ => ShaderGraph::preset_lava(),
            };
            graph.compile_live_scene_wgsl()
        } else {
            req_str(args, "wgsl_source")?.to_string()
        };

        let report = validate_wgsl_with_naga(&source)?;
        Ok(json!({
            "valid": true,
            "naga_report": report,
            "wgsl_bytes": source.len(),
        }))
    }

    fn tool_search_vault_and_stdlib(&self, args: &Value) -> Result<Value, String> {
        let query = req_str(args, "query")?;
        let vault_hits: Vec<Value> = self
            .vault
            .search(&VaultQuery::from_text(query))
            .into_iter()
            .take(8)
            .map(|m| {
                json!({
                    "id": m.manifest.id,
                    "kind": format!("{:?}", m.manifest.kind),
                    "score": m.score,
                    "summary": m.manifest.summary,
                    "tags": m.manifest.tags,
                })
            })
            .collect();
        let q_low = query.to_lowercase();
        let stdlib_hits: Vec<Value> = builtin_capabilities()
            .into_iter()
            .filter(|c| {
                q_low.is_empty()
                    || c.id.to_lowercase().contains(&q_low)
                    || c.summary.to_lowercase().contains(&q_low)
                    || c.tags.iter().any(|t| t.to_lowercase().contains(&q_low))
            })
            .take(8)
            .map(|c| {
                json!({
                    "id": c.id,
                    "mode": format!("{:?}", c.mode),
                    "summary": c.summary,
                    "parameters": c.parameters.keys().collect::<Vec<_>>(),
                })
            })
            .collect();

        Ok(json!({
            "query": query,
            "vault_matches": vault_hits,
            "library_3d": studio::search(query),
            "stdlib_matches": stdlib_hits,
        }))
    }

    fn tool_render_screenshot(&self, args: &Value) -> Value {
        let res = (|| -> Result<(Vec<u8>, Option<String>, u32, u32), String> {
            let scene_path = req_str(args, "scene_path")?;
            let width = args.get("width").and_then(Value::as_u64).unwrap_or(640) as u32;
            let height = args.get("height").and_then(Value::as_u64).unwrap_or(360) as u32;
            let view_preset = args.get("view").and_then(Value::as_str).unwrap_or("isometric");

            let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
            let world = LuroWorld::from_scene(&doc);
            let terrain = (doc.mode == SceneMode::D3).then(|| terrain_from_scene(&doc));

            let mut cam = match doc.mode {
                SceneMode::D2 => ViewportCamera::default_2d(),
                SceneMode::D3 => ViewportCamera::default(),
            };
            if doc.mode == SceneMode::D3 {
                match view_preset.to_lowercase().as_str() {
                    "top" => {
                        cam.position = Vec3::new(0.0, 26.0, 0.1);
                        cam.target = Vec3::ZERO;
                    }
                    "front" => {
                        cam.position = Vec3::new(0.0, 6.5, 16.0);
                        cam.target = Vec3::new(0.0, 1.5, 0.0);
                    }
                    "player" => cam = world3d::player_camera(&world),
                    _ => {
                        cam.position = Vec3::new(14.0, 11.5, 15.5);
                        cam.target = Vec3::new(0.0, 1.2, -1.0);
                    }
                }
            }
            if args.get("camera_pos").is_some() {
                cam.position = Vec3::from_array(opt_vec3(args, "camera_pos", cam.position.to_array()));
            }
            if args.get("camera_target").is_some() {
                cam.target = Vec3::from_array(opt_vec3(args, "camera_target", cam.target.to_array()));
            }

            let png = render_world_to_png_bytes(&world, terrain.as_ref(), &cam, width, height)
                .map_err(|e| e.to_string())?;
            let saved_path = if let Some(out) = args.get("output_png").and_then(Value::as_str) {
                let p = PathBuf::from(out);
                if let Some(parent) = p.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                }
                std::fs::write(&p, &png).map_err(|e| e.to_string())?;
                Some(p.to_string_lossy().to_string())
            } else {
                None
            };
            Ok((png, saved_path, width, height))
        })();

        match res {
            Ok((png, saved_path, w, h)) => {
                let b64 = encode_base64(&png);
                let meta = json!({
                    "width": w,
                    "height": h,
                    "png_bytes": png.len(),
                    "saved_path": saved_path,
                });
                json!({
                    "content": [
                        { "type": "text", "text": serde_json::to_string_pretty(&meta).unwrap_or_default() },
                        { "type": "image", "data": b64, "mimeType": "image/png" }
                    ],
                    "isError": false
                })
            }
            Err(e) => json!({
                "content": [{ "type": "text", "text": e }],
                "isError": true
            }),
        }
    }

    fn tool_generate_2d_sprite(&self, args: &Value) -> Result<Value, String> {
        let kind = req_str(args, "kind")?;
        let output_path = req_str(args, "output_path")?;
        let (w, h) = sprites2d::generate_sprite_png(kind, Path::new(output_path))?;
        Ok(json!({
            "kind": kind,
            "output_path": output_path,
            "width": w,
            "height": h,
        }))
    }

    fn tool_run_qa_and_smoke(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let frames = args.get("frames").and_then(Value::as_u64).unwrap_or(60) as u32;
        let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let world = LuroWorld::from_scene(&doc);
        let qa = run_qa_audit(&world);

        let mut rt = LuroRuntime::from_scene(&doc, 60);
        let stats = rt
            .run_headless_smoke_test(frames)
            .map_err(|e| format!("Smoke test failed: {e}"))?;

        Ok(json!({
            "scene": doc.name,
            "qa_grade": qa.grade,
            "qa_score": qa.score,
            "mobile_ready": qa.mobile_ready,
            "strengths": qa.strengths,
            "issues": qa.issues.iter().map(|i| json!({ "severity": i.severity, "message": i.message })).collect::<Vec<_>>(),
            "smoke_passed": true,
            "smoke_frames": frames,
            "rendered_entities": stats.rendered_entities,
            "draw_calls": stats.draw_calls,
        }))
    }

    fn tool_export_game(&self, args: &Value) -> Result<Value, String> {
        let scene_path = req_str(args, "scene_path")?;
        let target_str = args
            .get("target")
            .and_then(Value::as_str)
            .unwrap_or("steam-windows");
        let out_dir = args.get("output_dir").and_then(Value::as_str).unwrap_or("dist");

        let target = ExportTarget::from_cli_name(target_str)
            .ok_or_else(|| format!("Unknown export target '{target_str}' (use steam-windows|steam-linux|steam-macos|android|ios|web)"))?;
        let doc = SceneDocument::load_from_file(scene_path).map_err(|e| e.to_string())?;
        let project_root = Path::new(scene_path)
            .parent()
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty());

        let report = cook_and_export(&doc, target, out_dir, project_root)
            .map_err(|e| format!("Export failed: {e}"))?;

        Ok(json!({
            "target": report.target.display_name(),
            "output_dir": report.output_dir.to_string_lossy(),
            "lpak_bytes": report.lpak_bytes,
            "chunks_packed": report.chunks_packed,
            "prefabs_packed": report.prefabs_packed,
            "scripts_validated": report.scripts_validated,
            "sha256": report.bundle_sha256,
            "budget_passed": report.budget_warnings.is_empty(),
            "budget_warnings": report.budget_warnings,
            "generated_files": report.generated_files,
        }))
    }
}

// ============================================================================
// Helper Utilities & MCP Schemas
// ============================================================================

fn terrain_from_scene(doc: &SceneDocument) -> EditableTerrain {
    EditableTerrain::from_data(doc.terrain_data.as_ref(), 64)
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing required string argument `{key}`"))
}

fn opt_vec3(args: &Value, key: &str, default: [f32; 3]) -> [f32; 3] {
    args.get(key)
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(default[0] as f64) as f32,
                a[1].as_f64().unwrap_or(default[1] as f64) as f32,
                a[2].as_f64().unwrap_or(default[2] as f64) as f32,
            ]
        })
        .unwrap_or(default)
}

fn opt_vec4(args: &Value, key: &str, default: [f32; 4]) -> [f32; 4] {
    args.get(key)
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(default[0] as f64) as f32,
                a[1].as_f64().unwrap_or(default[1] as f64) as f32,
                a[2].as_f64().unwrap_or(default[2] as f64) as f32,
                a.get(3).and_then(Value::as_f64).unwrap_or(default[3] as f64) as f32,
            ]
        })
        .unwrap_or(default)
}

fn json_val_to_param_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": "luro://stdlib/capabilities",
            "name": "Luro Stdlib Capabilities",
            "description": "All built-in zero-token gameplay scripts (movement, combat, boss AI, NPC shop, portals, platforms, jump pads)",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "luro://vault/catalog",
            "name": "Luro Vault Asset Catalog",
            "description": "Reusable local-first asset & script packages indexed in Luro Vault",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "luro://templates/list",
            "name": "Playable Game Templates",
            "description": "Built-in starter game templates available for luro_new_project",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "luro://studio/guide",
            "name": "Luro studio quick start",
            "description": "Direct, score, preview and export a film in landscape and portrait, with or without shell access.",
            "mimeType": "text/markdown"
        }),
        json!({
            "uri": "luro://studio/shot",
            "name": "Editable six-second shot",
            "description": "JSON recipe for HeroPlayer and Yoru in a copy of the sanctuary duel. See luro://studio/guide.",
            "mimeType": "application/json"
        }),
        json!({
            "uri": "luro://editor/status",
            "name": "Live Luro Editor Status",
            "description": "Checks whether luro-editor Live-Link bridge (127.0.0.1:7799) is online",
            "mimeType": "application/json"
        }),
    ]
}

pub fn tool_definitions() -> Vec<Value> {
    let mut tools = world3d::definitions();
    tools.extend(models::definitions());
    tools.extend(animation::definitions());
    tools.extend(studio::definitions());
    assets::extend(&mut tools);
    production::extend(&mut tools);
    tools.push(json!({
        "name":"luro_review_3d",
        "description":"Read-only review of a .lscene or .lpak. Returns three real images (player, overview, map), structural QA and broken GLB references. Preview a look or post_process override without changing files.",
        "inputSchema":{"type":"object","required":["scene_path"],"properties":{
            "scene_path":{"type":"string"},"look":{"type":"string","enum":["cinematic","golden","noir","neon","fantasy"]},
            "post_process":world3d::grade_schema()
        }}
    }));
    tools.extend([
        json!({
            "name": "luro_new_project",
            "description": "Creates a new Luro Engine game project with luro.toml, starter playable scenes/main.lscene, and asset folders.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project_dir": { "type": "string", "description": "Target directory path for the new game project" },
                    "name": { "type": "string", "description": "Game title" },
                    "template": { "type": "string", "enum": ["adventure_3d", "fps_neon_3d", "boss_citadel_3d", "platformer_2d", "topdown_dungeon_2d", "blank_3d", "blank_2d"] },
                    "seed": { "type": "integer" }
                },
                "required": ["project_dir", "name"]
            }
        }),
        json!({
            "name": "luro_inspect_scene",
            "description": "Reads a .lscene file and returns structured JSON listing all entities, transforms, meshes, scripts, lighting, weather, terrain, and UI.",
            "inputSchema": {
                "type": "object",
                "properties": { "scene_path": { "type": "string" } },
                "required": ["scene_path"]
            }
        }),
        json!({
            "name": "luro_spawn_entity",
            "description": "Spawns a 3D or 2D entity into a .lscene with mesh/sprite, PBR material, physics collider, light, GPU particles, and gameplay script.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "name": { "type": "string" },
                    "tag": { "type": "string", "description": "e.g. Player, Enemy, Collectible, Destructible, NPC, Portal" },
                    "position": { "type": "array", "items": { "type": "number" } },
                    "rotation_deg": { "type": "array", "items": { "type": "number" } },
                    "scale": { "type": "array", "items": { "type": "number" } },
                    "mesh_uri": { "type": "string", "description": "builtin://hero|pine_tree|rock|house|tower|ruin_arch|crystal|chest|crate_wood|sentinel|halo_gate|spire|summit|basalt|meadow|desert_palm|cube|sphere|capsule|water or path to .glb" },
                    "sprite_texture": { "type": "string", "description": "2D PNG texture path for SpriteComponent" },
                    "sorting_layer": { "type": "integer", "description": "2D back-to-front draw order (lower draws behind)" },
                    "sheet_cols": { "type": "integer" },
                    "sheet_rows": { "type": "integer" },
                    "anim_fps": { "type": "number" },
                    "material_uri": { "type": "string" },
                    "base_color": { "type": "array", "items": { "type": "number" } },
                    "metallic": { "type": "number" },
                    "roughness": { "type": "number" },
                    "rigid_body": { "type": "string", "enum": ["static", "dynamic", "kinematic"] },
                    "light_kind": { "type": "string", "enum": ["point", "spot", "directional"] },
                    "light_color": { "type": "array", "items": { "type": "number" } },
                    "light_intensity": { "type": "number" },
                    "particles": { "type": "string", "enum": ["fire", "magic", "sparks", "smoke", "rain"] },
                    "script_uri": { "type": "string" },
                    "script_params": { "type": "object" }
                },
                "required": ["scene_path", "name"]
            }
        }),
        json!({
            "name": "luro_edit_entity",
            "description": "Edits an existing entity in a .lscene by name or UUID (transform, PBR color/metallic/roughness, tag, or attaching/updating scripts).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "target_name": { "type": "string" },
                    "new_name": { "type": "string" },
                    "tag": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" } },
                    "rotation_deg": { "type": "array", "items": { "type": "number" } },
                    "scale": { "type": "array", "items": { "type": "number" } },
                    "mesh_uri": { "type": "string" },
                    "material_uri": { "type": "string" },
                    "base_color": { "type": "array", "items": { "type": "number" } },
                    "metallic": { "type": "number" },
                    "roughness": { "type": "number" },
                    "attach_script": { "type": "string" },
                    "script_params": { "type": "object" }
                },
                "required": ["scene_path", "target_name"]
            }
        }),
        json!({
            "name": "luro_delete_entities",
            "description": "Removes entities from a .lscene matching exact name, tag, or name_contains substring.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "name": { "type": "string" },
                    "tag": { "type": "string" },
                    "name_contains": { "type": "string" }
                },
                "required": ["scene_path"]
            }
        }),
        json!({
            "name": "luro_apply_ai_tools",
            "description": "Executes a batch of Luro AiToolCall operations (dress_biome, sculpt_terrain, set_atmosphere, spawn_water, spawn_light, tune_player, spawn_entity, attach_script, delete_entities) deterministically.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "tool_calls": { "type": "array", "items": { "type": "object" } }
                },
                "required": ["scene_path", "tool_calls"]
            }
        }),
        json!({
            "name": "luro_sculpt_or_paint_terrain",
            "description": "Applies terrain sculpting (raise/lower/smooth/flatten) or 4-layer splatmap painting (paint_grass/paint_dirt/paint_stone/paint_snow) and persists TerrainHeightData in .lscene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "ops": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "brush": { "type": "string", "enum": ["raise", "lower", "smooth", "flatten", "paint_grass", "paint_dirt", "paint_stone", "paint_snow"] },
                                "x": { "type": "number" },
                                "z": { "type": "number" },
                                "radius": { "type": "number" },
                                "strength": { "type": "number" }
                            },
                            "required": ["brush", "x", "z"]
                        }
                    }
                },
                "required": ["scene_path", "ops"]
            }
        }),
        json!({
            "name": "luro_set_environment",
            "description": "Configures time of day (0-24h), live GPU weather (clear/rain/snow/embers), day-night cycle speed, and ambient lighting.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "look": {"type":"string","enum":["cinematic","golden","noir","neon","fantasy"]},
                    "post_process":world3d::grade_schema(),
                    "time_of_day": { "type": "number" },
                    "weather": { "type": "string", "enum": ["clear", "rain", "snow", "embers"] },
                    "cycle_speed": { "type": "number" },
                    "ambient_color": { "type": "array", "items": { "type": "number" } }
                },
                "required": ["scene_path"]
            }
        }),
        json!({
            "name": "luro_create_material",
            "description": "Creates a reusable .lmat GGX PBR material file and optionally applies it to an entity in a .lscene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "output_path": { "type": "string" },
                    "name": { "type": "string" },
                    "base_color": { "type": "array", "items": { "type": "number" } },
                    "metallic": { "type": "number" },
                    "roughness": { "type": "number" },
                    "albedo_texture": { "type": "string" },
                    "emissive_color": { "type": "array", "items": { "type": "number" } },
                    "emissive_strength": { "type": "number" },
                    "apply_to_scene": { "type": "string" },
                    "apply_to_entity": { "type": "string" }
                },
                "required": ["output_path", "name"]
            }
        }),
        json!({
            "name": "luro_create_blueprint",
            "description": "Creates a visual .lblueprint Behavior Graph, compiles it to validated --!strict Luau, and optionally attaches it to an entity.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "output_dir": { "type": "string" },
                    "name": { "type": "string" },
                    "preset": { "type": "string", "enum": ["orbital_patrol", "jump_booster", "turret_spawner", "rainbow_crystal"] },
                    "attach_to_scene": { "type": "string" },
                    "attach_to_entity": { "type": "string" }
                },
                "required": ["output_dir"]
            }
        }),
        json!({
            "name": "luro_write_luau_script",
            "description": "Validates a --!strict sandboxed Luau script, writes it to disk, and optionally attaches it to an entity in a .lscene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "script_path": { "type": "string" },
                    "source": { "type": "string" },
                    "attach_to_scene": { "type": "string" },
                    "attach_to_entity": { "type": "string" },
                    "params": { "type": "object" }
                },
                "required": ["script_path", "source"]
            }
        }),
        json!({
            "name": "luro_validate_wgsl",
            "description": "Validates custom WGSL or a built-in ShaderGraph preset (lava/hologram/crystal) using naga.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "preset": { "type": "string", "enum": ["lava", "hologram", "crystal"] },
                    "wgsl_source": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "luro_search_vault_and_stdlib",
            "description": "Searches Luro Vault v2 and built-in luro-stdlib mechanics so agents reuse verified behaviors for 0 extra code.",
            "inputSchema": {
                "type": "object",
                "properties": { "query": { "type": "string" } },
                "required": ["query"]
            }
        }),
        json!({
            "name": "luro_render_screenshot",
            "description": "Renders a .lscene on real GPU (wgpu GGX PBR + CSM + Skybox + Terrain) to PNG and returns an MCP image block so the AI can visually inspect the level.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "output_png": { "type": "string", "description": "Optional path to also save the rendered PNG file" },
                    "view": { "type": "string", "enum": ["isometric", "front", "top", "player"] },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "camera_pos": { "type": "array", "items": { "type": "number" } },
                    "camera_target": { "type": "array", "items": { "type": "number" } }
                },
                "required": ["scene_path"]
            }
        }),
        json!({
            "name": "luro_generate_2d_sprite",
            "description": "Synthesizes a crisp cartoon 2D RGBA PNG sprite or backdrop (prehistoric_bg, flintstone_cart, stone_wheel, cannon_barrel, dino_egg, bomb, bird_sheet, cloud).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["prehistoric_bg", "flintstone_cart", "stone_wheel", "cannon_barrel", "dino_egg", "bomb", "bird_sheet", "cloud"] },
                    "output_path": { "type": "string" }
                },
                "required": ["kind", "output_path"]
            }
        }),
        json!({
            "name": "luro_run_qa_and_smoke",
            "description": "Runs AI QA Playtester audit + deterministic headless simulation smoke test on a .lscene to guarantee playability and performance.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "frames": { "type": "integer" }
                },
                "required": ["scene_path"]
            }
        }),
        json!({
            "name": "luro_export_game",
            "description": "Cooks a .lpak v2 bundle and generates a commercial export build (steam-windows, steam-linux, steam-macos, android, ios, web) with budget audit and SHA-256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string" },
                    "target": { "type": "string", "enum": ["steam-windows", "steam-linux", "steam-macos", "android", "ios", "web"] },
                    "output_dir": { "type": "string" }
                },
                "required": ["scene_path", "target"]
            }
        }),
    ]);
    tools.extend(rules_ui_tools::rules_ui_tool_definitions());
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_lists_all_34_tools_and_6_resources() {
        let mut srv = McpServer::new();
        let init_resp: Value = serde_json::from_str(
            &srv.handle_json_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "luro-mcp");

        let tools_resp: Value = serde_json::from_str(
            &srv.handle_json_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(tools_resp["result"]["tools"].as_array().unwrap().len(), 34);

        let res_resp: Value = serde_json::from_str(
            &srv.handle_json_line(r#"{"jsonrpc":"2.0","id":3,"method":"resources/list"}"#)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(res_resp["result"]["resources"].as_array().unwrap().len(), 6);

        let cap_resp: Value = serde_json::from_str(
            &srv.handle_json_line(
                r#"{"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri":"luro://stdlib/capabilities"}}"#,
            )
            .unwrap(),
        )
        .unwrap();
        assert!(cap_resp["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("luro.movement.tps_3d"));
    }

    #[test]
    fn studio_resources_match_the_editable_scene_and_tool_contracts() {
        let server = McpServer::new();
        let read = |uri: &str| {
            let response = server.read_resource(uri).unwrap();
            let item = &response["contents"][0];
            let defs = resource_definitions();
            let advertised = defs.iter().find(|v| v["uri"] == uri).unwrap();
            assert_eq!(item["mimeType"], advertised["mimeType"]);
            item["text"].as_str().unwrap().to_owned()
        };
        let guide = read("luro://studio/guide");
        assert!(guide.contains("luro://studio/shot"));
        let recipe: Value = serde_json::from_str(&read("luro://studio/shot")).unwrap();
        let mut args = recipe["direction"].clone();
        args["scene_path"] = json!(Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/world3d/sanctuary/scenes/duel.lscene"));
        args["preview"] = json!(true);
        args["format"] = recipe["export"]["format"].clone();
        args["framing"] = recipe["export"]["framing"].clone();
        let response = server.direct(&args).unwrap();
        let info: Value = serde_json::from_str(response["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(info["saved"], false);
        assert_eq!(info["sizes"], json!([[640,360], [360,640]]));
        let mut track: luro_core::CinematicTrack = serde_json::from_value(info["track"].clone()).unwrap();
        track.score = serde_json::from_value(recipe["score"].clone()).unwrap();
        track.check_takes().unwrap();
        assert_eq!(track.duration(), 6.0);
        let times = recipe["times"].as_array().unwrap();
        assert!((1..=6).contains(&times.len()));
        for time in times {
            assert!((0.0..=6.0).contains(&time.as_f64().unwrap()));
        }
    }

    #[test]
    fn mcp_builds_tests_screenshots_and_exports_full_game_from_scratch() {
        let mut srv = McpServer::new();
        let tmp = std::env::temp_dir().join(format!("luro_mcp_e2e_{}", uuid::Uuid::new_v4()));
        let scene_path = tmp.join("scenes/main.lscene");
        let scene_str = scene_path.to_string_lossy().to_string();

        // 1. Create project via MCP
        let r1 = srv.call_tool(
            "luro_new_project",
            &json!({
                "project_dir": tmp.to_string_lossy(),
                "name": "McpQuest",
                "template": "adventure_3d"
            }),
        );
        assert_eq!(r1["isError"], false, "new_project failed: {r1}");

        // 2. Sculpt hill + paint dirt path
        let r2 = srv.call_tool(
            "luro_sculpt_or_paint_terrain",
            &json!({
                "scene_path": scene_str,
                "ops": [
                    { "brush": "raise", "x": 8.0, "z": -6.0, "radius": 5.0, "strength": 2.2 },
                    { "brush": "paint_dirt", "x": 0.0, "z": 0.0, "radius": 3.5, "strength": 0.6 }
                ]
            }),
        );
        assert_eq!(r2["isError"], false, "terrain failed: {r2}");

        // 3. Spawn custom fire brazier & set sunset + embers weather
        let r3 = srv.call_tool(
            "luro_spawn_entity",
            &json!({
                "scene_path": scene_str,
                "name": "SacredBrazier",
                "mesh_uri": "builtin://tower",
                "position": [5.0, 0.0, -5.0],
                "particles": "fire",
                "light_kind": "point",
                "light_color": [1.0, 0.55, 0.15],
                "light_intensity": 4.2
            }),
        );
        assert_eq!(r3["isError"], false, "spawn failed: {r3}");

        let r4 = srv.call_tool(
            "luro_set_environment",
            &json!({
                "scene_path": scene_str,
                "time_of_day": 18.4,
                "weather": "embers",
                "cycle_speed": 0.25
            }),
        );
        assert_eq!(r4["isError"], false, "env failed: {r4}");

        // 4. Create reusable .lmat + compiled .lblueprint
        let r5 = srv.call_tool(
            "luro_create_material",
            &json!({
                "output_path": tmp.join("assets/materials/GoldRelic.lmat").to_string_lossy(),
                "name": "GoldRelic",
                "base_color": [1.0, 0.82, 0.22, 1.0],
                "metallic": 0.95,
                "roughness": 0.16,
                "apply_to_scene": scene_str,
                "apply_to_entity": "SacredBrazier"
            }),
        );
        assert_eq!(r5["isError"], false, "material failed: {r5}");

        let r6 = srv.call_tool(
            "luro_create_blueprint",
            &json!({
                "output_dir": tmp.join("blueprints").to_string_lossy(),
                "name": "AuraOrbiter",
                "preset": "rainbow_crystal",
                "attach_to_scene": scene_str,
                "attach_to_entity": "SacredBrazier"
            }),
        );
        assert_eq!(r6["isError"], false, "blueprint failed: {r6}");

        // 5. Render real GPU offscreen PNG screenshot!
        let shot_path = tmp.join("preview.png");
        let r7 = srv.call_tool(
            "luro_render_screenshot",
            &json!({
                "scene_path": scene_str,
                "output_png": shot_path.to_string_lossy(),
                "view": "isometric",
                "width": 256,
                "height": 144
            }),
        );
        if r7["isError"] == false {
            assert_eq!(r7["content"][1]["type"], "image");
            assert_eq!(r7["content"][1]["mimeType"], "image/png");
            assert!(shot_path.exists());
        }

        // 6. Run QA Audit + 60-frame headless Smoke Test
        let r8 = srv.call_tool(
            "luro_run_qa_and_smoke",
            &json!({ "scene_path": scene_str, "frames": 60 }),
        );
        assert_eq!(r8["isError"], false, "qa+smoke failed: {r8}");
        assert!(r8["content"][0]["text"].as_str().unwrap().contains("\"smoke_passed\": true"));

        // 7. Export ready-to-ship WebGPU itch.io build!
        let r9 = srv.call_tool(
            "luro_export_game",
            &json!({
                "scene_path": scene_str,
                "target": "web",
                "output_dir": tmp.join("dist").to_string_lossy()
            }),
        );
        assert_eq!(r9["isError"], false, "export failed: {r9}");
        assert!(tmp.join("dist/web-wasm/index.html").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mcp_rules_and_ui_workflow_defines_validates_simulates_and_replays() {
        let mut srv = McpServer::new();
        let tmp = std::env::temp_dir().join(format!("luro_mcp_rules_{}", uuid::Uuid::new_v4()));
        let catalog_path = tmp.join("rules/catalog.json");
        let replay_path = tmp.join("replays/sample_match.json");
        let screen_path = tmp.join("ui/deck_builder.json");
        let i18n_path = tmp.join("ui/i18n.json");

        // 1. Define 2 Sovereigns & core cards across two factions via luro_rules_define_card
        let def_specs = vec![
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "sovereign": {
                    "id": "sov_solaris",
                    "name_key": "sov.solaris.name",
                    "faction": "Celestial",
                    "power_cost": 2,
                    "power_target": "OwnSovereign",
                    "power_op": { "Heal": { "amount": 2 } }
                },
                "id": "cel_paladin",
                "faction": "Celestial",
                "card_type": "Creature",
                "rarity": "Common",
                "cost": 2,
                "attack": 2,
                "health": 3,
                "keywords": ["Guard"]
            }),
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "id": "cel_vanguard",
                "faction": "Celestial",
                "card_type": "Creature",
                "rarity": "Common",
                "cost": 1,
                "attack": 2,
                "health": 1,
                "keywords": ["Shield"]
            }),
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "id": "cel_seraph",
                "faction": "Celestial",
                "card_type": "Creature",
                "rarity": "Rare",
                "cost": 4,
                "attack": 4,
                "health": 4,
                "keywords": ["Assault"]
            }),
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "sovereign": {
                    "id": "sov_malachar",
                    "name_key": "sov.malachar.name",
                    "faction": "Legion",
                    "power_cost": 2,
                    "power_target": "EnemySovereign",
                    "power_op": { "DealDamage": { "amount": 1, "pierce_armor": false } }
                },
                "id": "leg_ghoul",
                "faction": "Legion",
                "card_type": "Creature",
                "rarity": "Common",
                "cost": 1,
                "attack": 2,
                "health": 1,
                "keywords": ["Charge"]
            }),
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "id": "leg_reaper",
                "faction": "Legion",
                "card_type": "Creature",
                "rarity": "Common",
                "cost": 3,
                "attack": 3,
                "health": 3,
                "keywords": ["Drain"]
            }),
            json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "id": "leg_colossus",
                "faction": "Legion",
                "card_type": "Creature",
                "rarity": "Epic",
                "cost": 5,
                "attack": 5,
                "health": 5
            }),
        ];
        for spec in def_specs {
            let r = srv.call_tool("luro_rules_define_card", &spec);
            assert_eq!(r["isError"], false, "define_card failed: {r}");
        }

        // 2. Validate catalog
        let val = srv.call_tool(
            "luro_rules_validate_catalog",
            &json!({ "catalog_path": catalog_path.to_string_lossy() }),
        );
        assert_eq!(val["isError"], false, "validate_catalog failed: {val}");
        let val_json: Value = serde_json::from_str(val["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(val_json["valid"], true);
        assert_eq!(val_json["stats"]["total_cards"], 6);
        assert_eq!(val_json["stats"]["total_sovereigns"], 2);

        // 3. Run parallel balance simulation & save sample replay
        let sim = srv.call_tool(
            "luro_rules_simulate_matches",
            &json!({
                "catalog_path": catalog_path.to_string_lossy(),
                "difficulty": "standard",
                "matches_per_pair": 6,
                "seed": 777,
                "save_sample_replay": replay_path.to_string_lossy()
            }),
        );
        assert_eq!(sim["isError"], false, "simulate_matches failed: {sim}");
        assert!(replay_path.exists());

        // 4. Inspect replay + verify bit-for-bit determinism + snapshot at command 4
        let rep = srv.call_tool(
            "luro_rules_inspect_replay",
            &json!({
                "replay_path": replay_path.to_string_lossy(),
                "catalog_path": catalog_path.to_string_lossy(),
                "verify_determinism": true,
                "inspect_at_command": 4,
                "step_start": 0,
                "step_count": 10
            }),
        );
        assert_eq!(rep["isError"], false, "inspect_replay failed: {rep}");
        let rep_json: Value = serde_json::from_str(rep["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(rep_json["determinism_verified"], true);
        assert!(rep_json["state_snapshot"]["players"].as_array().unwrap().len() == 2);

        // 5. Generate declarative UI screen + i18n catalog via luro_ui_generate_screen
        let ui_res = srv.call_tool(
            "luro_ui_generate_screen",
            &json!({
                "output_path": screen_path.to_string_lossy(),
                "preset": "deck_builder",
                "i18n_output_path": i18n_path.to_string_lossy()
            }),
        );
        assert_eq!(ui_res["isError"], false, "ui_generate_screen failed: {ui_res}");
        assert!(screen_path.exists());
        assert!(i18n_path.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
