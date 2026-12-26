//! Opt-in lower-body gait audit for `luro_direct_3d` (Cinema 46). With `gait_audit: true` or
//! an options object the response adds a read-only `meta.gait_audit` built by
//! [`luro_render::gait_audit::audit`] from the final drawn poses and skinned meshes. It never
//! changes the track, the saved scene or playback, and it does not fix anything.
use luro_core::SceneDocument;
use luro_render::gait_audit::{self as audit, GaitAuditRequest};
use serde_json::{json, Value};

/// JSON schema for the `gait_audit` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let materials = |what: &str| json!({"type":"array","maxItems":32,"items":{"oneOf":[{"type":"integer","minimum":0},{"type":"string","minLength":1}]},"description":what});
    json!({"description":"Read-only lower-body advisory in meta.gait_audit (no auto-fix). Samples final drawn poses and CPU-skins the real mesh: garment_leg_crossing (leg vertices outside every covering layer of the selected garment materials, sleeves weighted to arm bones, seams and rest-pose crossings excluded), leg_crossing (knee or ankle past the other leg across the hip axis), inter_leg_penetration (measured core capsules, an estimate), and from evaluated sole vertices foot_sinking, stance_drift, foot_hovering (stationary foot above ground) and both_feet_off_ground (class airborne when the hips rise, hover otherwise). A garment crossing also needs the leg vertex's body path (hip joint, thigh or shin bone, vertex) to pass through the layer; projections onto unrelated faces are only counted in coverage.actors_audited[].garment_check.projection_only. garment_check also gives untested samples with reasons (max_pair_tests, max_cell_visits; untested samples report no crossing) and surface: independent proper leg/garment triangle-triangle intersections, rest versus animated, with intervals, peak times and points (seams and coplanar contacts excluded). Findings carry times, side, peak depth in metres, motion phase (idle, locomotion, turning) and evidence; coverage lists materials matched, budgets, truncation and warnings. true uses defaults (no garment check). Works when reviewing a saved scene (scene_path only), previewing or saving; never edits the track or files.",
        "oneOf":[{"type":"boolean"},{"type":"object","additionalProperties":false,"properties":{
            "actors":{"type":"array","maxItems":audit::MAX_ACTORS,"items":{"type":"string"},"description":"Actor entity names; default every actor of the track."},
            "start":{"type":"number","minimum":0},"end":{"type":"number","minimum":0},
            "step":{"type":"number","minimum":0.0083,"maximum":1,"default":0.041667},
            "garment":materials("glTF material indices or names of the garment (for example a coat); empty skips the garment check."),
            "legs":materials("glTF material indices or names of the leg surface (for example trousers); default the vertices weighted to the thigh, shin and foot bones."),
            "above_hip":{"type":"number","minimum":0,"maximum":1,"default":0.1,"description":"Metres above the hip joint kept in the garment band."},
            "below_hip":{"type":"number","minimum":0.05,"maximum":1.5,"description":"Metres below the hip joint kept; default the selected garment's lowest vertex plus 2 cm (its hem)."},
            "min_depth":{"type":"number","minimum":0.002,"maximum":0.2,"default":0.01},
            "min_seconds":{"type":"number","minimum":0,"maximum":5,"default":0.08},
            "seam_tolerance":{"type":"number","minimum":0,"maximum":0.05,"default":0.006},
            "search_depth":{"type":"number","minimum":0.02,"maximum":0.3,"default":0.12},
            "ground":{"type":"number","description":"Ground height; default the actor's footing ground, else 0."},
            "contact_band":{"type":"number","minimum":0.005,"maximum":0.2,"default":0.025},
            "sink_tolerance":{"type":"number","minimum":0,"maximum":0.1,"default":0.01},
            "drift_tolerance":{"type":"number","minimum":0.005,"maximum":0.3,"default":0.03},
            "crossing_margin":{"type":"number","minimum":0,"maximum":0.2,"default":0.02},
            "max_leg_vertices":{"type":"integer","minimum":16,"maximum":20000,"default":3000},
            "max_garment_triangles":{"type":"integer","minimum":16,"maximum":100000,"default":12000},
            "max_pair_tests":{"type":"integer","minimum":1000,"maximum":100000000,"default":20000000},
            "max_surface_tests":{"type":"integer","minimum":1000,"maximum":100000000,"default":20000000,"description":"Leg triangle to garment triangle surface tests per request for garment_check.surface."}}}]})
}

/// `None` when absent or false, the default options for `true`, else the parsed object.
pub(crate) fn parse(value: Option<&Value>) -> Result<Option<GaitAuditRequest>, String> {
    match value {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(GaitAuditRequest::default())),
        Some(o @ Value::Object(_)) => {
            let r: GaitAuditRequest =
                serde_json::from_value(o.clone()).map_err(|e| format!("gait_audit: {e}"))?;
            r.validate()?;
            Ok(Some(r))
        }
        Some(_) => Err("gait_audit must be true, false or an options object".into()),
    }
}

/// The `meta.gait_audit` report for the validated timeline of `doc`.
pub(crate) fn report(doc: &SceneDocument, req: &GaitAuditRequest) -> Result<Value, String> {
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
        let path =
            std::env::temp_dir().join(format!("luro_gait_audit_{}.lscene", uuid::Uuid::new_v4()));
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

    /// MaraA moves 1.5 m forward over 3 s, then stands.
    fn request(path: &std::path::Path) -> Value {
        let k = |t: f32, z: f32| json!({"time":t,"position":[0,0.85,z],"yaw":0,"clip":"Idle"});
        json!({"scene_path":path,"preview":true,
            "cameras":[{"time":0,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":4,"camera_pos":[0.5,1.5,5],"camera_target":[0,1,0],"fov_degrees":40}],
            "actors":[{"target":"MaraA","keys":[k(0.,0.),k(3.,1.5),k(4.,1.5)]}]})
    }

    #[test]
    fn gait_audit_is_opt_in_and_preview_never_writes() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("gait_audit").is_none(),
            "default response must not change"
        );
        req["gait_audit"] = json!({"actors":["MaraA"],"garment":["mara0"],"step":0.125});
        let audited = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(audited["saved"], false);
        assert_eq!(audited["track"], plain["track"]);
        let report = &audited["gait_audit"];
        let actor = &report["coverage"]["actors_audited"][0];
        assert_eq!(actor["actor"], "MaraA", "{report}");
        assert!(actor["garment_materials"]
            .as_array()
            .is_some_and(|m| !m.is_empty()));
        assert!(
            actor["phase_samples"]["locomotion"]
                .as_u64()
                .is_some_and(|n| n > 0),
            "{actor}"
        );
        assert!(report["summary"]["findings_total"].is_u64());
        assert!(report["limitations"]
            .as_str()
            .is_some_and(|s| !s.is_empty()));
        req["gait_audit"] = json!(true);
        let defaults = meta(&server.direct(&req).unwrap());
        assert!(defaults["gait_audit"]["coverage"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w
                .as_str()
                .unwrap()
                .contains("no garment materials selected")));
        for bad in [
            json!({"step":0}),
            json!({"actors":["Nobody"]}),
            json!({"phase":1}),
            json!("yes"),
            json!({"garment":[4],"legs":[4]}),
        ] {
            req["gait_audit"] = bad.clone();
            assert!(server.direct(&req).is_err(), "{bad}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gait_audit_reviews_saved_scene_without_rewriting() {
        let server = server();
        let path = scene();
        let mut save = request(&path);
        save["preview"] = json!(false);
        let saved = meta(&server.direct(&save).unwrap());
        assert_eq!(saved["saved"], true);
        assert!(saved.get("gait_audit").is_none());
        let bytes = std::fs::read(&path).unwrap();
        let review = meta(
            &server
                .direct(&json!({"scene_path":path,"gait_audit":{"actors":["MaraA"],"step":0.25}}))
                .unwrap(),
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "review must not write"
        );
        assert_eq!(review["saved"], false);
        assert_eq!(
            review["gait_audit"]["coverage"]["actors_audited"][0]["samples"],
            17
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gait_preflight_check_is_opt_in_and_read_only() {
        let server = server();
        let path = scene();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path);
        req["preflight"] = json!(true);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(plain["preflight"]["details"].get("gait_audit").is_none(), "not a default check");
        req["preflight"] = json!({"checks":["gait"],"gait":{"actors":["MaraA"],"step":0.25}});
        let gait = meta(&server.direct(&req).unwrap());
        let details = &gait["preflight"]["details"]["gait_audit"];
        assert_eq!(details["coverage"]["actors_audited"][0]["actor"], "MaraA", "{gait}");
        req["preflight"] = json!({"gait":{"step":0.25}});
        assert!(server.direct(&req).is_err(), "gait options need the gait check");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn gait_audit_schema_exposes_surface_budget_and_parses_it() {
        let s = super::schema();
        assert_eq!(s["oneOf"][1]["properties"]["max_surface_tests"]["minimum"], 1000);
        let r = super::parse(Some(&json!({"garment":[4],"max_surface_tests":5000})))
            .unwrap()
            .unwrap();
        assert_eq!(r.max_surface_tests, 5000);
        assert!(super::parse(Some(&json!({"max_surface_tests":10}))).is_err());
    }

    #[test]
    fn gait_audit_schema_is_discoverable() {
        let tools = crate::studio::definitions();
        let direct = tools
            .iter()
            .find(|t| t["name"] == "luro_direct_3d")
            .unwrap();
        let s = &direct["inputSchema"]["properties"]["gait_audit"];
        assert!(s["oneOf"][1]["properties"]["garment"].is_object(), "{s}");
        assert!(s["description"]
            .as_str()
            .unwrap()
            .contains("garment_leg_crossing"));
    }
}
