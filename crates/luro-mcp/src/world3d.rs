use super::*;
use luro_ai::world3d::{Gameplay, Style, World3d};
use luro_core::Tag;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    prompt: String,
    name: Option<String>,
    style: Option<Style>,
    gameplay: Option<Gameplay>,
    seed: Option<u32>,
    project_dir: Option<PathBuf>,
    character: Option<String>,
}

fn generate(args: &Value) -> Result<(Request, World3d, SceneDocument), String> {
    let mut req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    if req.prompt.trim().is_empty() || req.name.as_ref().is_some_and(|n| n.trim().is_empty()) {
        return Err("Provide a non-empty 3D prompt and title".into());
    }
    let mut plan = World3d::from_prompt(&req.prompt);
    if let Some(style) = req.style {
        plan.style = style;
    }
    if let Some(mode) = req.gameplay {
        plan.gameplay = mode;
    }
    if let Some(seed) = req.seed {
        plan.seed = seed;
    }
    let mut doc = plan.build(req.name.as_deref().unwrap_or(plan.style.label()));
    if plan.gameplay == Gameplay::Adventure && req.character.is_none() {
        req.character = Some("kaze".into());
    }
    if let Some(character) = &req.character {
        let asset = luro_render::library::get(character)
            .filter(|a| a.character())
            .ok_or("Choose a library character")?;
        if plan.gameplay != Gameplay::Adventure {
            return Err("character requires adventure gameplay".into());
        }
        doc.set_character(asset.uri, Some(3.1))?;
    }
    Ok((req, plan, doc))
}

pub(super) fn definitions() -> Vec<Value> {
    let mut props = json!({
        "prompt":{"type":"string","minLength":1,"description":"Spanish or English, e.g. aventura en un oasis, FPS en la nieve"},
        "name":{"type":"string","minLength":1},
        "style":{"type":"string","enum":["forest","oasis","alpine","neon"]},
        "gameplay":{"type":"string","enum":["adventure","fps"]},
        "character":{"enum":luro_render::library::ASSETS.iter().filter(|a|a.character()).map(|a|a.id).collect::<Vec<_>>(),"description":"Animated character for adventure mode. Defaults to kaze. No Blender required."},
        "seed":{"type":"integer","minimum":0,"maximum":4294967295_u32}
    });
    let preview = json!({
        "name":"luro_preview_3d",
        "description":"Preview a new playable world in memory, returning a real GPU PNG and reproducible settings. No files or editor changes. Use luro_create_game_3d with the same arguments plus project_dir to keep it.",
        "inputSchema":{"type":"object","properties":props,"required":["prompt"],"additionalProperties":false}
    });
    props["project_dir"] = json!({"type":"string","minLength":1,"description":"New project directory. Must not exist."});
    vec![
        preview,
        json!({
            "name":"luro_create_game_3d",
            "description":"Create an editable 3D game from a short prompt. Includes terrain, lighting, enemies, pickups, controls, HUD, QA and 60 simulated frames. Explicit values override prompt keywords.",
            "inputSchema":{"type":"object","properties":props,"required":["prompt","project_dir"],"additionalProperties":false}
        }),
    ]
}

pub(super) fn player_camera(world: &LuroWorld) -> ViewportCamera {
    let mut cam = ViewportCamera::default();
    for (e, (tag, t)) in world.ecs.query::<(&Tag, &Transform3D)>().iter() {
        if tag.0 != "Player" {
            continue;
        }
        let scripts = world.ecs.get::<&luro_core::ScriptList>(e).ok();
        let (eye, target) = scripts
            .as_deref()
            .and_then(|s| luro_stdlib::first_person_view(t, s))
            .unwrap_or_else(|| luro_stdlib::third_person_view(t, scripts.as_deref()));
        cam.position = eye;
        cam.target = target;
        break;
    }
    cam
}

impl McpServer {
    pub(super) fn preview_3d(&self, args: &Value) -> Result<Value, String> {
        let (req, plan, doc) = generate(args)?;
        if req.project_dir.is_some() {
            return Err("Use luro_create_game_3d to save a project".into());
        }
        let world = LuroWorld::from_scene(&doc);
        let mut cam = player_camera(&world);
        // Frame the approach and the distant landmark in one shot.
        if plan.gameplay == Gameplay::Adventure {
            cam.position = Vec3::new(2.45, 3.8, 12.9);
            cam.target = Vec3::new(0.0, 0.9, -4.0);
        }
        let png =
            render_world_to_png_bytes(&world, Some(&terrain_from_scene(&doc)), &cam, 960, 540)
                .map_err(|e| e.to_string())?;
        let meta = json!({"settings":plan,"name":doc.name,"entity_count":doc.entities.len(),"character":req.character,
            "camera_pos":cam.position.to_array(),"camera_target":cam.target.to_array(),"up":cam.up.to_array()});
        Ok(json!({"content":[{"type":"text","text":meta.to_string()},
            {"type":"image","mimeType":"image/png","data":encode_base64(&png)}],"isError":false}))
    }

    pub(super) fn create_game_3d(&self, args: &Value) -> Result<Value, String> {
        let (req, plan, doc) = generate(args)?;
        let root = req.project_dir.ok_or("Missing project_dir")?;
        if root.as_os_str().is_empty() {
            return Err("Empty project_dir".into());
        }
        let mut runtime = LuroRuntime::from_scene(&doc, 60);
        let qa = run_qa_audit(&runtime.world);
        runtime
            .run_headless_smoke_test(60)
            .map_err(|e| format!("Smoke test: {e}"))?;
        if let Some(parent) = root.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        // Exclusive creation prevents accidentally overwriting a project on retry.
        std::fs::create_dir(&root)
            .map_err(|e| format!("Choose a new project_dir ({}): {e}", root.display()))?;
        let mut result = self.save_project(&root, &doc.name, &doc)?;
        result["settings"] = json!(plan);
        result["character"] = json!(req.character);
        result["qa"] = json!({"score":qa.score,"grade":qa.grade,"smoke_frames":60,
            "issues":qa.issues.iter().map(|i|&i.message).collect::<Vec<_>>()});
        result["controls"] = json!(match plan.gameplay {
            Gameplay::Fps => "W/S forward/back, A/D turn, F fire, Space jump",
            Gameplay::Adventure => "WASD move, Shift run, Space jump, F combo, V guard, C dodge, R nova, Z lightning, X shield, E interact",
        });
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_settings_fail_before_writing() {
        for args in [
            json!({"prompt":""}),
            json!({"prompt":"A","style":"typo"}),
            json!({"prompt":"A","seed":4294967296_u64}),
            json!({"prompt":"A","extra":true}),
        ] {
            assert!(generate(&args).is_err());
        }
    }

    #[test]
    fn adventure_defaults_to_animated_kaze_only_in_third_person() {
        let (req, _, doc) = generate(&json!({"prompt":"forest","gameplay":"adventure"})).unwrap();
        assert_eq!(req.character.as_deref(), Some("kaze"));
        assert!(doc
            .entities
            .iter()
            .any(|e| e.tag.as_deref() == Some("Player")
                && e.mesh
                    .as_ref()
                    .is_some_and(|m| m.mesh_uri == "builtin://kaze")));
        let (req, _, _) = generate(&json!({"prompt":"forest","gameplay":"fps"})).unwrap();
        assert!(req.character.is_none());
        assert!(generate(&json!({"prompt":"forest","gameplay":"fps","character":"sol"})).is_err());
    }

    #[test]
    fn create_reload_move_and_refuse_overwrite() {
        let mut srv = McpServer::new();
        srv.live_link_addr = "disabled".into();
        let root = std::env::temp_dir().join(format!("luro_world_{}", uuid::Uuid::new_v4()));
        let args = json!({"project_dir":root,"prompt":"forest adventure","style":"alpine","gameplay":"fps","seed":42});
        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"luro_create_game_3d","arguments":args}});
        let response: Value =
            serde_json::from_str(&srv.handle_json_line(&request.to_string()).unwrap()).unwrap();
        let result = &response["result"];
        assert_eq!(result["isError"], false, "{result}");
        let data: Value =
            serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data["qa"]["smoke_frames"], 60);
        assert_eq!(data["settings"]["style"], "alpine");
        let scene_path = root.join("scenes/main.lscene");
        let doc = SceneDocument::load_from_file(&scene_path).unwrap();
        assert!(root.join("luro.toml").is_file());
        assert_eq!(doc.environment.weather, WeatherKind::Snow);
        assert_eq!(doc.terrain_data, generate(&args).unwrap().2.terrain_data);
        let mut rt = LuroRuntime::from_scene(&doc, 60);
        let cam = player_camera(&rt.world);
        rt.input.set_axis("move_y", 1.0);
        rt.run_headless_smoke_test(16).unwrap();
        assert!(
            rt.camera.position.z < cam.position.z - 1.0,
            "{:?}",
            rt.camera.position
        );
        assert!(rt.stdlib.collected_count > 0);
        rt.input.set_axis("move_y", 0.0);
        rt.input.set_axis("look_x", 1.0);
        rt.run_headless_smoke_test(15).unwrap();
        assert!(rt.camera.target.x > rt.camera.position.x + 0.4);
        assert_eq!(srv.call_tool("luro_create_game_3d", &args)["isError"], true);
        assert_eq!(doc, SceneDocument::load_from_file(&scene_path).unwrap());
        std::fs::remove_dir_all(root).unwrap();
    }
}

const GRADING: [(&str, f32, f32); 11] = [
    ("exposure", 0.4, 2.2),
    ("bloom_intensity", 0.0, 1.8),
    ("contrast", 0.7, 1.5),
    ("saturation", 0.0, 1.8),
    ("vignette", 0.0, 0.9),
    ("fog_scale", 0.0, 2.5),
    ("chromatic_aberration", 0.0, 0.015),
    ("ssao_strength", 0.0, 1.5),
    ("dof_strength", 0.0, 1.2),
    ("dof_focus_distance", 2.0, 60.0),
    ("dof_focus_range", 2.0, 30.0),
];

pub(super) fn grade_schema() -> Value {
    let mut props = json!({});
    for (key, min, max) in GRADING {
        props[key] = json!({"type":"number","minimum":min,"maximum":max});
    }
    json!({"type":"object","additionalProperties":false,"properties":props})
}

pub(super) fn grade(world: &mut LuroWorld, args: &Value) -> Result<(), String> {
    use luro_core::PostProcessSettings as Look;
    let look = match args.get("look") {
        None => world.post_process,
        Some(v) => match v.as_str() {
            Some("cinematic") => Look::cinematic_ue5(),
            Some("golden") => Look::golden_hour(),
            Some("noir") => Look::noir_moody(),
            Some("neon") => Look::cyber_neon(),
            Some("fantasy") => Look::vibrant_fantasy(),
            _ => return Err("Unknown look".into()),
        },
    };
    let mut settings = json!(look);
    if let Some(overrides) = args.get("post_process") {
        for (key, v) in overrides
            .as_object()
            .ok_or("Expected post_process object")?
        {
            let &(_, min, max) = GRADING
                .iter()
                .find(|(k, _, _)| *k == key)
                .ok_or_else(|| format!("Unknown setting {key}"))?;
            let val =
                v.as_f64()
                    .ok_or_else(|| format!("Expected a number for {key}"))? as f32;
            if !(min..=max).contains(&val) {
                return Err(format!("{key} must be in {min}..{max}"));
            }
            settings[key] = json!(val);
        }
    }
    world.post_process = serde_json::from_value(settings).map_err(|e| e.to_string())?;
    Ok(())
}

pub(super) fn review(args: &Value) -> Result<Value, String> {
    let path = req_str(args, "scene_path")?;
    let doc = if path.ends_with(".lpak") {
        luro_runtime::load_scene_from_lpak(path).map_err(|e| e.to_string())?
    } else {
        SceneDocument::load_from_file(path).map_err(|e| e.to_string())?
    };
    if doc.mode != SceneMode::D3 {
        return Err("Expected a 3D scene".into());
    }
    let mut world = LuroWorld::from_scene(&doc);
    grade(&mut world, args)?;
    let qa = run_qa_audit(&world);
    let terrain = terrain_from_scene(&doc);
    let mut checked = std::collections::BTreeSet::new();
    let mut errors = Vec::new();
    for mesh in doc.entities.iter().filter_map(|e| e.mesh.as_ref()) {
        let uri = &mesh.mesh_uri;
        if uri.ends_with(".glb") && checked.insert(uri) {
            if let Err(error) = luro_render::load_gltf_asset(luro_render::model_uri(&world, uri)) {
                errors.push(json!({"mesh_uri":uri,"error":error}));
            }
        }
    }
    let mut images = Vec::new();
    let mut views = Vec::new();
    let player = player_camera(&world);
    let orbit = ViewportCamera {
        position: Vec3::new(-0.32, 0.40, 0.44) * terrain.world_size,
        target: Vec3::new(0.0, 2.0, -2.0),
        ..Default::default()
    };
    let top = ViewportCamera {
        position: Vec3::Y * terrain.world_size * 1.24,
        up: -Vec3::Z,
        target: Vec3::ZERO,
        ..Default::default()
    };
    let look = world.post_process;
    let mut map_look = look;
    map_look.fog_scale = 0.0;
    map_look.dof_strength = 0.0;
    map_look.vignette = 0.0;
    let cameras = [(&player, look), (&orbit, look), (&top, map_look)];
    let frames = luro_render::render_world_views_to_png(&world, Some(&terrain), &cameras, 640, 360)
        .map_err(|e| e.to_string())?;
    for ((name, (cam, _)), png) in ["player", "overview", "map"]
        .into_iter()
        .zip(cameras)
        .zip(frames)
    {
        images.push(json!({"type":"image","mimeType":"image/png","data":encode_base64(&png)}));
        views.push(json!({"view":name,"camera_pos":cam.position.to_array(),"camera_target":cam.target.to_array(),"up":cam.up.to_array(),"map_clarity":name=="map"}));
    }
    let meta = json!({"scene":doc.name,"views":views,"post_process":world.post_process,
        "qa_score":qa.score,"issues":qa.issues.iter().map(|i|&i.message).collect::<Vec<_>>(),
        "glb_count":checked.len(),"model_errors":errors,"entity_count":qa.entity_count});
    images.insert(0, json!({"type":"text","text":meta.to_string()}));
    Ok(json!({"content":images,"isError":false}))
}
