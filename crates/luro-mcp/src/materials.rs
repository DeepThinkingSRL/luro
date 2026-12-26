//! Opt-in cinematic material profiles for `luro_direct_3d` (Cinema 44).
//!
//! `materials` sets `SceneDocument.cinema_materials`: skin, hair, cloth, metal or glass
//! shading on a whole entity (static props) or on one glTF material of a skinned GLB actor,
//! selected by `material` name or `material_index`. It is scene level, so it survives later
//! direction edits; `"materials": null` removes it. Selectors are checked against the
//! actual primitives of the actor's GLB and refused when they match nothing, are ambiguous
//! or target a mesh that is not drawn skinned. The response adds a read-only
//! `meta.materials` with the resolved profiles, the material list of every profiled actor
//! (so the right name or index can be picked), warnings and limitations.
use luro_core::material_look::{CinemaMaterials, MaterialProfile, Selector, MAX_ASSIGNMENTS};
use luro_core::SceneDocument;
use luro_render::material_render::{primitive_ranges, PrimitiveRange};
use serde_json::{json, Value};

pub(crate) const LIMITATIONS: [&str; 8] = [
    "Profiles are shading approximations in the forward renderer, not measured materials: skin is wrapped diffuse with a warm terminator band (no subsurface diffusion), hair assumes strands run down the surface (world up projected on it) because imported meshes carry no strand tangents, cloth is a Charlie-style sheen, metal is metallic GGX colored by the base color.",
    "Glass is two draws over the finished opaque image: what is behind is multiplied by tint x (1 - opacity) x (1 - Fresnel), then the Fresnel reflection of the environment and lights is added. There is no refraction offset, blur, caustics or absorption by thickness; glass does not write depth, so fog and depth of field use what is behind it.",
    "Overlapping glass surfaces are sorted per entity (back to front by origin), not per triangle; interpenetrating glass may composite in the wrong order.",
    "The stage mirror reflection draws every entity with its original shading: opaque profiles (skin, hair, cloth, metal) appear unprofiled in the mirror and glass is absent from it. Whole-entity glass casts no shadow; glass parts of a skinned actor still cast the actor's full shadow.",
    "Per-material selectors work only on skinned GLB actors that are drawn posed (bundled characters, or project GLBs with an actor track). Static GLB props merge their primitives and accept whole-entity profiles only.",
    "Selectors match glTF material names exactly and material indices as stored in the file; primitives without a material (glTF default material) cannot be selected.",
    "A tint multiplies the existing color (vertex colors, base color, texture); without a tint colors are unchanged. Profiles are static: they do not animate over the timeline.",
    "Profiles follow the stage scope rule (cinematic cursor only unless scope is always); no editor panel yet (MCP and scene files only).",
];

/// JSON schema for the `materials` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let num = |lo: f64, hi: f64| json!({"type":"number","minimum":lo,"maximum":hi});
    json!({"type":["object","null"],"additionalProperties":false,"required":["assignments"],
        "description":"Optional scene-level cinematic material profiles (Cinema 44), used by cutscene playback, editor preview, storyboards and video export (scope always also applies them in game play). null removes them. Each assignment shades a whole entity (static props) or, with material (glTF name) or material_index, only those primitives of a skinned GLB actor; the rest of the actor keeps its original draw. meta.materials lists the materials of every profiled actor. Source assets are never modified.",
        "properties":{
            "scope":{"enum":["cinematic","always"],"default":"cinematic"},
            "assignments":{"type":"array","minItems":1,"maxItems":MAX_ASSIGNMENTS,"items":{"type":"object","additionalProperties":false,"required":["entity","profile"],"properties":{
                "entity":{"type":"string","minLength":1},
                "material":{"type":"string","minLength":1,"description":"glTF material name of a skinned GLB actor (exact)."},
                "material_index":{"type":"integer","minimum":0,"description":"glTF material index of a skinned GLB actor. Not together with material."},
                "profile":{"enum":["skin","hair","cloth","metal","glass"]},
                "tint":{"type":"array","minItems":3,"maxItems":3,"items":num(0.,2.),"description":"Linear multiplier of the selected color (metal specular color, glass tint). Omit to keep colors."},
                "roughness":num(0.05,1.),
                "strength":{"type":"number","minimum":0,"maximum":1,"description":"Skin wrap, hair or cloth sheen, metalness. Defaults: skin 0.6, hair 0.7, cloth 0.8, metal 1. Not for glass."},
                "opacity":{"type":"number","minimum":0.02,"maximum":0.98,"description":"Glass only (default 0.15): light scattered instead of transmitted."}}}}}})
}

fn resolved_uri(doc: &SceneDocument, uri: &str) -> String {
    if uri.starts_with("assets/models/") && uri.ends_with(".glb") {
        if let Some(root) = &doc.asset_root {
            return root.join(uri).to_string_lossy().replace('\\', "/");
        }
    }
    uri.to_string()
}

/// Primitive ranges of the entity's mesh when it is drawn as a skinned GLB actor.
fn skinned_ranges(doc: &SceneDocument, mesh_uri: &str) -> Option<Vec<PrimitiveRange>> {
    if mesh_uri == "builtin://hero" {
        return None;
    }
    let uri = resolved_uri(doc, mesh_uri);
    let bundled = luro_render::library::get(&uri).is_some_and(|a| a.character());
    if !(bundled || uri.ends_with(".glb")) {
        return None;
    }
    luro_render::SkinnedAsset::load_character(&uri).ok()?;
    primitive_ranges(&uri).ok()
}

fn names(ranges: &[PrimitiveRange]) -> String {
    let mut seen: Vec<String> = Vec::new();
    for r in ranges {
        if let Some(i) = r.material_index {
            let label = format!("{i}:{}", r.material_name.as_deref().unwrap_or("(unnamed)"));
            if !seen.contains(&label) {
                seen.push(label);
            }
        }
    }
    seen.join(", ")
}

/// Checks every assignment against the scene and the actor's GLB.
pub(crate) fn check(doc: &SceneDocument, m: &CinemaMaterials) -> Result<(), String> {
    m.validate(&|n| doc.entities.iter().any(|e| e.name == n))?;
    for a in &m.assignments {
        let found: Vec<_> = doc.entities.iter().filter(|e| e.name == a.entity).collect();
        if found.len() != 1 {
            return Err(format!(
                "Material entity {} must exist exactly once",
                a.entity
            ));
        }
        let mesh = found[0]
            .mesh
            .as_ref()
            .ok_or_else(|| format!("Material entity {} has no mesh", a.entity))?;
        if matches!(
            mesh.mesh_uri.as_str(),
            "builtin://water" | "procedural://terrain"
        ) {
            return Err(format!(
                "{} is a water or terrain surface; cinematic profiles are not supported on it",
                a.entity
            ));
        }
        let sel = a.selector();
        if sel == Selector::Entity {
            continue;
        }
        let ranges = skinned_ranges(doc, &mesh.mesh_uri).ok_or_else(|| {
            format!("Per-material selectors need a skinned GLB actor; {} ({}) is not one. Use a whole-entity profile on static props", a.entity, mesh.mesh_uri)
        })?;
        let hit: Vec<&PrimitiveRange> = ranges
            .iter()
            .filter(|r| luro_render::material_render::selects(a, r))
            .collect();
        if hit.is_empty() {
            return Err(format!(
                "No primitive of {} uses that material; available: {}",
                a.entity,
                names(&ranges)
            ));
        }
        if let Selector::Name(n) = sel {
            let mut idx: Vec<Option<u32>> = hit.iter().map(|r| r.material_index).collect();
            idx.dedup();
            if idx.len() > 1 {
                return Err(format!(
                    "Several materials of {} are named {n}; use material_index ({})",
                    a.entity,
                    names(&ranges)
                ));
            }
        }
    }
    Ok(())
}

/// Applies the `materials` input: an object replaces the profiles after validation, `null`
/// removes them. On error the document is unchanged.
pub(crate) fn apply(doc: &mut SceneDocument, input: &Value) -> Result<(), String> {
    if input.is_null() {
        doc.cinema_materials = None;
        return Ok(());
    }
    if doc.mode != luro_core::SceneMode::D3 {
        return Err("materials needs a 3D scene".into());
    }
    let m: CinemaMaterials =
        serde_json::from_value(input.clone()).map_err(|e| format!("materials: {e}"))?;
    check(doc, &m).map_err(|e| format!("materials: {e}"))?;
    doc.cinema_materials = Some(m);
    Ok(())
}

/// Read-only `meta.materials`, or `None` without profiles.
pub(crate) fn report(doc: &SceneDocument) -> Option<Value> {
    let m = doc.cinema_materials.as_ref()?;
    let track = doc.cinematic_track.as_ref();
    let mut warnings: Vec<String> = Vec::new();
    let mirror = doc
        .cinema_stage
        .as_ref()
        .is_some_and(|s| s.mirror.is_some());
    if mirror
        && m
            .assignments
            .iter()
            .any(|a| a.profile != MaterialProfile::Glass)
    {
        warnings.push("The stage mirror reflection shows opaque profiles (skin, hair, cloth, metal) with their original shading".into());
    }
    let assignments: Vec<Value> = m
        .assignments
        .iter()
        .map(|a| {
            let r = a.resolve();
            let mut v = json!({"entity":a.entity,"profile":a.profile,"material":a.material,"material_index":a.material_index,
                "tint":r.tint,"roughness":r.roughness});
            if a.profile == MaterialProfile::Glass {
                v["opacity"] = json!(r.strength);
                v["transmission"] = json!(r.transmission());
            } else {
                v["strength"] = json!(r.strength);
            }
            v
        })
        .collect();
    let mut actors = Vec::new();
    let mut entities: Vec<&str> = m.assignments.iter().map(|a| a.entity.as_str()).collect();
    entities.dedup();
    for name in entities {
        let Some(mesh) = doc
            .entities
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| e.mesh.as_ref())
        else {
            continue;
        };
        let own: Vec<_> = m.for_entity(name).collect();
        let Some(ranges) = skinned_ranges(doc, &mesh.mesh_uri) else {
            if own.iter().any(|a| a.profile == MaterialProfile::Glass) {
                warnings.push(format!(
                    "Glass on {name} is not reflected by the stage mirror and casts no shadow"
                ));
            }
            continue;
        };
        let whole = own.iter().any(|a| a.selector() == Selector::Entity);
        let mut list: Vec<Value> = Vec::new();
        for r in &ranges {
            let Some(i) = r.material_index else { continue };
            let profile = own
                .iter()
                .find(|a| luro_render::material_render::selects(a, r))
                .map(|a| a.profile);
            if let Some(entry) = list.iter_mut().find(|e| e["index"] == i) {
                entry["triangles"] =
                    json!(entry["triangles"].as_u64().unwrap_or(0) + (r.count / 3) as u64);
            } else {
                list.push(json!({"index":i,"name":r.material_name,"base_color":r.base_color,"triangles":r.count / 3,"profile":profile}));
            }
        }
        if whole && list.len() > 1 {
            warnings.push(format!("{name} has {} materials and a whole-entity profile shades all of them; select materials by name or index instead", list.len()));
        }
        if own.iter().any(|a| a.profile == MaterialProfile::Glass) {
            warnings.push(format!("Glass parts of {name} still cast the actor's full shadow and are not reflected by the stage mirror"));
        }
        let bundled = luro_render::library::get(&mesh.mesh_uri).is_some();
        let directed = track.is_some_and(|t| t.actors.iter().any(|x| x.target == name));
        if !bundled && !directed {
            warnings.push(format!("{name} has no actor track; a project GLB is drawn static and its per-material profiles do not apply"));
        }
        actors.push(json!({"entity":name,"mesh":mesh.mesh_uri,"materials":list}));
    }
    Some(
        json!({"scope":m.scope,"assignments":assignments,"actors":actors,"warnings":warnings,
        "limits":{"max_assignments":MAX_ASSIGNMENTS},"limitations":LIMITATIONS}),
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
    fn cinema_materials_example_previews_saves_reloads_reports_and_refuses_invalid_input() {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let scene = root.join("scenes/camp.lscene");
        let example: Value =
            serde_json::from_str(include_str!("../studio/cinema-materials.json")).unwrap();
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
        assert_eq!(images, 2);
        let m = meta(&outs[0].1);
        let mm = &m["materials"];
        assert_eq!(mm["assignments"].as_array().unwrap().len(), 5, "{mm}");
        assert!(
            mm["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .all(|w| !w.as_str().unwrap().contains("whole-entity")),
            "{mm}"
        );
        assert_eq!(
            mm["limitations"].as_array().unwrap().len(),
            LIMITATIONS.len()
        );
        let mara = &mm["actors"][0];
        assert_eq!(mara["entity"], "Mara");
        let list = mara["materials"].as_array().unwrap();
        let profile_of = |name: &str| {
            list.iter()
                .find(|e| e["name"] == name)
                .map(|e| e["profile"].clone())
        };
        assert_eq!(profile_of("mara0"), Some(json!("skin")));
        assert_eq!(profile_of("mara2"), Some(json!("hair")));
        assert!(
            list.iter().filter(|e| e["profile"].is_null()).count() >= 2,
            "other materials keep their draw"
        );
        let pane = mm["assignments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["entity"] == "Pane")
            .unwrap();
        assert!(pane["transmission"][1].as_f64().unwrap() > 0.8);
        // Saved at scene level; reload, review and direction edits keep it.
        let saved = SceneDocument::load_from_file(&scene).unwrap();
        let stored = saved.cinema_materials.clone().unwrap();
        assert_eq!(stored.assignments.len(), 5);
        let review = meta(&server.direct(&json!({"scene_path":scene})).unwrap());
        assert_eq!(review["materials"]["assignments"], mm["assignments"]);
        let mut redo = outs[1].0.clone();
        redo.as_object_mut().unwrap().remove("materials");
        server.direct(&redo).unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene)
                .unwrap()
                .cinema_materials,
            Some(stored)
        );
        // Refusals change nothing, for saves and previews alike.
        let before = std::fs::read(&scene).unwrap();
        for (pointer, value) in [
            ("/materials/assignments/0/entity", json!("Ghost")),
            (
                "/materials/assignments/0/material",
                json!("no_such_material"),
            ),
            ("/materials/assignments/0/material_index", json!(0)),
            ("/materials/assignments/2/material_index", json!(99)),
            ("/materials/assignments/0/profile", json!("velvet")),
            ("/materials/assignments/0/subsurface", json!(1)),
            ("/materials/assignments/0/opacity", json!(0.5)),
            ("/materials/assignments/0/tint", json!([3, 1, 1])),
            ("/materials/assignments/3/material", json!("mara0")),
            ("/materials/assignments/4/opacity", json!(1)),
            ("/materials/assignments/4/strength", json!(0.5)),
            ("/materials/assignments/1/material", json!("mara0")),
            ("/materials/assignments", json!([])),
            ("/materials/shader", json!("x")),
        ] {
            for preview in [false, true] {
                let mut bad = outs[1].0.clone();
                bad["preview"] = json!(preview);
                set(&mut bad, pointer, value.clone());
                assert!(server.direct(&bad).is_err(), "{pointer} preview {preview}");
                assert_eq!(std::fs::read(&scene).unwrap(), before, "{pointer}");
            }
        }
        // A whole-entity profile on the multi-material actor is allowed but warned about.
        let mut whole = doc_with(&saved);
        apply(
            &mut whole,
            &json!({"assignments":[{"entity":"Mara","profile":"skin"}]}),
        )
        .unwrap();
        let w = report(&whole).unwrap();
        assert!(
            w["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x.as_str().unwrap().contains("whole-entity")),
            "{w}"
        );
        // A materials-only edit with null removes them.
        server
            .direct(&json!({"scene_path":scene,"materials":null}))
            .unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene)
                .unwrap()
                .cinema_materials,
            None
        );
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn opaque_profiles_warn_that_the_stage_mirror_shows_original_shading() {
        let mut doc = SceneDocument::default_starter(luro_core::SceneMode::D3);
        let mut cube = luro_core::EntityBlueprint::new("Box");
        cube.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://cube",
            [1.; 4],
        ));
        doc.entities.push(cube);
        apply(
            &mut doc,
            &json!({"assignments":[{"entity":"Box","profile":"metal"}]}),
        )
        .unwrap();
        let mirrored = |r: &Value| {
            r["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|w| w.as_str().unwrap().contains("original shading"))
        };
        assert!(!mirrored(&report(&doc).unwrap()), "no mirror, no warning");
        crate::stage::apply(
            &mut doc,
            &json!({"mirror":{"center":[0,1.5,-2],"width":1,"height":1}}),
        )
        .unwrap();
        assert!(mirrored(&report(&doc).unwrap()));
    }

    fn doc_with(d: &SceneDocument) -> SceneDocument {
        let mut d = d.clone();
        d.cinema_materials = None;
        d
    }

    #[test]
    fn flat_scenes_and_static_selectors_are_refused() {
        let mut flat = SceneDocument::default_starter(luro_core::SceneMode::D2);
        assert!(apply(&mut flat, &json!({"assignments":[]})).is_err());
        let mut doc = SceneDocument::default_starter(luro_core::SceneMode::D3);
        let mut cube = luro_core::EntityBlueprint::new("Box");
        cube.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://cube",
            [1.; 4],
        ));
        doc.entities.push(cube);
        let err = apply(
            &mut doc,
            &json!({"assignments":[{"entity":"Box","material_index":0,"profile":"metal"}]}),
        )
        .unwrap_err();
        assert!(err.contains("whole-entity"), "{err}");
        assert_eq!(doc.cinema_materials, None);
        apply(
            &mut doc,
            &json!({"assignments":[{"entity":"Box","profile":"metal"}]}),
        )
        .unwrap();
        assert!(report(&doc).unwrap()["actors"]
            .as_array()
            .unwrap()
            .is_empty());
        apply(&mut doc, &Value::Null).unwrap();
        assert!(report(&doc).is_none());
    }
}
