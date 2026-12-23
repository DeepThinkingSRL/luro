use super::*;
use luro_core::{ActorTrack, CinematicKeyframe, CinematicTrack, Tag};
use luro_render::{library, movie};
use serde::Deserialize;

pub(super) fn definitions() -> Vec<Value> {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    vec![
        score_definition(),
        json!({"name":"luro_library_3d","description":"Search bundled reusable assets in Spanish or English. Use mesh_uri with luro_place_model_3d, or luro_set_character_3d for a player. Search humanoid for Mara, Elias and Hollow. recipe returns Blender parts or a bundled_humanoid manifest with clips, bones and source. save copies a project GLB to personal Vault. install copies a personal id into a project.",
        "inputSchema":{"type":"object","properties":{"op":{"enum":["search","recipe","save","install"]},"query":{"type":"string"},"id":{"type":"string"},"project_dir":{"type":"string"},"mesh_uri":{"type":"string"}}}}),
        json!({"name":"luro_direct_3d","description":"Direct a 3D film. Use dialogue for automatic two-person coverage, or provide cameras or a camera_move (orbit/follow/dolly_zoom/crane) and optional actors to replace the timeline. Each actor target is a unique existing entity name. Keys are absolute world positions in metres, yaw degrees, time seconds. Set cuts to camera key times for hard cuts. Omit direction inputs to review existing track. preview=true never saves. times returns 1–6 storyboard frames per format. For both, horizontal frames precede vertical. Use the same framing when exporting.",
            "inputSchema":{"type":"object","required":["scene_path"],"properties":{
            "scene_path":{"type":"string"},"title":{"type":"string"},"preview":{"type":"boolean"},"autoplay":{"type":"boolean"},
            "format":{"enum":["horizontal","vertical","both"]},"framing":{"enum":["auto","native","fit"]},
            "times":{"type":"array","maxItems":6,"items":{"type":"number"}},"cuts":{"type":"array","items":{"type":"number"}},
            "camera_move":crate::camera_move::schema(),
            "dialogue":{"type":"object","description":"Exactly two stationary actors. Replaces cameras, camera_move, cuts, camera_rail and lens. Speaker is an actor target or Narrator. Cue times in seconds before duration. No audio generated.","additionalProperties":false,"required":["duration","lines"],"properties":{"duration":{"type":"number","minimum":0.1,"maximum":600},"lines":{"type":"array","maxItems":1024,"items":{"type":"object","additionalProperties":false,"required":["speaker","time"],"properties":{"speaker":{"type":"string"},"time":{"type":"number","minimum":0}}}}}},
            "lens":{"type":"object","additionalProperties":false,"description":"Cutscene playback, storyboard and export effects. Axial focus distance in meters, handheld gain 0 to 1.","properties":{"handheld":{"type":"number","minimum":0,"maximum":1},"strength":{"type":"number","minimum":0,"maximum":1.5},"range":{"type":"number","minimum":1,"maximum":500},"focus":{"type":"array","maxItems":1024,"items":{"type":"object","required":["time","distance"],"properties":{"time":{"type":"number","minimum":0,"maximum":600},"distance":{"type":"number","minimum":1,"maximum":500}}}}}},
            "camera_rail":{"type":"boolean","default":false,"description":"Glide through intermediate keys within each shot. Off by default."},
            "cameras":{"type":"array","minItems":2,"items":{"type":"object","required":["time","camera_pos","camera_target","fov_degrees"],"properties":{
                "time":{"type":"number"},"camera_pos":v,"camera_target":v,"fov_degrees":{"type":"number","minimum":10,"maximum":135}}}},
            "effects":{"type":"array","maxItems":256,"items":{"type":"object","required":["kind","time","duration","origin"],"properties":{
            "kind":{"enum":["slash","impact","lightning","nova","shield","dash","charge"]},"time":{"type":"number"},"duration":{"type":"number"},
            "origin":v,"target":v,"color":v,"radius":{"type":"number"}}}},
        "actors":{"type":"array","items":{"type":"object","required":["target","keys"],"properties":{"target":{"type":"string"},"keys":{"type":"array","items":{"type":"object","required":["time","position"],"properties":{
                "time":{"type":"number"},"position":v,"yaw":{"type":"number"},"clip":{"type":"string"},"speed":{"type":"number"},"ease":{"type":"boolean"}}}}}}}
        }}}),
        json!({"name":"luro_export_video","description":"Render a saved timeline as MP4 with stereo dialogue, music, ambience and effects using local FFmpeg at fixed FPS. No UI. Use a new output_path. Default horizontal HD 720p 30fps. Use vertical for 9:16 or both for 16:9 plus a -vertical.mp4 sibling. Auto frames actors by shot, fit retains full width, native keeps authored vertical FOV. Use either format/resolution or custom width/height.",
        "inputSchema":{"type":"object","required":["scene_path","output_path"],"properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"format":{"enum":["horizontal","vertical","both"]},"resolution":{"enum":[720,1080]},"framing":{"enum":["auto","native","fit"]},"width":{"type":"integer"},"height":{"type":"integer"},"fps":{"type":"integer","minimum":1,"maximum":60}}}}),
        json!({"name":"luro_playtest_3d","description":"Play 1–12 consecutive input steps at 60 Hz in memory. Returns visited player states, score and positions. Optional captures on up to 4 steps. expect matches a state reached during the step.",
        "inputSchema":{"type":"object","required":["scene_path","steps"],"properties":{"scene_path":{"type":"string"},"steps":{"type":"array","maxItems":12,"items":{"type":"object","required":["frames"],"properties":{
            "frames":{"type":"integer","minimum":1,"maximum":180},"hold":{"type":"array","items":{"enum":["move_up","move_down","move_left","move_right","attack","jump","sprint","block","dodge","nova","lightning","shield"]}},"capture":{"type":"boolean"},"expect":{"type":"string"}}}}}}}),
    ]
}

pub(super) fn search(query: &str) -> Vec<Value> {
    library::all().filter(|a|a.matches(query)).map(|a|json!({
        "id":a.id,"name":a.name,"category":a.category,"mesh_uri":a.uri,"animated":a.character()
    })).collect()
}

fn load(path: &str) -> Result<SceneDocument, String> {
    if path.ends_with(".lpak") {
        luro_runtime::load_scene_from_lpak(path).map_err(|e| e.to_string())
    } else {
        SceneDocument::load_from_file(path).map_err(|e| e.to_string())
    }
}

fn images(meta: Value, frames: Vec<Vec<u8>>) -> Value {
    let mut content = vec![json!({"type":"text","text":meta.to_string()})];
    for png in frames {
        content.push(json!({"type":"image","mimeType":"image/png","data":encode_base64(&png)}));
    }
    json!({"content":content,"isError":false})
}

impl McpServer {
    pub(super) fn library_tool(&self, args: &Value) -> Result<Value, String> {
        let query = args["query"].as_str().unwrap_or("");
        match args["op"].as_str().unwrap_or("search") {
            "search" => Ok(
                json!({"builtins":search(query),"personal":self.vault.model_ids().into_iter().filter(|id|id.to_lowercase().contains(&query.to_lowercase())).collect::<Vec<_>>()}),
            ),
            "recipe" => {
                let a = library::get(req_str(args, "id")?).ok_or("Unknown library id")?;
                serde_json::from_str(a.recipe).map_err(|e| e.to_string())
            }
            op @ ("save" | "install") => {
                let root = Path::new(req_str(args, "project_dir")?);
                if !root.join("luro.toml").is_file() {
                    return Err("Expected project directory".into());
                }
                let id = req_str(args, "id")?;
                if op == "save" {
                    let uri = req_str(args, "mesh_uri")?;
                    let name = uri
                        .strip_prefix("assets/models/")
                        .ok_or("Expected project GLB")?;
                    if name.contains(['/', '\\', ':']) || !name.ends_with(".glb") {
                        return Err("Invalid GLB name".into());
                    }
                    let src = root.join(uri);
                    luro_render::load_gltf_asset(&src)?;
                    self.vault.store_model(id, &src)?;
                    Ok(json!({"saved":id}))
                } else {
                    self.vault.install_model(id, root)?;
                    Ok(json!({"mesh_uri":format!("assets/models/{id}.glb")}))
                }
            }
            _ => Err("Unknown library operation".into()),
        }
    }

    pub(super) fn direct(&self, args: &Value) -> Result<Value, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Direction {
            scene_path: String,
            title: Option<String>,
            cameras: Option<Vec<CinematicKeyframe>>,
            camera_rail: Option<bool>,
            lens: Option<luro_core::film_lens::FilmLens>,
            camera_move: Option<crate::camera_move::Move>,
            dialogue: Option<crate::dialogue::Dialogue>,
            actors: Option<Vec<ActorTrack>>,
            cuts: Option<Vec<f32>>,
            effects: Option<Vec<luro_core::EffectCue>>,
            times: Option<Vec<f32>>,
            #[serde(default)]
            format: movie::VideoFormat,
            #[serde(default)]
            framing: movie::Framing,
            #[serde(default)]
            preview: bool,
            #[serde(default)]
            autoplay: bool,
        }
        let mut req: Direction = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        if let Some(dialogue) = req.dialogue.take() {
            if req.camera_move.is_some() || req.cameras.is_some() || req.cuts.is_some()
                || req.camera_rail.is_some() || req.lens.is_some()
            {
                return Err("Choose either dialogue or manual camera controls".into());
            }
            let (keys, cuts, lens) = dialogue.bake(req.actors.as_deref().unwrap_or_default())?;
            req.cameras = Some(keys);
            req.cuts = Some(cuts);
            req.lens = Some(lens);
        }
        if let Some(motion) = req.camera_move.take() {
            if req.cameras.is_some() || req.cuts.as_ref().is_some_and(|c| !c.is_empty())
                || req.camera_rail == Some(false)
            {
                return Err("Use camera_move without cameras, cuts or camera_rail:false".into());
            }
            req.cameras = Some(motion.bake(req.actors.as_deref().unwrap_or_default())?);
            req.camera_rail = Some(true);
        }
        let path = &req.scene_path;
        let mut doc = load(path)?;
        let save = req.cameras.is_some() && !req.preview;
        if let Some(keys) = req.cameras {
            let old = doc.cinematic_track.take();
            doc.cinematic_track = Some(CinematicTrack {
                score: old.as_ref().map(|t| t.score.clone()).unwrap_or_default(),
                takes: old.map(|t| t.takes).unwrap_or_default(),
                name: req.title.unwrap_or_else(|| "Film".into()),
                keyframes: keys,
                autoplay_on_enter: req.autoplay,
                camera_rail: req.camera_rail.unwrap_or(false),
                lens: req.lens,
                actors: req.actors.unwrap_or_default(),
                cuts: req.cuts.unwrap_or_default(),
                effects: req.effects.unwrap_or_default(),
            });
        } else if req.lens.is_some() || req.camera_rail.is_some() || req.actors.is_some() || req.cuts.is_some() || req.effects.is_some() {
            return Err("Include the complete camera track to edit".into());
        }
        let duration = movie::validate(&doc)?;
        let frames = if let Some(times) = &req.times {
            movie::storyboard_for(&doc, times, req.format, req.framing)?
        } else {
            vec![]
        };
        let mut synced = false;
        if save {
            if !path.ends_with(".lscene") {
                return Err("Only .lscene timelines can be saved".into());
            }
            doc.save_to_file(path).map_err(|e| e.to_string())?;
            synced = self.notify_editor_scene_saved(Path::new(path), "MCP · Cine");
        }
        if let Some(t) = &mut doc.cinematic_track {
            t.takes.clear();
        }
        Ok(images(
            json!({"track":doc.cinematic_track,"duration":duration,"format":req.format,"framing":req.framing,"sizes":req.format.sizes(360),"times":req.times,"saved":save,"editor_live_synced":synced}),
            frames,
        ))
    }
}

pub(super) fn export_video(args: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Request {
        scene_path: String,
        output_path: PathBuf,
        format: Option<movie::VideoFormat>,
        resolution: Option<u32>,
        #[serde(default)]
        framing: movie::Framing,
        width: Option<u32>,
        height: Option<u32>,
        fps: Option<u32>,
    }
    let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let doc = load(&req.scene_path)?;
    let fps = req.fps.unwrap_or(30);
    let outputs = if req.width.is_some() || req.height.is_some() {
        if req.format.is_some() || req.resolution.is_some() {
            return Err("Choose format/resolution or width/height, not both".into());
        }
        vec![movie::VideoOutput {
            path: req.output_path.clone(),
            width: req.width.unwrap_or(1280),
            height: req.height.unwrap_or(720),
            frames: 0,
        }]
    } else {
        req.format
            .unwrap_or_default()
            .outputs(&req.output_path, req.resolution.unwrap_or(720))?
    };
    let videos = movie::export_batch(&doc, outputs, fps, req.framing)?;
    Ok(
        json!({"video":req.output_path,"frames":videos[0].frames,"fps":fps,
              "framing":req.framing,"videos":videos}),
    )
}

pub(super) fn playtest(args: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Step {
        frames: u32,
        #[serde(default)]
        hold: Vec<String>,
        #[serde(default)]
        capture: bool,
        expect: Option<String>,
    }
    let steps: Vec<Step> =
        serde_json::from_value(args["steps"].clone()).map_err(|e| e.to_string())?;
    if !(1..=12).contains(&steps.len())
        || steps.iter().any(|s| !(1..=180).contains(&s.frames))
        || steps.iter().filter(|s| s.capture).count() > 4
    {
        return Err("Expected 1–12 steps of 1–180 frames and up to 4 captures".into());
    }
    let doc = load(req_str(args, "scene_path")?)?;
    if doc.mode != SceneMode::D3 {
        return Err("Expected a 3D scene".into());
    }
    let mut rt = LuroRuntime::from_scene(&doc, 60);
    let mut report = vec![];
    let mut frames = vec![];
    let mut passed = true;
    let allowed = [
        "move_up",
        "move_down",
        "move_left",
        "move_right",
        "attack",
        "jump",
        "sprint",
        "block",
        "dodge",
        "nova",
        "lightning",
        "shield",
    ];
    for step in steps {
        if step.hold.iter().any(|s| !allowed.contains(&s.as_str())) {
            return Err("Unknown action".into());
        }
        for action in allowed {
            let source = rt
                .input
                .map
                .actions
                .get(action)
                .and_then(|v| v.first())
                .ok_or("Missing action binding")?
                .clone();
            rt.input
                .set_source(source, step.hold.iter().any(|s| s == action));
        }
        let mut visited = vec![];
        for _ in 0..step.frames {
            rt.step_simulation(1.0 / 60.0).map_err(|e| e.to_string())?;
            let state = format!("{:?}", rt.world.player_motion.action);
            if visited.last() != Some(&state) {
                visited.push(state);
            }
        }
        let ok = step
            .expect
            .as_ref()
            .is_none_or(|expected| visited.iter().any(|a| a.eq_ignore_ascii_case(expected)));
        passed &= ok;
        let pos = rt
            .world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (tag, _))| tag.0 == "Player")
            .map(|(_, (_, t))| t.position.to_array())
            .ok_or("Missing Player")?;
        if step.capture {
            frames.push(
                render_world_to_png_bytes(&rt.world, Some(&rt.terrain), &rt.camera, 640, 360)
                    .map_err(|e| e.to_string())?,
            );
        }
        report.push(json!({"visited":visited,"position":pos,"score":rt.stdlib.score,"cooldowns":rt.world.cooldowns,"effects":rt.world.effects.len(),"defeated":rt.stdlib.enemies_defeated,"passed":ok,"capture":step.capture}));
    }
    Ok(images(json!({"passed":passed,"steps":report}), frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_copy_between_projects_and_protect_original() {
        if std::env::var_os("LURO_MODEL_LIBRARY").is_some() {
            return;
        }
        let tmp = std::env::temp_dir().join(format!("luro_studio_{}", uuid::Uuid::new_v4()));
        let server = McpServer {
            vault: VaultIndex::load_or_init(tmp.join("vault")).unwrap(),
            live_link_addr: String::new(),
        };
        let a = tmp.join("original");
        let b = tmp.join("sequel");
        for p in [&a, &b] {
            std::fs::create_dir_all(p.join("assets/models")).unwrap();
            std::fs::write(p.join("luro.toml"), "").unwrap();
        }
        let bytes = library::get("sol").unwrap().bytes;
        std::fs::write(a.join("assets/models/sol.glb"), bytes).unwrap();
        let save =
            json!({"op":"save","id":"hero","mesh_uri":"assets/models/sol.glb","project_dir":a});
        server.library_tool(&save).unwrap();
        server.library_tool(&save).unwrap();
        std::fs::write(
            a.join("assets/models/sol.glb"),
            library::get("iris").unwrap().bytes,
        )
        .unwrap();
        assert!(server.library_tool(&save).is_err());
        let install = json!({"op":"install","id":"hero","project_dir":b});
        let uri = server.library_tool(&install).unwrap();
        server.library_tool(&install).unwrap();
        assert_eq!(
            std::fs::read(b.join(uri["mesh_uri"].as_str().unwrap())).unwrap(),
            bytes
        );
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn rail_preview_preserves_scene_and_save_roundtrips() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_rail_{}.lscene", uuid::Uuid::new_v4()));
        SceneDocument::default_starter(SceneMode::D3).save_to_file(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let mut req = json!({"scene_path":path,"camera_rail":true,"preview":true,"cameras":[
            {"time":0,"camera_pos":[1,2,3],"camera_target":[0,1,0],"fov_degrees":40},
            {"time":1,"camera_pos":[2,2,3],"camera_target":[0,1,0],"fov_degrees":42},
            {"time":3,"camera_pos":[3,2,3],"camera_target":[0,1,0],"fov_degrees":45}]});
        server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        req["preview"] = json!(false);
        server.direct(&req).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap();
        assert!(saved.cinematic_track.unwrap().camera_rail);
        assert!(server.direct(&json!({"scene_path":path,"camera_rail":true})).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn validate_direction_before_replacing_scene() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path =
            std::env::temp_dir().join(format!("luro_direct_{}.lscene", uuid::Uuid::new_v4()));
        let doc = SceneDocument::default_starter(SceneMode::D3);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let mut req = json!({"scene_path":path,"preview":true,"cameras":[
            {"time":0,"camera_pos":[1,2,3],"camera_target":[0,1,0],"fov_degrees":40},
            {"time":2,"camera_pos":[2,2,3],"camera_target":[0,1,0],"fov_degrees":50}],
            "effects":[{"time":1,"kind":"nova","duration":0.5,"origin":[0,1,0]}]});
        server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        req["preview"] = json!(false);
        req["effects"][0]["time"] = json!(2);
        assert!(server.direct(&req).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        req["effects"][0]["time"] = json!(1);
        server.direct(&req).unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&path)
                .unwrap()
                .cinematic_track
                .unwrap()
                .effects
                .len(),
            1
        );
        std::fs::remove_file(path).unwrap();
    }
}

fn score_definition() -> Value {
    use luro_core::score::*;
    let gain = json!({"type":"number","minimum":0,"maximum":2});
    let lines = json!({"type":"array","maxItems":256,"items":{"type":"object","required":["text","time"],"properties":{
                "speaker":{"type":"string"},"time":{"type":"number"},"text":{"type":"string"},"translation":{"type":"string"},
                "gain":gain,"delivery":{"enum":Delivery::ALL},"gesture":gain,"speed":{"type":"number","minimum":0.6,"maximum":1.6},"gaze":{"type":"number","minimum":-1,"maximum":1}}}});
    json!({"name":"luro_score_3d","description":"Inspect a saved film with scene_path alone. Pass a complete score to bake local voices, music and sound design. speaker is Narrator or an actor target. Stable voice profiles are shared across languages. language alone automatically dubs the current script. Optional translation overrides machine translation. preview=true leaves scene unchanged. wav_path writes a new stereo WAV. Timing in seconds. duck is music level during speech.",
    "inputSchema":{"type":"object","required":["scene_path"],"additionalProperties":false,"properties":{
        "scene_path":{"type":"string"},"language":{"enum":Language::ALL},"preview":{"type":"boolean"},"wav_path":{"type":"string"},
        "score":{"type":"object","additionalProperties":false,"properties":{
            "cast":{"type":"object","additionalProperties":{"enum":Voice::ALL}},
            "language":{"enum":Language::ALL},"source":{"enum":Language::ALL},
            "theme":{"enum":Theme::ALL},"music":gain,"ambience":gain,"narration":gain,"dialogue":gain,"effects":gain,
            "duck":{"type":"number","minimum":0,"maximum":1},
            "room":{"enum":Room::ALL},"surface":{"enum":Surface::ALL},"footsteps":{"type":"boolean"},
            "lines":lines,"beds":{"type":"array","maxItems":64,"items":{"type":"object","required":["kind","time","duration"],"properties":{
                "kind":{"enum":BedKind::ALL},"time":{"type":"number"},"duration":{"type":"number"},"gain":gain,"fade":{"type":"number"}}}}
        }}
    }}})
}

impl McpServer {
    pub(super) fn score_3d(&self, args: &Value) -> Result<Value, String> {
        use luro_core::score::*;
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Request {
            scene_path: String,
            score: Option<Score>,
            language: Option<Language>,
            wav_path: Option<PathBuf>,
            #[serde(default)]
            preview: bool,
        }
        let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let mut doc = load(&req.scene_path)?;
        let update = req.score.is_some() || req.language.is_some();
        let save = update && !req.preview;
        if save && !req.scene_path.ends_with(".lscene") {
            return Err("Only .lscene files are editable".into());
        }
        let track = doc.cinematic_track.as_mut().ok_or("Direct a film first")?;
        if let Some(score) = req.score {
            track.score = score;
        }
        if let Some(lang) = req.language {
            track.score.language = lang;
        }
        if update {
            movie::validate(&doc)?;
            luro_render::speech::generate(doc.cinematic_track.as_mut().unwrap())?;
        }
        let track = doc.cinematic_track.as_ref().unwrap();
        if let Some(path) = &req.wav_path {
            movie::validate(&doc)?;
            luro_render::foley::wav(track, path)?;
        }
        let mut synced = false;
        if save {
            doc.save_to_file(&req.scene_path)
                .map_err(|e| e.to_string())?;
            synced = self.notify_editor_scene_saved(Path::new(&req.scene_path), "MCP · Sonido");
        }
        let takes: Vec<_> = track
            .takes
            .iter()
            .map(|t| json!({"spoken":t.text,"seconds":t.duration,"phonemes":t.phones.len()}))
            .collect();
        Ok(
            json!({"saved":save,"editor_live_synced":synced,"seconds":track.duration(),"score":track.score,"takes":takes,"wav":req.wav_path,
        "actors":track.actors.iter().map(|a|&a.target).collect::<Vec<_>>(),"voices":Voice::ALL,"themes":Theme::ALL,"beds":BedKind::ALL,"deliveries":Delivery::ALL,
        "ready":track.check_takes().is_ok()}),
        )
    }
}

#[cfg(test)]
mod score_tests {
    use super::*;
    #[test]
    fn local_score_preview_save_and_wav_without_models() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_audio_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        doc.cinematic_track = Some(CinematicTrack::preset_boss_reveal());
        doc.save_to_file(&path).unwrap();
        let wav = path.with_extension("wav");
        let old = std::fs::read(&path).unwrap();
        let mut q = json!({"scene_path":path,"preview":true,"wav_path":wav,"score":{"room":"cave","beds":[{"kind":"wind","time":0,"duration":1}]}});
        assert_eq!(server.score_3d(&q).unwrap()["saved"], false);
        assert_eq!(old, std::fs::read(&path).unwrap());
        let audio = std::fs::read(&wav).unwrap();
        assert_eq!(&audio[..4], b"RIFF");
        assert_eq!(audio[22], 2);
        assert!(audio[44..].iter().any(|v| *v > 0));
        assert!(server.score_3d(&q).is_err());
        q["wav_path"] = Value::Null;
        q["preview"] = json!(false);
        assert_eq!(server.score_3d(&q).unwrap()["saved"], true);
        let saved = server.score_3d(&json!({"scene_path":path})).unwrap();
        assert_eq!(saved["score"]["room"], "cave");
        q["score"]["lines"] = json!([{"text":"Test","time":1,"speaker":"Nonexistent"}]);
        assert!(server.score_3d(&q).is_err());
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(&wav).unwrap();
    }
}
