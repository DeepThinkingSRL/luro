//! Bake camera moves to normal scene keys. No runtime controller is required.
use glam::Vec3;
use luro_core::{ActorTrack, CinematicKeyframe};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Move {
    DollyZoom {
        duration: f32,
        fps: u32,
        fov_degrees: f32,
        start: [f32; 3],
        target: [f32; 3],
        end_distance: f32,
    },
    Crane {
        duration: f32,
        fps: u32,
        fov_degrees: f32,
        pivot: [f32; 3],
        target: [f32; 3],
        arm: f32,
        yaw_start: f32,
        yaw_end: f32,
        pitch_start: f32,
        pitch_end: f32,
    },
    Orbit {
        duration: f32,
        fps: u32,
        fov_degrees: f32,
        center: [f32; 3],
        radius: f32,
        height: f32,
        start_degrees: f32,
        sweep_degrees: f32,
    },
    Follow {
        duration: f32,
        fps: u32,
        fov_degrees: f32,
        actor: String,
        offset: [f32; 3],
        look_offset: [f32; 3],
    },
}

pub(super) fn schema() -> Value {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let num = json!({"type":"number"});
    json!({
      "type": "object",
      "description": "One shot instead of cameras. Native framing, match export fps, maximum 1024 keys. World meters, Y up. Angles in degrees from +Z toward +X. Dolly uses initial vertical FOV.",
      "additionalProperties": false,
      "required": [
        "kind",
        "duration",
        "fps",
        "fov_degrees"
      ],
      "properties": {
        "kind": {
          "enum": [
            "orbit",
            "follow",
            "dolly_zoom",
            "crane"
          ]
        },
        "duration": {
          "type": "number",
          "minimum": 0.1,
          "maximum": 600
        },
        "fps": {
          "type": "integer",
          "minimum": 1,
          "maximum": 60
        },
        "fov_degrees": {
          "type": "number",
          "minimum": 10,
          "maximum": 135
        },
        "center": v,
        "radius": {
          "type": "number",
          "minimum": 0.01
        },
        "height": num,
        "start_degrees": num,
        "sweep_degrees": num,
        "actor": {
          "type": "string"
        },
        "offset": v,
        "look_offset": v,
        "start": v,
        "target": v,
        "end_distance": {
          "type": "number",
          "minimum": 0.01
        },
        "pivot": v,
        "arm": {
          "type": "number",
          "minimum": 0.01
        },
        "yaw_start": num,
        "yaw_end": num,
        "pitch_start": {
          "type": "number",
          "minimum": -89,
          "maximum": 89
        },
        "pitch_end": {
          "type": "number",
          "minimum": -89,
          "maximum": 89
        }
      },
      "oneOf": [
        {
          "properties": {
            "kind": {
              "const": "orbit"
            }
          },
          "required": [
            "center",
            "radius",
            "height",
            "start_degrees",
            "sweep_degrees"
          ]
        },
        {
          "properties": {
            "kind": {
              "const": "follow"
            }
          },
          "required": [
            "actor",
            "offset",
            "look_offset"
          ]
        },
        {
          "properties": {
            "kind": {
              "const": "dolly_zoom"
            }
          },
          "required": [
            "start",
            "target",
            "end_distance"
          ]
        },
        {
          "properties": {
            "kind": {
              "const": "crane"
            }
          },
          "required": [
            "pivot",
            "target",
            "arm",
            "yaw_start",
            "yaw_end",
            "pitch_start",
            "pitch_end"
          ]
        }
      ]
    })
}

impl Move {
    pub(super) fn bake(&self, actors: &[ActorTrack]) -> Result<Vec<CinematicKeyframe>, String> {
        let (duration, fps, fov_degrees) = match *self {
            Self::Orbit {
                duration,
                fps,
                fov_degrees,
                ..
            }
            | Self::DollyZoom {
                duration,
                fps,
                fov_degrees,
                ..
            }
            | Self::Crane {
                duration,
                fps,
                fov_degrees,
                ..
            }
            | Self::Follow {
                duration,
                fps,
                fov_degrees,
                ..
            } => (duration, fps, fov_degrees),
        };
        if !(0.1..=600.).contains(&duration)
            || !(1..=60).contains(&fps)
            || !(10.0..=135.).contains(&fov_degrees)
        {
            return Err("Invalid duration, fps or FOV".into());
        }
        let frames = (duration * fps as f32).ceil() as usize;
        if frames > 1023 {
            return Err("Shorten shot or reduce fps: maximum 1024 keys".into());
        }
        let mut keys = Vec::with_capacity(frames + 1);
        for i in 0..=frames {
            let time = if i == frames {
                duration
            } else {
                i as f32 / fps as f32
            };
            let u = time / duration;
            let ease = u * u * u * (10. + u * (-15. + 6. * u));
            let mut fov_degrees = fov_degrees;
            let (pos, target) = match *self {
                Self::DollyZoom {
                    start,
                    target,
                    end_distance,
                    ..
                } => {
                    let focus = Vec3::from_array(target);
                    let axis = Vec3::from_array(start) - focus;
                    let initial = axis.length();
                    if initial < 0.01 || end_distance < 0.01 {
                        return Err("Dolly distances must be at least 0.01 m".into());
                    }
                    let dist = initial + (end_distance - initial) * ease.clamp(0., 1.);
                    // Hold the projected size of the plane through the target.
                    let half_height = initial * (0.5 * fov_degrees.to_radians()).tan();
                    if i > 0 {
                        fov_degrees = 2. * (half_height / dist).atan().to_degrees();
                    }
                    if !(10.0..=135.).contains(&fov_degrees) {
                        return Err(
                            "Dolly zoom exceeds lens range: adjust distance or initial FOV".into(),
                        );
                    }
                    (focus + axis * (dist / initial), focus)
                }
                Self::Crane {
                    pivot,
                    target,
                    arm,
                    yaw_start,
                    yaw_end,
                    pitch_start,
                    pitch_end,
                    ..
                } => {
                    if arm < 0.01 || pitch_start.abs() > 89. || pitch_end.abs() > 89. {
                        return Err(
                            "Crane needs a positive arm and pitch within +/-89 degrees".into()
                        );
                    }
                    let arc = (yaw_end - yaw_start + 180.).rem_euclid(360.) - 180.;
                    let (sy, cy) = (yaw_start + arc * ease).to_radians().sin_cos();
                    let (sp, cp) = (pitch_start + (pitch_end - pitch_start) * ease)
                        .to_radians()
                        .sin_cos();
                    let eye = Vec3::from_array(pivot) + arm * Vec3::new(sy * cp, sp, cy * cp);
                    let focus = Vec3::from_array(target);
                    if (eye - focus).normalize_or_zero().y.abs() > 0.9999 {
                        return Err("Crane would cross a vertical sightline".into());
                    }
                    (eye, focus)
                }
                Self::Orbit {
                    center,
                    radius,
                    height,
                    start_degrees,
                    sweep_degrees,
                    ..
                } => {
                    if radius < 0.01 {
                        return Err("Orbit radius must be at least 0.01 m".into());
                    }

                    let (sin, cos) = (start_degrees + sweep_degrees * ease)
                        .to_radians()
                        .sin_cos();
                    let pivot = Vec3::from_array(center);
                    (pivot + Vec3::new(radius * sin, height, radius * cos), pivot)
                }
                Self::Follow {
                    ref actor,
                    offset,
                    look_offset,
                    ..
                } => {
                    let track = actors
                        .iter()
                        .find(|a| a.target == *actor)
                        .ok_or_else(|| format!("Missing actor track: {actor}"))?;
                    if track.keys.len() > 512 {
                        return Err("Actor exceeds 512 keys".into());
                    }
                    let origin = track
                        .sample(time, Vec3::ONE)
                        .ok_or("Missing actor keys")?
                        .model
                        .w_axis
                        .truncate();
                    (
                        origin + Vec3::from_array(offset),
                        origin + Vec3::from_array(look_offset),
                    )
                }
            };
            if !pos.is_finite() || !target.is_finite() || pos.distance_squared(target) < 0.0001 {
                return Err("Invalid camera or coincident target".into());
            }
            keys.push(CinematicKeyframe {
                time,
                camera_pos: pos.to_array(),
                camera_target: target.to_array(),
                fov_degrees,
                weather: None,
                subtitle: String::new(),
            });
        }
        Ok(keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn orbit() -> Move {
        Move::Orbit {
            duration: 4.,
            fps: 24,
            fov_degrees: 40.,
            center: [1., 1., 2.],
            radius: 4.,
            height: 0.5,
            start_degrees: 0.,
            sweep_degrees: 90.,
        }
    }
    #[test]
    fn orbit_eases_and_preserves_radius() {
        let keys = orbit().bake(&[]).unwrap();
        assert_eq!(keys.len(), 97);
        assert_eq!(keys[0].camera_pos, [1., 1.5, 6.]);
        assert_eq!(keys[96].time, 4.);
        for k in &keys {
            let [x, y, z] = k.camera_pos;
            assert!(((x - 1.).hypot(z - 2.) - 4.).abs() < 1e-5);
            assert_eq!(y, 1.5);
        }
        assert!(keys[1].camera_pos[0] - 1. < 0.001);
        assert!(keys[48].camera_pos[0] - keys[47].camera_pos[0] > 0.05);
    }
    #[test]
    fn follows_eased_actor_and_rejects_missing_track() {
        let m = Move::Follow {
            duration: 2.,
            fps: 24,
            fov_degrees: 38.,
            actor: "Lead".into(),
            offset: [0., 1., 3.],
            look_offset: [0.5, 0., 0.],
        };
        assert!(m.bake(&[]).is_err());
        let a:ActorTrack=serde_json::from_value(json!({"target":"Lead","keys":[{"time":0,"position":[0,0,0],"ease":true},{"time":2,"position":[4,0,0]}]})).unwrap();
        let keys = m.bake(&[a]).unwrap();
        assert_eq!(keys[12].camera_pos, [0.625, 1., 3.]);
        assert_eq!(keys[12].camera_target, [1.125, 0., 0.]);
    }
    #[test]
    fn rejects_oversized_and_degenerate_moves() {
        let mut m = orbit();
        if let Move::Orbit { duration, .. } = &mut m {
            *duration = 60.;
        }
        assert!(m.bake(&[]).is_err());
        let mut m = orbit();
        if let Move::Orbit { radius, .. } = &mut m {
            *radius = 0.;
        }
        assert!(m.bake(&[]).is_err());
    }

    #[test]
    fn dolly_plane_and_lens_limits() {
        let shot = |end_distance| Move::DollyZoom {
            duration: 6.,
            fps: 24,
            fov_degrees: 24.,
            start: [0., 1., 6.],
            target: [0., 1., 0.],
            end_distance,
        };
        let keys = shot(2.).bake(&[]).unwrap();
        assert_eq!(keys.len(), 145);
        for k in keys {
            let scale = k.camera_pos[2] * (0.5 * k.fov_degrees.to_radians()).tan();
            assert!((scale - 6. * 12f32.to_radians().tan()).abs() < 0.00001);
        }
        assert!(shot(0.02).bake(&[]).is_err());
        assert!(shot(-1.).bake(&[]).is_err());
    }
    #[test]
    fn crane_uses_short_arc_and_preserves_arm() {
        let shot = |pitch_end| Move::Crane {
            duration: 2.,
            fps: 24,
            fov_degrees: 36.,
            pivot: [0.; 3],
            target: [0.; 3],
            arm: 5.,
            yaw_start: 350.,
            yaw_end: 10.,
            pitch_start: 0.,
            pitch_end,
        };
        let keys = shot(40.).bake(&[]).unwrap();
        assert!(keys[24].camera_pos[2] > 4.6);
        assert!(keys[24].camera_pos[0].abs() < 0.00001);
        for k in keys {
            assert!((Vec3::from_array(k.camera_pos).length() - 5.).abs() < 0.00001);
        }
        assert!(shot(90.).bake(&[]).is_err());
    }
}
