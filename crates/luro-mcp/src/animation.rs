//! Player setup and read-only GPU motion inspection for scenes and releases.
use super::*;
use luro_core::Action;
use luro_render::SkinnedAsset;

pub(super) fn definitions() -> Vec<Value> {
    vec![
        json!({"name":"luro_set_character_3d","description":"Attach an animated humanoid to the existing third-person Player. Omit mesh_uri for Kaze (built in) or use a mesh_uri from luro_library_3d (query humanoid) or a project GLB from luro_model_3d. Returns available clips and missing actions. preview validates without saving.",
        "inputSchema":{"type":"object","required":["scene_path"],"additionalProperties":false,"properties":{
            "scene_path":{"type":"string"},"mesh_uri":{"type":"string"},"walk_speed":{"type":"number","minimum":0.1,"maximum":30},"preview":{"type":"boolean"}
        }}}),
        json!({"name":"luro_preview_animation_3d","description":"List a player's bones, actions and durations on a .lscene or .lpak. Specify clip to also return up to four GPU pose images around the player. No writes.",
        "inputSchema":{"type":"object","required":["scene_path"],"additionalProperties":false,"properties":{
            "scene_path":{"type":"string"},"clip":{"type":"string"},"frames":{"type":"integer","minimum":1,"maximum":4},
            "view":{"enum":["front","side","back","three_quarter"]}
        }}}),
    ]
}

pub(super) fn describe(rig: &SkinnedAsset) -> Value {
    let mut actions = json!({});
    for a in [
        Action::Idle,
        Action::Walk,
        Action::Run,
        Action::Jump,
        Action::Land,
        Action::Slash,
        Action::Backslash,
        Action::Finisher,
        Action::Guard,
        Action::Dodge,
        Action::Hit,
        Action::Death,
    ] {
        actions[format!("{a:?}")] = json!(rig.action_clip(a).map(|i| &rig.clips[i].name));
    }
    json!({"bones":rig.bones.len(),"actions":actions,
        "clips":rig.clips.iter().map(|c|json!({"name":c.name,"seconds":c.duration})).collect::<Vec<_>>()})
}

impl McpServer {
    pub(super) fn set_character(&self, args: &Value) -> Result<Value, String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Request {
            scene_path: PathBuf,
            mesh_uri: Option<String>,
            walk_speed: Option<f32>,
            #[serde(default)]
            preview: bool,
        }
        let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let mut doc = SceneDocument::load_from_file(&req.scene_path).map_err(|e| e.to_string())?;
        let uri = req.mesh_uri.as_deref().unwrap_or("builtin://kaze");
        let builtin = luro_render::library::get(uri).is_some_and(|a| a.character() && a.uri == uri);
        if !builtin
            && !(uri.starts_with("assets/models/")
                && uri.ends_with(".glb")
                && !uri.contains('\\')
                && Path::new(uri)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_))))
        {
            return Err(
                "Expected a library character URI or a project GLB in assets/models".into(),
            );
        }
        let speed = req.walk_speed.or(builtin.then_some(3.1));
        doc.set_character(uri, speed)?;
        let world = LuroWorld::from_scene(&doc);
        let rig = SkinnedAsset::load_character(luro_render::model_uri(&world, uri))?;
        if rig.action_clip(Action::Idle).is_none() || rig.action_clip(Action::Walk).is_none() {
            return Err("Export named Idle and Walk or Run tracks for this controller".into());
        }
        let mut synced = false;
        if !req.preview {
            doc.save_to_file(&req.scene_path)
                .map_err(|e| e.to_string())?;
            synced = self.notify_editor_scene_saved(&req.scene_path, "MCP · Character");
        }
        Ok(
            json!({"mesh_uri":uri,"animation":describe(&rig),"saved":!req.preview,"editor_live_synced":synced,
            "next":"luro_preview_animation_3d"}),
        )
    }
}

pub(super) fn preview(args: &Value) -> Result<Value, String> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        scene_path: String,
        clip: Option<String>,
        frames: Option<usize>,
        view: Option<String>,
    }
    let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let doc = if req.scene_path.ends_with(".lpak") {
        luro_runtime::load_scene_from_lpak(&req.scene_path).map_err(|e| e.to_string())?
    } else {
        SceneDocument::load_from_file(&req.scene_path).map_err(|e| e.to_string())?
    };
    if doc.mode != SceneMode::D3 {
        return Err("Expected a 3D scene".into());
    }
    let player = doc
        .entities
        .iter()
        .find(|e| e.tag.as_deref() == Some("Player"))
        .ok_or("No Player")?;
    let uri = &player
        .mesh
        .as_ref()
        .ok_or("Player has no visible mesh")?
        .mesh_uri;
    let world = LuroWorld::from_scene(&doc);
    let rig = if uri == "builtin://hero" {
        SkinnedAsset::procedural_rigged_hero()
    } else {
        SkinnedAsset::load_character(luro_render::model_uri(&world, uri))?
    };
    let mut meta = describe(&rig);
    meta["mesh_uri"] = json!(uri);
    let mut content = Vec::new();
    if let Some(clip) = req.clip {
        let count = req.frames.unwrap_or(4);
        if !(1..=4).contains(&count) {
            return Err("Use 1 to 4 frames".into());
        }
        let i = rig
            .clips
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(&clip))
            .ok_or_else(|| format!("Choose one of {}", meta["clips"]))?;
        let times: Vec<_> = (0..count)
            .map(|k| (i, rig.clips[i].duration * (k as f32 + 0.5) / count as f32))
            .collect();
        let offset = match req.view.as_deref().unwrap_or("three_quarter") {
            "front" => Vec3::Z,
            "side" => -Vec3::X,
            "back" => -Vec3::Z,
            "three_quarter" => Vec3::new(-0.75, 0.0, 1.0).normalize(),
            _ => return Err("Unknown view".into()),
        };
        let t = player.transform;
        let camera = ViewportCamera {
            target: t.position,
            position: t.position
                + (Vec3::Y * 0.55 + t.rotation * offset * 2.85) * t.scale.y.abs().max(0.1),
            ..Default::default()
        };
        let images = luro_render::render_player_poses(
            &world,
            Some(&terrain_from_scene(&doc)),
            &camera,
            &times,
            512,
            320,
        )
        .map_err(|e| e.to_string())?;
        meta["clip"] = json!(clip);
        meta["seconds"] = json!(times.iter().map(|(_, s)| s).collect::<Vec<_>>());
        for png in images {
            content.push(json!({"type":"image","mimeType":"image/png","data":encode_base64(&png)}));
        }
    }
    content.insert(0, json!({"type":"text","text":meta.to_string()}));
    Ok(json!({"content":content,"isError":false}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kaze_has_twelve_distinct_nonempty_tracks_and_bends_limbs() {
        let rig = SkinnedAsset::load_character("builtin://kaze").unwrap();
        assert_eq!(rig.bones.len(), 22);
        let info = describe(&rig);
        assert_eq!(info["clips"].as_array().unwrap().len(), 12);
        for (action, mapped) in info["actions"].as_object().unwrap() {
            assert_eq!(action, mapped.as_str().unwrap());
        }
        for (idx, clip) in rig.clips.iter().enumerate() {
            let a = rig.evaluate_skin_matrices(idx, 0.0);
            let b = rig.evaluate_skin_matrices(idx, clip.duration * 0.28);
            assert!(a.iter().chain(&b).all(|m| m.is_finite()));
            assert!(
                a.iter().zip(b).any(|(x, y)| !x.abs_diff_eq(y, 0.015)),
                "{}",
                clip.name
            );
        }
        assert!(rig
            .vertices
            .iter()
            .any(|v| v.base.color[0] > 2.0 * v.base.color[1]));
        let run = rig.action_clip(Action::Run).unwrap();
        let t = rig.clips[run].duration;
        let p = rig.evaluate_skin_matrices(run, t * 0.25);
        let q = rig.evaluate_skin_matrices(run, t * 0.75);
        let foot = rig.bones.iter().position(|b| b.name == "Foot.L").unwrap();
        let rest = Vec3::new(0.145, -0.71, 0.046);
        assert!(
            p[foot]
                .transform_point3(rest)
                .distance(q[foot].transform_point3(rest))
                > 0.45
        );
    }

    #[test]
    fn attach_validates_before_writing_and_survives_export() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut srv = McpServer::new();
        srv.live_link_addr = "disabled".into();
        srv.create_game_3d(&json!({"project_dir":root,"prompt":"aventura en un bosque"}))
            .unwrap();
        let scene = root.join("scenes/main.lscene");
        let original = std::fs::read(&scene).unwrap();
        assert!(srv
            .set_character(&json!({"scene_path":scene,"mesh_uri":"assets/models/../no.glb"}))
            .is_err());
        let dry = srv
            .set_character(&json!({"scene_path":scene,"preview":true}))
            .unwrap();
        assert_eq!(dry["saved"], false);
        assert_eq!(std::fs::read(&scene).unwrap(), original);
        srv.set_character(&json!({"scene_path":scene})).unwrap();
        let doc = SceneDocument::load_from_file(&scene).unwrap();
        let bundle = root.join("kaze.lpak");
        luro_runtime::pack_scene_to_lpak(&doc, &bundle).unwrap();
        let info = preview(&json!({"scene_path":bundle})).unwrap();
        assert!(info["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Finisher"));
        assert!(preview(&json!({"scene_path":bundle,"clip":"Run","frames":5})).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
