//! Opt-in posed limb intrusion audit for `luro_direct_3d`. With `pose_audit: true` or an
//! options object the response adds a read-only `meta.pose_audit` built by
//! [`luro_render::pose_audit::audit`] from the final drawn poses. It never changes the track,
//! the saved scene or playback.
use luro_core::SceneDocument;
use luro_render::pose_audit::{self as audit, PoseAuditRequest};
use serde_json::{json, Value};

/// JSON schema for the `pose_audit` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    json!({"description":"Read-only advisory in meta.pose_audit: samples the final drawn poses (clip, motion layers, footing, reach IK, grasp, secondary, strands) and reports forearms or hands buried inside their own actor's torso (oriented abdomen and chest ellipsoids measured from the rig) for at least min_depth metres during min_seconds. true uses defaults; an object selects actors and an interval. Works when reviewing, previewing or saving; never edits the track or files.",
        "oneOf":[{"type":"boolean"},{"type":"object","additionalProperties":false,"properties":{
            "actors":{"type":"array","maxItems":audit::MAX_ACTORS,"items":{"type":"string"},"description":"Actor entity names; default every actor and acting target of the track."},
            "start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},
            "step":{"type":"number","minimum":0.0166,"maximum":2,"default":0.0667},
            "clothing_margin":{"type":"number","minimum":0,"maximum":0.15,"default":0,"description":"Metres added around the measured torso core for garments that are not part of the body mesh."},
            "min_depth":{"type":"number","minimum":0.005,"maximum":0.25,"default":0.04},
            "min_seconds":{"type":"number","minimum":0,"maximum":5,"default":0.2}}}]})
}

/// `None` when absent or false, the default options for `true`, else the parsed object.
pub(crate) fn parse(value: Option<&Value>) -> Result<Option<PoseAuditRequest>, String> {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(PoseAuditRequest::default())),
        Some(o @ Value::Object(_)) => {
            let r: PoseAuditRequest =
                serde_json::from_value(o.clone()).map_err(|e| format!("pose_audit: {e}"))?;
            r.validate()?;
            Ok(Some(r))
        }
        Some(_) => Err("pose_audit must be true, false or an options object".into()),
    }
}

/// The `meta.pose_audit` report for the validated timeline of `doc`.
pub(crate) fn report(doc: &SceneDocument, req: &PoseAuditRequest) -> Result<Value, String> {
    serde_json::to_value(audit::audit(doc, req)?).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{SceneDocument, SceneMode};
    use luro_render::attach::bone_world;
    use luro_render::SkinnedAsset;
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
            std::env::temp_dir().join(format!("luro_pose_audit_{}.lscene", uuid::Uuid::new_v4()));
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

    /// Left of MaraA's sternum in her own frame (+X is her left), measured from the rig.
    fn coat_point() -> [f32; 3] {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let at = |b: &str| bone_world(&rig, None, b).unwrap().w_axis.truncate();
        (at("Chest").lerp(at("Neck"), 0.35) + glam::Vec3::X * 0.04).to_array()
    }

    /// The old take: the right wrist is pulled toward MaraA's left into her coat at 9-12 s
    /// while she walks; `faded` is the corrected take with the reach weight at 0.
    fn request(path: &std::path::Path, faded: bool) -> Value {
        let k = |t: f32, z: f32| json!({"time":t,"position":[0,0.85,z],"yaw":0,"clip":"Idle"});
        let p = coat_point();
        let reach = |t: f32, w: f32| {
            json!({"time":t,"limb":"right_arm","weight":if faded {0.} else {w},
            "target":{"position":p,"relative_to":"MaraA"}})
        };
        json!({"scene_path":path,"preview":true,
            "cameras":[{"time":0,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":14,"camera_pos":[0.5,1.5,5],"camera_target":[0,1,0],"fov_degrees":40}],
            "actors":[{"target":"MaraA","keys":[k(0.,0.),k(10.6,0.),k(12.1,1.5),k(14.,1.5)]}],
            "acting":[{"target":"MaraA","reach":[reach(8.5,0.),reach(9.,1.),reach(12.,1.),reach(12.5,0.)]}]})
    }

    #[test]
    fn pose_audit_is_opt_in_and_preview_never_writes() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path, false);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("pose_audit").is_none(),
            "default response must not change"
        );
        req["pose_audit"] = json!({"actors":["MaraA"],"start":8,"end":13});
        let audited = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(audited["saved"], false);
        assert_eq!(audited["track"], plain["track"]);
        let report = &audited["pose_audit"];
        let found = report["findings"].as_array().unwrap();
        assert_eq!(found.len(), 1, "{report}");
        let f = &found[0];
        assert_eq!(f["code"], "limb_torso_intrusion");
        assert_eq!(f["actor"], "MaraA");
        assert_eq!(f["limb"], "right_arm");
        assert!(f["start"].as_f64().unwrap() <= 9.3, "{f}");
        assert!(f["end"].as_f64().unwrap() >= 11.7, "{f}");
        assert!(f["peak_depth_m"].as_f64().unwrap() >= 0.04, "{f}");
        assert!(f["suggestion"]
            .as_str()
            .is_some_and(|s| s.contains("reach weight")));
        assert_eq!(report["coverage"]["complete"], true, "{report}");
        assert!(report["limitations"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));

        let mut fixed = request(&path, true);
        fixed["pose_audit"] = json!(true);
        let clean = meta(&server.direct(&fixed).unwrap());
        assert_eq!(
            clean["pose_audit"]["findings"],
            json!([]),
            "{}",
            clean["pose_audit"]
        );

        req["pose_audit"] = json!({"step":0});
        assert!(server.direct(&req).is_err());
        req["pose_audit"] = json!({"actors":["Nobody"]});
        assert!(server.direct(&req).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn pose_audit_reviews_saved_scene_without_rewriting() {
        let server = server();
        let path = scene();
        let mut save = request(&path, false);
        save["preview"] = json!(false);
        let saved = meta(&server.direct(&save).unwrap());
        assert_eq!(saved["saved"], true);
        assert!(saved.get("pose_audit").is_none());
        let bytes = std::fs::read(&path).unwrap();
        let review = meta(
            &server
                .direct(&json!({"scene_path":path,"pose_audit":{"actors":["MaraA"],"start":8,"end":13}}))
                .unwrap(),
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "review must not write"
        );
        assert_eq!(review["saved"], false);
        assert_eq!(
            review["pose_audit"]["findings"].as_array().unwrap().len(),
            1
        );
        std::fs::remove_file(path).unwrap();
    }
}
