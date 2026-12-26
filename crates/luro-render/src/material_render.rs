//! Render-side helpers of the optional cinematic material profiles
//! (`SceneDocument.cinema_materials`, Cinema 44).
//!
//! A skinned GLB actor is uploaded once as one vertex and index buffer (`SkinnedAsset`), with
//! its primitives appended in glTF order. [`primitive_ranges`] reads the same file again
//! and returns the index range, material index, name and base color of every primitive in
//! that order, so the renderer can draw only the selected ranges with a profile and the
//! remaining ranges with the original instance data. Nothing is written back to the asset
//! or to the shared GPU buffers: the profile lives in per-draw instance data only.
use luro_core::material_look::{CinemaMaterials, MaterialAssignment, Selector};

/// One glTF primitive of a skinned actor, as a range of its shared index buffer.
#[derive(Debug, Clone, PartialEq)]
pub struct PrimitiveRange {
    /// First index in the actor's index buffer.
    pub start: u32,
    pub count: u32,
    /// glTF material index (`None` for the default material).
    pub material_index: Option<u32>,
    pub material_name: Option<String>,
    pub base_color: [f32; 4],
}

/// Primitive ranges of the skinned model at `uri`, in the order used by
/// `SkinnedAsset::load_gltf`.
pub fn primitive_ranges(uri: &str) -> Result<Vec<PrimitiveRange>, String> {
    let (doc, buffers, _) = crate::mesh::import_gltf(std::path::Path::new(uri))?;
    let mut out = Vec::new();
    let mut start = 0u32;
    // Same iteration and skip rule as the skinned loader: every primitive of every mesh,
    // in document order, skipping primitives without positions.
    for m in doc.meshes() {
        for prim in m.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let count = match reader.read_indices() {
                Some(ind) => ind.into_u32().count(),
                None => positions.count(),
            } as u32;
            let material = prim.material();
            out.push(PrimitiveRange {
                start,
                count,
                material_index: material.index().map(|i| i as u32),
                material_name: material.name().map(str::to_string),
                base_color: material.pbr_metallic_roughness().base_color_factor(),
            });
            start += count;
        }
    }
    Ok(out)
}

/// Whether `a` selects the primitive `r`.
pub fn selects(a: &MaterialAssignment, r: &PrimitiveRange) -> bool {
    match a.selector() {
        Selector::Entity => true,
        Selector::Name(n) => r.material_name.as_deref() == Some(n),
        Selector::Index(i) => r.material_index == Some(i),
    }
}

/// For each range, the assignment of `entity` that selects it (`None` keeps the original
/// draw).
pub fn assign<'a>(
    materials: &'a CinemaMaterials,
    entity: &str,
    ranges: &[PrimitiveRange],
) -> Vec<Option<&'a MaterialAssignment>> {
    let own: Vec<&'a MaterialAssignment> = materials
        .assignments
        .iter()
        .filter(|a| a.entity == entity)
        .collect();
    ranges
        .iter()
        .map(|r| own.iter().copied().find(|a| selects(a, r)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SkinnedAsset;

    fn mats(v: serde_json::Value) -> CinemaMaterials {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn ranges_follow_the_skinned_index_buffer_of_a_multi_material_glb() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let ranges = primitive_ranges("builtin://mara").unwrap();
        assert!(
            ranges.len() > 3,
            "Mara has several materials: {}",
            ranges.len()
        );
        let mut next = 0;
        for r in &ranges {
            assert_eq!(r.start, next, "ranges are contiguous and ordered");
            assert!(r.count % 3 == 0 && r.count > 0);
            next += r.count;
        }
        assert_eq!(
            next as usize,
            rig.indices.len(),
            "ranges cover the whole index buffer"
        );
        assert!(ranges
            .iter()
            .any(|r| r.material_name.as_deref() == Some("mara0")));
        assert!(primitive_ranges("builtin://no_such_model").is_err());
    }

    use glam::Vec3;
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, MeshComponent,
        SceneDocument, SceneMode, Transform3D,
    };

    fn cube(name: &str, pos: [f32; 3], scale: [f32; 3], color: [f32; 3]) -> EntityBlueprint {
        let mut e = EntityBlueprint::new(name);
        e.transform = Transform3D::from_xyz(pos[0], pos[1], pos[2]);
        e.transform.scale = Vec3::from_array(scale);
        e.mesh = Some(MeshComponent::primitive(
            "builtin://cube",
            [color[0], color[1], color[2], 1.],
        ));
        e
    }

    fn scene(
        eye: [f32; 3],
        look: [f32; 3],
        entities: Vec<EntityBlueprint>,
        actors: &[(&str, [f32; 3])],
    ) -> SceneDocument {
        let mut d = SceneDocument::default_starter(SceneMode::D3);
        d.entities.retain(|e| e.tag.as_deref() != Some("Player"));
        d.entities.extend(entities);
        let mut t = CinematicTrack::preset_boss_reveal();
        let key = |time| CinematicKeyframe {
            time,
            camera_pos: eye,
            camera_target: look,
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        };
        t.keyframes = vec![key(0.), key(2.)];
        t.cuts.clear();
        t.effects.clear();
        t.actors = actors
            .iter()
            .map(|(name, p)| {
                let mut m = EntityBlueprint::new(*name);
                m.transform = Transform3D::from_xyz(p[0], p[1], p[2]);
                m.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
                d.entities.push(m);
                ActorTrack {
                    target: name.to_string(),
                    keys: vec![ActorKey {
                        time: 0.,
                        position: *p,
                        yaw: 0.,
                        clip: "Idle".into(),
                        speed: 1.,
                        ease: false,
                    }],
                }
            })
            .collect();
        d.cinematic_track = Some(t);
        d
    }

    fn shot(d: &SceneDocument) -> image::RgbaImage {
        crate::movie::validate(d).unwrap();
        let png = crate::movie::storyboard(d, &[1.]).unwrap().remove(0);
        image::load_from_memory(&png).unwrap().to_rgba8()
    }

    fn with(d: &SceneDocument, m: serde_json::Value) -> SceneDocument {
        let mut d = d.clone();
        d.cinema_materials = Some(mats(m));
        d
    }

    /// Pixels whose rgb differs by more than 2 between two shots.
    fn changed(a: &image::RgbaImage, b: &image::RgbaImage) -> Vec<(u32, u32)> {
        a.enumerate_pixels()
            .filter(|(x, y, p)| (0..3).any(|c| p.0[c].abs_diff(b.get_pixel(*x, *y).0[c]) > 2))
            .map(|(x, y, _)| (x, y))
            .collect()
    }

    fn two_maras() -> SceneDocument {
        let mut d = scene(
            [0., 1.2, 3.2],
            [0., 1.0, 0.],
            vec![],
            &[("Mara", [-0.55, 0.85, 0.]), ("Twin", [0.55, 0.85, 0.])],
        );
        d.entities.push(cube(
            "Back",
            [0., 1.5, -1.5],
            [6., 4., 0.1],
            [0.2, 0.2, 0.22],
        ));
        d
    }

    #[test]
    fn gpu_per_material_profile_changes_only_the_selected_part_of_one_actor() {
        let d = two_maras();
        let base = shot(&d);
        let w = base.width();
        let part = shot(&with(
            &d,
            serde_json::json!({"assignments":[
            {"entity":"Mara","material":"mara0","profile":"metal","tint":[2.0,1.6,0.4],"roughness":0.2}]}),
        ));
        let whole = shot(&with(
            &d,
            serde_json::json!({"assignments":[
            {"entity":"Mara","profile":"metal","tint":[2.0,1.6,0.4],"roughness":0.2}]}),
        ));
        let (dp, dw) = (changed(&base, &part), changed(&base, &whole));
        assert!(
            dp.len() > 50,
            "the selected material is shaded: {}",
            dp.len()
        );
        assert!(
            dp.len() * 10 < dw.len() * 9,
            "only part of the actor changes: {} vs {}",
            dp.len(),
            dw.len()
        );
        // The twin shares the same GLB and GPU asset but keeps its original draw.
        for set in [&dp, &dw] {
            assert!(
                set.iter().all(|(x, _)| *x < w / 2),
                "no leak to the other actor"
            );
        }
        // Repeated renders are identical (no state carried between frames).
        assert!(changed(&part, &shot(&with(&d, serde_json::json!({"assignments":[
            {"entity":"Mara","material":"mara0","profile":"metal","tint":[2.0,1.6,0.4],"roughness":0.2}]})))).is_empty());
        // Skin without a tint keeps the warm vertex colors of the selected part.
        let skin = shot(&with(
            &d,
            serde_json::json!({"assignments":[
            {"entity":"Mara","material":"mara0","profile":"skin"}]}),
        ));
        let ds = changed(&base, &skin);
        assert!(!ds.is_empty() && ds.iter().all(|(x, _)| *x < w / 2));
        let mean = |img: &image::RgbaImage, set: &[(u32, u32)], c: usize| {
            set.iter()
                .map(|(x, y)| img.get_pixel(*x, *y).0[c] as f32)
                .sum::<f32>()
                / set.len() as f32
        };
        assert!(mean(&skin, &ds, 0) > mean(&skin, &ds, 2), "skin stays warm");
    }

    #[test]
    fn gpu_glass_is_tinted_and_see_through_with_depth() {
        let d = scene(
            [0., 1., 3.],
            [0., 1., 0.],
            vec![
                cube("Back", [0., 1., -2.], [6., 4., 0.1], [0.1, 0.6, 0.15]),
                cube("Red", [0., 1., -1.], [0.3, 0.3, 0.3], [0.9, 0.08, 0.06]),
                cube("Pane", [0., 1., 0.], [1.2, 1.2, 0.05], [0.9, 0.9, 0.9]),
            ],
            &[],
        );
        let base = shot(&d);
        let (w, h) = base.dimensions();
        let px = |img: &image::RgbaImage, fx: f32, fy: f32| {
            let p = img
                .get_pixel((w as f32 * fx) as u32, (h as f32 * fy) as u32)
                .0;
            [p[0] as f32, p[1] as f32, p[2] as f32]
        };
        let c = px(&base, 0.5, 0.5);
        assert!(
            c[0] < 1.5 * c[1],
            "without a profile the pane is opaque: {c:?}"
        );
        let clear = shot(&with(
            &d,
            serde_json::json!({"assignments":[{"entity":"Pane","profile":"glass","opacity":0.08}]}),
        ));
        let c = px(&clear, 0.5, 0.5);
        assert!(
            c[0] > 1.5 * c[1] && c[0] > 1.5 * c[2],
            "the red cube behind the glass is visible: {c:?}"
        );
        let side = px(&clear, 0.5 + 0.08, 0.5);
        assert!(
            side[1] > 1.3 * side[0],
            "the backdrop shows through the pane: {side:?}"
        );
        let green = shot(&with(
            &d,
            serde_json::json!({"assignments":[{"entity":"Pane","profile":"glass","opacity":0.08,"tint":[0.25,1.0,0.35]}]}),
        ));
        let g = px(&green, 0.5, 0.5);
        assert!(
            g[0] < 0.6 * c[0],
            "a green tint absorbs the red behind: {g:?} vs {c:?}"
        );
        // Outside the pane nothing changes.
        for (fx, fy) in [(0.05, 0.05), (0.95, 0.9), (0.1, 0.5)] {
            let (a, b) = (px(&base, fx, fy), px(&clear, fx, fy));
            assert!(
                (0..3).all(|i| (a[i] - b[i]).abs() <= 2.),
                "{fx},{fy}: {a:?} {b:?}"
            );
        }
    }

    #[test]
    fn gpu_cloth_hair_and_skin_profiles_shade_a_static_prop_differently() {
        let d = scene(
            [0., 1., 3.],
            [0., 1., 0.],
            vec![cube("Prop", [0., 1., 0.], [1., 1., 1.], [0.6, 0.45, 0.35])],
            &[],
        );
        let base = shot(&d);
        let mut seen = vec![base.clone()];
        for p in ["skin", "hair", "cloth", "metal"] {
            let img = shot(&with(
                &d,
                serde_json::json!({"assignments":[{"entity":"Prop","profile":p}]}),
            ));
            for (i, other) in seen.iter().enumerate() {
                assert!(changed(other, &img).len() > 50, "{p} differs from shot {i}");
            }
            seen.push(img);
        }
    }

    #[test]
    fn assignment_selects_only_matching_primitives_of_its_entity() {
        let ranges = primitive_ranges("builtin://mara").unwrap();
        let m = mats(serde_json::json!({"assignments":[
            {"entity":"Mara","material":"mara0","profile":"skin"},
            {"entity":"Mara","material_index":4,"profile":"cloth"},
            {"entity":"Elias","material":"mara2","profile":"hair"}]}));
        let picks = assign(&m, "Mara", &ranges);
        assert_eq!(picks.len(), ranges.len());
        for (r, p) in ranges.iter().zip(&picks) {
            let expected = if r.material_name.as_deref() == Some("mara0") {
                Some("skin")
            } else if r.material_index == Some(4) {
                Some("cloth")
            } else {
                None
            };
            assert_eq!(p.map(|a| a.profile.key()), expected, "{r:?}");
        }
        assert!(
            picks.iter().any(Option::is_none),
            "other materials keep their draw"
        );
        assert!(picks.iter().any(Option::is_some));
        assert!(assign(&m, "Nobody", &ranges).iter().all(Option::is_none));
    }
}
