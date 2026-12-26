//! Render-side helpers of the optional film finish (`SceneDocument.cinema_finish`,
//! Cinema 45). The finish is applied once per frame in the shared post-process pass:
//! its exposure multiplies the frame exposure before tone mapping, its grade is baked into
//! the same 3D LUT that track lighting uses (validation refuses both grading at once), its
//! vignette replaces the scene vignette and a fixed focus fills the depth of field only
//! when the track lens has no focus keys. Lens optics (live or offline) are applied first
//! and kept. Without a finish every value is unchanged, so the legacy path is identical.
use luro_core::finish::CinemaFinish;
use luro_core::grade::Grade;
use luro_core::{LuroWorld, PostProcessSettings, SceneMode};

/// The finish that applies to this frame, if any (3D scenes only).
pub fn active(world: &LuroWorld, cursor: Option<f32>) -> Option<&CinemaFinish> {
    if world.mode != SceneMode::D3 {
        return None;
    }
    world.cinema_finish.as_ref().filter(|f| f.active(cursor))
}

/// Post-process settings of the frame with the finish applied once.
pub(crate) fn post(
    finish: Option<&CinemaFinish>,
    world: &LuroWorld,
    pp: PostProcessSettings,
) -> PostProcessSettings {
    finish.map_or(pp, |f| f.apply_post(pp, world.cinematic_track.as_ref()))
}

/// The grade to bake into the shared LUT and its blend, when the finish grades.
pub(crate) fn grade(finish: Option<&CinemaFinish>) -> Option<(Grade, f32)> {
    finish
        .filter(|f| f.grades())
        .map(|f| (f.grade(), f.grade_strength))
}

/// Whether the finish drives a fixed focus this frame (drawn with the stable film kernel).
pub(crate) fn fixed_focus(finish: Option<&CinemaFinish>, world: &LuroWorld) -> bool {
    finish.is_some_and(|f| {
        f.fixed_focus(world.cinematic_track.as_ref().and_then(|t| t.lens.as_ref()))
            .is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use luro_core::film_lens::{FilmLens, FocusKey};
    use luro_core::{
        CinematicKeyframe, CinematicTrack, EntityBlueprint, MeshComponent, SceneDocument,
        Transform3D,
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

    /// A 2 s still shot from `[0, 1, 3]` toward `[0, 1, 0]` with only the given meshes.
    fn scene(entities: Vec<EntityBlueprint>) -> SceneDocument {
        let mut d = SceneDocument::default_starter(SceneMode::D3);
        d.entities.retain(|e| e.mesh.is_none());
        d.entities.extend(entities);
        let mut t = CinematicTrack::preset_boss_reveal();
        let key = |time| CinematicKeyframe {
            time,
            camera_pos: [0., 1., 3.],
            camera_target: [0., 1., 0.],
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        };
        t.keyframes = vec![key(0.), key(2.)];
        t.cuts.clear();
        t.effects.clear();
        t.actors.clear();
        d.cinematic_track = Some(t);
        d
    }

    fn room() -> SceneDocument {
        scene(vec![
            cube("Wall", [0., 1., -3.], [8., 5., 0.1], [0.55, 0.55, 0.55]),
            cube("Red", [-0.7, 1., -1.], [0.6, 0.6, 0.6], [0.8, 0.15, 0.12]),
            cube("Dark", [0.7, 1., -1.], [0.6, 0.6, 0.6], [0.04, 0.04, 0.04]),
        ])
    }

    /// A near cube on the left (2 m) and a far cube on the right (8 m), sky behind.
    fn depths() -> SceneDocument {
        scene(vec![
            cube("Near", [-0.6, 1., 1.], [0.3, 0.3, 0.3], [0.9, 0.8, 0.2]),
            cube("Far", [2.2, 1., -5.], [1.2, 1.2, 1.2], [0.2, 0.5, 0.9]),
        ])
    }

    fn with(d: &SceneDocument, f: serde_json::Value) -> SceneDocument {
        let mut d = d.clone();
        d.cinema_finish = Some(serde_json::from_value(f).unwrap());
        d
    }

    fn png(d: &SceneDocument, t: f32) -> Vec<u8> {
        crate::movie::storyboard(d, &[t]).unwrap().remove(0)
    }

    fn shot(d: &SceneDocument, t: f32) -> image::RgbaImage {
        image::load_from_memory(&png(d, t)).unwrap().to_rgba8()
    }

    fn luma(p: &image::Rgba<u8>) -> f32 {
        0.2126 * p.0[0] as f32 + 0.7152 * p.0[1] as f32 + 0.0722 * p.0[2] as f32
    }

    fn mean_luma(img: &image::RgbaImage) -> f32 {
        img.pixels().map(luma).sum::<f32>() / img.pixels().len() as f32
    }

    /// Pixels whose rgb differs by more than 2, split into (left half, right half).
    fn changed(a: &image::RgbaImage, b: &image::RgbaImage) -> (usize, usize) {
        let w = a.width();
        let mut out = (0, 0);
        for (x, y, p) in a.enumerate_pixels() {
            if (0..3).any(|c| p.0[c].abs_diff(b.get_pixel(x, y).0[c]) > 2) {
                if x < w / 2 {
                    out.0 += 1;
                } else {
                    out.1 += 1;
                }
            }
        }
        out
    }

    #[test]
    fn finish_scope_keeps_games_and_2d_unchanged() {
        let mut d = room();
        d.cinema_finish =
            Some(serde_json::from_value(serde_json::json!({"exposure_ev":1})).unwrap());
        let world = LuroWorld::from_scene(&d);
        assert!(active(&world, None).is_none(), "game play keeps its look");
        assert!(active(&world, Some(0.5)).is_some());
        let pp = PostProcessSettings::default();
        assert_eq!(post(active(&world, None), &world, pp), pp);
        d.cinema_finish =
            Some(serde_json::from_value(serde_json::json!({"scope":"always"})).unwrap());
        assert!(active(&LuroWorld::from_scene(&d), None).is_some());
        let mut flat = d.clone();
        flat.mode = SceneMode::D2;
        assert!(active(&LuroWorld::from_scene(&flat), Some(0.)).is_none());
        assert!(grade(None).is_none() && !fixed_focus(None, &world));
    }

    #[test]
    fn gpu_finish_absent_or_neutral_matches_legacy_and_exposure_scales_in_ev() {
        let d = room();
        let legacy = png(&d, 1.);
        assert!(
            legacy == png(&with(&d, serde_json::json!({})), 1.),
            "a neutral finish renders the legacy image"
        );
        let base = mean_luma(&image::load_from_memory(&legacy).unwrap().to_rgba8());
        let up = shot(&with(&d, serde_json::json!({"exposure_ev":1})), 1.);
        let down = shot(&with(&d, serde_json::json!({"exposure_ev":-1})), 1.);
        let (u, l) = (mean_luma(&up), mean_luma(&down));
        assert!(u > base + 8., "+1 EV brightens: {base} -> {u}");
        assert!(l < base - 8., "-1 EV darkens: {base} -> {l}");
        // Seek-stable and stateless: the same frame renders identically.
        assert!(up == shot(&with(&d, serde_json::json!({"exposure_ev":1})), 1.));
    }

    #[test]
    fn gpu_finish_looks_change_color_in_their_own_direction() {
        let d = room();
        let base = shot(&d, 1.);
        let noir = shot(
            &with(&d, serde_json::json!({"profile":"hotel_noir","vignette":0})),
            1.,
        );
        let archive = shot(
            &with(
                &d,
                serde_json::json!({"profile":"archival_photo","vignette":0}),
            ),
            1.,
        );
        // Cool shadows: blue minus red over the darkest base pixels rises with hotel noir.
        let mut lumas: Vec<f32> = base.pixels().map(luma).collect();
        lumas.sort_by(f32::total_cmp);
        let cut = lumas[lumas.len() / 20];
        let dark: Vec<(u32, u32)> = base
            .enumerate_pixels()
            .filter(|(_, _, p)| luma(p) <= cut)
            .map(|(x, y, _)| (x, y))
            .collect();
        assert!(dark.len() > 100, "the dark cube is visible: {}", dark.len());
        let cool = |img: &image::RgbaImage| {
            dark.iter()
                .map(|&(x, y)| {
                    let p = img.get_pixel(x, y).0;
                    p[2] as f32 - p[0] as f32
                })
                .sum::<f32>()
                / dark.len() as f32
        };
        assert!(
            cool(&noir) > cool(&base) + 2.,
            "{} -> {}",
            cool(&base),
            cool(&noir)
        );
        // Archival: lifted blacks and faded color.
        let min = |img: &image::RgbaImage| img.pixels().map(luma).fold(255., f32::min);
        assert!(
            min(&archive) > min(&base) + 6.,
            "{} -> {}",
            min(&base),
            min(&archive)
        );
        let sat = |img: &image::RgbaImage| {
            img.pixels()
                .map(|p| (*p.0[..3].iter().max().unwrap() - *p.0[..3].iter().min().unwrap()) as f32)
                .sum::<f32>()
        };
        assert!(
            sat(&archive) < sat(&base) * 0.7,
            "{} -> {}",
            sat(&base),
            sat(&archive)
        );
        // Grading twice is refused, not silently stacked.
        let mut lit = with(&d, serde_json::json!({"profile":"hotel_noir"}));
        lit.cinematic_track.as_mut().unwrap().lighting =
            Some(serde_json::from_value(serde_json::json!({"look":"horror"})).unwrap());
        assert!(crate::movie::validate(&lit).is_err());
        let bad = with(&d, serde_json::json!({"exposure_ev":4}));
        assert!(crate::movie::validate(&bad).is_err());
    }

    #[test]
    fn gpu_finish_fixed_focus_blurs_far_or_near() {
        let d = depths();
        let base = shot(&d, 1.);
        let near = shot(
            &with(
                &d,
                serde_json::json!({"depth_of_field":{"focus_m":2,"strength":1.5,"range":1}}),
            ),
            1.,
        );
        let far = shot(
            &with(
                &d,
                serde_json::json!({"depth_of_field":{"focus_m":8,"strength":1.5,"range":1}}),
            ),
            1.,
        );
        let (nl, nr) = changed(&base, &near);
        let (fl, fr) = changed(&base, &far);
        assert!(
            nr > 50 && nr > 3 * nl,
            "focus near blurs the far cube: {nl} {nr}"
        );
        assert!(
            fl > 50 && fl > 3 * fr,
            "focus far blurs the near cube: {fl} {fr}"
        );
    }

    #[test]
    fn gpu_finish_follows_moving_lens_focus_and_seeks_exactly() {
        let lens = |a: f32, b: f32| {
            let mut d = with(
                &depths(),
                serde_json::json!({"profile":"hotel_noir","depth_of_field":{"follow_lens":true}}),
            );
            d.cinematic_track.as_mut().unwrap().lens = Some(FilmLens {
                focus: vec![
                    FocusKey {
                        time: 0.,
                        distance: a,
                    },
                    FocusKey {
                        time: 2.,
                        distance: b,
                    },
                ],
                strength: 1.5,
                range: 1.,
                ..Default::default()
            });
            d
        };
        let pull = lens(2., 8.);
        crate::movie::validate(&pull).unwrap();
        // The finish keeps the lens focus at each time of the pull.
        assert!(
            png(&pull, 0.) == png(&lens(2., 2.), 0.),
            "starts on the near cube"
        );
        assert!(
            png(&pull, 2.) == png(&lens(8., 8.), 2.),
            "ends on the far cube"
        );
        assert!(png(&pull, 0.) != png(&pull, 2.));
        // Seeking straight to a time matches a sequential render.
        let both = crate::movie::storyboard(&pull, &[0., 2.]).unwrap();
        assert!(both[1] == png(&pull, 2.));
        // A fixed focus would override the lens: refused.
        let mut clash = pull.clone();
        clash.cinema_finish = Some(
            serde_json::from_value(serde_json::json!({"depth_of_field":{"focus_m":3}})).unwrap(),
        );
        assert!(crate::movie::validate(&clash).is_err());
    }

    #[test]
    fn gpu_finish_reaches_movie_frames() {
        let d = room();
        let raw = |d: &SceneDocument| {
            let mut sink: Vec<u8> = Vec::new();
            crate::movie::frames(
                d,
                &[1.],
                128,
                72,
                crate::movie::Framing::Auto,
                Some(&mut sink),
            )
            .unwrap();
            sink
        };
        let plain = raw(&d);
        let graded = raw(&with(
            &d,
            serde_json::json!({"profile":"archival_photo","exposure_ev":0.5}),
        ));
        assert_eq!(plain.len(), graded.len());
        assert!(
            !plain.is_empty() && plain != graded,
            "the export pipe receives finished pixels"
        );
        assert!(
            graded
                == raw(&with(
                    &d,
                    serde_json::json!({"profile":"archival_photo","exposure_ev":0.5})
                ))
        );
    }
}
