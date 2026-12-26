//! Opt-in surface audit for `luro_direct_3d`. With `surface_audit: true` the response adds a
//! read-only `meta.surface_audit` built by [`luro_render::surface_audit::audit_scene`]: faces
//! of two different materials of one GLB mesh that are near-coplanar and overlap with a
//! positive area (z-fighting risk). It never changes the track, the saved scene or playback.
use luro_core::SceneDocument;
use serde_json::{json, Value};

/// JSON schema for the `surface_audit` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    json!({"type":"boolean","default":false,"description":"Read-only advisory in meta.surface_audit: for each distinct GLB used by scene entities (bundled builtin:// GLBs and project assets/models/*.glb, read inside the project only), finds faces of two different materials of the same mesh that are near-coplanar and overlap with a positive area in bind/rest space (z-fighting risk, e.g. a cuff cap lying on a sleeve end cap). Shared vertices or edges alone are not reported. Each finding gives mesh_uri, entities, the material pair, overlap_area, example locations in asset space, reason and suggestion; coverage lists skipped assets and capped work. Works when reviewing, previewing or saving; never edits files or the track."})
}

/// The `meta.surface_audit` report for `doc`.
pub(crate) fn report(doc: &SceneDocument) -> Value {
    serde_json::to_value(luro_render::surface_audit::audit_scene(doc))
        .unwrap_or_else(|e| json!({"error": e.to_string()}))
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{EntityBlueprint, MeshComponent, SceneDocument, SceneMode};
    use luro_render::surface_audit::triangle_glb;
    use luro_vault::VaultIndex;
    use serde_json::{json, Value};
    use std::path::{Path, PathBuf};

    fn server() -> McpServer {
        McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    fn cap(c: [f32; 3], r: f32, n: usize, phase: f32) -> Vec<[f32; 3]> {
        let p = |k: usize| {
            let a = (phase + 360. * k as f32 / n as f32).to_radians();
            [c[0] + r * a.cos(), c[1], c[2] + r * a.sin()]
        };
        (0..n).flat_map(|k| [c, p(k), p(k + 1)]).collect()
    }

    /// A coat GLB whose sleeve end caps (material 4) and cuff caps (material 5) share a plane.
    fn project() -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("luro_surface_mcp_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("assets/models")).unwrap();
        std::fs::create_dir_all(root.join("scenes")).unwrap();
        let (mut sleeve, mut cuff) = (Vec::new(), Vec::new());
        for side in [-1f32, 1.] {
            sleeve.extend(cap([0.224 * side, 0.005, 0.043], 0.05, 8, 0.));
            cuff.extend(cap([0.224 * side, 0.005, 0.043], 0.045, 6, 15.));
        }
        let glb = triangle_glb(&[(sleeve, 4), (cuff, 5)], 6, false);
        std::fs::write(root.join("assets/models/coat.glb"), glb).unwrap();
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Coat");
        e.mesh = Some(MeshComponent::primitive("assets/models/coat.glb", [1.; 4]));
        doc.entities.push(e);
        let scene = root.join("scenes/film.lscene");
        doc.save_to_file(&scene).unwrap();
        (root, scene)
    }

    fn request(path: &Path) -> Value {
        json!({"scene_path":path,"preview":true,
            "cameras":[{"time":0,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":2,"camera_pos":[0.5,1.5,5],"camera_target":[0,1,0],"fov_degrees":40}]})
    }

    fn coat(report: &Value) -> Vec<Value> {
        report["surface_audit"]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["mesh_uri"] == "assets/models/coat.glb")
            .cloned()
            .collect()
    }

    #[test]
    fn surface_audit_is_opt_in_and_preview_never_writes() {
        let server = server();
        let (root, path) = project();
        let original = std::fs::read(&path).unwrap();
        let mut req = request(&path);
        let plain = meta(&server.direct(&req).unwrap());
        assert!(
            plain.get("surface_audit").is_none(),
            "default response must not change"
        );
        req["surface_audit"] = json!(true);
        let audited = meta(&server.direct(&req).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(audited["saved"], false);
        assert_eq!(audited["track"], plain["track"]);
        let found = coat(&audited);
        assert_eq!(found.len(), 1, "{}", audited["surface_audit"]);
        let f = &found[0];
        assert_eq!(f["code"], "coplanar_material_overlap");
        assert_eq!(f["entities"], json!(["Coat"]));
        assert_eq!(f["materials"][0]["index"], 4);
        assert_eq!(f["materials"][1]["index"], 5);
        let xs: Vec<f64> = f["locations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["center"][0].as_f64().unwrap())
            .collect();
        assert_eq!(xs.len(), 2);
        assert!(
            xs.iter().any(|x| (x + 0.224).abs() < 1e-3)
                && xs.iter().any(|x| (x - 0.224).abs() < 1e-3),
            "{xs:?}"
        );
        assert!(f["suggestion"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(
            audited["surface_audit"]["coverage"]["assets_audited"]
                .as_u64()
                .unwrap()
                >= 1
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn surface_audit_reviews_saved_scene_without_rewriting() {
        let server = server();
        let (root, path) = project();
        let mut save = request(&path);
        save["preview"] = json!(false);
        let saved = meta(&server.direct(&save).unwrap());
        assert_eq!(saved["saved"], true);
        assert!(saved.get("surface_audit").is_none());
        let bytes = std::fs::read(&path).unwrap();
        let review = meta(
            &server
                .direct(&json!({"scene_path":path,"surface_audit":true}))
                .unwrap(),
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "review must not write"
        );
        assert_eq!(review["saved"], false);
        assert_eq!(coat(&review).len(), 1);
        let _ = std::fs::remove_dir_all(root);
    }
}
