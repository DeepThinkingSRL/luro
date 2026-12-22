//! Speech-driven pose offsets, applied in bind space after sampling body animation.
use crate::SkinnedAsset;
use glam::{Mat4, Vec3};
use luro_core::{
    score::{Delivery, Phone},
    CinematicTrack,
};

fn mouth(p: &Phone) -> (f32, f32) {
    match p.sound.as_str() {
        "a" | "ɑ" | "æ" | "ɐ" | "ʌ" => (1.18, 3.55),
        "e" | "ɛ" | "i" | "ɪ" | "j" => (1.34, 1.84),
        "o" | "ɔ" | "ɒ" => (0.76, 2.85),
        "u" | "ʊ" | "w" => (0.63, 1.96),
        "m" | "b" | "p" | "β" => (1.03, 0.48),
        "f" | "v" | "s" | "z" | "ʃ" => (1.18, 1.18),
        " " | "_" | "^" | "$" | "." | "," | "!" | "?" => (1., 0.74),
        _ => (1., 1.55),
    }
}

fn around(p: Vec3, m: Mat4) -> Mat4 {
    Mat4::from_translation(p) * m * Mat4::from_translation(-p)
}
impl SkinnedAsset {
    pub fn perform(
        &self,
        pose: &mut [Mat4],
        track: Option<&CinematicTrack>,
        actor: &str,
        time: f32,
    ) {
        if !self.bones.iter().any(|b| b.name == "Mouth") {
            return;
        }
        let offset = (actor.bytes().map(u32::from).sum::<u32>() % 41) as f32 / 17.;
        let clock = time + offset;
        let blink = (1. - ((clock % 3.47) - 1.62).abs() / 0.094).max(0.);
        let mut gaze = 0.006 * (clock * 2.1).sin().tanh();
        let (mut width, mut height, mut brow, mut lift, mut gesture, mut nod) =
            (1., 0.82, 0., 0., 0., 0.);
        if let Some((l, take)) =
            track.and_then(|t| {
                t.score.lines.iter().zip(&t.takes).find(|(l, v)| {
                    l.speaker == actor && time >= l.time && time < l.time + v.duration
                })
            })
        {
            let t = time - l.time;
            let energy = (t * 10.).min(1.).min((take.duration - t) * 9.);
            let idx = take.phones.partition_point(|p| p.end <= t);
            let mut sum = 0.;
            let mut dims = (0., 0.);
            for p in take.phones.iter().skip(idx.saturating_sub(4)).take(10) {
                if matches!(p.sound.as_str(), "ˈ" | "ˌ" | "ː") || p.start >= p.end {
                    continue;
                }
                let weight = (1. - (p.start - t).max(t - p.end).max(0.) / 0.04).max(0.);
                let (w, h) = mouth(p);
                dims.0 += weight * w;
                dims.1 += weight * h;
                sum += weight;
            }
            if sum > 0. {
                width += (dims.0 / sum - 1.) * energy;
                height += (dims.1 / sum - 0.82) * energy;
            }
            let strength = match l.delivery {
                Delivery::Angry | Delivery::Shout => {
                    brow = 0.34;
                    height *= 1.16;
                    1.35
                }
                Delivery::Happy => {
                    lift = 0.009;
                    brow = -0.12;
                    width *= 1.15;
                    1.1
                }
                Delivery::Sad => {
                    brow = -0.31;
                    lift = -0.004;
                    0.52
                }
                Delivery::Whisper => {
                    height *= 0.72;
                    0.35
                }
                _ => 0.75,
            };
            brow *= energy;
            lift *= energy;
            gaze += l.gaze * 0.013 * energy;
            gesture = energy * l.gesture * strength * (0.6 + 0.4 * (t * 6.7).sin());
            nod = energy * l.gesture * strength * ((t * 9.2).sin() * 0.055 + 0.018 * height);
        }
        for (b, m) in self.bones.iter().zip(pose) {
            let name = b.name.as_str();
            let pivot = b.inverse_bind_matrix.inverse().transform_point3(Vec3::ZERO);
            let sign = if name.ends_with(".L") { 1. } else { -1. };
            let delta = match name {
                "Mouth" => Mat4::from_scale(Vec3::new(width, height, 1.)),
                "Eye.L" | "Eye.R" => {
                    Mat4::from_translation(Vec3::new(gaze, 0., 0.))
                        * Mat4::from_scale(Vec3::new(1., 1. - 0.93 * blink, 1.))
                }
                "Brow.L" | "Brow.R" => {
                    Mat4::from_translation(Vec3::Y * lift) * Mat4::from_rotation_z(sign * brow)
                }
                _ => Mat4::IDENTITY,
            };
            if name == "Head"
                || name.starts_with("Eye.")
                || name.starts_with("Brow.")
                || name == "Mouth"
            {
                *m = *m * around(Vec3::Y * 0.32, Mat4::from_rotation_x(nod)) * around(pivot, delta);
            } else if matches!(name, "UpperArm.L" | "Hand.L") {
                *m *= around(
                    Vec3::new(0.32, 0.21, 0.),
                    Mat4::from_rotation_x(-0.66 * gesture) * Mat4::from_rotation_z(0.31 * gesture),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::score::{Speech, Take};
    #[test]
    fn vowels_open_the_mouth_and_blinks_do_not_scale_the_head() {
        let rig = SkinnedAsset::load_character("builtin://kaze").unwrap();
        let index = |name: &str| rig.bones.iter().position(|b| b.name == name).unwrap();
        let mut t = CinematicTrack::preset_boss_reveal();
        t.score.lines.push(Speech {
            speaker: "A".into(),
            text: "pa".into(),
            ..Default::default()
        });
        t.takes.push(Take {
            duration: 1.,
            phones: vec![
                Phone {
                    start: 0.,
                    end: 0.4,
                    sound: "p".into(),
                },
                Phone {
                    start: 0.4,
                    end: 1.,
                    sound: "a".into(),
                },
            ],
            text: "pa".into(),
            key: String::new(),
            pcm: String::new(),
        });
        let sample = |time: f32| {
            let mut pose = rig.evaluate_skin_matrices(0, 0.);
            rig.perform(&mut pose, Some(&t), "A", time);
            pose
        };
        let closed = sample(0.2);
        let open = sample(0.6);
        let blink = sample(1.62 + 3.47 - 24. / 17.);
        assert!(open[index("Mouth")].y_axis.length() > closed[index("Mouth")].y_axis.length() * 3.);
        assert!(blink[index("Eye.L")].y_axis.length() < 0.12);
        assert!((blink[index("Head")].y_axis.length() - 1.).abs() < 0.01);
        assert_ne!(closed[index("UpperArm.L")], open[index("UpperArm.L")]);
    }
}
