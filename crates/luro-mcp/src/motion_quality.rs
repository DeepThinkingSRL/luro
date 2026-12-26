//! Opt-in motion quality audit for `luro_direct_3d` (Cinema 28). With `motion_quality: true`
//! or an options object the response adds a read-only `meta.motion_quality` built by
//! [`luro_render::motion_quality::audit`] from the final drawn poses. It is also a
//! selectable preflight check (`checks: ["motion_quality"]`). It never changes the track,
//! the saved scene or playback.
use luro_core::SceneDocument;
use luro_render::motion_quality::{self as audit, MotionQualityRequest};
use serde_json::{json, Value};

/// JSON schema for the `motion_quality` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    json!({"description":"Read-only advisory in meta.motion_quality: samples the final drawn poses and reports pose_pop (a hips, forearm or hand position that jumps between samples far more than around it), angular_snap (a hips, chest, head or arm bone that turns at least 30 degrees in one sample, far more than around it) and implausible_joint (an elbow folded below 20 degrees, a wrist bent past 110 degrees or a stretched arm segment held for 0.1 s), with actor, group, bone, times, evidence and a recommendation. Sample windows spanning camera cuts are skipped. Thresholds are fixed. true uses defaults; an object selects actors, an interval and the step.",
        "oneOf":[{"type":"boolean"},{"type":"object","additionalProperties":false,"properties":{
            "actors":{"type":"array","maxItems":audit::MAX_ACTORS,"items":{"type":"string"},"description":"Actor entity names; default every actor and acting target of the track."},
            "start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},
            "step":{"type":"number","minimum":0.0166,"maximum":0.25,"default":0.0333}}}]})
}

/// `None` when absent or false, the default options for `true`, else the parsed object.
pub(crate) fn parse(value: Option<&Value>) -> Result<Option<MotionQualityRequest>, String> {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(MotionQualityRequest::default())),
        Some(o @ Value::Object(_)) => {
            let r: MotionQualityRequest =
                serde_json::from_value(o.clone()).map_err(|e| format!("motion_quality: {e}"))?;
            r.validate()?;
            Ok(Some(r))
        }
        Some(_) => Err("motion_quality must be true, false or an options object".into()),
    }
}

/// The `meta.motion_quality` report for the validated timeline of `doc`.
pub(crate) fn report(doc: &SceneDocument, req: &MotionQualityRequest) -> Result<Value, String> {
    serde_json::to_value(audit::audit(doc, req)?).map_err(|e| e.to_string())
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
        let path = std::env::temp_dir().join(format!(
            "luro_motion_quality_{}.lscene",
            uuid::Uuid::new_v4()
        ));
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

    /// MaraA jumps 1 m sideways at 5 s; with `cut` the camera cuts at that moment.
    fn request(path: &std::path::Path, cut: bool) -> Value {
        let k = |t: f32, x: f32| json!({"time":t,"position":[x,0.85,0],"yaw":0,"clip":"Idle"});
        let cam = |t: f32| json!({"time":t,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40});
        let mut v = json!({"scene_path":path,"preview":true,
            "cameras":[cam(0.),cam(5.01),cam(14.)],
            "actors":[{"target":"MaraA","keys":[k(0.,0.),k(5.,0.),k(5.02,1.),k(14.,1.)]}]});
        if cut {
            v["cuts"] = json!([5.01]);
        }
        v
    }

    #[test]
    fn motion_quality_is_opt_in_and_preview_never_writes() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path, false);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("motion_quality").is_none(),
            "default response must not change"
        );
        req["motion_quality"] = json!({"actors":["MaraA"]});
        let audited = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(audited["saved"], false);
        assert_eq!(audited["track"], plain["track"]);
        let report = &audited["motion_quality"];
        let found = report["findings"].as_array().unwrap();
        assert_eq!(found.len(), 1, "{report}");
        assert_eq!(found[0]["code"], "pose_pop");
        assert_eq!(found[0]["actor"], "MaraA");
        assert_eq!(found[0]["group"], "body");
        assert!(found[0]["recommendation"]
            .as_str()
            .is_some_and(|s| s.contains("cut")));
        assert_eq!(report["coverage"]["complete"], true, "{report}");

        let mut cut = request(&path, true);
        cut["motion_quality"] = json!(true);
        let clean = meta(&server.direct(&cut).unwrap());
        assert_eq!(
            clean["motion_quality"]["findings"],
            json!([]),
            "{}",
            clean["motion_quality"]
        );
        let cuts = clean["motion_quality"]["coverage"]["cuts_excluded"]
            .as_array()
            .unwrap();
        assert_eq!(cuts.len(), 1);
        assert!((cuts[0].as_f64().unwrap() - 5.01).abs() < 1e-5, "{cuts:?}");

        req["motion_quality"] = json!({"step":0});
        assert!(server.direct(&req).is_err());
        req["motion_quality"] = json!({"actors":["Nobody"]});
        assert!(server.direct(&req).is_err());
        req["motion_quality"] = json!({"threshold":0.01});
        assert!(
            server.direct(&req).is_err(),
            "thresholds are not adjustable"
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn motion_quality_is_a_selectable_preflight_check() {
        let server = server();
        let path = scene();
        let mut req = request(&path, false);
        req["preflight"] =
            json!({"checks":["motion_quality"],"motion_quality":{"actors":["MaraA"]}});
        let out = meta(&server.direct(&req).unwrap());
        let report = &out["preflight"];
        assert_eq!(report["status"], "issues", "{report}");
        assert_eq!(report["coverage"]["checks_run"], json!(["motion_quality"]));
        let f = &report["findings"][0];
        assert_eq!(f["source"], "motion_quality");
        assert_eq!(f["code"], "pose_pop");
        assert_eq!(f["subject"], "MaraA");
        assert_eq!(f["evidence"]["group"], "body");
        assert!(report["details"]["motion_quality"].is_object());

        let mut cut = request(&path, true);
        cut["preflight"] = json!({"checks":["motion_quality"]});
        let out = meta(&server.direct(&cut).unwrap());
        assert_eq!(out["preflight"]["status"], "clean", "{}", out["preflight"]);

        // Not part of the default checks, and options without the check are refused.
        req["preflight"] = json!({"checks":["timeline"]});
        let out = meta(&server.direct(&req).unwrap());
        assert!(out["preflight"]["details"].get("motion_quality").is_none());
        req["preflight"] = json!({"checks":["timeline"],"motion_quality":true});
        assert!(server.direct(&req).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
