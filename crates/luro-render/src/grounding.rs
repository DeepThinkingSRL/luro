//! Grounded locomotion and stance correction for directed actors (Cinema 47a).
//!
//! Shared measurement for `luro_core::terrain::Grounded`: the terrain adaptation in
//! [`crate::ground`] lowers or raises the pelvis by [`pelvis_offset`] every frame, and
//! automatic plant detection ([`crate::footing::detect_footing`]) reads the same corrected
//! heights, so plants are found on the pose that is drawn. Heights come from the cached sole
//! vertices of each foot (the lowest bound vertices, skinned with the foot bone) in the final
//! animated, crossfaded and layered pose, against the support under each point.
use crate::acting::Pose;
use crate::footing::sole_points;
use crate::SkinnedAsset;
use glam::{Mat4, Vec3};
use luro_core::acting::Limb;
use luro_core::terrain::Grounded;

/// Smallest height of `points` (mapped to world by `to_world`) above the support under
/// each of them; negative is penetration. `None` without finite points.
pub(crate) fn sole_gap(
    points: &[Vec3],
    to_world: Mat4,
    support: &dyn Fn(f32, f32) -> f32,
) -> Option<f32> {
    points
        .iter()
        .map(|&p| to_world.transform_point3(p))
        .map(|w| w.y - support(w.x, w.z))
        .reduce(f32::min)
        .filter(|v| v.is_finite())
}

/// The pelvis (common parent of both thighs) and the two leg chains, left then right.
pub(crate) fn legs(rig: &SkinnedAsset) -> Option<(usize, [[usize; 3]; 2])> {
    let l = rig.chain(Limb::LeftLeg)?;
    let r = rig.chain(Limb::RightLeg)?;
    let hips = rig.bones[l[0]].parent?;
    (rig.bones[r[0]].parent == Some(hips)).then_some((hips, [l, r]))
}

/// Vertical world correction of the pelvis for `pose` (rig space, `model` to world) and
/// that pelvis bone: [`Grounded::offset`] of both feet's sole gaps. `None` when the rig has
/// no common pelvis or a foot has no bound mesh.
pub(crate) fn pelvis_offset(
    rig: &SkinnedAsset,
    pose: &Pose<'_>,
    model: Mat4,
    grounded: &Grounded,
    support: &dyn Fn(f32, f32) -> f32,
) -> Option<(usize, f32)> {
    let (hips, chains) = legs(rig)?;
    let gap = |c: usize| sole_gap(&sole_points(rig, c), model * pose.global[c], support);
    let gaps = [gap(chains[0][2])?, gap(chains[1][2])?];
    Some((hips, grounded.offset(gaps)))
}

#[cfg(test)]
mod tests {
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use crate::footing::{bound_vertices, skin_vertex};
    use crate::gait_audit::{audit, GaitAuditRequest};
    use crate::SkinnedAsset;
    use glam::{Mat4, Vec3};
    use luro_core::{
        ActingTrack, ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, LuroWorld,
        MeshComponent, PlayerMotion, SceneDocument, SceneMode,
    };

    const FPS: f32 = 24.;

    /// The reported route: seconds, x, z, yaw, clip; authored height 0.94.
    fn route() -> ActorTrack {
        let k = |time: f32, x: f32, z: f32, yaw: f32, clip: &str| ActorKey {
            time,
            position: [x, 0.94, z],
            yaw,
            clip: clip.into(),
            speed: 1.,
            ease: false,
        };
        ActorTrack {
            target: "Mara".into(),
            keys: vec![
                k(0., -1.7, 5.6, 180., "Idle"),
                k(2.35, -1.7, 5.6, 180., "Idle"),
                k(2.6, -1.55, 5.57, 90., "Walk"),
                k(4., 0.05, 5.52, 90., "Walk"),
                k(4.45, 0.2, 5.2, 180., "Walk"),
                k(5.15, 0.2, 4.35, 180., "Walk"),
                k(8.1, 0.18, 1.02, 180., "Walk"),
                k(8.6, 0.15, 0.76, 180., "Walk"),
                k(8.75, 0.15, 0.75, 180., "Idle"),
                k(9.5, 0.15, 0.75, 180., "Idle"),
            ],
        }
    }

    fn film(actor: ActorTrack) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = actor.keys.last().map_or(1., |k| k.time);
        t.cuts.clear();
        t.effects.clear();
        t.actors = vec![actor];
        t.acting = vec![ActingTrack {
            target: "Mara".into(),
            crossfade: Some(0.35),
            ..Default::default()
        }];
        t.presence = vec![serde_json::from_value(
            serde_json::json!({"target":"Mara","breathing":{},"weight_shift":{},"micro":{}}),
        )
        .unwrap()];
        t
    }

    fn doc(track: CinematicTrack) -> SceneDocument {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut mara = EntityBlueprint::new("Mara");
        mara.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(mara);
        doc.cinematic_track = Some(track);
        doc
    }

    fn frame(rig: &SkinnedAsset, track: &CinematicTrack, t: f32) -> (Vec<Mat4>, Mat4) {
        let world = LuroWorld::new("Grounding", SceneMode::D3);
        let s = track.actors[0]
            .sample_with_crossfade(t, Vec3::ONE, 0.35)
            .unwrap();
        let locate = |_: &str, _: f32| -> Option<Mat4> { None };
        let ctx = ActingContext {
            model: s.model,
            locate: &locate,
            world: &world,
        };
        let (pose, _) = body_pose(
            rig,
            "builtin://mara",
            &mut MotionClips::new(),
            PlayerMotion::default(),
            Some(&s),
            ("Mara", t, Some(track)),
            Some(&ctx),
            None,
        );
        (pose, s.model)
    }

    /// Per frame: lowest skinned sole point of each foot and the actor root.
    fn soles(rig: &SkinnedAsset, track: &CinematicTrack) -> Vec<([Vec3; 2], Vec3)> {
        let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap();
        let verts = ["Foot.L", "Foot.R"].map(|n| bound_vertices(rig, idx(n)));
        let n = (track.duration() * FPS + 1e-3).floor() as usize + 1;
        (0..n)
            .map(|i| {
                let (pose, model) = frame(rig, track, i as f32 / FPS);
                let low = |k: usize| {
                    verts[k]
                        .iter()
                        .map(|&v| skin_vertex(rig, &pose, model, v))
                        .fold(Vec3::splat(f32::MAX), |m, p| if p.y < m.y { p } else { m })
                };
                ([low(0), low(1)], model.w_axis.truncate())
            })
            .collect()
    }

    /// The real case with grounded Walk and Idle on the flat ground and detected plants.
    fn grounded(base: &CinematicTrack) -> CinematicTrack {
        let mut t = base.clone();
        let mut actor = luro_core::TerrainActor::new("Mara");
        actor.grounded = Some(luro_core::terrain::Grounded {
            clips: vec!["Walk".into(), "Idle".into()],
            windows: vec![],
            ramp: 0.3,
            smoothing: 0.03,
            max_offset: 0.25,
        });
        t.terrain = Some(luro_core::Terrain {
            surfaces: vec![],
            actors: vec![actor],
        });
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let world = LuroWorld::new("Grounding", SceneMode::D3);
        let d = crate::footing::detect_footing(
            &rig,
            "builtin://mara",
            &world,
            &t,
            &luro_core::AutoFooting {
                speed: 10.,
                ..luro_core::AutoFooting::new("Mara")
            },
        )
        .unwrap();
        t.footing = vec![d.track];
        t
    }

    fn findings(
        track: &CinematicTrack,
    ) -> (std::collections::BTreeMap<&'static str, usize>, String) {
        let report = audit(&doc(track.clone()), &GaitAuditRequest::default()).unwrap();
        let mut text = format!("{:?}\n", report.summary.by_code);
        for f in &report.findings {
            text += &format!(
                "{} {:?} {:.2}-{:.2} peak {:.3}\n",
                f.code, f.side, f.start, f.end, f.peak_m
            );
        }
        (report.summary.by_code, text)
    }

    #[test]
    fn grounded_real_walk_rests_on_the_ground_without_sinking_or_skating() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let plain = film(route());
        let fixed = grounded(&plain);
        let (before, tb) = findings(&plain);
        let (after, ta) = findings(&fixed);
        let s = soles(&rig, &fixed);
        let p = soles(&rig, &plain);
        let mut text = String::new();
        let mut worst = [f32::MAX, f32::MIN];
        for (i, (f, r)) in s.iter().enumerate() {
            let low = f[0].y.min(f[1].y);
            worst = [worst[0].min(f[0].y.min(f[1].y)), worst[1].max(low)];
            text += &format!("{i:3} L {:+.3} R {:+.3}\n", f[0].y, f[1].y);
            assert!(
                (*r - p[i].1).length() < 1e-5,
                "route and root untouched\n{text}"
            );
        }
        text = format!(
            "{text}lowest sole range {worst:?}\nplants {:?}\n",
            fixed.footing[0]
                .plants
                .iter()
                .map(|p| (p.limb.is_left(), p.start, p.end, p.blend))
                .collect::<Vec<_>>()
        );
        // Ankle hold over each full plant and the largest leg extension there.
        let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap();
        let leg = [
            ["Thigh.L", "Shin.L", "Foot.L"],
            ["Thigh.R", "Shin.R", "Foot.R"],
        ]
        .map(|l| l.map(idx));
        for p in &fixed.footing[0].plants {
            let k = usize::from(!p.limb.is_left());
            let (a, b) = (
                (p.start * FPS).ceil() as usize,
                (p.end * FPS).floor() as usize,
            );
            let mut slide = 0f32;
            let mut ext = 0f32;
            let first = {
                let (pose, m) = frame(&rig, &fixed, a as f32 / FPS);
                crate::footing::joint_world(&rig, &pose, m, leg[k][2])
            };
            for f in a..=b {
                let (pose, m) = frame(&rig, &fixed, f as f32 / FPS);
                let j = |i| crate::footing::joint_world(&rig, &pose, m, i);
                let d = j(leg[k][2]) - first;
                slide = slide.max(Vec3::new(d.x, 0., d.z).length());
                ext = ext.max(
                    (j(leg[k][2]) - j(leg[k][0])).length()
                        / ((j(leg[k][1]) - j(leg[k][0])).length()
                            + (j(leg[k][2]) - j(leg[k][1])).length()),
                );
            }
            text += &format!("plant {k} {a}-{b}: ankle slide {slide:.3} extension {ext:.3}\n");
        }
        // The naive fix: lower the authored height to 0.85 m.
        let mut lowered = plain.clone();
        lowered.actors[0]
            .keys
            .iter_mut()
            .for_each(|k| k.position[1] = 0.85);
        let low = audit(&doc(lowered), &GaitAuditRequest::default()).unwrap();
        let fixed_report = audit(&doc(fixed.clone()), &GaitAuditRequest::default()).unwrap();
        let drift = |r: &crate::gait_audit::GaitAudit, a: f32, b: f32| {
            r.findings
                .iter()
                .filter(|f| f.code == "stance_drift" && f.start >= a && f.end <= b)
                .map(|f| f.peak_m)
                .fold(0f32, f32::max)
        };
        let text = format!(
            "{text}BEFORE {tb}AFTER {ta}LOWERED {:?} steady drift {:.3}\n",
            low.summary.by_code,
            drift(&low, 4.5, 8.4)
        );
        assert!(before.contains_key("both_feet_off_ground"), "{text}");
        assert!(worst[0] >= -0.01, "no sinking\n{text}");
        assert!(
            worst[1] <= 0.045,
            "a foot is on the ground every frame\n{text}"
        );
        for code in ["both_feet_off_ground", "foot_sinking", "foot_hovering"] {
            assert!(!after.contains_key(code), "{code}\n{text}");
        }
        // Straight walking after the turn: about 5 cm (heel-to-toe roll and the ease into
        // each hold), against about 0.5 m per step with the constant height.
        let steady = drift(&fixed_report, 4.5, 8.4);
        assert!(steady <= 0.06, "steady drift {steady}\n{text}");
        assert!(steady <= 0.3 * drift(&low, 4.5, 8.4), "{text}");
        for code in ["both_feet_off_ground", "foot_sinking"] {
            assert!(
                low.summary.by_code.contains_key(code),
                "the constant height fails: {code}\n{text}"
            );
        }
        assert!(
            drift(&fixed_report, 0., 9.5) <= 0.25,
            "start and turn stay bounded\n{text}"
        );
    }

    #[test]
    fn grounded_is_opt_in_seek_stable_and_deterministic() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let plain = film(route());
        let fixed = grounded(&plain);
        assert_eq!(
            fixed.footing,
            grounded(&plain).footing,
            "detection is deterministic"
        );
        // Seeking in any order gives the same final pose.
        let order = [200, 3, 97, 61, 0, 228, 150, 61, 97];
        let a: Vec<_> = order
            .iter()
            .map(|&f| frame(&rig, &fixed, f as f32 / FPS).0)
            .collect();
        let b: Vec<_> = order
            .iter()
            .rev()
            .map(|&f| frame(&rig, &fixed, f as f32 / FPS).0)
            .collect();
        assert!(a.iter().eq(b.iter().rev()));
        // Unselected clips: identical to the same terrain without grounded.
        let mut off = fixed.clone();
        off.terrain.as_mut().unwrap().actors[0]
            .grounded
            .as_mut()
            .unwrap()
            .clips = vec!["Run".into()];
        let mut none = fixed.clone();
        none.terrain.as_mut().unwrap().actors[0].grounded = None;
        for f in [0, 40, 97, 150, 228] {
            let t = f as f32 / FPS;
            assert!(
                frame(&rig, &off, t).0 == frame(&rig, &none, t).0,
                "frame {f}"
            );
        }
        // The saved track roundtrips and re-detection on it is refused (no double lock).
        let text = serde_json::to_string(&fixed).unwrap();
        let back: CinematicTrack = serde_json::from_str(&text).unwrap();
        assert_eq!(back, fixed);
        let world = LuroWorld::new("Grounding", SceneMode::D3);
        let again = crate::footing::detect_footing(
            &rig,
            "builtin://mara",
            &world,
            &fixed,
            &luro_core::AutoFooting::new("Mara"),
        );
        assert!(again.unwrap_err().contains("manual"));
    }

    /// Per-frame trace of the uncorrected case, used while calibrating; kept for diagnosis.
    #[allow(dead_code)]
    fn measure_real_case_before_correction() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let track = film(route());
        let s = soles(&rig, &track);
        let mut text = String::new();
        for (i, w) in s.windows(3).enumerate() {
            let f = i + 1;
            let root_v = (w[2].1 - w[0].1) * FPS / 2.;
            let dir = Vec3::new(root_v.x, 0., root_v.z);
            let lo = if w[1].0[0].y < w[1].0[1].y { 0 } else { 1 };
            let fv = (w[2].0[lo] - w[0].0[lo]) * FPS / 2.;
            let along = if dir.length() > 1e-3 {
                fv.dot(dir.normalize())
            } else {
                0.
            };
            text += &format!(
                "{f:3} t {:.3} L {:+.3} R {:+.3} root_v {:.2} low {lo} foot_v_along {:+.2}\n",
                f as f32 / FPS,
                w[1].0[0].y,
                w[1].0[1].y,
                dir.length(),
                along
            );
        }
        let report = audit(&doc(track), &GaitAuditRequest::default()).unwrap();
        text += &format!("{:?}\n", report.summary.by_code);
        for f in &report.findings {
            text += &format!(
                "{} {:?} {:.2}-{:.2} peak {:.3}\n",
                f.code, f.side, f.start, f.end, f.peak_m
            );
        }
        panic!("MEASURE\n{text}");
    }
}
