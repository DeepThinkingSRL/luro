//! Opt-in reusable film finish for `luro_direct_3d` (Cinema 45).
//!
//! `finish` sets `SceneDocument.cinema_finish`: a named look (`neutral`, `hotel_noir`,
//! `archival_photo`) with explicit exposure in EV, grade strength and color overrides, a
//! vignette and optional depth of field that either follows the track lens focus (moving
//! focus included) or sets a fixed focus on a track without lens focus. It is scene level,
//! so it survives later direction edits; `"finish": null` removes it. Conflicts are refused,
//! never resolved silently: a grading finish with grading track lighting, a fixed focus over
//! lens focus keys, `follow_lens` without lens focus. The response adds a read-only
//! `meta.finish` with the resolved values, precedence rules and limitations.
use luro_core::finish::{CinemaFinish, MAX_EV};
use luro_core::SceneDocument;
use serde_json::{json, Value};

pub(crate) const PRECEDENCE: [&str; 5] = [
    "Exposure: the scene post-process exposure is multiplied by 2^exposure_ev once, before tone mapping; lens optics never change exposure.",
    "Grade: the finish grade uses the same 3D LUT as track lighting. A grading finish together with track lighting that grades (a look other than neutral or an explicit grade, with grade_strength above 0) is refused; lighting rig, fog and shadows still combine with any finish.",
    "Vignette: the profile vignette (hotel_noir 0.25, archival_photo 0.45) or an explicit one replaces the scene vignette while the finish applies; neutral keeps the scene vignette.",
    "Depth of field: lens focus keys (authored lens or director focus) always own focus, strength and range. follow_lens: true keeps them and requires them; focus_m is a fixed focus only for tracks without lens focus keys and is refused otherwise.",
    "Scope: like the stage, the finish applies only while the cinematic cursor is set (cutscenes, editor preview, storyboards, video export) unless scope is always; game play and the editor viewport are unchanged by default.",
];

pub(crate) const LIMITATIONS: [&str; 6] = [
    "The finish is a post-process look (exposure, display-referred LUT grade, vignette, depth of field); it does not relight the scene or change materials. Use the stage light rig or track lighting for light.",
    "Profiles are static: exposure, grade and vignette do not animate over the timeline. Use separate saved films (or a later edit) for a change of look; moving focus comes from lens focus keys.",
    "Grades are baked into a 16^3 LUT with 8-bit texels, so very smooth gradients may show slight banding at full strength.",
    "Depth of field uses the existing single-pass depth-aware blur: no bokeh shapes, and foreground blur over sharp backgrounds is approximate. Glass does not write depth, so it takes the depth of what is behind it.",
    "No grain, halation, gate weave or film emulation; archival_photo is a color treatment only.",
    "No editor panel yet (MCP and scene files only). A later direction edit that removes lens focus while the finish has follow_lens: true is refused by validation until the finish is changed or removed.",
];

/// JSON schema for the `finish` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let num = |lo: f64, hi: f64| json!({"type":"number","minimum":lo,"maximum":hi});
    let tint = json!({"type":"array","minItems":3,"maxItems":3,"items":num(-0.5,0.5)});
    json!({"type":["object","null"],"additionalProperties":false,
        "description":"Optional scene-level reusable film finish (Cinema 45) for cutscene playback, editor preview, storyboards and video export (scope always also applies it in game play). null removes it. A named profile (neutral, hotel_noir: warm skin, cool shadows, restrained; archival_photo: faded print with lifted blacks) plus explicit exposure in EV, grade strength, color overrides, vignette and depth of field. depth_of_field is either follow_lens: true (keep the lens or director focus keys, moving focus included) or focus_m (fixed focus, only without lens focus keys). Conflicts with lens focus or with grading track lighting are refused. meta.finish reports the resolved values and precedence.",
        "properties":{
            "scope":{"enum":["cinematic","always"],"default":"cinematic"},
            "profile":{"enum":["neutral","hotel_noir","archival_photo"],"default":"neutral"},
            "exposure_ev":{"type":"number","minimum":-MAX_EV,"maximum":MAX_EV,"default":0,"description":"Exposure change in stops: the scene exposure is multiplied by 2^ev."},
            "grade_strength":{"type":"number","minimum":0,"maximum":1,"default":1},
            "temperature":num(-1.,1.),
            "saturation":num(0.,2.),
            "fade":{"type":"number","minimum":0,"maximum":0.25,"description":"Extra warm lift of the blacks."},
            "vignette":num(0.,1.2),
            "shadow_tint":tint.clone(),
            "highlight_tint":tint,
            "depth_of_field":{"type":"object","additionalProperties":false,"properties":{
                "follow_lens":{"type":"boolean","description":"Keep the track lens focus keys, strength and range; requires lens focus."},
                "focus_m":{"type":"number","minimum":1,"maximum":500,"description":"Fixed axial focus; refused when the track lens has focus keys."},
                "strength":{"type":"number","minimum":0,"maximum":1.5,"description":"focus_m only (default 1)."},
                "range":{"type":"number","minimum":1,"maximum":500,"description":"focus_m only, in-focus range in metres (default 1.2)."}}}}})
}

/// Applies the `finish` input after the track edits of the same request: an object replaces
/// the finish after validation against the final track, `null` removes it. On error the
/// document is unchanged.
pub(crate) fn apply(doc: &mut SceneDocument, input: &Value) -> Result<(), String> {
    if input.is_null() {
        doc.cinema_finish = None;
        return Ok(());
    }
    if doc.mode != luro_core::SceneMode::D3 {
        return Err("finish needs a 3D scene".into());
    }
    let f: CinemaFinish =
        serde_json::from_value(input.clone()).map_err(|e| format!("finish: {e}"))?;
    f.validate()?;
    f.check_track(doc.cinematic_track.as_ref())?;
    doc.cinema_finish = Some(f);
    Ok(())
}

/// Read-only `meta.finish`, or `None` without a finish.
pub(crate) fn report(doc: &SceneDocument) -> Option<Value> {
    let f = doc.cinema_finish.as_ref()?;
    let lens = doc.cinematic_track.as_ref().and_then(|t| t.lens.as_ref());
    let keys = lens.map_or(0, |l| l.focus.len());
    let mut warnings: Vec<String> = Vec::new();
    let dof = match &f.depth_of_field {
        None => {
            if keys > 0 {
                warnings.push("The track lens focus keys still drive depth of field; the finish adds none of its own".into());
            }
            json!({"mode":"none","lens_focus_keys":keys})
        }
        Some(d) if d.follow_lens => {
            let l = lens.cloned().unwrap_or_default();
            let min = l
                .focus
                .iter()
                .map(|k| k.distance)
                .fold(f32::INFINITY, f32::min);
            let max = l.focus.iter().map(|k| k.distance).fold(0., f32::max);
            json!({"mode":"lens","lens_focus_keys":keys,"focus_min_m":min,"focus_max_m":max,
                "strength":l.strength,"range":l.range,"moving":min < max})
        }
        Some(_) => {
            let [strength, focus, range] = f.fixed_focus(lens).unwrap_or([0.; 3]);
            json!({"mode":"fixed","focus_m":focus,"strength":strength,"range":range})
        }
    };
    if f.exposure_ev.abs() > 2. {
        warnings.push(format!(
            "exposure_ev {} changes exposure {}x; check highlights and shadows in the storyboard",
            f.exposure_ev,
            f.exposure_scale()
        ));
    }
    Some(
        json!({"scope":f.scope,"profile":f.profile,"exposure_ev":f.exposure_ev,
        "exposure_scale":f.exposure_scale(),"grades":f.grades(),"grade_strength":f.grade_strength,
        "grade":f.grade(),"vignette":f.vignette(),"depth_of_field":dof,"warnings":warnings,
        "limits":{"max_ev":MAX_EV},"precedence":PRECEDENCE,"limitations":LIMITATIONS}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::finish::FinishProfile;

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn images(out: &Value) -> Vec<Value> {
        out["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "image")
            .map(|c| c["data"].clone())
            .collect()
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
    fn hotel_noir_finish_example_previews_saves_reloads_reports_and_refuses_invalid_input() {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let scene = root.join("scenes/camp.lscene");
        let example: Value =
            serde_json::from_str(include_str!("../studio/hotel-noir-finish.json")).unwrap();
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
        assert_eq!(outs.len(), 3);
        assert_eq!(images(&outs[0].1).len(), 2);
        let m = meta(&outs[0].1);
        let fm = &m["finish"];
        assert_eq!(fm["profile"], "hotel_noir", "{fm}");
        assert_eq!(fm["depth_of_field"]["mode"], "lens");
        assert_eq!(fm["depth_of_field"]["lens_focus_keys"], 2);
        assert_eq!(fm["depth_of_field"]["moving"], true);
        assert!((fm["exposure_scale"].as_f64().unwrap() - 2f64.powf(-0.3)).abs() < 1e-4);
        assert_eq!(fm["grades"], true);
        assert_eq!(fm["precedence"].as_array().unwrap().len(), PRECEDENCE.len());
        assert_eq!(
            fm["limitations"].as_array().unwrap().len(),
            LIMITATIONS.len()
        );
        // Preview frames at the start and end of the focus pull differ.
        let shots = images(&outs[0].1);
        assert_ne!(shots[0], shots[1]);
        // Saved at scene level, reloaded and reviewed identically.
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        let stored = saved.cinema_finish.clone().unwrap();
        assert_eq!(stored.profile, FinishProfile::HotelNoir);
        let review = meta(&server.direct(&json!({"scene_path":scene})).unwrap());
        assert_eq!(review["finish"], meta(&outs[1].1)["finish"]);
        // The archival preview changes pixels at the same time but saves nothing.
        let noir_at_1 = images(
            &server
                .direct(&json!({"scene_path":scene,"preview":true,"times":[1]}))
                .unwrap(),
        );
        let archival_at_1 = images(&outs[2].1);
        assert_eq!(noir_at_1.len(), archival_at_1.len());
        assert_ne!(noir_at_1, archival_at_1);
        assert_eq!(meta(&outs[2].1)["finish"]["profile"], "archival_photo");
        assert_eq!(
            SceneDocument::load_from_file(&scene).unwrap().cinema_finish,
            Some(stored.clone())
        );
        // A later direction edit without finish keeps it.
        let mut redo = outs[1].0.clone();
        redo.as_object_mut().unwrap().remove("finish");
        server.direct(&redo).unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene).unwrap().cinema_finish,
            Some(stored)
        );
        // Refusals change nothing, for saves and previews alike.
        let before = std::fs::read(&scene).unwrap();
        for (pointer, value) in [
            ("/finish/exposure_ev", json!(4)),
            ("/finish/exposure_ev", json!(-3.5)),
            ("/finish/profile", json!("sepia")),
            ("/finish/grain", json!(1)),
            ("/finish/grade_strength", json!(2)),
            ("/finish/saturation", json!(-1)),
            ("/finish/shadow_tint", json!([1, 0, 0])),
            ("/finish/depth_of_field", json!({})),
            ("/finish/depth_of_field", json!({"focus_m":3})),
            (
                "/finish/depth_of_field",
                json!({"follow_lens":true,"strength":0.5}),
            ),
            (
                "/finish/depth_of_field",
                json!({"focus_m":0.2,"follow_lens":false}),
            ),
            ("/lighting", json!({"look":"horror"})),
            ("/lens", json!({"strength":1.0})),
        ] {
            for preview in [false, true] {
                let mut bad = outs[1].0.clone();
                bad["preview"] = json!(preview);
                set(&mut bad, pointer, value.clone());
                assert!(
                    server.direct(&bad).is_err(),
                    "{pointer} {value} preview {preview}"
                );
                assert_eq!(std::fs::read(&scene).unwrap(), before, "{pointer}");
            }
        }
        // A finish-only edit with null removes it, and the review has no finish.
        server
            .direct(&json!({"scene_path":scene,"finish":null}))
            .unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene).unwrap().cinema_finish,
            None
        );
        let review = meta(&server.direct(&json!({"scene_path":scene})).unwrap());
        assert!(review.get("finish").is_none_or(|f| f.is_null()), "{review}");
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn finish_needs_a_3d_scene_and_focus_follows_the_track() {
        let mut flat = SceneDocument::default_starter(luro_core::SceneMode::D2);
        assert!(apply(&mut flat, &json!({"profile":"hotel_noir"})).is_err());
        assert_eq!(flat.cinema_finish, None);
        let mut doc = SceneDocument::default_starter(luro_core::SceneMode::D3);
        assert!(apply(&mut doc, &json!({"depth_of_field":{"follow_lens":true}})).is_err());
        assert_eq!(doc.cinema_finish, None);
        apply(
            &mut doc,
            &json!({"profile":"archival_photo","depth_of_field":{"focus_m":3}}),
        )
        .unwrap();
        let r = report(&doc).unwrap();
        assert_eq!(r["depth_of_field"]["mode"], "fixed");
        assert_eq!(r["depth_of_field"]["focus_m"], 3.0);
        assert!((r["vignette"].as_f64().unwrap() - 0.45).abs() < 1e-6);
        apply(&mut doc, &Value::Null).unwrap();
        assert!(report(&doc).is_none());
    }
}
