//! Opt-in stage atmosphere for `luro_direct_3d` (Cinema 43).
//!
//! `atmosphere` sets `SceneDocument.cinema_atmosphere`: a depth-aware fog (start, density,
//! color, maximum opacity and exponential height falloff) and up to eight bounded
//! world-space particle volumes (rain streaks driven by wind and terminal fall speed, dust
//! motes, snow). It is scene level, so it survives later direction edits; `"atmosphere": null`
//! removes it. Particles are a pure function of seed, volume name, index and timeline time,
//! so previews, storyboards and exports seek exactly. The response adds a read-only
//! `meta.atmosphere` with resolved volumes, fog on each actor's face per camera key, a
//! checksum of the sampled particles per camera key and warnings for cameras or actors
//! inside falling volumes.
use glam::Vec3;
use luro_core::atmosphere::{self as atmo, ParticleKind, StageAtmosphere};
use luro_core::SceneDocument;
use serde_json::{json, Value};

const LIMITATIONS: [&str; 7] = [
    "Particles are drawn only in the direct view: the stage mirror reflection does not include them, and the stage fog is applied at the depth of the mirror surface, not along the reflected path.",
    "Rain falls at a constant terminal speed (gravity balanced by drag) plus wind; there are no splashes, puddles, wet shading, drops on glass or collisions inside a volume. Keep volumes out of interiors.",
    "Particles are additive, unlit, depth-tested quads that never write depth: opaque geometry and actors hide them, but they cast no shadows and are not fogged by their own distance (fog uses the scene depth behind them).",
    "Antialiasing and bloom may tint a few pixels on the silhouette edge of an actor in front of bright rain; the interior of the actor is always occluded.",
    "At most 8 volumes, 6000 particles per volume and 12000 in total; every particle is evaluated each frame on the CPU (no simulation state, cache or GPU compute).",
    "The stage fog is one global depth fog with exponential height falloff; it is not volumetric lighting and draws no light shafts (the cinematic lighting fog still provides shafts).",
    "Particles follow the editor viewport particle toggle; storyboards and video export always draw them. No audio is generated or read.",
];

/// JSON schema for the `atmosphere` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let c3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let num = |lo: f64, hi: f64| json!({"type":"number","minimum":lo,"maximum":hi});
    json!({"type":["object","null"],"additionalProperties":false,
        "description":"Optional scene-level stage atmosphere (Cinema 43), used by cutscene playback, editor preview, storyboards and video export (scope always also applies it in game play). null removes it. Needs fog or at least one volume. Volumes are world-space boxes (metres, Y up): particles never leave them, walls and actors hide them by depth, and nothing is drawn over the screen. Rain velocity is wind minus fall_speed on Y; a streak is velocity times streak seconds long. Same seed and time always give the same particles.",
        "properties":{
            "scope":{"enum":["cinematic","always"],"default":"cinematic"},
            "seed":{"type":"integer","minimum":0,"maximum":4294967295u32,"default":0},
            "fog":{"type":"object","additionalProperties":false,"required":["density"],
                "description":"Depth fog: density per metre at base_height, thinning by exp(-height_falloff * (y - base_height)), starting start metres from the camera, capped at max_opacity.",
                "properties":{"density":{"type":"number","exclusiveMinimum":0,"maximum":2},"color":c3,
                    "start":num(0.,1000.),"base_height":num(-1000.,1000.),"height_falloff":num(0.,10.),"max_opacity":num(0.,1.)}},
            "volumes":{"type":"array","maxItems":atmo::MAX_VOLUMES,
                "description":"At most 8 volumes and 12000 particles in total. Defaults per kind: rain fall_speed 9, streak 1/30 s, size 0.004; dust turbulence 0.12, size 0.006; snow fall_speed 1, turbulence 0.25, size 0.015.",
                "items":{"type":"object","additionalProperties":false,"required":["name","kind","min","max","count"],"properties":{
                "name":{"type":"string","minLength":1,"maxLength":64},"kind":{"enum":["rain","dust","snow"]},
                "min":c3,"max":c3,"count":{"type":"integer","minimum":1,"maximum":atmo::MAX_VOLUME_PARTICLES},
                "wind":c3,"fall_speed":num(0.,30.),"turbulence":num(0.,2.),"size":num(0.0005,0.2),"streak":num(0.,0.1),
                "color":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number"},"description":"Linear rgb 0 to 4 and alpha 0 to 1."}}}}}})
}

/// Applies the `atmosphere` input: an object replaces the scene atmosphere after
/// validation, `null` removes it. On error the document is unchanged.
pub(crate) fn apply(doc: &mut SceneDocument, input: &Value) -> Result<(), String> {
    if input.is_null() {
        doc.cinema_atmosphere = None;
        return Ok(());
    }
    let a: StageAtmosphere =
        serde_json::from_value(input.clone()).map_err(|e| format!("atmosphere: {e}"))?;
    a.validate().map_err(|e| format!("atmosphere: {e}"))?;
    if doc.mode != luro_core::SceneMode::D3 {
        return Err("atmosphere needs a 3D scene".into());
    }
    doc.cinema_atmosphere = Some(a);
    Ok(())
}

/// FNV-1a of every sampled head and tail, for exact seek and replay checks.
fn checksum(a: &StageAtmosphere, time: f32) -> String {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for p in a.sample(time) {
        for v in p.head.to_array().into_iter().chain(p.tail.to_array()) {
            for b in v.to_bits().to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x0100_0000_01B3);
            }
        }
    }
    format!("{h:016x}")
}

/// Read-only `meta.atmosphere`, or `None` without an atmosphere.
pub(crate) fn report(doc: &SceneDocument) -> Option<Value> {
    let a = doc.cinema_atmosphere.as_ref()?;
    let track = doc.cinematic_track.as_ref();
    let keys = track.map(|t| t.keyframes.as_slice()).unwrap_or_default();
    let actors = track.map(|t| t.actors.as_slice()).unwrap_or_default();
    // Approximate face height above the actor root.
    let face = |target: &str, time: f32| {
        let actor = actors.iter().find(|x| x.target == target)?;
        Some(actor.sample(time, Vec3::ONE)?.model.w_axis.truncate() + Vec3::Y * 0.75)
    };
    let mut warnings: Vec<String> = Vec::new();
    let mut volumes = Vec::new();
    for v in &a.volumes {
        let r = v.resolve();
        for k in keys {
            if v.contains(Vec3::from_array(k.camera_pos)) {
                warnings.push(format!(
                    "Camera key at {} s is inside volume {}; its particles would cover the lens",
                    k.time, v.name
                ));
            }
            for actor in actors {
                let falling = v.kind != ParticleKind::Dust;
                if falling && face(&actor.target, k.time).is_some_and(|p| v.contains(p)) {
                    warnings.push(format!(
                        "Actor {} is inside volume {} at {} s; particles fall around their face",
                        actor.target, v.name, k.time
                    ));
                }
            }
        }
        volumes.push(json!({"name":v.name,"kind":v.kind,"min":v.min,"max":v.max,"count":v.count,
            "velocity":r.velocity.to_array(),"turbulence":r.turbulence,"size":r.size,"streak":r.streak,
            "streak_length":r.velocity.length() * r.streak,"color":r.color}));
    }
    if !a.volumes.is_empty()
        && doc
            .cinema_stage
            .as_ref()
            .is_some_and(|s| s.mirror.is_some())
    {
        warnings.push("The stage mirror does not reflect atmosphere particles".into());
    }
    let fog = a.fog.as_ref().map(|f| {
        let per_key: Vec<Value> = keys
            .iter()
            .map(|k| {
                let eye = Vec3::from_array(k.camera_pos);
                let faces: Vec<Value> = actors
                    .iter()
                    .filter_map(|x| {
                        let p = face(&x.target, k.time)?;
                        Some(json!({"target":x.target,"face":p.to_array(),"opacity":f.opacity(eye, p)}))
                    })
                    .collect();
                json!({"time":k.time,"faces":faces})
            })
            .collect();
        json!({"density":f.density,"color":f.color,"start":f.start,"base_height":f.base_height,
            "height_falloff":f.height_falloff,"max_opacity":f.max_opacity,"camera_keys":per_key})
    });
    let sums: Vec<Value> = keys
        .iter()
        .map(|k| json!({"time":k.time,"checksum":checksum(a, k.time)}))
        .collect();
    Some(
        json!({"scope":a.scope,"seed":a.seed,"particle_count":a.particle_count(),
        "limits":{"max_volumes":atmo::MAX_VOLUMES,"max_volume_particles":atmo::MAX_VOLUME_PARTICLES,"max_particles":atmo::MAX_PARTICLES},
        "fog":fog,"volumes":volumes,"sample_checksums":sums,"warnings":warnings,"limitations":LIMITATIONS}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn set(args: &mut Value, pointer: &str, value: Value) {
        match args.pointer_mut(pointer) {
            Some(v) => *v = value,
            None => {
                let (parent, key) = pointer.rsplit_once('/').unwrap();
                args.pointer_mut(parent).unwrap()[key] = value;
            }
        }
    }

    #[test]
    fn hotel_storm_example_previews_saves_reloads_reports_and_refuses_invalid_input() {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let scene = root.join("scenes/camp.lscene");
        let example: Value =
            serde_json::from_str(include_str!("../studio/hotel-storm.json")).unwrap();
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
        let a = &m["atmosphere"];
        assert_eq!(a["particle_count"], 2720);
        assert_eq!(a["seed"], 43);
        assert!(a["warnings"].as_array().unwrap().is_empty(), "{a}");
        assert_eq!(
            a["limitations"].as_array().unwrap().len(),
            LIMITATIONS.len()
        );
        let rain = &a["volumes"][0];
        assert_eq!(rain["kind"], "rain");
        // The dry interior: the rain box ends 0.2 m behind the back face of the window wall
        // (z = 2.1) and stays below the 3 m wall top.
        assert!(rain["max"][2].as_f64().unwrap() <= 1.9 + 1e-6, "{rain}");
        let v = rain["velocity"].as_array().unwrap();
        assert!(
            (v[0].as_f64().unwrap() - 0.9).abs() < 1e-5
                && (v[1].as_f64().unwrap() + 9.).abs() < 1e-5
        );
        assert!(rain["streak_length"].as_f64().unwrap() > 0.2);
        let keys = a["fog"]["camera_keys"].as_array().unwrap();
        assert_eq!(keys.len(), 2);
        for k in keys {
            let faces = k["faces"].as_array().unwrap();
            assert_eq!(faces.len(), 2);
            for f in faces {
                let o = f["opacity"].as_f64().unwrap();
                assert!(
                    o > 0. && o < 0.3,
                    "faces stay readable through the fog: {f}"
                );
            }
        }
        let sums = &a["sample_checksums"];
        assert_eq!(sums.as_array().unwrap().len(), 2);
        assert_ne!(sums[0]["checksum"], sums[1]["checksum"]);
        assert_eq!(
            meta(&outs[1].1)["atmosphere"]["sample_checksums"],
            *sums,
            "seek-stable"
        );
        // The save stores the atmosphere at scene level and it reloads.
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        let stored = saved.cinema_atmosphere.clone().unwrap();
        assert_eq!(stored.volumes.len(), 2);
        assert_eq!(stored.seed, 43);
        assert!(
            saved.cinema_stage.is_some(),
            "combines with the Cinema 41 rig"
        );
        // Review only reports the saved atmosphere; direction edits keep it.
        let review = meta(&server.direct(&json!({"scene_path":scene})).unwrap());
        assert_eq!(review["atmosphere"]["sample_checksums"], *sums);
        let mut redo = outs[1].0.clone();
        redo.as_object_mut().unwrap().remove("atmosphere");
        server.direct(&redo).unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene)
                .unwrap()
                .cinema_atmosphere,
            Some(stored.clone())
        );
        // Refusals change nothing, for saves and previews alike.
        let before = std::fs::read(&scene).unwrap();
        for (pointer, value) in [
            ("/atmosphere/volumes/0/count", json!(0)),
            ("/atmosphere/volumes/0/count", json!(7000)),
            ("/atmosphere/volumes/0/kind", json!("hail")),
            ("/atmosphere/volumes/0/screen_space", json!(true)),
            ("/atmosphere/volumes/0/max", json!([0, 0, 0])),
            ("/atmosphere/volumes/0/wind", json!([99, 0, 0])),
            ("/atmosphere/volumes/0/streak", json!(1)),
            ("/atmosphere/volumes/1/name", json!("Rain")),
            ("/atmosphere/fog/density", json!(0)),
            ("/atmosphere/fog/height_falloff", json!(20)),
            ("/atmosphere/fog/max_opacity", json!(2)),
            ("/atmosphere/fog/thickness", json!(1)),
            ("/atmosphere/seed", json!(-1)),
            ("/atmosphere/clouds", json!({})),
            ("/atmosphere", json!({})),
        ] {
            for preview in [false, true] {
                let mut bad = outs[1].0.clone();
                bad["preview"] = json!(preview);
                set(&mut bad, pointer, value.clone());
                assert!(server.direct(&bad).is_err(), "{pointer} preview {preview}");
                assert_eq!(std::fs::read(&scene).unwrap(), before, "{pointer}");
            }
        }
        // An atmosphere-only edit with null removes it and keeps the stage.
        server
            .direct(&json!({"scene_path":scene,"atmosphere":null}))
            .unwrap();
        let cleared = SceneDocument::load_from_file(&scene).unwrap();
        assert_eq!(cleared.cinema_atmosphere, None);
        assert!(cleared.cinema_stage.is_some());
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn reports_lens_and_face_hazards_and_the_mirror_limitation() {
        let mut doc = SceneDocument::default_starter(luro_core::SceneMode::D3);
        let mut track = luro_core::CinematicTrack::preset_boss_reveal();
        for k in &mut track.keyframes {
            k.camera_pos = [0., 1.5, 5.];
        }
        doc.cinematic_track = Some(track);
        apply(
            &mut doc,
            &json!({"volumes":[{"name":"Rain","kind":"rain","min":[-2,0,3],"max":[2,3,7],"count":100}]}),
        )
        .unwrap();
        crate::stage::apply(
            &mut doc,
            &json!({"mirror":{"center":[0,1.5,-2],"width":1,"height":1}}),
        )
        .unwrap();
        let r = report(&doc).unwrap();
        let w = r["warnings"].as_array().unwrap();
        assert!(
            w.iter()
                .any(|w| w.as_str().unwrap().contains("cover the lens")),
            "{r}"
        );
        assert!(
            w.iter().any(|w| w.as_str().unwrap().contains("mirror")),
            "{r}"
        );
        assert!(
            apply(&mut doc, &json!({"volumes":[]})).is_err(),
            "empty atmosphere"
        );
        assert_eq!(
            doc.cinema_atmosphere.as_ref().unwrap().volumes.len(),
            1,
            "refused input keeps it"
        );
        let mut flat = SceneDocument::default_starter(luro_core::SceneMode::D2);
        assert!(apply(&mut flat, &json!({"fog":{"density":0.1}})).is_err());
        apply(&mut doc, &Value::Null).unwrap();
        assert!(report(&doc).is_none());
    }
}
