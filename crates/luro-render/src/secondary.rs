//! Applies optional secondary motion to skinning matrices: idle sway and breathing on the
//! spine, then damped follow-through on named bone chains (hair, coats, straps,
//! accessories) pushed out of body capsules. Works on any rig whose bones carry the
//! names used by the track; it runs after acting so chains follow the acted body.
use crate::skeleton::SkinnedAsset;
use glam::{EulerRot, Mat4, Quat, Vec3};
use luro_core::secondary::SecondaryTrack;
use luro_core::ActorTrack;

/// Name without namespace prefixes such as `mixamorig:`, lowercase.
fn norm(name: &str) -> String {
    name.rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

fn closest_on_segment(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ab = b - a;
    let u = ((p - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0., 1.);
    a + ab * u
}

/// Rig-space joint positions and subtree rotations on skinning matrices.
struct Joints<'a> {
    rig: &'a SkinnedAsset,
    bind: Vec<Vec3>,
}

impl Joints<'_> {
    fn at(&self, pose: &[Mat4], i: usize) -> Vec3 {
        pose[i].transform_point3(self.bind[i])
    }
    /// Rotates bone `i` and its descendants about the joint of `i`.
    fn turn(&self, pose: &mut [Mat4], i: usize, q: Quat) {
        let p = self.at(pose, i);
        let m = Mat4::from_translation(p) * Mat4::from_quat(q) * Mat4::from_translation(-p);
        let mut inside = vec![false; pose.len()];
        inside[i] = true;
        for j in i..pose.len() {
            if j > i {
                inside[j] = self.rig.bones[j].parent.is_some_and(|p| p < j && inside[p]);
            }
            if inside[j] {
                pose[j] = m * pose[j];
            }
        }
    }
}

impl SkinnedAsset {
    /// Adds idle, breathing and chain motion for `track` at timeline `time`.
    pub fn apply_secondary(
        &self,
        pose: &mut [Mat4],
        track: &SecondaryTrack,
        actor: Option<&ActorTrack>,
        time: f32,
    ) {
        if pose.len() != self.bones.len() {
            return;
        }
        let j = Joints {
            rig: self,
            bind: self
                .bones
                .iter()
                .map(|b| b.inverse_bind_matrix.inverse().transform_point3(Vec3::ZERO))
                .collect(),
        };
        let find = |names: &[&str]| names.iter().find_map(|n| self.find_bone(n));
        if track.idle.is_some() {
            let idle = track.idle(time);
            for (names, v) in [
                (&["hips"][..], idle.hips),
                (&["spine"][..], idle.spine),
                (&["head"][..], idle.head),
            ] {
                if let Some(i) = find(names) {
                    j.turn(pose, i, Quat::from_euler(EulerRot::YXZ, v.y, v.x, v.z));
                }
            }
        }
        // Rigs face +Z, so a negative pitch lifts and opens the chest on the inhale;
        // the neck counter-rotates to keep the head steady.
        let breath = track.breath(time);
        if breath > 1e-5 {
            for (names, pitch) in [
                (&["spine"][..], -0.012),
                (&["chest", "upperchest", "spine2", "spine1"][..], -0.02),
                (&["neck"][..], 0.026),
            ] {
                if let Some(i) = find(names) {
                    j.turn(pose, i, Quat::from_rotation_x(pitch * breath));
                }
            }
        }
        for (ci, chain) in track.chains.iter().enumerate() {
            let Some(ids) = chain
                .bones
                .iter()
                .map(|b| self.find_bone(b))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let colliders: Vec<(usize, usize, f32)> = track
                .colliders
                .iter()
                .filter_map(|c| Some((self.find_bone(&c.from)?, self.find_bone(&c.to)?, c.radius)))
                .filter(|(a, b, _)| !ids.contains(a) && !ids.contains(b))
                .collect();
            let tilt = track.deflection(ci, actor, time);
            let share = tilt.length() / ids.len() as f32;
            for (k, &i) in ids.iter().enumerate() {
                let end = ids
                    .get(k + 1)
                    .copied()
                    .or_else(|| self.bones.iter().position(|b| b.parent == Some(i)));
                let Some(end) = end else {
                    continue;
                };
                if share > 1e-6 {
                    let dir = j.at(pose, end) - j.at(pose, i);
                    if let Some(axis) = dir.cross(tilt).try_normalize() {
                        j.turn(pose, i, Quat::from_axis_angle(axis, share));
                    }
                }
                // A few passes settle the segment end on the capsule surfaces it touches.
                for _ in 0..4 {
                    let mut moved = false;
                    for &(a, b, radius) in &colliders {
                        let (p, q) = (j.at(pose, i), j.at(pose, end));
                        let (a, b) = (j.at(pose, a), j.at(pose, b));
                        let closest = closest_on_segment(a, b, q);
                        let off = q - closest;
                        if off.length() >= radius {
                            continue;
                        }
                        let n = off
                            .try_normalize()
                            .or_else(|| (q - p).cross(b - a).try_normalize())
                            .unwrap_or(Vec3::X);
                        let target = closest + n * radius * 1.002;
                        if let (Some(from), Some(to)) =
                            ((q - p).try_normalize(), (target - p).try_normalize())
                        {
                            j.turn(pose, i, Quat::from_rotation_arc(from, to));
                            moved = true;
                        }
                    }
                    if !moved {
                        break;
                    }
                }
            }
        }
    }

    fn find_bone(&self, name: &str) -> Option<usize> {
        let want = norm(name);
        self.bones.iter().position(|b| norm(&b.name) == want)
    }

    /// Fails when the track names bones this rig does not have or chains that are not
    /// connected parent to child.
    pub fn check_secondary(&self, track: &SecondaryTrack) -> Result<(), String> {
        let bone = |name: &str| {
            self.find_bone(name).ok_or_else(|| {
                format!(
                    "{} has no bone {name} for secondary motion of {}",
                    self.name, track.target
                )
            })
        };
        for chain in &track.chains {
            let ids = chain
                .bones
                .iter()
                .map(|b| bone(b))
                .collect::<Result<Vec<_>, _>>()?;
            if ids
                .windows(2)
                .any(|w| self.bones[w[1]].parent != Some(w[0]))
            {
                return Err(format!(
                    "Secondary chain {:?} of {} must list bones parent to child",
                    chain.bones, track.target
                ));
            }
        }
        for c in &track.colliders {
            bone(&c.from)?;
            bone(&c.to)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::secondary::{BodyCollider, Breathing, IdleMotion, SecondaryChain};
    use luro_core::ActorKey;

    fn rig() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }
    fn rest(rig: &SkinnedAsset) -> Vec<Mat4> {
        let t: Vec<_> = rig.bones.iter().map(|b| b.rest_translation).collect();
        let r: Vec<_> = rig.bones.iter().map(|b| b.rest_rotation).collect();
        let s: Vec<_> = rig.bones.iter().map(|b| b.rest_scale).collect();
        rig.build_skin_matrices(&t, &r, &s)
    }
    fn joint(rig: &SkinnedAsset, pose: &[Mat4], name: &str) -> Vec3 {
        let i = rig.bones.iter().position(|b| b.name == name).unwrap();
        pose[i].transform_point3(
            rig.bones[i]
                .inverse_bind_matrix
                .inverse()
                .transform_point3(Vec3::ZERO),
        )
    }
    /// The bundled humanoids have no hair bones, so the left arm stands in for a strap.
    fn strap() -> SecondaryTrack {
        SecondaryTrack {
            target: "Mara".into(),
            chains: vec![SecondaryChain {
                bones: vec!["UpperArm.L".into(), "Forearm.L".into()],
                frequency: 2.,
                damping: 0.3,
                inertia: 1.,
                max_angle: 40.,
            }],
            colliders: vec![],
            breathing: None,
            idle: None,
        }
    }
    fn runner() -> ActorTrack {
        let key = |time: f32, x: f32| ActorKey {
            time,
            position: [x, 0., 0.],
            yaw: 0.,
            clip: String::new(),
            speed: 1.,
            ease: false,
        };
        ActorTrack {
            target: "Mara".into(),
            keys: vec![key(0., 0.), key(1., 0.), key(2., 4.), key(6., 4.)],
        }
    }

    #[test]
    fn chain_trails_motion_and_stays_out_of_body_capsules() {
        let rig = rig();
        let base = rest(&rig);
        let s = strap();
        rig.check_secondary(&s).unwrap();
        let mut still = base.clone();
        rig.apply_secondary(&mut still, &s, Some(&runner()), 0.5);
        assert_eq!(still, base, "no motion, no change");
        let mut moving = base.clone();
        rig.apply_secondary(&mut moving, &s, Some(&runner()), 1.08);
        let (before, after) = (joint(&rig, &base, "Hand.L"), joint(&rig, &moving, "Hand.L"));
        assert!(
            after.x < before.x - 0.02,
            "hand trails the run: {before} {after}"
        );
        let shoulder = joint(&rig, &base, "UpperArm.L");
        assert!((joint(&rig, &moving, "UpperArm.L") - shoulder).length() < 1e-4);
        let mut again = base.clone();
        rig.apply_secondary(&mut again, &s, Some(&runner()), 1.08);
        assert_eq!(again, moving, "seek stable");

        let mut fenced = s.clone();
        let hips = joint(&rig, &base, "Hips");
        let head = joint(&rig, &base, "Head");
        let radius = (before - closest_on_segment(hips, head, before)).length() + 0.05;
        fenced.colliders.push(BodyCollider {
            from: "Hips".into(),
            to: "Head".into(),
            radius,
        });
        rig.check_secondary(&fenced).unwrap();
        let mut pushed = base.clone();
        rig.apply_secondary(&mut pushed, &fenced, Some(&runner()), 0.5);
        let hand = joint(&rig, &pushed, "Hand.L");
        let off = hand - closest_on_segment(hips, head, hand);
        assert!(
            off.length() > radius - 0.01,
            "pushed out: {} vs {radius}",
            off.length()
        );
    }

    #[test]
    fn breathing_and_idle_move_the_spine_only_when_enabled() {
        let rig = rig();
        let base = rest(&rig);
        let mut s = strap();
        s.chains.clear();
        let mut pose = base.clone();
        rig.apply_secondary(&mut pose, &s, None, 2.5);
        assert_eq!(pose, base);
        s.breathing = Some(Breathing {
            rate: 12.,
            depth: 1.,
        });
        rig.apply_secondary(&mut pose, &s, None, 2.5);
        let neck = (joint(&rig, &pose, "Neck") - joint(&rig, &base, "Neck")).length();
        assert!(neck > 1e-3 && neck < 0.05, "{neck}");
        s.breathing = None;
        s.idle = Some(IdleMotion {
            amount: 1.,
            seed: 1,
        });
        let mut idle = base.clone();
        rig.apply_secondary(&mut idle, &s, None, 1.7);
        let head = (joint(&rig, &idle, "Head") - joint(&rig, &base, "Head")).length();
        assert!(head > 1e-4 && head < 0.05, "{head}");
    }

    #[test]
    fn check_reports_missing_or_disconnected_bones() {
        let rig = rig();
        let mut s = strap();
        s.chains[0].bones = vec!["Hair1".into()];
        assert!(rig.check_secondary(&s).is_err());
        s.chains[0].bones = vec!["UpperArm.L".into(), "Hand.L".into()];
        assert!(rig.check_secondary(&s).is_err());
        s = strap();
        s.colliders.push(BodyCollider {
            from: "Hips".into(),
            to: "Tail".into(),
            radius: 0.1,
        });
        assert!(rig.check_secondary(&s).is_err());
    }
}
