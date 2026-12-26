//! Non-destructive local animation tracks. Camera and actor timestamps use seconds.
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorTrack {
    pub target: String,
    pub keys: Vec<ActorKey>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorKey {
    pub time: f32,
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    #[serde(default)]
    pub clip: String,
    #[serde(default = "one")]
    pub speed: f32,
    #[serde(default)]
    pub ease: bool,
}

fn one() -> f32 {
    1.0
}

pub struct ActorSample<'a> {
    pub model: Mat4,
    pub clip: &'a str,
    pub seconds: f32,
    pub previous: Option<(&'a str, f32)>,
    pub mix: f32,
}

impl ActorTrack {
    pub fn sample(&self, time: f32, scale: Vec3) -> Option<ActorSample<'_>> {
        self.sample_with_crossfade(time, scale, 0.10)
    }

    /// Same as [`Self::sample`] with an explicit clip crossfade in seconds.
    pub fn sample_with_crossfade(&self, time: f32, scale: Vec3, crossfade: f32) -> Option<ActorSample<'_>> {
        let i = self
            .keys
            .partition_point(|k| k.time <= time)
            .saturating_sub(1);
        let a = self.keys.get(i)?;
        let b = self.keys.get(i + 1).unwrap_or(a);
        let elapsed = (time - a.time).max(0.0);
        let mut u = (elapsed / (b.time - a.time).max(0.0001)).clamp(0.0, 1.0);
        if a.ease {
            u = u * u * (3.0 - 2.0 * u);
        }
        let rot = |k: &ActorKey| Quat::from_rotation_y(k.yaw.to_radians());
        let model = Mat4::from_scale_rotation_translation(
            scale,
            rot(a).slerp(rot(b), u),
            Vec3::from_array(a.position).lerp(Vec3::from_array(b.position), u),
        );
        let mut start = i;
        while start > 0 && self.keys[start - 1].clip == a.clip {
            start -= 1;
        }
        let clock = |first: usize, last: usize| {
            (first..=last)
                .map(|idx| {
                    let k = &self.keys[idx];
                    let end = self
                        .keys
                        .get(idx + 1)
                        .filter(|_| idx < last)
                        .map_or(time, |v| v.time);
                    (end - k.time).max(0.0) * k.speed
                })
                .sum()
        };
        let previous = if start > 0 {
            let mut j = start - 1;
            while j > 0 && self.keys[j - 1].clip == self.keys[j].clip {
                j -= 1;
            }
            Some((self.keys[j].clip.as_str(), clock(j, start - 1)))
        } else {
            None
        };
        Some(ActorSample {
            model,
            clip: &a.clip,
            seconds: clock(start, i),
            previous,
            mix: ((time - self.keys[start].time) / crossfade.max(1e-3)).clamp(0.0, 1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpolation_and_scrubbing_are_deterministic() {
        let key = |t, clip: &str| ActorKey {
            time: t,
            position: [t, 0., 0.],
            yaw: 0.,
            speed: 1.0,
            ease: false,
            clip: clip.into(),
        };
        let track = ActorTrack {
            target: "Actor".into(),
            keys: vec![key(0., "Run"), key(1., "Run"), key(2., "Guard")],
        };
        let b = track.sample(2.04, Vec3::ONE).unwrap();
        assert_eq!(b.previous.unwrap().0, "Run");
        assert!((b.mix - 0.4).abs() < 0.001);
        let a = track.sample(1.5, Vec3::ONE).unwrap();
        assert_eq!(a.seconds, 1.5);
        assert_eq!(a.model.w_axis.x, 1.5);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FxKind {
    Slash,
    Impact,
    Lightning,
    Nova,
    Shield,
    Dash,
    Charge,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectCue {
    pub kind: FxKind,
    pub time: f32,
    pub duration: f32,
    pub origin: [f32; 3],
    #[serde(default)]
    pub target: Option<[f32; 3]>,
    #[serde(default = "one")]
    pub radius: f32,
    #[serde(default = "gold")]
    pub color: [f32; 3],
}
fn gold() -> [f32; 3] {
    [1., 0.46, 0.06]
}
impl EffectCue {
    pub fn active(&self, time: f32) -> bool {
        time >= self.time && time < self.time + self.duration
    }
    pub fn progress(&self, time: f32) -> f32 {
        ((time - self.time) / self.duration.max(0.001)).clamp(0., 1.)
    }
}
