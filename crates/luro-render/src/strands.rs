//! Applies optional constrained strand dynamics (`luro_core::strands`) to skinning
//! matrices. Strand joints are read from the final pose, simulated in the actor's frame and
//! written back as rotations of each bone toward its simulated child joint, so bone lengths
//! are kept exactly and skinned garments, hair and attachments follow. It runs after
//! secondary motion in the shared body pose.
use crate::skeleton::SkinnedAsset;
use glam::{Mat4, Quat, Vec3};
use luro_core::strands::{Capsule, StrandTrack};
use luro_core::ActorTrack;

/// Name without namespace prefixes such as `mixamorig:`, lowercase.
fn norm(name: &str) -> String {
    name.rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

impl SkinnedAsset {
    fn strand_bone(&self, name: &str) -> Option<usize> {
        let want = norm(name);
        self.bones.iter().position(|b| norm(&b.name) == want)
    }

    fn joint_at(&self, pose: &[Mat4], i: usize) -> Vec3 {
        let bind = self.bones[i].inverse_bind_matrix.inverse();
        pose[i].transform_point3(bind.transform_point3(Vec3::ZERO))
    }

    /// Rotates bone `i` and its descendants about the joint of `i`.
    fn turn_subtree(&self, pose: &mut [Mat4], i: usize, q: Quat) {
        let p = self.joint_at(pose, i);
        let m = Mat4::from_translation(p) * Mat4::from_quat(q) * Mat4::from_translation(-p);
        let mut inside = vec![false; pose.len()];
        inside[i] = true;
        for j in i..pose.len() {
            if j > i {
                inside[j] = self.bones[j].parent.is_some_and(|p| p < j && inside[p]);
            }
            if inside[j] {
                pose[j] = m * pose[j];
            }
        }
    }

    /// Joint indices of a strand: its bones, then the first child of the last bone when
    /// it has one. Without a child the last bone is a leaf and gets a virtual tip.
    fn strand_joints(&self, bones: &[String]) -> Option<(Vec<usize>, bool)> {
        let mut ids = bones
            .iter()
            .map(|b| self.strand_bone(b))
            .collect::<Option<Vec<_>>>()?;
        let last = *ids.last()?;
        match self.bones.iter().position(|b| b.parent == Some(last)) {
            Some(tip) => {
                ids.push(tip);
                Some((ids, false))
            }
            None => Some((ids, true)),
        }
    }

    /// Virtual tip of leaf bone `i`: its joint continued by its parent's segment, since
    /// glTF stores no bone tails.
    fn leaf_tip(&self, pose: &[Mat4], i: usize) -> Vec3 {
        let a = self.joint_at(pose, i);
        let step = self.bones[i]
            .parent
            .map(|p| a - self.joint_at(pose, p))
            .filter(|d| d.length() > 1e-6)
            .unwrap_or(Vec3::new(0., -0.05, 0.));
        a + step
    }

    /// Joint `k` of a strand, including the virtual tip after a leaf bone.
    fn strand_point(&self, pose: &[Mat4], chain: &(Vec<usize>, bool), k: usize) -> Vec3 {
        match chain.0.get(k) {
            Some(&i) => self.joint_at(pose, i),
            None => self.leaf_tip(pose, chain.0[k - 1]),
        }
    }

    /// Adds strand dynamics for `track` at timeline `time`.
    pub fn apply_strands(
        &self,
        pose: &mut [Mat4],
        track: &StrandTrack,
        actor: Option<&ActorTrack>,
        time: f32,
    ) {
        if pose.len() != self.bones.len() {
            return;
        }
        let Some(chains) = track
            .strands
            .iter()
            .map(|s| self.strand_joints(&s.bones))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let rest: Vec<Vec<Vec3>> = chains
            .iter()
            .map(|c| {
                let count = c.0.len() + usize::from(c.1);
                (0..count).map(|k| self.strand_point(pose, c, k)).collect()
            })
            .collect();
        let capsules: Vec<Capsule> = track
            .colliders
            .iter()
            .filter_map(|c| {
                Some((
                    self.strand_bone(&c.from)?,
                    self.strand_bone(&c.to)?,
                    c.radius,
                ))
            })
            .filter(|(a, b, _)| !chains.iter().any(|c| c.0.contains(a) || c.0.contains(b)))
            .map(|(a, b, radius)| Capsule {
                a: self.joint_at(pose, a),
                b: self.joint_at(pose, b),
                radius,
            })
            .collect();
        let simulated = track.simulate(&rest, &capsules, actor, time);
        // Turning each bone toward its simulated child joint keeps bone lengths exactly.
        for (chain, points) in chains.iter().zip(&simulated) {
            for k in 0..points.len().saturating_sub(1) {
                let a = self.strand_point(pose, chain, k);
                let b = self.strand_point(pose, chain, k + 1);
                if let (Some(from), Some(to)) =
                    ((b - a).try_normalize(), (points[k + 1] - a).try_normalize())
                {
                    if from.dot(to) < 1. - 1e-9 {
                        self.turn_subtree(pose, chain.0[k], Quat::from_rotation_arc(from, to));
                    }
                }
            }
        }
    }

    /// Fails when the track names bones this rig does not have, strands that are not
    /// connected parent to child, or a strand hanging from another strand.
    pub fn check_strands(&self, track: &StrandTrack) -> Result<(), String> {
        let bone = |name: &str| {
            self.strand_bone(name).ok_or_else(|| {
                format!(
                    "{} has no bone {name} for strands of {}",
                    self.name, track.target
                )
            })
        };
        let mut chains = Vec::new();
        for strand in &track.strands {
            let ids = strand
                .bones
                .iter()
                .map(|b| bone(b))
                .collect::<Result<Vec<_>, _>>()?;
            if ids
                .windows(2)
                .any(|w| self.bones[w[1]].parent != Some(w[0]) || w[1] <= w[0])
            {
                return Err(format!(
                    "Strand {:?} of {} must list connected bones parent to child",
                    strand.bones, track.target
                ));
            }
            chains.push(ids);
        }
        for (s, ids) in chains.iter().enumerate() {
            let mut up = self.bones[ids[0]].parent;
            while let Some(p) = up {
                if chains
                    .iter()
                    .enumerate()
                    .any(|(o, c)| o != s && c.contains(&p))
                {
                    return Err(format!(
                        "Strand {:?} of {} hangs from another strand; join them into one",
                        track.strands[s].bones, track.target
                    ));
                }
                up = self.bones[p].parent;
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
    use crate::skeleton::Bone;
    use glam::Vec3;
    use luro_core::secondary::BodyCollider;
    use luro_core::strands::{length_error, penetration, Capsule, Strand, StrandPreset, Wind};
    use luro_core::ActorKey;

    /// Scarf joints of tools/cinema_scarf.py in its design space (Z up, -Y forward).
    const JOINTS: [[f32; 3]; 5] = [
        [0.010, 0.095, 1.475],
        [0.030, 0.125, 1.400],
        [0.038, 0.142, 1.300],
        [0.041, 0.148, 1.190],
        [0.043, 0.152, 1.080],
    ];
    const HANGING: [&str; 4] = ["Scarf2", "Scarf3", "Scarf4", "Scarf5"];

    /// The shipped 53-bone Mara rig plus the five scarf bones of tools/cinema_scarf.py,
    /// placed as the glTF exporter writes them (lowered by 0.85, Y up, +Z forward).
    /// Scarf5 is a leaf, as in the exported GLB.
    fn scarf_rig() -> SkinnedAsset {
        let mut rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        assert_eq!(rig.bones.len(), 53);
        let chest = rig.bones.iter().position(|b| b.name == "Chest").unwrap();
        for (k, p) in JOINTS.iter().enumerate() {
            let parent = if k == 0 { chest } else { rig.bones.len() - 1 };
            let global = Mat4::from_translation(Vec3::new(p[0], p[2] - 0.85, -p[1]));
            let up = rig.bones[parent].inverse_bind_matrix.inverse();
            let (s, r, t) = (up.inverse() * global).to_scale_rotation_translation();
            rig.bones.push(Bone {
                name: format!("Scarf{}", k + 1),
                parent: Some(parent),
                rest_translation: t,
                rest_rotation: r,
                rest_scale: s,
                inverse_bind_matrix: global.inverse(),
            });
        }
        assert!(rig.bones.len() <= 64);
        rig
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
    /// The comparison take: Mara walks along +X facing yaw 90, then stands.
    fn walker() -> ActorTrack {
        let key = |time: f32, x: f32, clip: &str| ActorKey {
            time,
            position: [x, 0.85, 0.],
            yaw: 90.,
            clip: clip.into(),
            speed: 1.,
            ease: false,
        };
        ActorTrack {
            target: "Mara".into(),
            keys: vec![
                key(0., -8.4, "Walk"),
                key(1., -7., "Walk"),
                key(2., -5.6, "Idle"),
                key(3., -5.6, "Idle"),
            ],
        }
    }
    fn scarf() -> StrandTrack {
        StrandTrack {
            target: "Mara".into(),
            strands: vec![Strand {
                bones: HANGING.iter().map(|b| b.to_string()).collect(),
                preset: StrandPreset::Scarf,
                ..Default::default()
            }],
            links: vec![],
            colliders: vec![BodyCollider {
                from: "Spine".into(),
                to: "Neck".into(),
                radius: 0.1,
            }],
            wind: None,
            iterations: 4,
        }
    }
    fn drawn(rig: &SkinnedAsset, s: &StrandTrack, a: Option<&ActorTrack>, t: f32) -> Vec<Mat4> {
        let mut pose = rest(rig);
        rig.apply_strands(&mut pose, s, a, t);
        pose
    }
    fn points(rig: &SkinnedAsset, pose: &[Mat4]) -> Vec<Vec3> {
        HANGING.iter().map(|n| joint(rig, pose, n)).collect()
    }

    /// Chains of tools/cinema_strands.py in the same design space.
    const HAIR_L: [[f32; 3]; 2] = [[0.018, 0.112, 1.695], [0.022, 0.135, 1.6]];
    const HAIR_R: [[f32; 3]; 2] = [[-0.018, 0.112, 1.695], [-0.022, 0.135, 1.6]];
    const PENDANT: [[f32; 3]; 2] = [[0., -0.115, 1.43], [0., -0.15, 1.36]];

    fn add_chain(rig: &mut SkinnedAsset, parent: &str, names: [&str; 2], joints: &[[f32; 3]]) {
        let mut up = rig.bones.iter().position(|b| b.name == parent).unwrap();
        for (name, p) in names.iter().zip(joints) {
            let global = Mat4::from_translation(Vec3::new(p[0], p[2] - 0.85, -p[1]));
            let parent_global = rig.bones[up].inverse_bind_matrix.inverse();
            let (s, r, t) = (parent_global.inverse() * global).to_scale_rotation_translation();
            rig.bones.push(Bone {
                name: name.to_string(),
                parent: Some(up),
                rest_translation: t,
                rest_rotation: r,
                rest_scale: s,
                inverse_bind_matrix: global.inverse(),
            });
            up = rig.bones.len() - 1;
        }
    }

    /// The scarf rig plus two hair strands under Head and a pendant under Chest: 64 bones.
    fn strand_rig() -> SkinnedAsset {
        let mut rig = scarf_rig();
        add_chain(&mut rig, "Head", ["HairL1", "HairL2"], &HAIR_L);
        add_chain(&mut rig, "Head", ["HairR1", "HairR2"], &HAIR_R);
        add_chain(&mut rig, "Chest", ["Pendant1", "Pendant2"], &PENDANT);
        assert_eq!(rig.bones.len(), 64);
        rig
    }

    fn everything() -> StrandTrack {
        let strand = |bones: [&str; 2], preset| Strand {
            bones: bones.iter().map(|b| b.to_string()).collect(),
            preset,
            ..Default::default()
        };
        let mut s = scarf();
        s.strands
            .push(strand(["HairL1", "HairL2"], StrandPreset::Hair));
        s.strands
            .push(strand(["HairR1", "HairR2"], StrandPreset::Hair));
        let mut pendant = strand(["Pendant1", "Pendant2"], StrandPreset::Pendant);
        pendant.masses = vec![0.02, 0.12];
        s.strands.push(pendant);
        s.links.push(luro_core::strands::StrandLink {
            a: 1,
            b: 2,
            stiffness: 0.6,
        });
        s.colliders.push(BodyCollider {
            from: "Neck".into(),
            to: "Head".into(),
            radius: 0.09,
        });
        s
    }

    #[test]
    fn hair_pendant_and_scarf_move_together_within_the_bone_limit() {
        let rig = strand_rig();
        let s = everything();
        s.validate().unwrap();
        rig.check_strands(&s).unwrap();
        let a = walker();
        let base = rest(&rig);
        let caps = [
            Capsule {
                a: joint(&rig, &base, "Spine"),
                b: joint(&rig, &base, "Neck"),
                radius: 0.1,
            },
            Capsule {
                a: joint(&rig, &base, "Neck"),
                b: joint(&rig, &base, "Head"),
                radius: 0.09,
            },
        ];
        let chains: [&[&str]; 4] = [
            &HANGING,
            &["HairL1", "HairL2"],
            &["HairR1", "HairR2"],
            &["Pendant1", "Pendant2"],
        ];
        let at =
            |pose: &[Mat4], c: &[&str]| c.iter().map(|n| joint(&rig, pose, n)).collect::<Vec<_>>();
        let gap =
            |pose: &[Mat4]| (joint(&rig, pose, "HairL2") - joint(&rig, pose, "HairR2")).length();
        let (mut length, mut inside, mut spacing) = (0f32, 0f32, 0f32);
        let mut moved = [0f32; 4];
        for i in 0..=105 {
            let pose = drawn(&rig, &s, Some(&a), i as f32 / 30.);
            assert_eq!(pose[..53], base[..53], "body bones are untouched");
            for (k, c) in chains.iter().enumerate() {
                let (p, r) = (at(&pose, c), at(&base, c));
                length = length.max(length_error(&p, &r));
                inside = inside.max(penetration(&p, &caps));
                moved[k] = moved[k].max((p[p.len() - 1] - r[r.len() - 1]).length());
            }
            spacing = spacing.max((gap(&pose) - gap(&base)).abs());
        }
        assert!(length < 1e-4, "segment length error {length}");
        assert!(inside < 1e-3, "capsule penetration {inside}");
        assert!(
            moved.iter().all(|m| *m > 0.002),
            "every chain moves: {moved:?}"
        );
        assert!(
            spacing < 0.01,
            "linked hair strands keep their spacing: {spacing}"
        );
    }

    #[test]
    fn scarf_rig_matches_the_exported_layout() {
        let rig = scarf_rig();
        let base = rest(&rig);
        let chest = joint(&rig, &base, "Chest");
        assert!((chest - Vec3::new(0., 0.41, 0.)).length() < 0.02, "{chest}");
        assert!(
            joint(&rig, &base, "Scarf5").z < -0.14,
            "the tail hangs at the back"
        );
    }

    #[test]
    fn walking_braking_and_settling_keep_lengths_and_clear_the_body() {
        let rig = scarf_rig();
        let s = scarf();
        rig.check_strands(&s).unwrap();
        let a = walker();
        let base = rest(&rig);
        let rest_points = points(&rig, &base);
        let body = [Capsule {
            a: joint(&rig, &base, "Spine"),
            b: joint(&rig, &base, "Neck"),
            radius: 0.1,
        }];
        let (mut moved, mut length, mut inside) = (0f32, 0f32, 0f32);
        for fps in [24., 30., 60.] {
            for i in 0..=(3.5 * fps) as usize {
                let pose = drawn(&rig, &s, Some(&a), i as f32 / fps);
                let p = points(&rig, &pose);
                moved = moved.max((p[3] - rest_points[3]).length());
                length = length.max(length_error(&p, &rest_points));
                inside = inside.max(penetration(&p, &body));
                assert_eq!(pose[..54], base[..54], "only strand bones move");
            }
        }
        assert!(moved > 0.02, "the scarf reacts to walking: {moved}");
        assert!(length < 1e-4, "segment length error {length}");
        assert!(inside < 1e-3, "capsule penetration {inside}");
        let tail = |t: f32| joint(&rig, &drawn(&rig, &s, Some(&a), t), "Scarf5");
        let walking = tail(1.5);
        let braking = (0..14)
            .map(|i| tail(2. + 0.05 * i as f32).z)
            .fold(f32::MIN, f32::max);
        assert!(
            braking > walking.z + 0.01,
            "tail swings forward on braking: {walking} {braking}"
        );
        let (late, later) = (tail(5.), tail(5.2));
        assert!(
            (late - later).length() < 1e-3 && (late - rest_points[3]).length() < 5e-3,
            "{late} {later}"
        );
    }

    #[test]
    fn shuffled_seeks_draw_the_same_scarf() {
        let rig = scarf_rig();
        let s = scarf();
        let a = walker();
        let times: Vec<f32> = [24., 30., 60.]
            .iter()
            .flat_map(|f| (0..(3. * f) as usize).step_by(7).map(move |i| i as f32 / f))
            .collect();
        let ordered: Vec<_> = times
            .iter()
            .map(|t| drawn(&rig, &s, Some(&a), *t))
            .collect();
        for (i, t) in times.iter().enumerate().rev() {
            assert_eq!(drawn(&rig, &s, Some(&a), *t), ordered[i], "t={t}");
        }
    }

    #[test]
    fn still_scarf_rests_and_wind_lifts_it_off_the_back() {
        let rig = scarf_rig();
        let mut s = scarf();
        let base = rest(&rig);
        let tail = joint(&rig, &base, "Scarf5");
        let still = joint(&rig, &drawn(&rig, &s, None, 2.), "Scarf5");
        assert!((still - tail).length() < 3e-3, "{still} {tail}");
        s.wind = Some(Wind {
            velocity: [0., 0., -5.],
            gust: 0.2,
            frequency: 0.5,
        });
        let blown = joint(&rig, &drawn(&rig, &s, None, 2.), "Scarf5");
        assert!(
            blown.z < tail.z - 0.01,
            "wind lifts the tail backward: {blown}"
        );
    }

    #[test]
    fn check_reports_missing_disconnected_and_nested_strands() {
        let rig = scarf_rig();
        rig.check_strands(&scarf()).unwrap();
        let mut s = scarf();
        s.strands[0].bones[0] = "HairL1".into();
        assert!(rig.check_strands(&s).is_err(), "missing bone");
        s = scarf();
        s.strands[0].bones.remove(1);
        assert!(rig.check_strands(&s).is_err(), "not parent to child");
        s = scarf();
        s.strands[0].bones.truncate(2);
        s.strands.push(Strand {
            bones: vec!["Scarf5".into()],
            ..Default::default()
        });
        assert!(
            rig.check_strands(&s).is_err(),
            "a strand hanging from another strand"
        );
        s = scarf();
        s.colliders[0].to = "Tail".into();
        assert!(rig.check_strands(&s).is_err(), "missing collider bone");
    }
}
