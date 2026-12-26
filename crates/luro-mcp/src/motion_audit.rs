//! Opt-in motion audit for `luro_direct_3d`. With `motion_audit: true` the response adds a
//! read-only `meta.motion_audit` built by the pure [`luro_core::motion_audit::audit`]. It
//! never changes the track, the saved scene or playback.
use luro_core::motion_audit as audit;
use luro_core::SceneDocument;
use serde_json::{json, Value};

/// JSON schema for the `motion_audit` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    json!({"type":"boolean","default":false,"description":"Read-only advisory in meta.motion_audit: flags arm reach keys anchored to the actor itself that keep a hand on the wrong side of the body (right hand at +X, left hand at -X; actors face +Z) with weight >= 0.5 for 0.75 s or more while the actor walks or turns. Works when reviewing, previewing or saving; never edits the track. Not a collision test."})
}

/// The `meta.motion_audit` report for the validated timeline of `doc`.
pub(crate) fn report(doc: &SceneDocument, duration: f32) -> Value {
    let findings = doc
        .cinematic_track
        .as_ref()
        .map(|t| audit::audit(&t.actors, &t.acting, duration))
        .unwrap_or_default();
    json!({
        "seconds": duration,
        "findings": findings,
        "thresholds": {
            "side_margin_m": audit::SIDE_MARGIN,
            "min_weight": audit::MIN_WEIGHT,
            "min_crossed_seconds": audit::MIN_CROSSED_SECONDS,
            "min_moving_seconds": audit::MIN_MOVING_SECONDS,
            "move_speed_m_per_s": audit::MOVE_SPEED,
            "turn_speed_deg_per_s": audit::TURN_SPEED
        },
        "limitations": "Advisory heuristic over key data only: arm reach targets anchored to their own actor, sampled every 1/30 s (at most 18000 samples per arm) with playback interpolation. It does not test meshes, posed bones or collisions, skips spans anchored to other entities and ignores brief crosses and stationary actors."
    })
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{SceneDocument, SceneMode};
    use luro_vault::VaultIndex;
    use serde_json::{json, Value};

    fn server() -> McpServer {
        McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn scene() -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("luro_motion_audit_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("MaraA");
        e.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://mara",
            [1.; 4],
        ));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        path
    }

    /// The real regression: right_arm world stop at 7.5, self-relative (+0.2,-0.13,0) at 7.85
    /// and 12.3 with default weight while MaraA walks 10.6-12.1 and turns 12.3-13.2.
    fn request(path: &std::path::Path, x: f32, weight: f32) -> Value {
        let k = |t: f32, z: f32, yaw: f32| json!({"time":t,"position":[0,0.85,z],"yaw":yaw,"clip":"Idle"});
        let self_key = |t: f32| {
            let mut v = json!({"time":t,"limb":"right_arm","target":{"position":[x,-0.13,0],"relative_to":"MaraA"}});
            if weight < 1. {
                v["weight"] = json!(weight);
            }
            v
        };
        json!({"scene_path":path,"preview":true,
            "cameras":[{"time":0,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":14,"camera_pos":[0.5,1.5,5],"camera_target":[0,1,0],"fov_degrees":40}],
            "actors":[{"target":"MaraA","keys":[k(0.,0.,0.),k(10.6,0.,0.),k(12.1,1.5,0.),k(12.3,1.5,0.),k(13.2,1.5,90.),k(14.,1.5,90.)]}],
            "acting":[{"target":"MaraA","reach":[{"time":7.5,"limb":"right_arm","target":{"position":[-0.25,1.0,0.35]}},
                self_key(7.85),self_key(12.3)]}]})
    }

    #[test]
    fn motion_audit_is_opt_in_and_preview_never_writes() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path, 0.2, 1.);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("motion_audit").is_none(),
            "default response must not change"
        );
        req["motion_audit"] = json!(true);
        let audited = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(audited["saved"], false);
        assert_eq!(audited["track"], plain["track"]);
        let found = audited["motion_audit"]["findings"].as_array().unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["code"], "wrong_side_self_reach");
        assert_eq!(found[0]["target"], "MaraA");
        assert_eq!(found[0]["limb"], "right_arm");
        assert!(found[0]["start"].as_f64().unwrap() <= 7.85);
        assert!(found[0]["end"].as_f64().unwrap() >= 13.2);
        assert!(found[0]["suggestion"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn motion_audit_reviews_saved_scene_without_rewriting() {
        let server = server();
        let path = scene();
        for (x, weight, expected) in [(0.2, 1., 1), (-0.23, 0., 0)] {
            let mut save = request(&path, x, weight);
            save["preview"] = json!(false);
            let saved = meta(&server.direct(&save).unwrap());
            assert_eq!(saved["saved"], true);
            assert!(saved.get("motion_audit").is_none());
            let bytes = std::fs::read(&path).unwrap();
            let review = meta(
                &server
                    .direct(&json!({"scene_path":path,"motion_audit":true}))
                    .unwrap(),
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
                bytes,
                "review must not write"
            );
            assert_eq!(review["saved"], false);
            assert_eq!(review["track"]["acting"], saved["track"]["acting"]);
            assert_eq!(
                review["motion_audit"]["findings"].as_array().unwrap().len(),
                expected,
                "x={x}"
            );
        }
        std::fs::remove_file(path).unwrap();
    }
}
