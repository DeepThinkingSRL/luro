//! Frame the same take for different screens without modifying authored camera keys.
use super::*;
use luro_core::CinematicTrack;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoFormat {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Framing {
    /// Fit visible actor centers with a margin and hold the zoom ratio across each shot.
    #[default]
    Auto,
    /// Retain the entire horizontal field of view of the 16:9 camera.
    Fit,
    /// Use the vertical field of view as keyed, useful for native portrait shots.
    Native,
}

#[derive(Debug, Clone, Serialize)]
pub struct VideoOutput {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub frames: usize,
}

impl VideoFormat {
    pub fn sizes(self, short_side: u32) -> Vec<(u32, u32)> {
        let long = short_side * 16 / 9;
        match self {
            Self::Horizontal => vec![(long, short_side)],
            Self::Vertical => vec![(short_side, long)],
            Self::Both => vec![(long, short_side), (short_side, long)],
        }
    }

    pub fn outputs(self, path: &Path, resolution: u32) -> Result<Vec<VideoOutput>, String> {
        if !matches!(resolution, 720 | 1080) {
            return Err("Use resolution 720 or 1080".into());
        }
        let mut outputs = Vec::new();
        for (i, (width, height)) in self.sizes(resolution).into_iter().enumerate() {
            let mut dest = path.to_owned();
            if i == 1 {
                let mut name = path.file_stem().ok_or("Missing file name")?.to_os_string();
                name.push("-vertical.mp4");
                dest.set_file_name(name);
            }
            outputs.push(VideoOutput {
                path: dest,
                width,
                height,
                frames: 0,
            });
        }
        Ok(outputs)
    }
}

pub fn export_batch(
    doc: &SceneDocument,
    mut outputs: Vec<VideoOutput>,
    fps: u32,
    framing: Framing,
) -> Result<Vec<VideoOutput>, String> {
    // Catch collisions before spending time rendering the first version.
    for out in &outputs {
        validate_output(&out.path, out.width, out.height, fps)?;
    }
    for i in 0..outputs.len() {
        let out = &outputs[i];
        let frames =
            export_framed(doc, &out.path, out.width, out.height, fps, framing).map_err(|e| {
                if i == 0 {
                    e
                } else {
                    format!(
                        "Saved {}. Next export failed: {e}",
                        outputs[0].path.display()
                    )
                }
            })?;
        outputs[i].frames = frames;
    }
    Ok(outputs)
}

fn original_camera(track: &CinematicTrack, time: f32) -> Result<ViewportCamera, String> {
    let sample = track.sample(time).ok_or("Missing camera")?;
    let position = Vec3::from_array(sample.camera_pos);
    let target = Vec3::from_array(sample.camera_target);
    let dir = (target - position)
        .try_normalize()
        .ok_or_else(|| format!("Camera crosses target at {time}s"))?;
    Ok(ViewportCamera {
        position,
        target,
        up: if dir.y.abs() > 0.9999 {
            -Vec3::Z
        } else {
            Vec3::Y
        },
        fov_degrees: sample.fov_degrees,
        ..Default::default()
    })
}

const WIDE: f32 = 16.0 / 9.0;

/// The editor can seek in either direction. Use the same shot bounds as offline capture.
fn shot(track: &CinematicTrack, time: f32) -> (f32, f32) {
    let mut start = 0f32;
    let mut end = track.duration();
    for &cut in &track.cuts {
        if cut <= time {
            start = start.max(cut);
        } else {
            end = end.min(cut);
        }
    }
    (start, end)
}

fn shot_zoom(
    track: &CinematicTrack,
    (start, end): (f32, f32),
    aspect: f32,
    framing: Framing,
) -> f32 {
    if aspect >= 1.0 || framing == Framing::Native {
        return 1.;
    }
    let full = WIDE / aspect;
    if framing == Framing::Fit || track.actors.is_empty() {
        return full;
    }
    // Sample the original frustum, ignoring offstage actors. Reserve space for
    // shoulders and small props. A single factor per cut avoids zoom pumping.
    let mut required = 0f32;
    let steps = ((end - start) * 4.).ceil().clamp(2., 48.) as usize;
    for i in 0..=steps {
        let t = start + (end - start - 0.001).max(0.) * i as f32 / steps as f32;
        let Ok(cam) = original_camera(track, t) else {
            continue;
        };
        let vp = cam.view_projection();
        let tan = (cam.fov_degrees.to_radians() * 0.5).tan();
        for actor in &track.actors {
            let Some(pose) = actor.sample(t, Vec3::ONE) else {
                continue;
            };
            let p = vp * pose.model.w_axis;
            if p.w <= cam.near || p.x.abs() > p.w || p.y.abs() > p.w {
                continue;
            }
            let radius = if pose.clip.is_empty() { 0.18 } else { 0.48 };
            let margin = radius / (p.w * tan * WIDE);
            required = required.max(p.x.abs() / p.w + margin);
        }
    }
    if required == 0. {
        full
    } else {
        (required * full * 1.08).clamp(1.25, full)
    }
}

/// Cache the zoom for consecutive frames of one shot, but never across scene edits.
#[derive(Default)]
pub(super) struct CameraSampler {
    cached: Option<(f32, f32, f32)>,
}

impl CameraSampler {
    pub(super) fn camera(
        &mut self,
        track: &CinematicTrack,
        time: f32,
        aspect: f32,
        framing: Framing,
    ) -> Result<ViewportCamera, String> {
        let mut camera = original_camera(track, time)?;
        camera.aspect_ratio = aspect;
        if aspect < 1.0 && framing != Framing::Native {
            let zoom = match self.cached {
                Some((a, b, z)) if a <= time && time < b => z,
                _ => {
                    let bounds = shot(track, time);
                    let z = shot_zoom(track, bounds, aspect, framing);
                    self.cached = Some((bounds.0, bounds.1, z));
                    z
                }
            };
            let tangent = (camera.fov_degrees.to_radians() * 0.5).tan();
            camera.fov_degrees = 2. * (tangent * zoom).atan().to_degrees();
        }
        Ok(camera)
    }
}

pub fn preview_camera(
    track: &CinematicTrack,
    time: f32,
    aspect: f32,
    framing: Framing,
) -> Result<ViewportCamera, String> {
    CameraSampler::default().camera(track, time, aspect, framing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::{ActorKey, ActorTrack, CinematicKeyframe};

    #[test]
    fn both_preflights_files_and_respects_pixel_limits() {
        let path = std::env::temp_dir().join(format!("{}.take.mp4", uuid::Uuid::new_v4()));
        let outputs = VideoFormat::Both.outputs(&path, 1080).unwrap();
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0].path, path);
        assert_eq!(
            outputs[1].path,
            path.with_extension("").with_extension("take-vertical.mp4")
        );
        assert_eq!((outputs[0].width, outputs[0].height), (1920, 1080));
        assert_eq!((outputs[1].width, outputs[1].height), (1080, 1920));
        assert!(validate_output(&path, 1080, 1920, 60).is_ok());
        for (w, h, fps) in [
            (1081, 1920, 24),
            (1082, 1920, 30),
            (720, 1922, 30),
            (720, 1279, 24),
            (1080, 1920, 61),
        ] {
            assert!(validate_output(&path, w, h, fps).is_err());
        }
        assert!(VideoFormat::Vertical.outputs(&path, 999).is_err());
        let existing = outputs[1].path.clone();
        std::fs::write(&existing, b"untouched").unwrap();
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let err = export_batch(&doc, outputs, 24, Framing::Auto).unwrap_err();
        assert!(err.contains("vertical.mp4"));
        assert!(!path.exists());
        assert_eq!(std::fs::read(&existing).unwrap(), b"untouched");
        std::fs::remove_file(existing).unwrap();
    }

    fn scene() -> CinematicTrack {
        let mut track = CinematicTrack::preset_boss_reveal();
        track.keyframes = [0., 1., 2., 3.]
            .map(|time| CinematicKeyframe {
                time,
                camera_pos: [0., 0., 5.],
                camera_target: [0.; 3],
                fov_degrees: 50.,
                weather: None,
                subtitle: String::new(),
            })
            .to_vec();
        track.cuts = vec![2.];
        track.actors = vec![ActorTrack {
            target: "actor".into(),
            keys: [(0., 0.), (1., 3.), (1.999, 3.), (2., 0.)]
                .map(|(time, x)| ActorKey {
                    time,
                    position: [x, 0., 0.],
                    yaw: 0.,
                    speed: 1.,
                    ease: false,
                    clip: "Idle".into(),
                })
                .to_vec(),
        }];
        track
    }

    #[test]
    fn framing_preserves_width_or_native_lens_without_touching_keys() {
        let track = scene();
        let original = track.clone();
        let horizontal = preview_camera(&track, 1., WIDE, Framing::Auto).unwrap();
        let native = preview_camera(&track, 1., 1. / WIDE, Framing::Native).unwrap();
        let fit = preview_camera(&track, 1., 1. / WIDE, Framing::Fit).unwrap();
        assert_eq!(horizontal.fov_degrees, 50.);
        assert_eq!(native.fov_degrees, 50.);
        let x = |camera: &ViewportCamera| camera.view_projection().project_point3(Vec3::X * 3.).x;
        assert!((x(&horizontal) - x(&fit)).abs() < 1e-5);
        assert!(x(&native) > 1.);
        assert_eq!(track, original);
    }

    #[test]
    fn auto_is_stable_per_cut_and_matches_random_access_preview() {
        let track = scene();
        let mut sampler = CameraSampler::default();
        let mut fovs = vec![];
        for t in [0., 1., 2., 2.7, 1.5] {
            let cam = sampler.camera(&track, t, 1. / WIDE, Framing::Auto).unwrap();
            let preview = preview_camera(&track, t, 1. / WIDE, Framing::Auto).unwrap();
            assert_eq!(cam.fov_degrees, preview.fov_degrees);
            if t == 1. {
                assert!(cam.view_projection().project_point3(Vec3::X * 3.).x < 1.);
            }
            fovs.push(cam.fov_degrees);
        }
        assert_eq!(fovs[0], fovs[1]);
        assert_eq!(fovs[0], fovs[4]);
        assert!(fovs[1] > fovs[2]);
        assert_eq!(fovs[2], fovs[3]);
    }
}
