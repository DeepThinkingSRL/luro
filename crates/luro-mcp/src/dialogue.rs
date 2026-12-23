//! Bake dialogue cues into ordinary camera, cut and lens tracks.
use glam::Vec3;
use luro_core::{
    film_lens::{FilmLens, FocusKey},
    ActorTrack, CinematicKeyframe,
};
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cue {
    time: f32,
    speaker: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dialogue {
    duration: f32,
    lines: Vec<Cue>,
}
type Coverage = (Vec<CinematicKeyframe>, Vec<f32>, FilmLens);
fn key(time: f32, eye: Vec3, target: Vec3, fov_degrees: f32) -> CinematicKeyframe {
    CinematicKeyframe {
        time,
        camera_pos: eye.to_array(),
        camera_target: target.to_array(),
        fov_degrees,
        weather: None,
        subtitle: String::new(),
    }
}
fn marks(actors: &[ActorTrack]) -> Result<[Vec3; 2], String> {
    if actors.len() != 2
        || actors[0].target == actors[1].target
        || actors
            .iter()
            .any(|a| a.target.is_empty() || a.target == "Narrator")
    {
        return Err("Expected two distinct actors; Narrator is reserved".into());
    }
    let mut pts = [Vec3::ZERO; 2];
    for (i, a) in actors.iter().enumerate() {
        let p = a.keys.first().ok_or("Missing actor position")?.position;
        if !Vec3::from_array(p).is_finite() || a.keys.iter().any(|k| k.position != p) {
            return Err("Dialogue requires stationary actors".into());
        }
        pts[i] = Vec3::from_array(p) + Vec3::Y * 0.22;
    }
    Ok(pts)
}
impl Dialogue {
    pub fn bake(self, actors: &[ActorTrack]) -> Result<Coverage, String> {
        let d = self.duration;
        if !(0.1..=600.).contains(&d) || self.lines.len() > 1024 {
            return Err("Invalid dialogue duration or line count".into());
        }
        let pts = marks(actors)?;
        let dx = pts[1].x - pts[0].x;
        let dz = pts[1].z - pts[0].z;
        let span = dx.hypot(dz);
        if !span.is_finite() || span < 0.5 {
            return Err("Separate actors by at least half a metre".into());
        }
        let mut normal = Vec3::new(-dz, 0., dx) / span;
        if normal.z < 0. {
            normal = -normal;
        }
        let mut cues = self.lines;
        cues.sort_by(|a, b| a.time.total_cmp(&b.time));
        let mid = (pts[0] + pts[1]) * 0.5;
        let wide = mid + normal * 4.2f32.max(span * 1.35) + Vec3::Y * 0.32;
        let mut keys = vec![key(0., wide, mid, 38.)];
        let mut cuts = Vec::new();
        let mut focus = vec![FocusKey {
            time: 0.,
            distance: wide.distance(mid),
        }];
        let mut last = 0.;
        let mut prev = None;
        for c in cues {
            if !(0.0..d).contains(&c.time) {
                return Err("Cue outside dialogue".into());
            }
            if c.speaker == "Narrator" {
                continue;
            }
            let si = actors
                .iter()
                .position(|a| a.target == c.speaker)
                .ok_or("Unknown speaker")?;
            if c.time < last + 2. || c.time > d - 1.2 || prev == Some(si) {
                continue;
            }
            let (speaker, listener) = (pts[si], pts[1 - si]);
            let eye =
                listener + (listener - speaker) * 0.85 / span + normal * 1.18 + Vec3::Y * 0.23;
            keys.push(key(c.time, eye, speaker, 26.));
            cuts.push(c.time);
            focus.push(FocusKey {
                time: c.time,
                distance: eye.distance(speaker),
            });
            last = c.time;
            prev = Some(si);
        }
        let mut end = keys.last().cloned().ok_or("Missing master shot")?;
        end.time = d;
        keys.push(end);
        let lens = FilmLens {
            focus,
            strength: 0.95,
            range: 1.25,
            handheld: 0.22,
        };
        lens.validate(d)?;
        Ok((keys, cuts, lens))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn cast() -> Vec<ActorTrack> {
        serde_json::from_value(json!([{"target":"A","keys":[{"time":0,"position":[-1,1,0]}]},{"target":"B","keys":[{"time":0,"position":[1,1,0]}]}])).unwrap()
    }
    fn cues() -> Dialogue {
        serde_json::from_value(json!({"duration":6,"lines":[{"time":4,"speaker":"A"},{"time":2,"speaker":"B"},{"time":3,"speaker":"B"},{"time":0,"speaker":"Narrator"}]})).unwrap()
    }
    #[test]
    fn coverage_keeps_axis_focus_and_reaction_time() {
        let (keys, cuts, lens) = cues().bake(&cast()).unwrap();
        assert_eq!(cuts, vec![2., 4.]);
        assert_eq!(keys.len(), 4);
        assert_eq!(keys[3].time, 6.);
        assert_eq!(keys[1].camera_target[0], 1.);
        assert_eq!(keys[2].camera_target[0], -1.);
        assert!(keys.iter().all(|k| k.camera_pos[2] > 0.));
        lens.validate(6.).unwrap();
        assert_eq!(lens.focus.len(), 3);
    }
    #[test]
    fn rejects_unknown_speakers_and_bad_blocking() {
        let mut actors = cast();
        assert!(cues().bake(&actors[..1]).is_err());
        actors[1].target = "Unknown".into();
        assert!(cues().bake(&actors).is_err());
        actors = cast();
        let mut k = actors[0].keys[0].clone();
        k.position[0] += 1.;
        k.time = 1.;
        actors[0].keys.push(k);
        assert!(cues().bake(&actors).is_err());
    }
}
