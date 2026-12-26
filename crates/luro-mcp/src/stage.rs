//! Opt-in photographic stage for `luro_direct_3d` (Cinema 41 and 42).
//!
//! `stage` sets `SceneDocument.cinema_stage`: a photographic light rig (directional key that
//! casts the shadow map, shadowless fill and rim, ambient level and color, presets with
//! validated overrides) and one static vertical planar mirror that reflects the rendered
//! scene, with optional per-entity exclusion from the reflection only. It is scene level, so
//! it survives later direction edits; `"stage": null` removes it. The response adds a
//! read-only `meta.stage` with resolved values, the mirror geometry and, per camera key,
//! where each actor's probe point appears on the glass, for independent checks of renders.
use glam::Vec3;
use luro_core::stage::CinemaStage;
use luro_core::SceneDocument;
use serde_json::{json, Value};

const LIMITATIONS: [&str; 7] = [
    "One static, vertical, rectangular mirror per scene; no recursive reflections (the mirror is not visible in itself).",
    "The reflection is a second full scene pass at the frame size, so mirrors roughly double scene draw cost while visible.",
    "Geometry within 2 mm of the mirror plane or behind it is not reflected; place walls at or behind the plane.",
    "Excluded entities still cast shadows, which stay visible in the reflection; exclude worn items by their own names.",
    "Particles, weather, debug lines and custom shader-graph materials are not reflected (custom materials use the standard shader in the reflection).",
    "The rig key replaces the scene sun while the stage is active; point and spot lights, the cinematic lighting rig and post grading still apply.",
    "Fill and rim are directional and cast no shadows; only the key draws shadows.",
];

/// JSON schema for the `stage` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let c3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let soft = json!({"type":"object","additionalProperties":false,"properties":{
        "azimuth":{"type":"number","minimum":-360,"maximum":360},"elevation":{"type":"number","minimum":-30,"maximum":89},
        "color":c3,"intensity":{"type":"number","minimum":0,"maximum":20}}});
    json!({"type":["object","null"],"additionalProperties":false,
        "description":"Optional scene-level photographic stage (Cinema 41 and 42), used by cutscene playback, editor preview, storyboards and video export (scope always also applies it in game play). null removes it. Angles in degrees: azimuth is where a light comes from around +Y (0 = from +Z, 90 = from +X), elevation above the horizon. Colors are linear 0 to 4 (ambient and tint 0 to 1).",
        "properties":{
            "scope":{"enum":["cinematic","always"],"default":"cinematic"},
            "light_rig":{"type":"object","additionalProperties":false,"properties":{
                "preset":{"enum":["neutral","warm_practical","cool_night"],"default":"neutral"},
                "key":{"type":"object","additionalProperties":false,"description":"Directional key that replaces the sun and casts the shadow map.","properties":{
                    "azimuth":{"type":"number","minimum":-360,"maximum":360},"elevation":{"type":"number","minimum":5,"maximum":89},
                    "color":c3,"intensity":{"type":"number","minimum":0,"maximum":20},"shadows":{"type":"boolean","default":true},
                    "softness":{"type":"number","minimum":0,"maximum":1},"bias":{"type":"number","minimum":0.25,"maximum":4,"description":"Multiplier of the shadow bias (raise for acne, lower for peter-panning)."},
                    "shadow_strength":{"type":"number","minimum":0,"maximum":1}}},
                "fill":soft.clone(),"rim":soft,
                "ambient":{"type":"object","additionalProperties":false,"properties":{"color":c3,"level":{"type":"number","minimum":0,"maximum":4}}}}},
            "mirror":{"type":"object","additionalProperties":false,"required":["center","width","height"],
                "description":"One static vertical rectangular planar mirror. The scene is rendered again from the camera reflected in its plane and shown only on the rectangle, depth tested against the direct view. exclude lists entity names absent from the reflection only.",
                "properties":{"center":c3,"yaw_degrees":{"type":"number","minimum":-360,"maximum":360,"description":"Facing direction: 0 faces +Z, 90 faces +X."},
                    "width":{"type":"number","minimum":0.05,"maximum":20},"height":{"type":"number","minimum":0.05,"maximum":20},
                    "tint":c3,"exclude":{"type":"array","maxItems":luro_core::stage::MAX_EXCLUDE,"uniqueItems":true,"items":{"type":"string"}}}}}})
}

/// Applies the `stage` input: an object replaces the scene stage after validation, `null`
/// removes it. On error the document is unchanged.
pub(crate) fn apply(doc: &mut SceneDocument, input: &Value) -> Result<(), String> {
    if input.is_null() {
        doc.cinema_stage = None;
        return Ok(());
    }
    let stage: CinemaStage =
        serde_json::from_value(input.clone()).map_err(|e| format!("stage: {e}"))?;
    stage.validate(&|n| doc.entities.iter().any(|e| e.name == n))?;
    doc.cinema_stage = Some(stage);
    Ok(())
}

fn light(l: luro_core::stage::DirLight) -> Value {
    json!({"direction":l.direction.to_array(),"color":l.color,"intensity":l.intensity})
}

/// Read-only `meta.stage`, or `None` without a stage.
pub(crate) fn report(doc: &SceneDocument) -> Option<Value> {
    let stage = doc.cinema_stage.as_ref()?;
    let mut warnings: Vec<String> = Vec::new();
    let rig = stage.light_rig.as_ref().map(|r| {
        let x = r.resolve();
        json!({"preset":r.preset,
            "key":{"direction":x.key.direction.to_array(),"color":x.key.color,"intensity":x.key.intensity,
                "shadows":x.shadows,"softness":x.softness,"bias":x.bias,"shadow_strength":x.shadow_strength},
            "fill":light(x.fill),"rim":light(x.rim),"ambient":{"color":x.ambient,"level":x.ambient_level}})
    });
    let track = doc.cinematic_track.as_ref();
    let mut mirror = Value::Null;
    if let Some(m) = &stage.mirror {
        let model = m.surface_model();
        let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
            .map(|(x, y)| model.transform_point3(Vec3::new(x, y, 0.)).to_array());
        let mut keys = Vec::new();
        for k in track.map(|t| t.keyframes.as_slice()).unwrap_or_default() {
            let eye = Vec3::from_array(k.camera_pos);
            let sees = m.sees(eye);
            if !sees {
                warnings.push(format!(
                    "Camera key at {} s is behind the mirror plane; the mirror shows its dark back",
                    k.time
                ));
            }
            let reflections: Vec<Value> = track
                .map(|t| t.actors.as_slice())
                .unwrap_or_default()
                .iter()
                .filter_map(|a| {
                    let root = a.sample(k.time, Vec3::ONE)?.model.w_axis.truncate();
                    let probe = root + Vec3::Y * 0.5;
                    Some(
                        json!({"target":a.target,"excluded":m.exclude.contains(&a.target),
                        "probe":probe.to_array(),
                        "on_mirror":m.image_on_surface(eye, probe).map(|h| h.to_array())}),
                    )
                })
                .collect();
            keys.push(json!({"time":k.time,"camera_pos":k.camera_pos,"sees_mirror":sees,"reflections":reflections}));
        }
        mirror = json!({"center":m.center,"normal":m.normal().to_array(),"right":m.right().to_array(),
            "plane":m.plane(),"corners":corners,"width":m.width,"height":m.height,"tint":m.tint,
            "exclude":m.exclude,"camera_keys":keys});
    }
    Some(
        json!({"scope":stage.scope,"light_rig":rig,"mirror":mirror,"warnings":warnings,"limitations":LIMITATIONS}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::stage::RigPreset;

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn hotel_mirror_example_previews_saves_reloads_reports_and_refuses_invalid_input() {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let scene = root.join("scenes/camp.lscene");
        let example: Value =
            serde_json::from_str(include_str!("../studio/hotel-mirror.json")).unwrap();
        let mut outs = Vec::new();
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            args["scene_path"] = json!(scene);
            match step["tool"].as_str().unwrap() {
                "luro_spawn_entity" => {
                    server.tool_spawn_entity(&args).unwrap();
                }
                "luro_direct_3d" => {
                    let before = std::fs::read(&scene).unwrap();
                    let out = server.direct(&args).unwrap_or_else(|e| panic!("{e}"));
                    if args["preview"] == true {
                        assert_eq!(
                            before,
                            std::fs::read(&scene).unwrap(),
                            "preview never saves"
                        );
                    }
                    outs.push((args, out));
                }
                t => panic!("unexpected tool {t}"),
            }
        }
        let images = outs[0].1["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "image")
            .count();
        assert_eq!(images, 3, "one horizontal frame per time");
        let m = meta(&outs[0].1);
        let mirror = &m["stage"]["mirror"];
        assert_eq!(mirror["normal"], json!([0.0, 0.0, 1.0]));
        assert_eq!(mirror["exclude"], json!(["Elias"]));
        assert!(
            m["stage"]["warnings"].as_array().unwrap().is_empty(),
            "{}",
            m["stage"]
        );
        assert_eq!(m["stage"]["light_rig"]["preset"], "warm_practical");
        assert_eq!(
            m["stage"]["light_rig"]["key"]["softness"].as_f64().unwrap() as f32,
            0.6
        );
        let keys = mirror["camera_keys"].as_array().unwrap();
        assert_eq!(keys.len(), 2);
        let mut xs = Vec::new();
        for k in keys {
            assert_eq!(k["sees_mirror"], true);
            let mara = k["reflections"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["target"] == "Mara")
                .unwrap();
            assert_eq!(mara["excluded"], false);
            let hit = mara["on_mirror"]
                .as_array()
                .unwrap_or_else(|| panic!("Mara is visible in the mirror: {k}"));
            assert!(
                (hit[2].as_f64().unwrap() - 2.31).abs() < 1e-4,
                "on the glass"
            );
            xs.push(hit[0].as_f64().unwrap());
            let elias = k["reflections"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["target"] == "Elias")
                .unwrap();
            assert_eq!(elias["excluded"], true);
        }
        assert!(
            (xs[0] - xs[1]).abs() > 0.05,
            "reflection moves with the camera: {xs:?}"
        );
        // The save stores the stage at scene level and it reloads.
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        let stage = saved.cinema_stage.clone().unwrap();
        assert_eq!(
            stage.light_rig.as_ref().unwrap().preset,
            RigPreset::WarmPractical
        );
        assert_eq!(stage.mirror.as_ref().unwrap().width, 1.2);
        // Review only (no inputs) reports the saved stage; direction edits keep it.
        let review = meta(&server.direct(&json!({"scene_path":scene})).unwrap());
        assert_eq!(review["stage"]["mirror"]["exclude"], json!(["Elias"]));
        let mut redo = outs[1].0.clone();
        redo.as_object_mut().unwrap().remove("stage");
        server.direct(&redo).unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene).unwrap().cinema_stage,
            Some(stage)
        );
        // Refusals change nothing.
        let before = std::fs::read(&scene).unwrap();
        for (pointer, value) in [
            ("/stage/mirror/exclude/0", json!("Ghost")),
            ("/stage/mirror/width", json!(0)),
            ("/stage/mirror/center", json!([0, 1e7, 2.31])),
            ("/stage/light_rig/key/elevation", json!(100)),
            ("/stage/light_rig/rim/intensity", json!(-1)),
            ("/stage/light_rig/key/softness", json!(2)),
            ("/stage/light_rig/preset", json!("noon")),
            ("/stage/mirror/recursive", json!(true)),
            ("/stage/lights", json!({})),
            ("/stage", json!({})),
        ] {
            let mut bad = outs[1].0.clone();
            match bad.pointer_mut(pointer) {
                Some(v) => *v = value,
                None => {
                    let (parent, key) = pointer.rsplit_once('/').unwrap();
                    bad.pointer_mut(parent).unwrap()[key] = value;
                }
            }
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&scene).unwrap(), before, "{pointer}");
        }
        // A stage-only edit with null removes it.
        server
            .direct(&json!({"scene_path":scene,"stage":null}))
            .unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene).unwrap().cinema_stage,
            None
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn reports_cameras_behind_the_mirror() {
        let mut doc = SceneDocument::default_starter(luro_core::SceneMode::D3);
        let mut track = luro_core::CinematicTrack::preset_boss_reveal();
        for k in &mut track.keyframes {
            k.camera_pos = [0., 1.5, -5.];
        }
        doc.cinematic_track = Some(track);
        apply(
            &mut doc,
            &json!({"mirror":{"center":[0,1.5,-2],"width":1,"height":1}}),
        )
        .unwrap();
        let r = report(&doc).unwrap();
        assert!(!r["warnings"].as_array().unwrap().is_empty(), "{r}");
        assert!(apply(
            &mut doc,
            &json!({"mirror":{"center":[0,1.5,-2],"width":1,"height":1,"exclude":["Nobody"]}})
        )
        .is_err());
        assert!(
            doc.cinema_stage
                .as_ref()
                .unwrap()
                .mirror
                .as_ref()
                .unwrap()
                .exclude
                .is_empty(),
            "refused input leaves the stage"
        );
        apply(&mut doc, &Value::Null).unwrap();
        assert!(report(&doc).is_none());
    }
}
