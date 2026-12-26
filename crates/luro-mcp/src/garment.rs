//! Opt-in dynamic lower garment fit for `luro_direct_3d` (Cinema 47c). The `garments` input
//! is stored as `CinematicTrack.garments` and drawn by `luro_render::garment_fit` in the
//! renderer, storyboards, exports and `gait_audit`; nothing runs at playback beyond that.
use serde_json::{json, Value};

/// JSON schema for the `garments` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let material = json!({"oneOf":[{"type":"integer","minimum":0},{"type":"string","minLength":1,"maxLength":128}]});
    json!({"type":"array","maxItems":64,
        "description":"Opt-in dynamic lower garment fit per actor (Cinema 47c). Every frame the lower band of the selected glTF materials (between above_hip over the hip joints and the hem or below_hip; vertices weighted to the arm chains, i.e. sleeves, and upper parts excluded) is rebuilt from its rest shape carried by the posed pelvis and widened into a smooth taut envelope around both final skinned legs (after IK, footing and stride), keeping shell order, the anchored waist and the hem length. Deterministic per seek; source GLBs are never edited. Needs the complete camera track.",
        "items":{"type":"object","additionalProperties":false,"required":["target","garment"],"properties":{
            "target":{"type":"string","description":"Actor of the track with a skinned GLB"},
            "garment":{"type":"array","minItems":1,"maxItems":32,"items":material,"description":"Coat or skirt materials by glTF index or name"},
            "legs":{"type":"array","maxItems":32,"items":material,"description":"Trouser or leg materials; only leg-weighted vertices are used. Empty: leg-weighted vertices of any other material"},
            "above_hip":{"type":"number","minimum":0,"maximum":0.5,"default":0.06},
            "below_hip":{"type":"number","minimum":0.05,"maximum":1.5,"description":"Default: the hem (lowest selected vertex)"},
            "anchor":{"type":"number","minimum":0.02,"maximum":0.6,"default":0.14,"description":"Metres over which the fit eases in below the band top"},
            "clearance":{"type":"number","minimum":0,"maximum":0.1,"default":0.025},
            "strength":{"type":"number","minimum":0,"maximum":1,"default":1},
            "max_flare":{"type":"number","minimum":0.02,"maximum":0.4,"default":0.2,"description":"Largest widening, metres"}}}})
}

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::{SceneDocument, SceneMode};
    use luro_vault::VaultIndex;
    use serde_json::{json, Value};

    fn request(path: &std::path::Path) -> Value {
        let key = |t: f32, x: f32, z: f32, yaw: f32, clip: &str| json!({"time":t,"position":[x,0.94,z],"yaw":yaw,"clip":clip,"speed":1,"ease":false});
        // The documented request fragment (studio guide, Cinema 47c).
        json!({"scene_path":path,"preview":true,"times":[4.125],
            "cameras":[{"time":0,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45},
                {"time":9.5,"camera_pos":[2.5,1.4,7.5],"camera_target":[0,0.8,3.5],"fov_degrees":45}],
            "actors":[{"target":"Mara","keys":[key(0.,-1.7,5.6,180.,"Idle"),key(2.35,-1.7,5.6,180.,"Idle"),
                key(2.6,-1.55,5.57,90.,"Walk"),key(4.,0.05,5.52,90.,"Walk"),key(4.45,0.2,5.2,180.,"Walk"),
                key(5.15,0.2,4.35,180.,"Walk"),key(8.1,0.18,1.02,180.,"Walk"),key(8.6,0.15,0.76,180.,"Walk"),
                key(8.75,0.15,0.75,180.,"Idle"),key(9.5,0.15,0.75,180.,"Idle")]}],
            "acting":[{"target":"Mara","crossfade":0.35}],
            "terrain":{"actors":[{"target":"Mara","grounded":{"clips":["Walk","Idle"]},"stride":{}}]},
            "footing_auto":[{"target":"Mara","ground":0,"speed":10}],
            "garments":[{"target":"Mara","garment":[4],"legs":[6],"below_hip":0.5,"clearance":0.06}],
            "gait_audit":{"actors":["Mara"],"garment":[4],"legs":[6],"start":3.5,"end":4.75,"step":0.125}})
    }

    #[test]
    fn garments_preview_save_reload_audit_and_validate() {
        let server = McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        };
        let path =
            std::env::temp_dir().join(format!("luro_garments_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Mara");
        e.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://mara",
            [1.; 4],
        ));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let original = std::fs::read(&path).unwrap();
        let req = request(&path);
        let out = server.direct(&req).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            original,
            "preview never saves"
        );
        let meta: Value =
            serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let warnings = meta["gait_audit"]["coverage"]["warnings"].to_string();
        assert!(!warnings.contains("garment fit not applied"), "{warnings}");
        let mut plain = req.clone();
        plain.as_object_mut().unwrap().remove("garments");
        let without = server.direct(&plain).unwrap();
        let m2: Value =
            serde_json::from_str(without["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_ne!(
            meta["gait_audit"]["coverage"], m2["gait_audit"]["coverage"],
            "the audit sees the fitted coat"
        );
        // Save, reload, roundtrip.
        let mut save = req.clone();
        save["preview"] = json!(false);
        save.as_object_mut().unwrap().remove("times");
        server.direct(&save).unwrap();
        let saved = SceneDocument::load_from_file(&path).unwrap();
        let g = &saved.cinematic_track.as_ref().unwrap().garments;
        assert_eq!(g.len(), 1);
        assert_eq!(
            g[0].garment,
            vec![luro_core::garment::GarmentMaterial::Index(4)]
        );
        assert_eq!(g[0].below_hip, Some(0.5));
        // Without garments the saved track has no garments field.
        let mut bare = save.clone();
        bare.as_object_mut().unwrap().remove("garments");
        server.direct(&bare).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("garments"));
        // Refusals: unknown material, out of range, unknown field, unknown actor, no camera track.
        for (ptr, value) in [
            ("/garments/0/garment/0", json!("Cape")),
            ("/garments/0/strength", json!(2)),
            ("/garments/0/wind", json!(1)),
            ("/garments/0/target", json!("Ghost")),
        ] {
            let mut bad = save.clone();
            let (parent, key) = ptr.rsplit_once('/').unwrap();
            match bad.pointer_mut(parent).unwrap() {
                Value::Array(a) => a[key.parse::<usize>().unwrap()] = value,
                Value::Object(o) => {
                    o.insert(key.into(), value);
                }
                _ => unreachable!(),
            }
            assert!(server.direct(&bad).is_err(), "{ptr}");
        }
        assert!(server
            .direct(&json!({"scene_path":path,"garments":[{"target":"Mara","garment":[4]}]}))
            .is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn garments_schema_is_discoverable() {
        let tools = crate::studio::definitions();
        let direct = tools
            .iter()
            .find(|t| t["name"] == "luro_direct_3d")
            .unwrap();
        let s = &direct["inputSchema"]["properties"]["garments"];
        assert_eq!(s["items"]["required"], json!(["target", "garment"]));
    }
}
