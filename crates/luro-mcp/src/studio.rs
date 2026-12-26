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
        json!({"name":"luro_direct_3d","description":"Direct a 3D film. Use dialogue for automatic two-person coverage, or provide cameras or a camera_move (orbit/follow/dolly_zoom/crane) and optional actors to replace the timeline. Each actor target is a unique existing entity name. Keys are absolute world positions in metres, yaw degrees, time seconds. Set cuts to camera key times for hard cuts. Omit direction inputs to review existing track. preview=true never saves. times returns 1–6 storyboard frames per format. For both, horizontal frames precede vertical. Use the same framing when exporting. Optional acting persists per-actor two-bone IK reach (pole, grip, moving contact, planted feet), gaze, face, blinks, visemes and BVH/glTF motion layers retargeted by bone name; lipsync imports character timestamps as visemes. Optional footing locks planted feet to the ground at user-given contact times; footing_auto detects those contacts from the posed animation and stores them as the same plants. Optional terrain lists static support boxes (tilted ramps, stair treads) and actors whose plants fit them, with pelvis lowering and weight transfer. Supplying cameras replaces acting, footing and terrain too. motion_audit:true adds a read-only advisory meta.motion_audit, also when only reviewing. surface_audit:true adds a read-only meta.surface_audit of coplanar overlapping faces of different materials in scene GLBs (z-fighting risk). pose_audit (true or {actors,start,end,step,clothing_margin,min_depth,min_seconds}) adds a read-only meta.pose_audit of forearms or hands buried in their own torso in the final drawn poses. gait_audit (true or {actors,garment,legs,below_hip,...}) adds a read-only meta.gait_audit of skinned leg vertices poking through selected garment materials, crossing or interpenetrating legs, and sinking, drifting or hovering feet. motion_quality (true or {actors,start,end,step}) adds a read-only meta.motion_quality of pops, angular snaps and implausible arm poses in the final drawn poses, skipping camera cuts. reach_fix (only with scene_path) previews or explicitly applies a reversible mirror of self-relative arm reach keys flagged as wrong_side_self_reach, with a fingerprint stale guard and exact inverse edits. preflight (true or options) adds a read-only meta.preflight export review: timeline gaps and flash cuts, framing and occlusion of selected subjects with the export camera for each format, plus motion, surface and pose audits, with severity and coverage. continuity (true or options) adds a read-only meta.continuity audit across cuts: screen order and 180 degree line, eyeline from authored gaze, actor and prop jumps, prop holder changes with expected windows, and focus targets leaving the frame during a focus cue. director.editorial plans real cuts and shot choices from supplied dialogue, silence, action and tension timing. Optional stage (scene level, kept across direction edits, may be sent alone, null removes) adds a photographic light rig (directional key that casts real shadows with softness, bias and strength, shadowless fill and rim, ambient level and color; presets warm_practical and cool_night) and one real static vertical planar mirror rendered from the reflected camera, with exclude listing entities absent from the reflection only; meta.stage reports resolved values, mirror corners and per camera key where each actor appears on the glass.",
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
                "time":{"type":"number"},"position":v,"yaw":{"type":"number"},"clip":{"type":"string"},"speed":{"type":"number"},"ease":{"type":"boolean"}}}}}}},
        "acting":crate::acting::schema().0,"lipsync":crate::acting::schema().1,"facial":crate::acting::facial_schema(),"presence":crate::presence::schema(),"contacts":crate::contact::schema(),"choreography":crate::choreo::schema(),
        "director":crate::director::schemas().0,"secondary":crate::director::schemas().1,"lighting":crate::director::schemas().2,"stage":crate::stage::schema(),"atmosphere":crate::atmosphere::schema(),"materials":crate::materials::schema(),"finish":crate::finish::schema(),
        "footing":crate::acting::footing_schema(),"footing_auto":crate::acting::footing_auto_schema(),"terrain":crate::acting::terrain_schema(),"strands":crate::director::strands_schema(),"garments":crate::garment::schema(),"motion_audit":crate::motion_audit::schema(),"surface_audit":crate::surface_audit::schema(),"pose_audit":crate::pose_audit::schema(),"gait_audit":crate::gait_audit::schema(),"motion_quality":crate::motion_quality::schema(),"reach_fix":crate::reach_fix::schema(),"preflight":crate::preflight::schema(),"continuity":crate::continuity::schema()
        }}}),
        json!({"name":"luro_export_video","description":"Render a saved timeline as MP4 with stereo dialogue, music, ambience and effects using local FFmpeg at fixed FPS. No UI. Use a new output_path. Default horizontal HD 720p 30fps. Use vertical for 9:16 or both for 16:9 plus a -vertical.mp4 sibling. Auto frames actors by shot, fit retains full width, native keeps authored vertical FOV. Use either format/resolution or custom width/height. preflight_only:true returns only a preflight report (optional preflight options) for the planned outputs without rendering, running FFmpeg or writing any file.",
        "inputSchema":{"type":"object","required":["scene_path","output_path"],"properties":{"scene_path":{"type":"string"},"output_path":{"type":"string"},"preflight_only":{"type":"boolean","default":false},"preflight":crate::preflight::schema(),"format":{"enum":["horizontal","vertical","both"]},"resolution":{"enum":[720,1080]},"framing":{"enum":["auto","native","fit"]},"width":{"type":"integer"},"height":{"type":"integer"},"fps":{"type":"integer","minimum":1,"maximum":60}}}}),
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
            acting: Option<Vec<luro_core::ActingTrack>>,
            lipsync: Option<Vec<crate::acting::LipSyncLine>>,
            facial: Option<Vec<luro_core::FacialTrack>>,
            presence: Option<Vec<luro_core::PresenceTrack>>,
            contacts: Option<Vec<crate::contact::Contact>>,
            choreography: Option<crate::choreo::Choreography>,
            director: Option<crate::director::Director>,
            secondary: Option<Vec<luro_core::SecondaryTrack>>,
            strands: Option<Vec<luro_core::StrandTrack>>,
            garments: Option<Vec<luro_core::GarmentFitTrack>>,
            footing: Option<Vec<luro_core::FootingTrack>>,
            footing_auto: Option<Vec<luro_core::AutoFooting>>,
            terrain: Option<luro_core::Terrain>,
            lighting: Option<luro_core::grade::CinematicLighting>,
            /// Read raw from `args` so that `null` (remove) differs from absent.
            #[serde(default)]
            #[allow(dead_code)]
            stage: Option<Value>,
            /// Read raw from `args` like `stage`.
            #[serde(default)]
            #[allow(dead_code)]
            atmosphere: Option<Value>,
            /// Read raw from `args` like `stage` (Cinema 44).
            #[serde(default)]
            #[allow(dead_code)]
            materials: Option<Value>,
            /// Read raw from `args` like `stage` (Cinema 45).
            #[serde(default)]
            #[allow(dead_code)]
            finish: Option<Value>,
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
            #[serde(default)]
            motion_audit: bool,
            #[serde(default)]
            surface_audit: bool,
            #[serde(default)]
            pose_audit: Option<Value>,
            #[serde(default)]
            gait_audit: Option<Value>,
            #[serde(default)]
            motion_quality: Option<Value>,
            #[serde(default)]
            preflight: Option<Value>,
            #[serde(default)]
            continuity: Option<Value>,
        }
        // The reach fix mode works on the saved track only and never mixes with direction inputs.
        if args.get("reach_fix").is_some() {
            return crate::reach_fix::run(self, args);
        }
        let mut req: Direction = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        // Opt-in audit and preflight options are checked before any direction work.
        let pose_audit = crate::pose_audit::parse(req.pose_audit.take().as_ref())?;
        let gait_audit = crate::gait_audit::parse(req.gait_audit.take().as_ref())?;
        let motion_quality = crate::motion_quality::parse(req.motion_quality.take().as_ref())?;
        let preflight = crate::preflight::parse(req.preflight.take().as_ref())?;
        let continuity = crate::continuity::parse(req.continuity.take().as_ref())?;
        let mut report = None;
        // Editorial plans (Cinema 40) become beats; their report is completed after compiling.
        let mut editorial_report = None;
        let mut director_focus = None;
        // Beats and focus (Cinema 36 to 38) are compiled after choreography, on the final tracks.
        let mut deferred = None;
        if let Some(mut director) = req.director.take() {
            if req.dialogue.is_some() || req.camera_move.is_some() || req.cameras.is_some()
                || req.cuts.is_some() || req.camera_rail.is_some() || req.lens.is_some()
            {
                return Err("Choose either director or dialogue/manual camera controls".into());
            }
            editorial_report = crate::editorial::expand(&mut director)?;
            director_focus = director.focus.as_ref().map(|f| f.cues.clone());
            if director.film() {
                req.cameras = Some(crate::film::placeholder(director.duration));
                req.cuts = Some(Vec::new());
                req.camera_rail = Some(true);
                deferred = Some(director);
            } else {
            let actors = req.actors.as_deref().unwrap_or_default();
            let aspect = director.visibility.as_ref().map(|v| v.aspect);
            let geometry = match &director.visibility {
                Some(v) => {
                    let scene = load(&req.scene_path)?;
                    let mut g = crate::visibility::from_scene(&scene, actors, director.duration)?;
                    if !v.scene_geometry {
                        g.occluders.clear();
                        g.ignored.clear();
                    }
                    g
                }
                None => Default::default(),
            };
            let (keys, cuts, lens, mut r) = if aspect.is_some() {
                director.bake_with(actors, &geometry)?
            } else {
                director.bake(actors)?
            };
            if let Some(aspect) = aspect {
                // Uniform follow keys glide on the rail; cuts still isolate shots.
                req.camera_rail = Some(true);
                use crate::director::Aspect;
                let matches = match aspect {
                    Aspect::Vertical => req.format == movie::VideoFormat::Vertical && req.framing == movie::Framing::Native,
                    Aspect::Horizontal => req.format == movie::VideoFormat::Horizontal,
                };
                if !matches {
                    r.warnings.push(format!("Keys are composed for {} ; frames in another format or framing are not composition-checked",
                        if aspect == Aspect::Vertical { "9:16 with format vertical and framing native" } else { "16:9 with format horizontal" }));
                }
            }
            req.cameras = Some(keys);
            req.cuts = Some(cuts);
            req.lens = Some(lens);
            report = Some(r);
            }
        }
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
        let mut lipsync_report = None;
        if let Some(lines) = req.lipsync.take() {
            lipsync_report = Some(crate::acting::merge_lines(req.acting.get_or_insert_with(Vec::new), lines)?);
        }
        if let Some(layers) = &req.facial {
            // A facial layer sits on an acting track; add an empty one when missing.
            let acting = req.acting.get_or_insert_with(Vec::new);
            for layer in layers {
                if !acting.iter().any(|a| a.target == layer.target) {
                    acting.push(luro_core::ActingTrack { target: layer.target.clone(), ..Default::default() });
                }
            }
        }
        if let Some(layers) = &req.presence {
            // A presence layer also sits on an acting track; add an empty one when missing.
            let acting = req.acting.get_or_insert_with(Vec::new);
            for layer in layers {
                if !acting.iter().any(|a| a.target == layer.target) {
                    acting.push(luro_core::ActingTrack { target: layer.target.clone(), ..Default::default() });
                }
            }
        }
        let contacts = req.contacts.take();
        let choreography = req.choreography.take();
        if let Some(list) = &contacts {
            let props = crate::contact::bake(
                list,
                req.actors.as_deref().unwrap_or_default(),
                req.acting.get_or_insert_with(Vec::new),
            )?;
            req.actors.get_or_insert_with(Vec::new).extend(props);
        }
        let path = &req.scene_path;
        let mut doc = load(path)?;
        if let Some(list) = &contacts {
            crate::contact::check_scene(list, &doc)?;
        }
        // The scene-level stage may be edited alone; it is kept across direction edits.
        let stage_input = args.get("stage");
        let atmosphere_input = args.get("atmosphere");
        let materials_input = args.get("materials");
        let finish_input = args.get("finish");
        let save = (req.cameras.is_some() || stage_input.is_some() || atmosphere_input.is_some() || materials_input.is_some() || finish_input.is_some())
            && !req.preview;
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
                acting: req.acting.unwrap_or_default(),
                secondary: req.secondary.unwrap_or_default(),
                footing: req.footing.unwrap_or_default(),
                lighting: req.lighting,
                terrain: req.terrain,
                strands: req.strands.unwrap_or_default(),
                facial: req.facial.unwrap_or_default(),
                presence: req.presence.unwrap_or_default(),
                garments: req.garments.unwrap_or_default(),
            });
        } else if req.lens.is_some() || req.camera_rail.is_some() || req.actors.is_some() || req.acting.is_some() || req.cuts.is_some() || req.effects.is_some()
            || req.secondary.is_some() || req.strands.is_some() || req.footing.is_some() || req.footing_auto.is_some() || req.lighting.is_some() || req.terrain.is_some() || req.facial.is_some() || req.presence.is_some() || req.garments.is_some() || choreography.is_some() {
            return Err("Include the complete camera track to edit".into());
        }
        // Opt-in choreography compiles into ordinary tracks before plant detection and
        // validation, so both see exactly what will be saved.
        let mut choreo_compiled = None;
        if let Some(c) = &choreography {
            let (compiled, auto) = crate::choreo::apply(&mut doc, c)?;
            if !auto.is_empty() {
                req.footing_auto.get_or_insert_with(Vec::new).extend(auto);
            }
            choreo_compiled = Some(compiled);
        }
        if let Some(director) = deferred.take() {
            let mut r = crate::film::compile_in_scene(&mut doc, director, req.format, req.framing, req.times.as_deref())?;
            if let Some(mut e) = editorial_report.take() {
                let compiled = doc.cinematic_track.as_ref().map(|t| t.cuts.clone()).unwrap_or_default();
                e["matches_plan"] = json!(e["cuts"] == json!(compiled));
                e["compiled_cuts"] = json!(compiled);
                r.editorial = Some(e);
            }
            report = Some(r);
        }
        let mut detection = None;
        if let Some(requests) = req.footing_auto {
            if requests.is_empty() {
                return Err("footing_auto needs at least one actor".into());
            }
            // Poses are read only from a valid timeline; detected plants are merged and the
            // whole track is validated again before anything is saved.
            movie::validate(&doc)?;
            let found = luro_render::footing::detect_in_scene(&doc, &requests)?;
            if let Some(t) = &mut doc.cinematic_track {
                t.footing.extend(found.iter().map(|d| d.track.clone()));
            }
            detection = Some(found);
        }
        if let Some(t) = &doc.cinematic_track {
            for a in t.terrain.iter().flat_map(|g| &g.actors) {
                if t.footing_for(&a.target).is_none() {
                    return Err(format!("Terrain actor {} needs footing or footing_auto plants", a.target));
                }
            }
        }
        if let Some(input) = stage_input {
            crate::stage::apply(&mut doc, input)?;
        }
        if let Some(input) = atmosphere_input {
            crate::atmosphere::apply(&mut doc, input)?;
        }
        if let Some(input) = materials_input {
            crate::materials::apply(&mut doc, input)?;
        }
        if let Some(input) = finish_input {
            crate::finish::apply(&mut doc, input)?;
        }
        let duration = movie::validate(&doc)?;
        let contact_report = match &contacts {
            Some(list) => Some(crate::contact::report(list, &doc)?),
            None => None,
        };
        let choreo_report = match (&choreography, &choreo_compiled) {
            (Some(c), Some(compiled)) => Some(crate::choreo::report(c, compiled, &doc)?),
            _ => None,
        };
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
        let mut meta = json!({"track":doc.cinematic_track,"duration":duration,"format":req.format,"framing":req.framing,"sizes":req.format.sizes(360),"times":req.times,"saved":save,"editor_live_synced":synced,"director":report,"footing_detection":detection});
        if let Some(r) = lipsync_report {
            meta["lipsync"] = json!(r);
        }
        if let Some(s) = crate::stage::report(&doc) {
            meta["stage"] = s;
        }
        if let Some(a) = crate::atmosphere::report(&doc) {
            meta["atmosphere"] = a;
        }
        if let Some(m) = crate::materials::report(&doc) {
            meta["materials"] = m;
        }
        if let Some(f) = crate::finish::report(&doc) {
            meta["finish"] = f;
        }
        if let Some(t) = doc.cinematic_track.as_ref().filter(|t| !t.facial.is_empty()) {
            meta["facial"] = crate::acting::facial_report(t);
        }
        if doc.cinematic_track.as_ref().is_some_and(|t| !t.presence.is_empty()) {
            meta["presence"] = crate::presence::report(&doc)?;
        }
        if let Some(ink) = ink_report(&doc) {
            meta["ink"] = ink;
        }
        if let Some(c) = contact_report {
            meta["contacts"] = c;
        }
        if let Some(c) = choreo_report {
            meta["choreography"] = c;
        }
        if req.motion_audit {
            meta["motion_audit"] = crate::motion_audit::report(&doc, duration);
        }
        if req.surface_audit {
            meta["surface_audit"] = crate::surface_audit::report(&doc);
        }
        if let Some(options) = &pose_audit {
            meta["pose_audit"] = crate::pose_audit::report(&doc, options)?;
        }
        if let Some(options) = &gait_audit {
            meta["gait_audit"] = crate::gait_audit::report(&doc, options)?;
        }
        if let Some(options) = &motion_quality {
            meta["motion_quality"] = crate::motion_quality::report(&doc, options)?;
        }
        if let Some(options) = &preflight {
            meta["preflight"] =
                crate::preflight::run(&doc, duration, &req.format.sizes(360), req.framing, options)?;
        }
        if let Some(options) = &continuity {
            meta["continuity"] = crate::continuity::audit(&doc, duration, &req.format.sizes(360), req.framing, options, director_focus.as_deref())?;
        }
        Ok(images(meta, frames))
    }
}

/// Summary of the pen ink a scene writes, or `None` when it has none.
fn ink_report(doc: &SceneDocument) -> Option<Value> {
    let world = luro_core::LuroWorld::from_scene(doc);
    if !luro_render::ink::has_ink(&world) {
        return None;
    }
    let mut cache = luro_render::attach::RigCache::new();
    let mut clips = luro_render::attach::MotionClips::new();
    let all = luro_render::ink::strokes(&world, &mut cache, &mut clips);
    let out: Vec<Value> = all
        .iter()
        .map(|a| {
            let points: Vec<[f32; 3]> = a.strokes.iter().flatten().map(|p| p.position).collect();
            let length: f32 = a
                .strokes
                .iter()
                .flat_map(|s| s.windows(2))
                .map(|w| {
                    let d = [0, 1, 2].map(|i| w[1].position[i] - w[0].position[i]);
                    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
                })
                .sum();
            let lo = [0, 1, 2].map(|i| points.iter().map(|p| p[i]).fold(f32::MAX, f32::min));
            let hi = [0, 1, 2].map(|i| points.iter().map(|p| p[i]).fold(f32::MIN, f32::max));
            json!({"target":a.actor,"limb":a.plan.limb,"strokes":a.strokes.len(),"points":points.len(),
                "length_m":length,
                "contacts":a.strokes.iter().map(|s| [s[0].time, s[s.len() - 1].time]).collect::<Vec<_>>(),
                "extent_min":if points.is_empty() { Value::Null } else { json!(lo) },
                "extent_max":if points.is_empty() { Value::Null } else { json!(hi) }})
        })
        .collect();
    Some(json!(out))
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
        #[serde(default)]
        preflight_only: bool,
        #[serde(default)]
        preflight: Option<Value>,
    }
    let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    if req.preflight.is_some() && !req.preflight_only {
        return Err("preflight options need preflight_only:true; luro_export_video never combines a preflight with a render".into());
    }
    let options = crate::preflight::parse(req.preflight.as_ref())?;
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
    if req.preflight_only {
        // Report only: no rendering, no FFmpeg and no file is created.
        let duration = movie::validate(&doc)?;
        let sizes: Vec<(u32, u32)> = outputs.iter().map(|o| (o.width, o.height)).collect();
        let report = crate::preflight::run(&doc, duration, &sizes, req.framing, &options.unwrap_or_default())?;
        let planned: Vec<Value> = outputs
            .iter()
            .map(|o| json!({"path":o.path,"width":o.width,"height":o.height,"exists":o.path.exists()}))
            .collect();
        return Ok(json!({"preflight":report,"rendered":false,"files_written":[],"planned_outputs":planned,"fps":fps,"framing":req.framing}));
    }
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

    #[test]
    fn acting_and_imported_lipsync_validate_preview_and_save() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_acting_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        for (name, uri, x) in [("Mara", "builtin://mara", 0.), ("Cup", "builtin://cube", 0.6)] {
            let mut e = luro_core::EntityBlueprint::new(name);
            e.transform.position.x = x;
            e.mesh = Some(luro_core::MeshComponent::primitive(uri, [1.; 4]));
            doc.entities.push(e);
        }
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let req = json!({"scene_path":path,"preview":true,
            "cameras":[{"time":0,"camera_pos":[0,1.5,3],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":3,"camera_pos":[0.5,1.5,3],"camera_target":[0,1,0],"fov_degrees":40}],
            "actors":[{"target":"Mara","keys":[{"time":0,"position":[0,0.85,0],"clip":"Idle"}]}],
            "acting":[{"target":"Mara","crossfade":0.3,
                "reach":[{"time":0.5,"limb":"right_arm","target":{"position":[0,0.9,0],"relative_to":"Cup"},"grip":0.8},
                    {"time":2,"limb":"left_leg","target":{"position":[0.1,0.05,0.1]},"plant":true}],
                "gaze":[{"time":0,"target":{"position":[0,1.2,0],"relative_to":"Cup"}}],
                "face":[{"time":0,"expression":"smile","weight":0.6}],
                "blinks":[1.2],
                "motions":[{"time":1,"source":"builtin://elias","clip":"Act","fade":0.3}]}],
            "lipsync":[{"target":"Mara","time":0.4,"alignment":{"characters":["H","o","l","a"],
                "character_start_times_seconds":[0,0.08,0.16,0.24],"character_end_times_seconds":[0.08,0.16,0.24,0.4]}}]});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let meta: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let visemes = meta["track"]["acting"][0]["visemes"].as_array().unwrap();
        assert_eq!(visemes[0]["viseme"], "o");
        assert!((visemes[0]["time"].as_f64().unwrap() - 0.48).abs() < 1e-4);
        let mut save = req.clone();
        save["preview"] = json!(false);
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap().cinematic_track.unwrap();
        assert_eq!(saved.acting.len(), 1);
        assert_eq!(saved.acting[0].motions[0].clip, "Act");
        assert!(!saved.acting[0].visemes.is_empty());
        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/acting/0/gaze/0/target/relative_to", json!("Ghost")),
            ("/acting/0/motions/0/clip", json!("Missing")),
            ("/acting/0/reach/0/grip", json!(2)),
            ("/lipsync/0/target", json!("Cup")),
            ("/lipsync/0/alignment/character_start_times_seconds/2", json!(0.01)),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        assert!(server.direct(&json!({"scene_path":path,"acting":[]})).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn facial_closeup_example_previews_saves_reloads_and_refuses_bad_data() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_facial_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Elias");
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://elias", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let example: Value = serde_json::from_str(include_str!("../studio/facial-closeup.json")).unwrap();
        let mut req = example["request"].clone();
        req["scene_path"] = json!(path);
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview does not save");
        let meta: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let line = &meta["lipsync"][0];
        assert_eq!(line["articulated"], true);
        assert_eq!(line["report"]["ignored"].as_array().unwrap().len(), 1, "{line}");
        assert_eq!(line["report"]["pauses"].as_array().unwrap().len(), 1, "{line}");
        assert!((line["first_key"].as_f64().unwrap() - 1.3).abs() < 1e-4, "{line}");
        let facial = &meta["facial"][0];
        assert_eq!(facial["target"], "Elias");
        assert!(facial["closures"].as_array().unwrap().len() >= 3, "{facial}");
        assert!(facial["layer_neutral_after"].as_f64().unwrap() < 3.6);
        assert_eq!(out["content"].as_array().unwrap().len(), 1 + 5, "one frame per time");
        let mut save = req.clone();
        save["preview"] = json!(false);
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap().cinematic_track.unwrap();
        assert_eq!(saved.facial.len(), 1);
        assert_eq!(saved.facial[0].emotions.len(), 2);
        assert!(saved.facial[0].speech.is_some());
        assert!(!saved.acting[0].visemes.is_empty());
        let reloaded = SceneDocument::load_from_file(&path).unwrap();
        assert_eq!(reloaded.cinematic_track.unwrap(), saved, "reload is stable");
        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/facial/0/target", json!("Ghost")),
            ("/facial/0/darts/0/yaw", json!(40)),
            ("/facial/0/micro/0/weight", json!(0.9)),
            ("/facial/0/emotions/0/end", json!(9)),
            ("/lipsync/0/articulation/pause", json!(0.01)),
            ("/lipsync/0/alignment/characters/2", json!("x")),
            ("/lipsync/0/alignment/character_start_times_seconds/5", json!(f64::NAN)),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        let mut silent = save.clone();
        silent.as_object_mut().unwrap().remove("lipsync");
        assert!(server.direct(&silent).is_err(), "speech needs imported visemes");
        let mut unknown = save.clone();
        unknown["facial"][0]["smirk"] = json!(1);
        assert!(server.direct(&unknown).is_err());
        assert!(server.direct(&json!({"scene_path":path,"facial":[]})).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn lantern_grip_example_seats_the_lantern_and_directs_a_grasp() {
        use luro_core::asset_studio as lib;
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/lantern-grip.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            let mut m = manifest.clone();
            // Generated GLBs are not in git; the built-in lantern exercises the same path.
            if m["kind"] == "accessory" {
                m["mesh"] = json!("builtin://lantern");
            }
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), m.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let mut placed = None;
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                args["project_dir"] = json!(root);
                let out = server.assets_3d(&args).unwrap();
                if let Some(a) = out["attachments"].as_array().and_then(|a| a.first()) {
                    placed = Some(a.clone());
                }
            } else {
                assert_eq!(step["tool"], "luro_direct_3d");
                args["scene_path"] = json!(scene);
                server.direct(&args).unwrap();
            }
        }
        let placed = placed.expect("lantern attached");
        let documented = &example["manifests"]["storm_lantern.json"]["attach"];
        for (field, tolerance) in [("offset", 5e-4), ("rotation_degrees", 0.05)] {
            for i in 0..3 {
                let got = placed[field][i].as_f64().unwrap();
                let want = documented[field][i].as_f64().unwrap();
                assert!((got - want).abs() < tolerance, "{field}[{i}] {got} vs {want}");
            }
        }
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        assert!(saved.attachments.iter().any(|a| a.entity == "Mara.storm_lantern"));
        let track = saved.cinematic_track.unwrap();
        assert_eq!(track.acting[0].reach.iter().filter(|k| k.grasp.is_some()).count(), 3);

        let apply = |extra: Value| {
            let mut args = json!({"op":"assets_apply","scene":"scenes/camp.lscene","actor":"Mara","project_dir":root,"preview":true});
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
            server.assets_3d(&args)
        };
        assert!(apply(json!({"id":"hand_lantern","grip_socket":true})).is_ok());
        assert!(apply(json!({"id":"back_banner","grip_socket":true}))
            .unwrap_err()
            .contains("grip_socket"));
        assert!(apply(json!({"id":"hand_lantern","grip_socket":true,"grip_radius":0.5})).is_err());
        assert!(apply(json!({"id":"hand_lantern","grip_radius":0.02})).is_err());

        let mut direction = example["requests"][2]["arguments"].clone();
        direction["scene_path"] = json!(scene);
        direction["preview"] = json!(true);
        assert!(server.direct(&direction).is_ok());
        for (pointer, value) in [
            ("/acting/0/reach/1/grasp/radius", json!(0.2)),
            ("/acting/0/reach/2/grasp/wrist/0", json!(95)),
            ("/acting/0/reach/3/grasp/amount", json!(-0.5)),
        ] {
            let mut bad = direction.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
        }
        let mut unknown = direction.clone();
        unknown["acting"][0]["reach"][1]["grasp"]["curl"] = json!(1);
        assert!(server.direct(&unknown).is_err(), "unknown grasp field");
        let mut leg = direction.clone();
        leg["acting"][0]["reach"][3]["limb"] = json!("left_leg");
        assert!(server.direct(&leg).is_err(), "legs cannot grasp");

        let (acting, _) = crate::acting::schema();
        let grasp = acting
            .pointer("/items/properties/reach/items/properties/grasp")
            .unwrap();
        assert_eq!(grasp["additionalProperties"], false);
        assert_eq!(grasp["properties"]["radius"]["maximum"], 0.05);
        let mut tools = vec![json!({"name":"luro_library_3d","description":"","inputSchema":{"properties":{}}})];
        crate::assets::extend(&mut tools);
        assert!(tools[0]["inputSchema"]["properties"]["grip_socket"].is_object());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pen_writing_example_seats_the_pen_and_writes_on_the_paper() {
        use luro_core::acting::Limb;
        use luro_core::asset_studio as lib;
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/pen-writing.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            let mut m = manifest.clone();
            // Generated GLBs are not in git; a built-in prop exercises the same socket path.
            if m["kind"] == "accessory" {
                m["mesh"] = json!("builtin://lantern");
            }
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), m.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let (mut placed, mut previewed) = (None, None);
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                args["project_dir"] = json!(root);
                let out = server.assets_3d(&args).unwrap();
                if let Some(a) = out["attachments"].as_array().and_then(|a| a.first()) {
                    placed = Some(a.clone());
                }
            } else {
                args["scene_path"] = json!(scene);
                let before = std::fs::read(&scene).unwrap();
                let mut preview = args.clone();
                preview["preview"] = json!(true);
                let out = server.direct(&preview).unwrap();
                assert_eq!(std::fs::read(&scene).unwrap(), before, "preview never saves");
                let meta: Value =
                    serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
                previewed = Some(meta["track"]["acting"].clone());
                server.direct(&args).unwrap();
            }
        }
        let placed = placed.expect("pen attached");
        let documented = &example["manifests"]["writing_pen.json"]["attach"];
        for (field, tolerance) in [("offset", 5e-4), ("rotation_degrees", 0.05)] {
            for i in 0..3 {
                let got = placed[field][i].as_f64().unwrap();
                let want = documented[field][i].as_f64().unwrap();
                assert!((got - want).abs() < tolerance, "{field}[{i}] {got} vs {want}: {placed}");
            }
        }
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        assert!(saved.attachments.iter().any(|a| a.entity == "Mara.writing_pen"));
        let track = saved.cinematic_track.clone().unwrap();
        assert_eq!(
            serde_json::to_value(&track.acting).unwrap(),
            previewed.unwrap(),
            "the saved acting equals the preview"
        );
        let acting = &track.acting[0];
        let pens: Vec<_> = acting.reach.iter().filter_map(|k| k.grasp.and_then(|g| g.pen)).collect();
        assert_eq!(pens.len(), 6);
        assert!(pens.iter().all(|p| *p == luro_core::pen::PenGrip::default()), "documented values are the defaults");

        // Measured from the attached pen entity, which follows the final drawn hand.
        let world = luro_core::LuroWorld::from_scene(&saved);
        let mut cache = luro_render::attach::RigCache::new();
        let (mut path, mut paper) = (0f32, 0f32);
        for i in 0..=48 {
            let t = 1.0 + i as f32 * 0.025;
            let m = luro_render::attach::evaluate(&world, Some(t), 0., &mut cache)["Mara.writing_pen"];
            let tip = m.w_axis.truncate();
            let s = acting.reach(Limb::RightArm, t).unwrap();
            let want = glam::Vec3::from_array(s.from.target.position)
                .lerp(glam::Vec3::from_array(s.to.target.position), s.u);
            path = path.max((tip - want).length());
            paper = paper.max((tip.y - 1.05).abs());
        }
        assert!(
            path < 0.002 && paper < 0.002,
            "attached pen tip vs path {:.2} mm, vs paper {:.2} mm",
            path * 1e3,
            paper * 1e3
        );

        let mut direction = example["requests"][2]["arguments"].clone();
        direction["scene_path"] = json!(scene);
        let before = std::fs::read(&scene).unwrap();
        let refused = |bad: &Value, what: &str| {
            let err = server.direct(bad).expect_err(what);
            assert_eq!(std::fs::read(&scene).unwrap(), before, "{what} leaves the scene untouched");
            err
        };
        for (pointer, value) in [
            ("/acting/0/reach/1/grasp/pen/radius", json!(0.02)),
            ("/acting/0/reach/2/grasp/pen/incline", json!(10)),
            ("/acting/0/reach/3/grasp/pen/paper", json!([0, 0, 0])),
            ("/acting/0/reach/4/grasp/pen/heading", json!(400)),
            ("/acting/0/reach/5/grasp/pen/tip", json!(0.5)),
        ] {
            let mut bad = direction.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            refused(&bad, pointer);
        }
        let mut bad = direction.clone();
        bad["acting"][0]["reach"][2]["grasp"]["upright"] = json!(true);
        refused(&bad, "upright with a pen");
        let mut bad = direction.clone();
        bad["acting"][0]["reach"][2]["grasp"]["pen"]["length"] = json!(0.14);
        refused(&bad, "unknown pen field");
        let mut bad = direction.clone();
        bad["acting"][0]["reach"][0]["grasp"] = json!({});
        refused(&bad, "cylinder grasp next to a pen key");
        let mut bad = direction.clone();
        bad["acting"][0]["reach"][3]["target"]["position"][2] = json!(1.8);
        let err = refused(&bad, "unreachable stroke");
        assert!(err.contains("unreachable"), "{err}");

        let apply = |extra: Value| {
            let mut args = json!({"op":"assets_apply","scene":"scenes/camp.lscene","actor":"Mara","project_dir":root,"preview":true});
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
            server.assets_3d(&args)
        };
        assert!(apply(json!({"id":"hand_lantern","pen_socket":true})).is_ok());
        assert!(apply(json!({"id":"back_banner","pen_socket":true})).unwrap_err().contains("pen_socket"));
        assert!(apply(json!({"id":"hand_lantern","pen_socket":true,"pen_radius":0.02})).is_err());
        assert!(apply(json!({"id":"hand_lantern","pen_tip":0.02})).is_err());
        assert!(apply(json!({"id":"hand_lantern","pen_socket":true,"grip_socket":true})).is_err());
        assert_eq!(std::fs::read(&scene).unwrap(), before);

        let (schema, _) = crate::acting::schema();
        let pen = schema
            .pointer("/items/properties/reach/items/properties/grasp/properties/pen")
            .unwrap();
        assert_eq!(pen["additionalProperties"], false);
        assert_eq!(pen["properties"]["radius"]["maximum"], 0.01);
        let mut tools = vec![json!({"name":"luro_library_3d","description":"","inputSchema":{"properties":{}}})];
        crate::assets::extend(&mut tools);
        assert!(tools[0]["inputSchema"]["properties"]["pen_socket"].is_object());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn pen_signature_recipe_keeps_the_grip_and_inks_above_the_desk() {
        use glam::Vec3;
        use luro_core::acting::Limb;
        use luro_core::asset_studio as lib;
        use luro_render::attach::{drawn_pose, evaluate, MotionClips, RigCache};
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/pen-signature.json")).unwrap();
        let writing: Value =
            serde_json::from_str(include_str!("../studio/pen-writing.json")).unwrap();
        assert_eq!(example["manifests"], writing["manifests"], "same manifests as pen-writing");
        for i in 0..2 {
            assert_eq!(example["requests"][i], writing["requests"][i], "same asset request {i}");
        }
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            let mut m = manifest.clone();
            // Generated GLBs are not in git; a built-in prop exercises the same socket path.
            if m["kind"] == "accessory" {
                m["mesh"] = json!("builtin://lantern");
            }
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), m.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let mut previewed = None;
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                args["project_dir"] = json!(root);
                server.assets_3d(&args).unwrap();
            } else {
                args["scene_path"] = json!(scene);
                let before = std::fs::read(&scene).unwrap();
                let mut preview = args.clone();
                preview["preview"] = json!(true);
                let out = server.direct(&preview).unwrap();
                assert_eq!(std::fs::read(&scene).unwrap(), before, "preview never saves");
                let meta: Value =
                    serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
                previewed = Some((meta["track"]["acting"].clone(), meta["ink"].clone()));
                server.direct(&args).unwrap();
            }
        }
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        let track = saved.cinematic_track.clone().unwrap();
        let (acting_preview, ink_preview) = previewed.unwrap();
        let from_preview: Vec<luro_core::ActingTrack> =
            serde_json::from_value(acting_preview.clone()).unwrap();
        for (i, (p, s)) in from_preview.iter().zip(&track.acting).enumerate() {
            for (k, (a, b)) in p.reach.iter().zip(&s.reach).enumerate() {
                assert_eq!(a, b, "acting {i} reach key {k}: preview vs saved");
            }
            assert_eq!(p, s, "acting {i}: preview vs saved");
        }
        assert_eq!(from_preview.len(), track.acting.len());
        let acting = &track.acting[0];
        assert!(
            acting.reach.iter().all(|k| k.weight == 1.
                && k.grasp.and_then(|g| g.pen).and_then(|p| p.ink).is_some()),
            "every key holds the inked pen at full weight"
        );
        let end = track.duration();
        assert!((end - 4.8).abs() < 1e-4 && acting.reach.last().unwrap().time >= end - 1e-4);

        let world = luro_core::LuroWorld::from_scene(&saved);
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        let rig = luro_render::SkinnedAsset::load_character("builtin://mara").unwrap();
        let bone = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap_or_else(|| panic!("bone {n}"));
        let (upper, fore, hand) = (bone("UpperArm.R"), bone("Forearm.R"), bone("Hand.R"));
        let under = |mut i: usize, top: usize| loop {
            if i == top {
                return true;
            }
            match rig.bones[i].parent {
                Some(p) if p < i => i = p,
                _ => return false,
            }
        };
        const NAMES: [&str; 5] = ["body", "upper arm", "forearm", "palm", "fingers"];
        let region: Vec<usize> = rig
            .vertices
            .iter()
            .map(|v| {
                let k = (0..4).max_by(|&a, &b| v.weights[a].total_cmp(&v.weights[b])).unwrap();
                let d = v.joints[k] as usize;
                if under(d, hand) {
                    if d == hand { 3 } else { 4 }
                } else if under(d, fore) {
                    2
                } else if under(d, upper) {
                    1
                } else {
                    0
                }
            })
            .collect();
        let in_desk = |q: Vec3| q.x.abs() <= 0.75 && (0.14..=0.78).contains(&q.z);
        let in_paper = |q: Vec3| (-0.22..=0.07).contains(&q.x) && (0.215..=0.425).contains(&q.z);
        let (mut desk, mut desk_at, mut desk_region) = (f32::MAX, 0f32, 0usize);
        let (mut paper_clear, mut body_desk) = (f32::MAX, f32::MAX);
        let (mut shaft, mut above) = ([f32::MAX; 5], [f32::MAX; 5]);
        let (mut path, mut contact_err, mut first_tip, mut view_angle) = (0f32, 0f32, 0f32, 180f32);
        let mut framed = true;
        let mut miss = String::new();
        let mut worst_finger = (f32::MAX, 0f32, 0f32, String::new());
        for i in 0..=240 {
            let t = i as f32 * 0.02;
            let m = evaluate(&world, Some(t), 0., &mut cache)["Mara.writing_pen"];
            let tip = m.w_axis.truncate();
            let up = m.y_axis.truncate().normalize();
            if i == 0 {
                first_tip = tip.y;
            }
            let s = acting.reach(Limb::RightArm, t).unwrap();
            let want = Vec3::from_array(s.from.target.position)
                .lerp(Vec3::from_array(s.to.target.position), s.u);
            path = path.max((tip - want).length());
            if s.from.target.position[1] == 1.05 && s.to.target.position[1] == 1.05 {
                contact_err = contact_err.max((tip.y - 1.05).abs());
            }
            let (_, model, pose) = drawn_pose(&world, t, &mut cache, &mut clips, "Mara").unwrap();
            for (v, &r) in rig.vertices.iter().zip(&region) {
                let b = Vec3::from_array(v.base.position);
                let (mut q, mut sum) = (Vec3::ZERO, 0.);
                for k in 0..4 {
                    let w = v.weights[k];
                    if w > 0. {
                        q += pose[v.joints[k] as usize].transform_point3(b) * w;
                        sum += w;
                    }
                }
                let q = model.transform_point3(if sum > 0. { q / sum } else { b });
                if in_desk(q) && q.y > 1.008 {
                    body_desk = body_desk.min(q.y - 1.048);
                    if r > 0 && q.y - 1.048 < desk {
                        (desk, desk_at, desk_region) = (q.y - 1.048, t, r);
                    }
                }
                if r > 0 && in_paper(q) {
                    paper_clear = paper_clear.min(q.y - 1.05);
                }
                if r >= 2 {
                    let d = q - tip;
                    let a = d.dot(up);
                    if (0.0..=0.14).contains(&a) {
                        let g = (d - up * a).length() - 0.005;
                        shaft[r] = shaft[r].min(g);
                        if a >= 0.04 {
                            above[r] = above[r].min(g);
                        }
                        if r == 4 && g < worst_finger.0 {
                            let k = (0..4).max_by(|&x, &y| v.weights[x].total_cmp(&v.weights[y])).unwrap();
                            worst_finger = (g, a, t, rig.bones[v.joints[k] as usize].name.clone());
                        }
                    }
                }
            }
            let cam = track.sample(t).unwrap();
            let (eye, aim) = (Vec3::from_array(cam.camera_pos), Vec3::from_array(cam.camera_target));
            let fwd = (aim - eye).normalize();
            let right = fwd.cross(Vec3::Y).normalize();
            let camup = right.cross(fwd);
            let half = (cam.fov_degrees.to_radians() * 0.5).tan() * 0.9;
            for (n, p) in [tip, tip + up * 0.14, m.transform_point3(Vec3::new(0., 0.03, 0.))].into_iter().enumerate() {
                let d = p - eye;
                let z = d.dot(fwd);
                let (vy, vx) = ((d.dot(camup) / z) / half, (d.dot(right) / z) / (half * 16. / 9.));
                if z <= 0.05 || vy.abs() >= 1. || vx.abs() >= 1. {
                    if framed {
                        miss = format!("point {n} at {t:.2} s: x {vx:.2}, y {vy:.2} of the safe frame");
                    }
                    framed = false;
                }
            }
            view_angle = view_angle.min(up.dot(fwd).abs().clamp(0., 1.).acos().to_degrees());
        }
        let all = luro_render::ink::strokes(&world, &mut cache, &mut clips);
        assert_eq!(all.len(), 1, "one inked arm");
        let a = &all[0];
        let points: Vec<_> = a.strokes.iter().flatten().collect();
        let length: f32 = a
            .strokes
            .iter()
            .flat_map(|s| s.windows(2))
            .map(|w| (Vec3::from_array(w[1].position) - Vec3::from_array(w[0].position)).length())
            .sum();
        let (first_ink, last_ink) = (
            points.first().map_or(-1., |p| p.time),
            points.last().map_or(-1., |p| p.time),
        );
        let written = |t: f32, c: &mut RigCache, k: &mut MotionClips| luro_render::ink::written(&world, t, c, k);
        let report = format!(
            "tip path {:.2} mm, contact {:.2} mm, first tip height {:.3} m; arm vs desk {:.1} mm ({} at {:.2} s), arm vs paper {:.1} mm, whole body vs desk {:.1} mm; shaft gap over the barrel (forearm, palm, fingers) {:.1}/{:.1}/{:.1} mm, above the fingers {:.1}/{:.1}/{:.1} mm; ink {} strokes, {} points, {:.1} mm long, {:.2}..{:.2} s; camera framed {framed}, closest view angle to the shaft {:.0} deg",
            path * 1e3, contact_err * 1e3, first_tip, desk * 1e3, NAMES[desk_region], desk_at, paper_clear * 1e3, body_desk * 1e3,
            shaft[2] * 1e3, shaft[3] * 1e3, shaft[4] * 1e3, above[2] * 1e3, above[3] * 1e3, above[4] * 1e3,
            a.strokes.len(), points.len(), length * 1e3, first_ink, last_ink, view_angle
        ) + &format!("; deepest finger {:.1} mm on {} at {:.1} mm along the shaft ({:.2} s); {miss}", worst_finger.0 * 1e3, worst_finger.3, worst_finger.1 * 1e3, worst_finger.2);
        assert!(written(0.6, &mut cache, &mut clips).is_empty(), "no ink before contact: {report}");
        assert!(!written(2.0, &mut cache, &mut clips).is_empty(), "ink while signing: {report}");
        let after = written(4.3, &mut cache, &mut clips);
        assert_eq!(after, written(4.8, &mut cache, &mut clips), "no ink after the lift: {report}");
        assert_eq!(after[0].2.len(), a.strokes.len());
        assert!(points.iter().all(|p| in_paper(Vec3::from_array(p.position))), "ink stays on the sheet: {report}");
        assert_eq!(ink_preview[0]["strokes"], json!(a.strokes.len()), "preview reports the ink");
        assert!(first_tip > 1.09, "starts above the page: {report}");
        assert!(path < 0.003 && contact_err < 0.0015, "tip on its path: {report}");
        assert!(first_ink > 0.8 && last_ink < 4.14 && length > 0.2, "signature ink: {report}");
        assert!(desk > 0.001 && paper_clear > 0.001 && body_desk > 0., "hand, forearm and body stay out of the desk: {report}");
        assert!(shaft[2] > 0.002 && shaft[3] > 0., "shaft clears palm and forearm: {report}");
        assert!(above[4] > -0.0025, "no finger deep inside the barrel above the pads: {report}");
        assert!(shaft[4] > -0.0025, "no finger deep inside the shaft: {report}");
        assert!(framed && view_angle > 45., "camera sees tip, shaft and fingers: {report}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn director_secondary_and_lighting_preview_save_and_validate() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_director_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        for (name, uri, x) in [("Mara", "builtin://mara", -1.), ("Elias", "builtin://elias", 1.)] {
            let mut e = luro_core::EntityBlueprint::new(name);
            e.transform.position.x = x;
            e.mesh = Some(luro_core::MeshComponent::primitive(uri, [1.; 4]));
            doc.entities.push(e);
        }
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let req = json!({"scene_path":path,"preview":true,"times":[3],
            "actors":[{"target":"Mara","keys":[{"time":0,"position":[-1,0.85,0],"clip":"Idle"},{"time":8,"position":[-1,0.85,2],"clip":"Idle"}]},
                {"target":"Elias","keys":[{"time":0,"position":[1,0.85,0]},{"time":8,"position":[1,0.85,2]}]}],
            "director":{"duration":8,"min_shot":1.5,"cues":[
                {"time":1.5,"speaker":"Mara","text":"Hola"},
                {"time":3.5,"speaker":"Elias","emotion":"fear"},
                {"time":5.5,"speaker":"Narrator","duration":2,"text":"Later"}],
                "blockers":[{"center":[0,1,-3],"radius":0.4,"height":3,"name":"pillar"}]},
            "secondary":[{"target":"Mara","chains":[{"bones":["UpperArm.L","Forearm.L"]}],
                "colliders":[{"from":"Hips","to":"Head","radius":0.12}],"breathing":{},"idle":{"seed":2}}],
            "lighting":{"look":"suspense","rig":{"subject":"Mara"},"fog":{"density":0.04},"shadow_softness":0.5}});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(out["content"].as_array().unwrap().len(), 2, "one storyboard frame");
        let meta: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(meta["track"]["cuts"], json!([1.5, 3.5, 5.5]));
        assert_eq!(meta["director"]["shots"][3]["kind"], "narration");
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap().cinematic_track.unwrap();
        assert_eq!(saved.secondary.len(), 1);
        assert_eq!(saved.lighting.as_ref().unwrap().look, luro_core::grade::Look::Suspense);
        assert!(saved.keyframes.iter().any(|k| k.subtitle == "Hola"));
        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/lighting/rig/subject", json!("Ghost")),
            ("/lighting/fog/density", json!(5)),
            ("/secondary/0/chains/0/bones/0", json!("Hair1")),
            ("/secondary/0/target", json!("Ghost")),
            ("/director/cues/0/speaker", json!("Ghost")),
            ("/director/min_shot", json!(0.1)),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        let mut both = save.clone();
        both["cuts"] = json!([2]);
        assert!(server.direct(&both).is_err());
        assert!(server.direct(&json!({"scene_path":path,"lighting":{}})).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn director_visibility_example_previews_saves_reloads_and_matches_the_render_camera() {
        use luro_core::asset_studio as lib;
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value =
            serde_json::from_str(include_str!("../studio/director-visibility.json")).unwrap();
        for (file, m) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), m.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let mut outs = Vec::new();
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            match step["tool"].as_str().unwrap() {
                "luro_library_3d" => {
                    args["project_dir"] = json!(root);
                    server.assets_3d(&args).unwrap();
                }
                "luro_spawn_entity" => {
                    args["scene_path"] = json!(scene);
                    server.tool_spawn_entity(&args).unwrap();
                }
                "luro_direct_3d" => {
                    args["scene_path"] = json!(scene);
                    let before = std::fs::read(&scene).unwrap();
                    let out = server.direct(&args).unwrap_or_else(|e| panic!("{e}"));
                    if args["preview"] == true {
                        assert_eq!(before, std::fs::read(&scene).unwrap(), "preview never saves");
                    }
                    outs.push((args, out));
                }
                t => panic!("unexpected tool {t}"),
            }
        }
        let meta = |o: &Value| -> Value { serde_json::from_str(o["content"][0]["text"].as_str().unwrap()).unwrap() };
        let images = |o: &Value| o["content"].as_array().unwrap().iter().filter(|c| c["type"] == "image").count();
        let a = meta(&outs[0].1);
        assert_eq!(images(&outs[0].1), outs[0].0["times"].as_array().unwrap().len(), "one 9:16 frame per time");
        let vis = &a["director"]["visibility"];
        for name in ["BackWall", "Pillar", "Bench", "Ground"] {
            assert!(vis["occluders"].as_array().unwrap().iter().any(|o| o == name), "{name}: {vis}");
        }
        for s in vis["shots"].as_array().unwrap() {
            assert_eq!(s["clear"], 1.0, "{s}");
        }
        for f in vis["faces"].as_array().unwrap() {
            let h = f["above_origin"].as_f64().unwrap();
            assert!((0.4..1.1).contains(&h), "measured eye height {f}");
        }
        assert_eq!(a["track"]["camera_rail"], true);
        assert!(a["director"]["warnings"].as_array().unwrap().is_empty(), "{}", a["director"]["warnings"]);
        // The save stores exactly the previewed take, and it reloads.
        let track = SceneDocument::load_from_file(&scene).unwrap().cinematic_track.unwrap();
        let previewed: Vec<CinematicKeyframe> = serde_json::from_value(a["track"]["keyframes"].clone()).unwrap();
        assert_eq!(track.keyframes.len(), previewed.len(), "key count");
        if let Some(i) = (0..previewed.len()).find(|&i| track.keyframes[i] != previewed[i]) {
            panic!("key {i} differs: saved {:?} preview {:?}", track.keyframes[i], previewed[i]);
        }
        assert_eq!(json!(track.cuts), a["track"]["cuts"]);
        // Re-measure the saved take on the scene geometry at 24 fps with the camera that
        // storyboards and exports sample (9:16 native).
        let doc = load(scene.to_str().unwrap()).unwrap();
        let geo = crate::visibility::from_scene(&doc, &track.actors, track.duration()).unwrap();
        let shots = a["director"]["shots"].as_array().unwrap().clone();
        let names: Vec<&str> = track.actors.iter().map(|x| x.target.as_str()).collect();
        for i in 0..(track.duration() * 24.) as usize {
            let t = i as f32 / 24.;
            let cam = movie::preview_camera(&track, t, 9. / 16., movie::Framing::Native).unwrap();
            let s = track.sample(t).unwrap();
            assert_eq!(cam.position.to_array(), s.camera_pos);
            assert_eq!(cam.target.to_array(), s.camera_target);
            assert_eq!(cam.fov_degrees, s.fov_degrees, "native framing keeps the keyed lens");
            assert!(geo.enclosing(cam.position, 0.25).is_none(), "camera in a wall at {t}");
            let shot = shots.iter().rev().find(|x| x["start"].as_f64().unwrap() as f32 <= t).unwrap();
            let who: Vec<usize> = match shot["subject"].as_str() {
                Some(n) => vec![names.iter().position(|x| *x == n).unwrap()],
                None => vec![0, 1],
            };
            for k in who {
                let f = geo.face(k, t).unwrap();
                let d = f - cam.position;
                let end = cam.position + d * ((d.length() - 0.12) / d.length());
                assert!(geo.obstruction(cam.position, end).is_none(), "{} hidden at {t}", names[k]);
            }
        }
        // B is the classic director on the same set, for an A/B render.
        let b = meta(&outs[2].1);
        assert!(b["director"].get("visibility").is_none());
        let mut classic: CinematicTrack = serde_json::from_value(b["track"].clone()).unwrap();
        classic.actors = track.actors.clone();
        let b_shots = b["director"]["shots"].as_array().unwrap().clone();
        let mut hidden = 0;
        for i in 0..(classic.duration() * 24.) as usize {
            let t = i as f32 / 24.;
            let s = classic.sample(t).unwrap();
            let eye = glam::Vec3::from_array(s.camera_pos);
            let shot = b_shots.iter().rev().find(|x| x["start"].as_f64().unwrap() as f32 <= t).unwrap();
            let who: Vec<usize> = match shot["subject"].as_str() {
                Some(n) => vec![names.iter().position(|x| *x == n).unwrap()],
                None => vec![0, 1],
            };
            if who.into_iter().any(|k| {
                let d = geo.face(k, t).unwrap() - eye;
                geo.obstruction(eye, eye + d * ((d.length() - 0.12) / d.length())).is_some()
            }) {
                hidden += 1;
            }
        }
        assert!(hidden > 0, "take B should show the problem A solves; hidden frames: {hidden}");
        assert_ne!(b["track"]["camera_rail"], true, "classic keys keep classic easing");
        let before = std::fs::read(&scene).unwrap();
        let mut bad = outs[1].0.clone();
        bad["director"]["visibility"]["clearance"] = json!(9);
        assert!(server.direct(&bad).is_err());
        bad = outs[1].0.clone();
        bad["director"]["visibility"]["aspect"] = json!("square");
        assert!(server.direct(&bad).is_err());
        assert_eq!(before, std::fs::read(&scene).unwrap(), "refused requests never write");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn strand_example_requests_are_valid() {
        let example: Value =
            serde_json::from_str(include_str!("../studio/strands-scarf.json")).unwrap();
        let mut generated: Vec<String> = (1..=5).map(|i| format!("Scarf{i}")).collect();
        generated.extend(["HairL1", "HairL2", "HairR1", "HairR2", "Pendant1", "Pendant2"].map(String::from));
        let body = ["Spine", "Neck", "Head", "Chest"];
        let mut tracks = 0;
        for request in example["requests"].as_array().unwrap() {
            let args = &request["arguments"];
            if request["tool"] == "luro_direct_3d" {
                let xs: Vec<f64> = args["actors"][0]["keys"].as_array().unwrap().iter()
                    .map(|k| k["position"][0].as_f64().unwrap()).collect();
                assert_eq!(xs, vec![-8.4, -7.0, -5.6, -5.6]);
            }
            let Some(list) = args.get("strands") else { continue };
            let list: Vec<luro_core::StrandTrack> = serde_json::from_value(list.clone()).unwrap();
            for track in &list {
                track.validate().unwrap();
                for bone in track.strands.iter().flat_map(|s| &s.bones) {
                    assert!(generated.contains(bone), "{bone}");
                }
                for c in &track.colliders {
                    assert!(body.contains(&c.from.as_str()) && body.contains(&c.to.as_str()));
                }
                tracks += 1;
            }
        }
        assert_eq!(tracks, 2);
    }

    #[test]
    fn strands_preview_save_reload_and_validate() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_strands_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.transform.position.x = -8.4;
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        // The bundled Mara has no scarf bones, so the forearm and hand stand in for a pendant.
        let req = json!({"scene_path":path,"preview":true,"times":[2.2],
            "cameras":[{"time":0,"camera_pos":[-6,1.6,4],"camera_target":[-6.5,1,0],"fov_degrees":40},
                {"time":3,"camera_pos":[-6,1.6,4],"camera_target":[-6.5,1,0],"fov_degrees":40}],
            "actors":[{"target":"Mara","keys":[
                {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk"},
                {"time":1,"position":[-7,0.85,0],"yaw":90,"clip":"Walk"},
                {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle"},
                {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle"}]}],
            "strands":[{"target":"Mara","strands":[{"bones":["Forearm.L","Hand.L"],"preset":"pendant","masses":[0.05,0.2]}],
                "colliders":[{"from":"Hips","to":"Head","radius":0.1}],"wind":{"velocity":[0,0,-2],"gust":0.3}}]});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview writes nothing");
        assert_eq!(out["content"].as_array().unwrap().len(), 2, "one storyboard frame");
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap().cinematic_track.unwrap();
        assert_eq!(saved.strands.len(), 1);
        assert_eq!(saved.strands[0].strands[0].preset, luro_core::strands::StrandPreset::Pendant);
        assert_eq!(saved.strands[0].strands[0].masses, vec![0.05, 0.2]);
        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/strands/0/strands/0/bones/0", json!("HairL1")),
            ("/strands/0/strands/0/bones/1", json!("Hand.R")),
            ("/strands/0/target", json!("Ghost")),
            ("/strands/0/strands/0/preset", json!("silk")),
            ("/strands/0/strands/0/masses", json!([0.1])),
            ("/strands/0/wind/gust", json!(3)),
            ("/strands/0/colliders/0/to", json!("Tail")),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        let mut nested = save.clone();
        nested["strands"][0]["strands"] = json!([{"bones":["UpperArm.L","Forearm.L"]},{"bones":["Hand.L"]}]);
        assert!(server.direct(&nested).is_err(), "strand hanging from a strand");
        let mut both = save.clone();
        both["secondary"] = json!([{"target":"Mara","chains":[{"bones":["Forearm.L"]}]}]);
        assert!(server.direct(&both).is_err(), "a bone in both systems");
        assert!(server.direct(&json!({"scene_path":path,"strands":[]})).is_err(), "needs the camera track");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        // Saving the same take without strands writes the legacy track again.
        let mut plain = save.clone();
        plain.as_object_mut().unwrap().remove("strands");
        server.direct(&plain).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("strands"), "no strands field without strands");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn footing_walk_into_idle_preview_save_and_validate() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_footing_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.transform.position.x = -8.4;
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        // The studio guide recipe: bundled mara walks into idle, yaw 90, ground y = 0.
        let req = json!({"scene_path":path,"preview":true,"times":[1.0],
            "cameras":[{"time":0,"camera_pos":[-7,1.2,4.5],"camera_target":[-7,0.5,0],"fov_degrees":40},
                {"time":3,"camera_pos":[-5.6,1.2,4.5],"camera_target":[-5.6,0.5,0],"fov_degrees":40}],
            "actors":[{"target":"Mara","keys":[
                {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk","speed":1},
                {"time":1,"position":[-7,0.85,0],"yaw":90,"clip":"Walk","speed":1},
                {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1},
                {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1}]}],
            "acting":[{"target":"Mara","crossfade":0.24}],
            "footing":[{"target":"Mara","ground":0,"plants":[
                {"limb":"right_leg","start":0,"end":0.0834},
                {"limb":"left_leg","start":0.4166,"end":0.5834},
                {"limb":"right_leg","start":0.9166,"end":1.0834},
                {"limb":"left_leg","start":1.4166,"end":1.5834},
                {"limb":"right_leg","start":1.9166,"end":3,"blend":0.06,"anchor":2.4}]}]});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview never saves");
        assert_eq!(out["content"].as_array().unwrap().len(), 2, "one storyboard frame");
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap().cinematic_track.unwrap();
        let footing = saved.footing_for("Mara").unwrap();
        assert_eq!(footing.plants.len(), 5);
        assert_eq!(footing.plants[4].anchor_time(), 2.4);
        assert_eq!(footing.plants[3].anchor_time(), 0.5 * (1.4166 + 1.5834));
        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/footing/0/target", json!("Ghost")),
            ("/footing/0/plants/0/limb", json!("left_arm")),
            ("/footing/0/plants/1/end", json!(0.4)),
            ("/footing/0/plants/3/start", json!(0.6)),
            ("/footing/0/plants/4/end", json!(4.)),
            ("/footing/0/plants/4/blend", json!(1.5)),
            ("/footing/0/plants/4/anchor", json!(1.)),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        let mut unknown = save.clone();
        unknown["footing"][0]["plants"][0]["phase"] = json!(0.5);
        assert!(server.direct(&unknown).is_err(), "unknown plant field");
        assert!(server.direct(&json!({"scene_path":path,"footing":[]})).is_err());
        let schema = crate::acting::footing_schema();
        assert_eq!(schema["items"]["additionalProperties"], false);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn grounded_walk_previews_saves_and_audits_clean_contact() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_grounded_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let key = |t: f32, x: f32, z: f32, yaw: f32, clip: &str| json!({"time":t,"position":[x,0.94,z],"yaw":yaw,"clip":clip,"speed":1,"ease":false});
        // The documented request fragment (studio guide, Cinema 47a).
        let req = json!({"scene_path":path,"preview":true,"times":[5.0],
            "cameras":[{"time":0,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45},
                {"time":9.5,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45}],
            "actors":[{"target":"Mara","keys":[key(0.,-1.7,5.6,180.,"Idle"),key(2.35,-1.7,5.6,180.,"Idle"),
                key(2.6,-1.55,5.57,90.,"Walk"),key(4.,0.05,5.52,90.,"Walk"),key(4.45,0.2,5.2,180.,"Walk"),
                key(5.15,0.2,4.35,180.,"Walk"),key(8.1,0.18,1.02,180.,"Walk"),key(8.6,0.15,0.76,180.,"Walk"),
                key(8.75,0.15,0.75,180.,"Idle"),key(9.5,0.15,0.75,180.,"Idle")]}],
            "acting":[{"target":"Mara","crossfade":0.35}],
            "presence":[{"target":"Mara","breathing":{},"weight_shift":{},"micro":{}}],
            "terrain":{"actors":[{"target":"Mara","grounded":{"clips":["Walk","Idle"]}}]},
            "footing_auto":[{"target":"Mara","ground":0,"speed":10}],
            "gait_audit":true});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview never saves");
        let meta: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let codes = &meta["gait_audit"]["summary"]["by_code"];
        for code in ["both_feet_off_ground", "foot_sinking", "foot_hovering"] {
            assert!(codes.get(code).is_none(), "{code}: {codes}");
        }
        assert!(meta["footing_detection"][0]["warnings"].is_array(), "{}", meta["footing_detection"]);
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        let g = track.terrain.as_ref().unwrap().actors[0].grounded.as_ref().unwrap();
        assert_eq!(g.clips, vec!["Walk".to_string(), "Idle".to_string()]);
        assert!(!track.footing_for("Mara").unwrap().plants.is_empty());
        assert!(movie::validate(&saved).is_ok());
        let mut bad = save.clone();
        bad["terrain"]["actors"][0]["grounded"]["clips"] = json!([]);
        assert!(server.direct(&bad).is_err(), "invalid grounded settings are refused");
        let mut unknown = save.clone();
        unknown["terrain"]["actors"][0]["grounded"]["phase"] = json!(1);
        assert!(server.direct(&unknown).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn stride_walk_previews_saves_and_audits_without_crossing() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_stride_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let key = |t: f32, x: f32, z: f32, yaw: f32, clip: &str| json!({"time":t,"position":[x,0.94,z],"yaw":yaw,"clip":clip,"speed":1,"ease":false});
        // The documented request fragment (studio guide, Cinema 47a stride).
        let req = json!({"scene_path":path,"preview":true,"times":[5.0],
            "cameras":[{"time":0,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45},
                {"time":9.5,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45}],
            "actors":[{"target":"Mara","keys":[key(0.,-1.7,5.6,180.,"Idle"),key(2.35,-1.7,5.6,180.,"Idle"),
                key(2.6,-1.55,5.57,90.,"Walk"),key(4.,0.05,5.52,90.,"Walk"),key(4.45,0.2,5.2,180.,"Walk"),
                key(5.15,0.2,4.35,180.,"Walk"),key(8.1,0.18,1.02,180.,"Walk"),key(8.6,0.15,0.76,180.,"Walk"),
                key(8.75,0.15,0.75,180.,"Idle"),key(9.5,0.15,0.75,180.,"Idle")]}],
            "acting":[{"target":"Mara","crossfade":0.35}],
            "presence":[{"target":"Mara","breathing":{},"weight_shift":{},"micro":{}}],
            "terrain":{"actors":[{"target":"Mara","grounded":{"clips":["Walk","Idle"]},"stride":{}}]},
            "footing_auto":[{"target":"Mara","ground":0,"speed":10}],
            "gait_audit":true});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview never saves");
        let meta: Value = serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let codes = &meta["gait_audit"]["summary"]["by_code"];
        for code in ["leg_crossing", "both_feet_off_ground", "foot_sinking", "foot_hovering"] {
            assert!(codes.get(code).is_none(), "{code}: {codes}");
        }
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        assert_eq!(
            track.terrain.as_ref().unwrap().actors[0].stride,
            Some(luro_core::stride::Stride::default())
        );
        let plants = &track.footing_for("Mara").unwrap().plants;
        assert!(plants.len() >= 12, "{plants:?}");
        for p in plants {
            assert!(p.end.min(8.5) - p.start.max(2.6) <= 0.8, "{p:?}");
        }
        assert!(movie::validate(&saved).is_ok());
        let mut orphan = save.clone();
        orphan["terrain"]["actors"][0].as_object_mut().unwrap().remove("grounded");
        assert!(server.direct(&orphan).is_err(), "stride needs grounded");
        let mut unknown = save.clone();
        unknown["terrain"]["actors"][0]["stride"]["phase"] = json!(1);
        assert!(server.direct(&unknown).is_err());
        let mut bad = save.clone();
        bad["terrain"]["actors"][0]["stride"]["stance"] = json!(0.9);
        assert!(server.direct(&bad).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn footing_auto_detects_previews_saves_and_validates() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_footauto_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.transform.position.x = -8.4;
        e.mesh = Some(luro_core::MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        // The studio guide example: same walk into idle, contacts detected from the pose.
        let req = json!({"scene_path":path,"preview":true,"times":[1.0],
            "cameras":[{"time":0,"camera_pos":[-7,1.2,4.5],"camera_target":[-7,0.5,0],"fov_degrees":40},
                {"time":3,"camera_pos":[-5.6,1.2,4.5],"camera_target":[-5.6,0.5,0],"fov_degrees":40}],
            "actors":[{"target":"Mara","keys":[
                {"time":0,"position":[-8.4,0.85,0],"yaw":90,"clip":"Walk","speed":1},
                {"time":1,"position":[-7,0.85,0],"yaw":90,"clip":"Walk","speed":1},
                {"time":2,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1},
                {"time":3,"position":[-5.6,0.85,0],"yaw":90,"clip":"Idle","speed":1}]}],
            "acting":[{"target":"Mara","crossfade":0.24}],
            "footing_auto":[{"target":"Mara","ground":0,"fps":24}]});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview never saves");
        let content = out["content"].as_array().unwrap();
        assert_eq!(content.len(), 2, "one storyboard frame");
        let meta: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        let found = &meta["footing_detection"][0];
        let frames: Vec<(String, u64, u64)> = found["contacts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["limb"].as_str().unwrap().to_string(), c["first_frame"].as_u64().unwrap(), c["last_frame"].as_u64().unwrap()))
            .collect();
        let has = |limb: &str, a: u64, b: u64| frames.iter().any(|f| f.0 == limb && f.1 == a && f.2 == b);
        assert!(has("left_leg", 10, 14) && has("left_leg", 34, 38), "{frames:?}");
        assert!(has("right_leg", 0, 2) && has("right_leg", 22, 26) && has("right_leg", 46, 72), "{frames:?}");
        assert_eq!(meta["track"]["footing"][0]["plants"].as_array().unwrap().len(), frames.len());
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        // The saved scene holds ordinary plants that every player reads; reloading keeps them.
        let saved = SceneDocument::load_from_file(&path).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        let footing = track.footing_for("Mara").unwrap();
        assert_eq!(footing.plants.len(), frames.len());
        let previewed: luro_core::FootingTrack =
            serde_json::from_value(meta["track"]["footing"][0].clone()).unwrap();
        assert_eq!(footing, &previewed, "saved plants equal the previewed detection");
        assert!(footing.plants.iter().any(|p| p.limb == luro_core::acting::Limb::LeftLeg && (p.start - 10. / 24.).abs() < 1e-5));
        assert!(movie::validate(&saved).is_ok());
        let before = std::fs::read(&path).unwrap();
        let mut conflict = save.clone();
        conflict["footing"] = json!([{"target":"Mara","plants":[{"limb":"left_leg","start":0.5,"end":0.6}]}]);
        assert!(server.direct(&conflict).unwrap_err().contains("manual"));
        for (key, value) in [
            ("target", json!("Ghost")),
            ("fps", json!(0)),
            ("height", json!(-1)),
            ("blend", json!(2)),
            ("ground", json!("low")),
        ] {
            let mut bad = save.clone();
            bad["footing_auto"][0][key] = value;
            assert!(server.direct(&bad).is_err(), "{key}");
        }
        let mut unknown = save.clone();
        unknown["footing_auto"][0]["phase"] = json!(0.5);
        assert!(server.direct(&unknown).is_err(), "unknown field");
        let mut twice = save.clone();
        twice["footing_auto"] = json!([{"target":"Mara"},{"target":"Mara"}]);
        assert!(server.direct(&twice).is_err(), "repeated target");
        let mut empty = save.clone();
        empty["footing_auto"] = json!([]);
        assert!(server.direct(&empty).is_err(), "empty request");
        assert!(server.direct(&json!({"scene_path":path,"footing_auto":[{"target":"Mara"}]})).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before, "failed requests never write");
        let schema = crate::acting::footing_auto_schema();
        assert_eq!(schema["items"]["additionalProperties"], false);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn terrain_recipe_previews_saves_reloads_and_validates() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path = std::env::temp_dir().join(format!("luro_terrain_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        for name in ["Mara", "Elias"] {
            let mut e = luro_core::EntityBlueprint::new(name);
            e.mesh = Some(luro_core::MeshComponent::primitive(&format!("builtin://{}", name.to_lowercase()), [1.; 4]));
            doc.entities.push(e);
        }
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        // The studio guide recipe, plus Elias walking on flat ground behind Mara.
        let key = |t: f32, x: f32, y: f32, z: f32, clip: &str| json!({"time":t,"position":[x,y,z],"yaw":90,"clip":clip,"speed":1});
        let req = json!({"scene_path":path,"preview":true,"times":[0.5,1.5],
            "cameras":[{"time":0,"camera_pos":[-7,0.8,5.5],"camera_target":[-7,0.45,0],"fov_degrees":40},
                {"time":3,"camera_pos":[-7,0.8,5.5],"camera_target":[-7,0.45,0],"fov_degrees":40}],
            "actors":[{"target":"Mara","keys":[key(0.,-8.4,0.85,0.,"Walk"),key(1.,-7.,1.05,0.,"Walk"),key(2.,-5.6,0.85,0.,"Idle"),key(3.,-5.6,0.85,0.,"Idle")]},
                {"target":"Elias","keys":[key(0.,-8.4,0.85,-1.5,"Walk"),key(1.,-7.,0.85,-1.5,"Walk"),key(2.,-5.6,0.85,-1.5,"Idle"),key(3.,-5.6,0.85,-1.5,"Idle")]}],
            "acting":[{"target":"Mara","crossfade":0.24},{"target":"Elias","crossfade":0.24}],
            "footing_auto":[{"target":"Mara"},{"target":"Elias"}],
            "terrain":{"surfaces":[
                {"name":"ramp","center":[-7.685858,0.001005,0],"size":[(std::f64::consts::SQRT_2 * 1e6).round() / 1e6,0.2,1.2],"roll":8.130102},
                {"name":"upper_tread","center":[-6.765,0.1,0],"size":[0.47,0.2,1.2]},
                {"name":"lower_tread","center":[-6.3,0.05,0],"size":[0.46,0.1,1.2]}],
                "actors":[{"target":"Mara"},{"target":"Elias"}]}});
        let out = server.direct(&req).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original, "preview never saves");
        let content = out["content"].as_array().unwrap();
        assert_eq!(content.len(), 3, "two storyboard frames");
        let meta: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        let detections = meta["footing_detection"].as_array().unwrap();
        assert_eq!(detections.len(), 2);
        for d in detections {
            let contacts = d["contacts"].as_array().unwrap();
            for limb in ["left_leg", "right_leg"] {
                assert!(contacts.iter().any(|c| c["limb"] == limb), "{d}");
            }
        }
        // Mara's raised stances are measured against the ramp and treads.
        let mara = &detections[0]["contacts"];
        assert!(mara.as_array().unwrap().iter().all(|c| c["sole_min"].as_f64().unwrap() > -0.09), "{mara}");
        assert_eq!(meta["track"]["terrain"]["surfaces"].as_array().unwrap().len(), 3);
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        let previewed: luro_core::Terrain = serde_json::from_value(meta["track"]["terrain"].clone()).unwrap();
        assert_eq!(track.terrain.as_ref(), Some(&previewed), "saved terrain equals the preview");
        assert_eq!(track.terrain.as_ref().unwrap().actors[0], luro_core::TerrainActor::new("Mara"), "defaults");
        assert!(track.footing_for("Mara").is_some() && track.footing_for("Elias").is_some());
        assert!(movie::validate(&saved).is_ok());
        let reloaded = SceneDocument::load_from_file(&path).unwrap();
        assert_eq!(reloaded.cinematic_track, saved.cinematic_track);
        let before = std::fs::read(&path).unwrap();
        let bad = |edit: &dyn Fn(&mut Value)| {
            let mut r = save.clone();
            edit(&mut r);
            server.direct(&r).is_err()
        };
        assert!(bad(&|r| r["terrain"]["surfaces"][0]["roll"] = json!(60)), "too steep");
        assert!(bad(&|r| r["terrain"]["surfaces"][1]["size"] = json!([0, 0.2, 1.2])), "empty box");
        assert!(bad(&|r| r["terrain"]["surfaces"][2]["name"] = json!("ramp")), "duplicate name");
        assert!(bad(&|r| r["terrain"]["surfaces"][0]["height"] = json!(1)), "unknown field");
        assert!(bad(&|r| r["terrain"]["actors"][0]["target"] = json!("Ghost")), "unknown actor");
        assert!(bad(&|r| r["terrain"]["actors"][0]["transfer"] = json!(2)), "range");
        assert!(bad(&|r| r["terrain"]["center"] = json!([0, 0, 0])), "unknown terrain field");
        assert!(bad(&|r| { r.as_object_mut().unwrap().remove("footing_auto"); }), "terrain needs plants");
        assert!(server.direct(&json!({"scene_path":path,"terrain":{"surfaces":[]}})).is_err(), "needs the camera track");
        assert_eq!(std::fs::read(&path).unwrap(), before, "failed requests never write");
        // Without terrain the same request stores no terrain field at all.
        let mut plain = save.clone();
        plain.as_object_mut().unwrap().remove("terrain");
        server.direct(&plain).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("terrain:"));
        assert_eq!(crate::acting::terrain_schema()["additionalProperties"], false);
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
