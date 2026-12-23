use crate::ViewportCamera;
use glam::{Quat, Vec3};
use luro_core::{CinematicTrack, PostProcessSettings};

/// Apply a live cutscene to a temporary camera. Offline frames already have optics.
pub(crate) fn live(
    world: &luro_core::LuroWorld,
    film_time: Option<f32>,
    camera: &ViewportCamera,
    post: PostProcessSettings,
) -> Option<(ViewportCamera, PostProcessSettings)> {
    if film_time.is_some() {
        return None;
    }
    let t = world.cinematic_cursor?;
    let track = world.cinematic_track.as_ref()?;
    track.lens.as_ref()?;
    let mut cam = camera.clone();
    let settings = apply(&mut cam, post, track, t);
    Some((cam, settings))
}

pub(super) fn apply(
    cam: &mut ViewportCamera,
    mut post: PostProcessSettings,
    track: &CinematicTrack,
    time: f32,
) -> PostProcessSettings {
    let Some(lens) = &track.lens else { return post };
    if let Some(depth) = lens.focus_at(time, &track.cuts) {
        post.dof_strength = lens.strength;
        post.dof_focus_distance = depth;
        post.dof_focus_range = lens.range;
        post.chromatic_aberration = 0.;
    }
    if lens.handheld > 0. {
        handheld(cam, lens.handheld, time);
    }
    post
}

/// Time-based drift, independent of render order and FPS. No frame noise.
fn handheld(cam: &mut ViewportCamera, gain: f32, time: f32) {
    let t = std::f32::consts::TAU * time;
    let wave = |hz: f32, phase: f32| (t * hz + phase).sin();
    let axis = cam.target - cam.position;
    let forward = axis.normalize_or_zero();
    let right = forward.cross(cam.up).normalize_or_zero();
    if right == Vec3::ZERO {
        return;
    }
    let up = right.cross(forward);
    let shift = right * (0.018 * wave(0.31, 0.) + 0.004 * wave(1.17, 1.2))
        + up * (0.013 * wave(0.42, 0.7) + 0.003 * wave(1.47, 0.));
    let yaw = 0.0025 * wave(0.37, 0.9) + 0.0006 * wave(1.31, 1.7);
    let pitch = 0.0019 * wave(0.48, 2.2) + 0.0004 * wave(1.73, 0.3);
    let roll = 0.0017 * wave(0.29, 0.2);
    let rot = Quat::from_axis_angle(up, gain * yaw)
        * Quat::from_axis_angle(right, gain * pitch)
        * Quat::from_axis_angle(forward, gain * roll);
    cam.position += shift * gain;
    cam.target = cam.position + rot * axis;
    cam.up = rot * up;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_is_identity_and_enabled_is_repeatable() {
        let mut track = CinematicTrack::preset_boss_reveal();
        let original = ViewportCamera::default();
        let mut a = original.clone();
        let mut b = original.clone();
        let post = PostProcessSettings::default();
        assert_eq!(apply(&mut a, post, &track, 1.), post);
        assert_eq!(a.position, original.position);
        assert_eq!(a.target, original.target);
        track.lens = Some(luro_core::film_lens::FilmLens {
            handheld: 1.,
            ..Default::default()
        });
        apply(&mut a, post, &track, 1.);
        apply(&mut b, post, &track, 1.);
        assert_eq!(a.position, b.position);
        assert_eq!(a.target, b.target);
        assert!(a.position.distance(original.position) < 0.03);
        assert_ne!(a.position, original.position);
    }
}

#[test]
fn playback_is_transient_and_never_stacks_on_export() {
    use luro_core::{
        film_lens::{FilmLens, FocusKey},
        LuroWorld, SceneDocument, SceneMode,
    };
    let mut world = LuroWorld::from_scene(&SceneDocument::default_starter(SceneMode::D3));
    let mut track = CinematicTrack::preset_boss_reveal();
    let camera = ViewportCamera::default();
    let original = camera.clone();
    let post = PostProcessSettings::default();
    world.cinematic_cursor = Some(1.);
    world.cinematic_track = Some(track.clone());
    assert!(live(&world, None, &camera, post).is_none());
    track.lens = Some(FilmLens {
        handheld: 0.8,
        focus: vec![FocusKey {
            time: 0.,
            distance: 3.5,
        }],
        ..Default::default()
    });
    world.cinematic_track = Some(track);
    let (shifted, adjusted) = live(&world, None, &camera, post).unwrap();
    assert_ne!(shifted.position, camera.position);
    assert_eq!(adjusted.dof_focus_distance, 3.5);
    assert_eq!(original.position, camera.position);
    assert!(live(&world, Some(1.), &camera, post).is_none());
    world.cinematic_cursor = None;
    assert!(live(&world, None, &camera, post).is_none());
}
