//! Opt-in presence layer for `luro_direct_3d` (Cinema 30 to 33): breathing, weight
//! transfer, micro-movement, emotional beats with face and body language, and eye-led
//! looks, stored as `CinematicTrack.presence` and drawn by `luro_render::presence`. With a
//! `presence` input the response adds a read-only `meta.presence` with the exact timing of
//! every beat and look and what the actor's rig supports.
use luro_core::SceneDocument;
use serde_json::{json, Value};

/// JSON schema for the `presence` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let num = |lo: f64, hi: f64, d: &str| json!({"type":"number","minimum":lo,"maximum":hi,"description":d});
    let anchor = json!({"type":"object","additionalProperties":false,"required":["position"],"properties":{
        "position":{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3},
        "relative_to":{"type":"string","description":"scene entity or actor the position follows"}}});
    json!({"type":"array","maxItems":64,
        "description":"Optional presence layer per actor (an empty acting track is added when missing). breathing: short inhale, longer exhale, chest lift and uneven shoulders. weight_shift: restrained foot-to-foot transfer through pelvis and spine. micro: subtle head, neck and chest movement. seed gives each actor its own phase; intensity scales the body. beats ramp over attack, hold and release: fear (fear face, withdrawal), nervous (fear plus a tight smile, asymmetric shoulders, fidget), surprise (surprise face, recoil then settle), anger (angry face, forward tension), sadness (sad face, slump). looks: eyes turn first over eye_time, neck and head follow after lead over head_time, limited by max_eye and max_head; each look must start after the previous one is released. Body runs before footing and reach IK, feet stay where the animation put them, the actor root never moves, authored acting gaze keeps priority, lip-synced mouth shapes and blinks are kept. Rigs without eye joints turn the head only; rigs without Hips/Spine/Chest refuse body features; facial beats need a Mouth bone (or face:false). Identity outside start..end and every beat or look. Pure function of timeline time; playback uses no model or service. Omitted when empty; without it nothing changes.",
        "items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
        "target":{"type":"string"},
        "seed":{"type":"integer","minimum":0,"maximum":4294967295u64},
        "intensity":num(0.,1.5,"body scale, default 1"),
        "start":time,"end":time,"fade":num(0.,3.,"seconds inside start..end, default 0.5"),
        "breathing":{"type":"object","additionalProperties":false,"properties":{
            "rate":num(6.,30.,"breaths per minute, default 14"),"depth":num(0.,2.,"default 1"),"asymmetry":num(0.,1.,"default 0.3")}},
        "weight_shift":{"type":"object","additionalProperties":false,"properties":{
            "period":num(4.,30.,"seconds per left-right-left, default 9"),"amount":num(0.,1.,"default 0.5")}},
        "micro":{"type":"object","additionalProperties":false,"properties":{"amount":num(0.,1.,"default 0.5")}},
        "beats":{"type":"array","maxItems":256,"items":{"type":"object","additionalProperties":false,"required":["emotion","start"],"properties":{
            "emotion":{"enum":["fear","nervous","surprise","anger","sadness"]},"start":time,
            "attack":num(0.05,3.,"default 0.3"),"hold":num(0.,30.,"default 1"),"release":num(0.05,5.,"default 0.8"),
            "intensity":num(0.,1.,"default 1"),"face":{"type":"boolean","description":"default true"},"body":{"type":"boolean","description":"default true"}}}},
        "looks":{"type":"array","maxItems":256,"items":{"type":"object","additionalProperties":false,"required":["start","end","target"],"properties":{
            "start":time,"end":time,"target":anchor,"weight":num(0.,1.,"default 1"),
            "eye_time":num(0.03,0.4,"default 0.1"),"lead":num(0.,1.,"head delay after the eyes, default 0.18"),
            "head_time":num(0.1,2.,"default 0.5"),"head_share":num(0.,1.,"share of the turn taken by neck and head, default 0.75"),
            "max_eye":num(5.,35.,"degrees, default 25"),"max_head":num(5.,80.,"degrees, default 60")}}}}}})
}

/// The `meta.presence` report: timing in timeline seconds and rig support per actor.
pub(crate) fn report(doc: &SceneDocument) -> Result<Value, String> {
    let Some(track) = &doc.cinematic_track else {
        return Ok(json!([]));
    };
    let coverage = luro_render::presence::coverage(doc)?;
    let out: Vec<Value> = track
        .presence
        .iter()
        .zip(coverage)
        .map(|(p, c)| {
            let beats: Vec<Value> = p
                .beats
                .iter()
                .map(|b| {
                    let peak = b.start + b.attack;
                    json!({"emotion":b.emotion,"start":b.start,"peak":peak,"release":peak + b.hold,
                        "neutral":peak + b.hold + b.release,"face":b.face,"body":b.body})
                })
                .collect();
            let looks: Vec<Value> = p
                .looks
                .iter()
                .map(|l| {
                    json!({"start":l.start,"eyes_on_target":l.start + l.eye_time,"head_starts":l.start + l.lead,
                        "head_settled":l.start + l.lead + l.head_time,"end":l.end,"released":l.released(),
                        "mode":if c.eyes {"eyes_then_head"} else {"head_only"},"target":l.target.relative_to})
                })
                .collect();
            json!({"target":p.target,"window":[p.start, p.end],"fade":p.fade,
                "breathing":p.breathing.is_some(),"weight_shift":p.weight_shift.is_some(),"micro":p.micro.is_some(),
                "beats":beats,"looks":looks,
                "rig":{"name":c.rig,"eyes":c.eyes,"head":c.head,"neck":c.neck,"torso":c.torso,
                    "shoulders":c.shoulders,"feet_held":c.feet,"notes":c.notes}})
        })
        .collect();
    Ok(json!(out))
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{EntityBlueprint, MeshComponent, SceneDocument, SceneMode, Transform3D};
    use serde_json::{json, Value};

    fn server() -> McpServer {
        McpServer {
            vault: luro_vault::VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    fn lobby() -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("luro_presence_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut clerk = EntityBlueprint::new("Clerk");
        clerk.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        let mut photo = EntityBlueprint::new("Photograph");
        photo.transform = Transform3D::from_xyz(0.55, 1.0, 0.45);
        doc.entities.extend([clerk, photo]);
        doc.save_to_file(&path).unwrap();
        path
    }

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn hotel_clerk_example_previews_reports_saves_reloads_and_refuses_bad_data() {
        let server = server();
        let path = lobby();
        let original = std::fs::read(&path).unwrap();
        let example: Value =
            serde_json::from_str(include_str!("../studio/hotel-clerk-presence.json")).unwrap();
        let mut req = example["request"].clone();
        req["scene_path"] = json!(path);
        let out = server.direct(&req).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "preview does not save"
        );
        assert_eq!(
            out["content"].as_array().unwrap().len(),
            1 + 5,
            "one rendered frame per time"
        );
        let m = meta(&out);
        let p = &m["presence"][0];
        assert_eq!(p["target"], "Clerk");
        assert_eq!(p["rig"]["eyes"], true, "{p}");
        assert_eq!(p["rig"]["feet_held"], 2);
        let look = &p["looks"][0];
        assert_eq!(look["mode"], "eyes_then_head");
        assert!(look["head_starts"].as_f64().unwrap() > look["eyes_on_target"].as_f64().unwrap());
        assert_eq!(look["target"], "Photograph");
        let beats = p["beats"].as_array().unwrap();
        assert_eq!(
            (beats[0]["emotion"].as_str(), beats[1]["emotion"].as_str()),
            (Some("surprise"), Some("fear"))
        );
        assert!(beats[1]["neutral"].as_f64().unwrap() <= 10.);

        let mut save = req.clone();
        save["preview"] = json!(false);
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path)
            .unwrap()
            .cinematic_track
            .unwrap();
        assert_eq!(saved.presence.len(), 1);
        assert_eq!(saved.presence[0].beats.len(), 3);
        assert!(
            saved.acting_for("Clerk").is_some(),
            "an empty acting track is added"
        );
        let reloaded = SceneDocument::load_from_file(&path).unwrap();
        assert_eq!(reloaded.cinematic_track.unwrap(), saved, "reload is stable");
        // Reviewing the saved scene reports the same layer.
        let review = meta(
            &server
                .direct(&json!({"scene_path":path,"times":[3.4]}))
                .unwrap(),
        );
        assert_eq!(review["presence"][0]["looks"], m["presence"][0]["looks"]);

        let before = std::fs::read(&path).unwrap();
        for (pointer, value) in [
            ("/presence/0/target", json!("Ghost")),
            ("/presence/0/intensity", json!(-1)),
            ("/presence/0/breathing/rate", json!(90)),
            ("/presence/0/looks/0/max_eye", json!(70)),
            ("/presence/0/looks/0/target/relative_to", json!("Nobody")),
            ("/presence/0/beats/0/emotion", json!("joy")),
            ("/presence/0/beats/1/start", json!(30)),
        ] {
            let mut bad = save.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(server.direct(&bad).is_err(), "{pointer}");
            assert_eq!(std::fs::read(&path).unwrap(), before, "{pointer}");
        }
        let mut unknown = save.clone();
        unknown["presence"][0]["swagger"] = json!(1);
        assert!(server.direct(&unknown).is_err());
        assert!(server
            .direct(&json!({"scene_path":path,"presence":[]}))
            .is_err());

        // Without the input nothing changes: no meta, no field in the saved file.
        let mut plain = save.clone();
        plain.as_object_mut().unwrap().remove("presence");
        let m = meta(&server.direct(&plain).unwrap());
        assert!(m.get("presence").is_none());
        assert!(!std::fs::read_to_string(&path).unwrap().contains("presence"));
        std::fs::remove_file(path).unwrap();
    }
}
