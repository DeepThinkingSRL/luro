//! Phase-aware grounded walking (opt-in `TerrainActor::stride`, Cinema 47a follow-up).
//!
//! The pure planner [`luro_core::stride::plan`] times alternating steps from the actor's
//! route; this module feeds it the sampled actor root, the grounded selection and the rig's
//! hip joint spacing. [`crate::ground`] places the feet on the plan every frame and
//! [`crate::footing::detect_footing`] stores the plan's holds as ordinary plants, so the
//! drawn pose, the saved plants and the audits agree. Pure function of timeline time.
use crate::SkinnedAsset;
use glam::Vec3;
use luro_core::stride::{plan, Plan, RootPose, Stride};
use luro_core::terrain::Grounded;
use luro_core::ActorTrack;

/// Horizontal spacing of the rig's hip (thigh) joints in world metres at `scale`.
pub(crate) fn hip_width(rig: &SkinnedAsset, scale: Vec3) -> Option<f32> {
    let (_, [l, r]) = crate::grounding::legs(rig)?;
    let bind = |i: usize| rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate();
    let d = bind(l[0]) - bind(r[0]);
    Some((d.x * scale.x).hypot(d.z * scale.z)).filter(|w| w.is_finite() && *w > 1e-3)
}

/// The step plan of `actor` over its keys, stepping only where `grounded` selects it.
pub(crate) fn walk_plan(
    actor: &ActorTrack,
    grounded: &Grounded,
    stride: &Stride,
    scale: Vec3,
    width: f32,
) -> Plan {
    let end = actor.keys.last().map_or(0., |k| k.time).max(0.);
    let root = |t: f32| {
        actor.sample(t, scale).map_or(
            RootPose {
                x: 0.,
                z: 0.,
                yaw: 0.,
            },
            |s| {
                let (p, f) = (s.model.w_axis, s.model.z_axis);
                RootPose {
                    x: p.x,
                    z: p.z,
                    yaw: f.x.atan2(f.z),
                }
            },
        )
    };
    let active = |t: f32| grounded.weight(&actor.keys, t) > 0.5;
    plan(stride, width, [0., end], &root, &active)
}

#[cfg(test)]
mod tests {
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use crate::footing::joint_world;
    use crate::gait_audit::{audit, GaitAuditRequest};
    use crate::SkinnedAsset;
    use glam::{Mat4, Vec3};
    use luro_core::stride::Stride;
    use luro_core::terrain::Grounded;
    use luro_core::{
        ActingTrack, ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, LuroWorld,
        MeshComponent, PlayerMotion, SceneDocument, SceneMode, Terrain, TerrainActor,
    };

    const FPS: f32 = 24.;

    /// The reported route: seconds, x, z, yaw, clip; authored height 0.94, ease false.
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

    fn film() -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = 9.5;
        t.cuts.clear();
        t.effects.clear();
        t.actors = vec![route()];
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

    fn rig() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }

    /// Grounded Walk and Idle on flat ground 0 with `footing_auto` speed 10 (the report).
    fn walking(clips: &[&str], stride: Option<Stride>) -> CinematicTrack {
        let mut t = film();
        let mut actor = TerrainActor::new("Mara");
        actor.grounded = Some(Grounded {
            clips: clips.iter().map(|c| c.to_string()).collect(),
            windows: vec![],
            ramp: 0.3,
            smoothing: 0.03,
            max_offset: 0.25,
        });
        actor.stride = stride;
        t.terrain = Some(Terrain {
            surfaces: vec![],
            actors: vec![actor],
        });
        let world = LuroWorld::new("Stride", SceneMode::D3);
        let d = crate::footing::detect_footing(
            &rig(),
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

    fn frame(rig: &SkinnedAsset, track: &CinematicTrack, t: f32) -> (Vec<Mat4>, Mat4) {
        let world = LuroWorld::new("Stride", SceneMode::D3);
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

    /// Hips, then thigh, shin and foot joints of left and right, world, per 1/24 s frame.
    fn joints(rig: &SkinnedAsset, track: &CinematicTrack) -> Vec<(Mat4, Vec3, [[Vec3; 3]; 2])> {
        let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap();
        let leg = [
            ["Thigh.L", "Shin.L", "Foot.L"],
            ["Thigh.R", "Shin.R", "Foot.R"],
        ]
        .map(|l| l.map(idx));
        let hips = rig.bones[leg[0][0]].parent.unwrap();
        (0..=(9.5 * FPS) as usize)
            .map(|f| {
                let (pose, m) = frame(rig, track, f as f32 / FPS);
                let j = |i| joint_world(rig, &pose, m, i);
                (m, j(hips), leg.map(|l| l.map(j)))
            })
            .collect()
    }

    #[test]
    fn stride_walk_alternates_without_crossing_sinking_or_collapsing() {
        let rig = rig();
        let plain = film();
        let track = walking(&["Walk", "Idle"], Some(Stride::default()));
        let plants = &track.footing[0].plants;
        let mut text = format!(
            "plants {:?}\n",
            plants
                .iter()
                .map(|p| (p.limb.is_left(), p.start, p.end))
                .collect::<Vec<_>>()
        );
        // Timing: no hold covers most of a cycle while walking, release at motion onset,
        // and one foot always supports the body.
        for p in plants {
            let held = p.end.min(8.5) - p.start.max(2.6);
            assert!(held <= 0.8, "hold {:.2}-{:.2}\n{text}", p.start, p.end);
        }
        assert!(
            plants.iter().any(|p| (2.3..=2.45).contains(&p.end)),
            "a foot leaves at the motion onset (2.35 s)\n{text}"
        );
        for f in 0..=(9.5 * FPS) as usize {
            let t = f as f32 / FPS;
            assert!(
                plants.iter().any(|p| p.start <= t && t <= p.end),
                "no support at {t}\n{text}"
            );
        }
        // Drawn pose: route untouched, feet on their side of the hip frame, upright pelvis,
        // continuous legs, bounded reach.
        let j = joints(&rig, &track);
        let standing = j[0].1.y;
        let leg_len =
            (j[0].2[0][1] - j[0].2[0][0]).length() + (j[0].2[0][2] - j[0].2[0][1]).length();
        let mut worst = [f32::MAX, f32::MAX, 0., 0., 0., 0.];
        let mut speed = 0f32;
        for (f, (m, hips, legs)) in j.iter().enumerate() {
            let t = f as f32 / FPS;
            let s = plain.actors[0].sample(t, Vec3::ONE).unwrap();
            assert!(
                (m.w_axis - s.model.w_axis).length() < 1e-5,
                "route edited at {t}"
            );
            let left = m.x_axis.truncate().normalize();
            let gap = |k: usize| (legs[0][k] - legs[1][k]).dot(left);
            worst[0] = worst[0].min(gap(2));
            worst[1] = worst[1].min(gap(1));
            worst[2] = worst[2].max(standing - hips.y);
            for k in 0..2 {
                let h = legs[k][2] - legs[k][0];
                worst[5] = worst[5].max(Vec3::new(h.x, 0., h.z).length() / leg_len);
            }
            if f > 0 {
                let (_, ph, pl) = &j[f - 1];
                worst[3] = worst[3].max((hips.y - ph.y).abs());
                for k in 0..2 {
                    for b in 1..3 {
                        speed = speed.max((legs[k][b] - pl[k][b]).length() * FPS);
                        if f > 1 {
                            let pp = &j[f - 2].2;
                            let acc = legs[k][b] - 2. * pl[k][b] + pp[k][b];
                            worst[4] = worst[4].max(acc.length());
                        }
                    }
                }
            }
            let ext = |k: usize| {
                (legs[k][2] - legs[k][0]).length()
                    / ((legs[k][1] - legs[k][0]).length() + (legs[k][2] - legs[k][1]).length())
            };
            if (92..=116).contains(&f) || gap(1) < 0.08 || gap(2) < 0.08 {
                text += &format!(
                    "{f:3} hips {:.3} gap {:+.3}/{:+.3} ext {:.3}/{:.3} ankles y {:.3}/{:.3}\n",
                    hips.y,
                    gap(2),
                    gap(1),
                    ext(0),
                    ext(1),
                    legs[0][2].y,
                    legs[1][2].y
                );
            }
        }
        let report = audit(&doc(track.clone()), &GaitAuditRequest::default()).unwrap();
        text += &format!("worst {worst:?}\naudit {:?}\n", report.summary.by_code);
        for f in &report.findings {
            text += &format!(
                "{} {:?} {:.2}-{:.2} peak {:.3}\n",
                f.code, f.side, f.start, f.end, f.peak_m
            );
        }
        assert!(worst[0] > 0.05, "ankles cross\n{text}");
        assert!(worst[1] > 0.05, "knees cross\n{text}");
        assert!(worst[2] < 0.12, "pelvis drops {:.3}\n{text}", worst[2]);
        assert!(worst[3] < 0.02, "pelvis jumps {:.3}\n{text}", worst[3]);
        assert!(
            worst[4] < 0.15,
            "leg joint pops {:.3} m/frame2\n{text}",
            worst[4]
        );
        assert!(speed < 4.4, "knee or ankle speed {speed:.2} m/s\n{text}");
        assert!(worst[5] < 0.62, "overreach {:.3}\n{text}", worst[5]);
        for code in [
            "leg_crossing",
            "foot_sinking",
            "foot_hovering",
            "both_feet_off_ground",
        ] {
            assert!(!report.summary.by_code.contains_key(code), "{code}\n{text}");
        }
        let pen = report
            .findings
            .iter()
            .filter(|f| f.code == "inter_leg_penetration")
            .map(|f| f.peak_m)
            .fold(0f32, f32::max);
        assert!(pen <= 0.01, "capsule penetration {pen}\n{text}");
    }

    #[test]
    fn stride_is_opt_in_seek_stable_and_roundtrips() {
        let rig = rig();
        let track = walking(&["Walk", "Idle"], Some(Stride::default()));
        assert_eq!(
            track.footing,
            walking(&["Walk", "Idle"], Some(Stride::default())).footing
        );
        let order = [200, 3, 97, 61, 0, 228, 150, 61, 97];
        let a: Vec<_> = order
            .iter()
            .map(|&f| frame(&rig, &track, f as f32 / FPS).0)
            .collect();
        let b: Vec<_> = order
            .iter()
            .rev()
            .map(|&f| frame(&rig, &track, f as f32 / FPS).0)
            .collect();
        assert!(a.iter().eq(b.iter().rev()));
        // A stride whose grounded clips are never active changes nothing.
        let mut off = walking(&["Walk", "Idle"], None);
        off.terrain.as_mut().unwrap().actors[0]
            .grounded
            .as_mut()
            .unwrap()
            .clips = vec!["Run".into()];
        let mut on = off.clone();
        on.terrain.as_mut().unwrap().actors[0].stride = Some(Stride::default());
        for f in [0, 40, 97, 150, 228] {
            let t = f as f32 / FPS;
            assert!(frame(&rig, &off, t).0 == frame(&rig, &on, t).0, "frame {f}");
        }
        // Files: absent stays absent; present roundtrips; stride needs grounded.
        let plain = walking(&["Walk", "Idle"], None);
        assert!(!serde_json::to_string(&plain).unwrap().contains("stride"));
        let text = serde_json::to_string(&track).unwrap();
        let back: CinematicTrack = serde_json::from_str(&text).unwrap();
        assert_eq!(back, track);
        let mut bad = track.terrain.clone().unwrap();
        bad.actors[0].grounded = None;
        assert!(bad
            .validate()
            .unwrap_err()
            .contains("stride needs grounded"));
    }
}
