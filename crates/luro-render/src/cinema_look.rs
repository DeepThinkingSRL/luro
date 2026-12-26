//! Render-side parameters for optional cinematic lighting (`CinematicTrack.lighting`):
//! uniforms for the graded LUT, depth fog and light shafts. Without lighting every value
//! is zero, so the post-process shader keeps its legacy path; the three-point rig is
//! added as ordinary spot lights by the renderer.
use glam::{Mat4, Vec3};
use luro_core::grade::{CinematicLighting, Grade, LUT_SIZE};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct PostExtras {
    /// x = LUT blend (0 skips the LUT), y = LUT size.
    pub grade: [f32; 4],
    /// rgb = fog color, w = extinction per metre.
    pub fog: [f32; 4],
    /// xy = sun position in uv, z = strength (0 skips), w = how much the camera faces it.
    pub shafts: [f32; 4],
}

pub(crate) fn post_extras(
    lighting: Option<&CinematicLighting>,
    view_proj: Mat4,
    camera_pos: Vec3,
    camera_target: Vec3,
    light_dir: Vec3,
) -> PostExtras {
    let Some(l) = lighting else {
        return PostExtras::default();
    };
    let grade = l.effective_grade();
    // A neutral grade is the identity, so it is skipped rather than quantized through 8 bits.
    let strength = if grade == Grade::default() {
        0.
    } else {
        l.grade_strength
    };
    let mut out = PostExtras {
        grade: [strength, LUT_SIZE as f32, 0., 0.],
        ..Default::default()
    };
    if let Some(f) = l.fog.as_ref() {
        let c = l.fog_color();
        out.fog = [c[0], c[1], c[2], f.density];
        if f.shafts > 0. {
            out.shafts = shaft_params(view_proj, camera_pos, camera_target, light_dir, f.shafts);
        }
    }
    out
}

/// Screen position of the sun for radial light shafts; zero when it is behind the camera.
pub(crate) fn shaft_params(
    view_proj: Mat4,
    camera_pos: Vec3,
    camera_target: Vec3,
    light_dir: Vec3,
    strength: f32,
) -> [f32; 4] {
    let Some(to_sun) = (-light_dir).try_normalize() else {
        return [0.; 4];
    };
    let facing = (camera_target - camera_pos).normalize_or_zero().dot(to_sun);
    let clip = view_proj * (camera_pos + to_sun * 1000.).extend(1.);
    if facing <= 0. || clip.w <= 1e-4 {
        return [0.; 4];
    }
    let ndc = clip.truncate() / clip.w;
    [ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, strength, facing]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ViewportCamera;
    use luro_core::grade::Look;
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, MeshComponent,
        SceneDocument, SceneMode,
    };

    fn lighting(text: &str) -> CinematicLighting {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn no_or_neutral_lighting_keeps_every_effect_off() {
        let cam = ViewportCamera::default();
        let vp = cam.view_projection();
        let args = (vp, cam.position, cam.target, Vec3::new(-0.4, -0.8, -0.35));
        assert_eq!(
            post_extras(None, args.0, args.1, args.2, args.3),
            PostExtras::default()
        );
        let neutral = lighting("{}");
        let e = post_extras(Some(&neutral), args.0, args.1, args.2, args.3);
        assert_eq!((e.grade[0], e.fog, e.shafts), (0., [0.; 4], [0.; 4]));
        let horror = lighting(r#"{"look":"horror","fog":{"density":0.2},"grade_strength":0.7}"#);
        let e = post_extras(Some(&horror), args.0, args.1, args.2, args.3);
        assert_eq!(e.grade[0], 0.7);
        assert_eq!(e.fog[3], 0.2);
        assert_eq!(&e.fog[..3], &Look::Horror.fog_color());
    }

    #[test]
    fn shafts_follow_the_sun_on_screen_and_vanish_behind() {
        let cam = ViewportCamera {
            position: Vec3::ZERO,
            target: Vec3::NEG_Z,
            ..Default::default()
        };
        let vp = cam.view_projection();
        let ahead = shaft_params(vp, cam.position, cam.target, Vec3::Z, 0.8);
        assert!((ahead[0] - 0.5).abs() < 1e-3 && (ahead[1] - 0.5).abs() < 1e-3);
        assert_eq!(ahead[2], 0.8);
        assert!(ahead[3] > 0.99);
        let high = shaft_params(vp, cam.position, cam.target, Vec3::new(0., -0.3, 1.), 1.);
        assert!(high[1] < 0.5, "a higher sun is nearer the top: {high:?}");
        assert_eq!(
            shaft_params(vp, cam.position, cam.target, Vec3::NEG_Z, 1.),
            [0.; 4]
        );
    }

    fn film(lighting: Option<CinematicLighting>) -> SceneDocument {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Mara");
        e.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = [0., 2.]
            .map(|time| CinematicKeyframe {
                time,
                camera_pos: [0., 1.4, 3.],
                camera_target: [0., 1., 0.],
                fov_degrees: 40.,
                weather: None,
                subtitle: String::new(),
            })
            .to_vec();
        t.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0., 0.85, 0.],
                yaw: 0.,
                clip: "Idle".into(),
                speed: 1.,
                ease: false,
            }],
        }];
        t.lighting = lighting;
        doc.cinematic_track = Some(t);
        doc
    }

    #[test]
    fn lighting_changes_storyboard_pixels_and_disabled_lighting_matches_legacy() {
        let legacy = crate::movie::storyboard(&film(None), &[1.]).unwrap();
        let off = crate::movie::storyboard(&film(Some(lighting("{}"))), &[1.]).unwrap();
        assert!(
            legacy == off,
            "lighting with every effect off renders the legacy image"
        );
        let lit = lighting(
            r#"{"look":"horror","rig":{"subject":"Mara"},"fog":{"density":0.25,"shafts":1.0},"shadow_softness":1.0}"#,
        );
        crate::movie::validate(&film(Some(lit.clone()))).unwrap();
        let graded = crate::movie::storyboard(&film(Some(lit.clone())), &[1.]).unwrap();
        assert!(legacy != graded, "lighting must change the image");
        let mut ghost = lit;
        ghost.rig.as_mut().unwrap().subject = "Ghost".into();
        assert!(crate::movie::validate(&film(Some(ghost))).is_err());
    }
}
