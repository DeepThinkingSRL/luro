//! Rig measurements and drawn-pose probes for `luro_core::choreo` (Cinema 34 and 35).
//!
//! [`body`] and [`gait`] measure, once per direction, the landmarks and clip stride speeds
//! that the pure choreography compiler needs; [`joints`] reads named bones of the final
//! drawn pose (`attach::drawn_pose`) for diagnostics and tests. Nothing here runs during
//! playback: compiled choreography is ordinary keys.
use crate::attach::{bone_world, drawn_pose, MotionClips, RigCache};
use crate::SkinnedAsset;
use glam::Vec3;
use luro_core::acting::Limb;
use luro_core::choreo::{Body, Gait};
use luro_core::{GlobalTransform, LuroWorld, MeshComponent, Name, SceneDocument};

/// Loaded rig and model scale of a scene actor.
fn rig_of(doc: &SceneDocument, actor: &str) -> Result<(SkinnedAsset, Vec3), String> {
    let world = LuroWorld::from_scene(doc);
    let (uri, scale) = {
        let mut q = world
            .ecs
            .query::<(&Name, &GlobalTransform, &MeshComponent)>();
        let (_, (_, g, m)) = q
            .iter()
            .find(|(_, (n, ..))| n.0 == actor)
            .ok_or_else(|| format!("{actor} is not a scene entity with a mesh"))?;
        (
            crate::model_uri(&world, &m.mesh_uri),
            g.0.to_scale_rotation_translation().0,
        )
    };
    let rig = if uri == "builtin://hero" {
        Ok(SkinnedAsset::procedural_rigged_hero())
    } else {
        SkinnedAsset::load_character(&uri)
    }
    .map_err(|e| format!("{actor}: {e}"))?;
    Ok((rig, scale))
}

fn bind(rig: &SkinnedAsset, i: usize) -> Vec3 {
    rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate()
}

/// Body landmarks of a scene actor's rig in its bind pose, scaled like the entity.
pub fn body(doc: &SceneDocument, actor: &str) -> Result<Body, String> {
    let (rig, scale) = rig_of(doc, actor)?;
    body_of(&rig, scale).ok_or_else(|| {
        format!("{actor} has no supported humanoid rig: choreography needs connected UpperArm, Forearm, Hand, Thigh, Shin and Foot bones on both sides")
    })
}

/// Landmarks of a rig in its bind pose at `scale`; `None` without two arm and leg chains.
pub fn body_of(rig: &SkinnedAsset, scale: Vec3) -> Option<Body> {
    let at = |i: usize| bind(rig, i) * scale;
    let [ul, fl, hl] = rig.chain(Limb::LeftArm)?.map(at);
    let [ur, ..] = rig.chain(Limb::RightArm)?.map(at);
    let [tl, sl, kl] = rig.chain(Limb::LeftLeg)?.map(at);
    let [tr, _, kr] = rig.chain(Limb::RightLeg)?.map(at);
    let shoulder = (ul.y + ur.y) * 0.5;
    let hips = (tl.y + tr.y) * 0.5;
    let chest = rig
        .bones
        .iter()
        .position(|b| b.name == "Chest")
        .map_or((shoulder + hips) * 0.5, |i| at(i).y);
    let b = Body {
        hips,
        chest,
        shoulder,
        shoulder_x: (ul.x - ur.x).abs() * 0.5,
        arm: (fl - ul).length() + (hl - fl).length(),
        thigh: (sl - tl).length(),
        shin: (kl - sl).length(),
        hip_x: (tl.x - tr.x).abs() * 0.5,
        ankle: (kl.y + kr.y) * 0.5,
        floor: rig
            .vertices
            .iter()
            .map(|v| v.base.position[1] * scale.y)
            .fold(f32::MAX, f32::min)
            .min((kl.y + kr.y) * 0.5),
    };
    [b.hips, b.chest, b.shoulder, b.arm, b.thigh, b.shin]
        .iter()
        .all(|v| v.is_finite() && *v > 0.)
        .then_some(b)
}

/// Median ground speed of the stance foot of `clip` at clip speed 1 (both feet, samples
/// whose ankle is in the lowest fifth of its height range), for an in-place clip.
pub fn stride_speed(rig: &SkinnedAsset, scale: Vec3, clip: &str) -> Option<f32> {
    let idx = rig.clips.iter().position(|c| c.name == clip)?;
    let dur = rig.clips[idx].duration;
    if !(dur > 0.05 && dur.is_finite()) {
        return None;
    }
    let feet = [rig.chain(Limb::LeftLeg)?[2], rig.chain(Limb::RightLeg)?[2]];
    const N: usize = 240;
    let poses: Vec<Vec<glam::Mat4>> = (0..=N)
        .map(|i| rig.evaluate_skin_matrices(idx, dur * i as f32 / N as f32))
        .collect();
    let mut speeds = Vec::new();
    for f in feet {
        let unbind = rig.bones[f].inverse_bind_matrix.inverse();
        let pos: Vec<Vec3> = poses
            .iter()
            .map(|p| (p[f] * unbind).w_axis.truncate() * scale)
            .collect();
        let low = pos.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let high = pos.iter().map(|p| p.y).fold(f32::MIN, f32::max);
        let band = low + (high - low) * 0.2;
        let dt = dur / N as f32;
        for w in pos.windows(2) {
            if w[0].y <= band && w[1].y <= band {
                speeds.push(((w[1].z - w[0].z) / dt).abs());
            }
        }
    }
    if speeds.is_empty() {
        return None;
    }
    speeds.sort_by(f32::total_cmp);
    Some(speeds[speeds.len() / 2]).filter(|s| *s > 0.05)
}

/// Stance-foot ground speed at clip speed 1 of the actor's walk and run clips.
pub fn gait(doc: &SceneDocument, actor: &str, walk: &str, run: &str) -> Result<Gait, String> {
    let (rig, scale) = rig_of(doc, actor)?;
    let speed = |clip: &str| {
        stride_speed(&rig, scale, clip).ok_or_else(|| {
            format!("{actor} has no in-place clip {clip} with measurable foot strides; set locomotion clips to clips of this rig")
        })
    };
    Ok(Gait {
        walk: speed(walk)?,
        run: speed(run)?,
    })
}

/// World positions of the upper, middle and end joints of `limb` of the drawn pose of
/// `actor` at each of `times` (shoulder, elbow, wrist or hip, knee, ankle).
pub fn limb_joints(
    doc: &SceneDocument,
    actor: &str,
    limb: Limb,
    times: &[f32],
) -> Result<Vec<[Vec3; 3]>, String> {
    let (rig, _) = rig_of(doc, actor)?;
    let chain = rig
        .chain(limb)
        .ok_or_else(|| format!("{actor} has no connected {limb:?} bones"))?;
    let names: Vec<&str> = chain.iter().map(|&i| rig.bones[i].name.as_str()).collect();
    Ok(joints(doc, actor, &names, times)?
        .into_iter()
        .map(|r| [r[0], r[1], r[2]])
        .collect())
}

/// World positions of `bones` of the drawn pose of `actor` at each of `times`.
pub fn joints(
    doc: &SceneDocument,
    actor: &str,
    bones: &[&str],
    times: &[f32],
) -> Result<Vec<Vec<Vec3>>, String> {
    let world = LuroWorld::from_scene(doc);
    let mut cache = RigCache::new();
    let mut clips = MotionClips::new();
    let mut out = Vec::with_capacity(times.len());
    for &t in times {
        let (uri, model, pose) = drawn_pose(&world, t, &mut cache, &mut clips, actor)
            .ok_or_else(|| format!("{actor} has no animated skinned pose at {t:.2} s"))?;
        let rig = cache
            .get(&uri)
            .and_then(|r| r.as_ref().ok())
            .ok_or_else(|| format!("{actor}: rig {uri} did not load"))?;
        let mut row = Vec::with_capacity(bones.len());
        for b in bones {
            let m = bone_world(rig, Some(&pose), b)
                .ok_or_else(|| format!("{actor} has no bone {b}"))?;
            row.push(model.transform_point3(m.w_axis.truncate()));
        }
        out.push(row);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::acting::{ActingTrack, Limb};
    use luro_core::choreo::*;
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, LuroWorld,
        MeshComponent, SceneMode,
    };

    const MARA: &str = "builtin://mara";

    fn still(name: &str, x: f32, z: f32, yaw: f32) -> ActorTrack {
        ActorTrack {
            target: name.into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [x, 0., z],
                yaw,
                clip: "Idle".into(),
                speed: 1.,
                ease: false,
            }],
        }
    }

    fn scene(actors: Vec<ActorTrack>, acting: Vec<ActingTrack>, props: &[&str]) -> SceneDocument {
        let mut doc = SceneDocument::new("Choreo", SceneMode::D3);
        for a in &actors {
            let mut e = EntityBlueprint::new(a.target.clone());
            let uri = if props.contains(&a.target.as_str()) {
                "builtin://cube"
            } else {
                MARA
            };
            e.mesh = Some(MeshComponent::primitive(uri, [1.; 4]));
            doc.entities.push(e);
        }
        let key = |time: f32| CinematicKeyframe {
            time,
            camera_pos: [2.5, 1.5, 0.5],
            camera_target: [0., 1., 0.5],
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        };
        doc.cinematic_track = Some(CinematicTrack {
            name: "Choreo".into(),
            autoplay_on_enter: false,
            camera_rail: false,
            lens: None,
            keyframes: vec![key(0.), key(12.)],
            actors,
            cuts: vec![],
            effects: vec![],
            score: Default::default(),
            takes: vec![],
            acting,
            secondary: vec![],
            footing: vec![],
            lighting: None,
            terrain: None,
            strands: vec![],
            facial: vec![],
            presence: vec![],
            garments: vec![],
        });
        doc
    }

    fn mara_body() -> Body {
        body(&scene(vec![still("Mara", 0., 0., 0.)], vec![], &[]), "Mara").unwrap()
    }

    fn build(
        actors: Vec<ActorTrack>,
        i: &[Interaction],
        l: &[Locomotion],
        props: &[&str],
    ) -> (SceneDocument, Compiled) {
        let b = mara_body();
        let g = gait(
            &scene(vec![still("Mara", 0., 0., 0.)], vec![], &[]),
            "Mara",
            "Walk",
            "Run",
        )
        .ok();
        let bf = |_: &str| Some(b);
        let gf = |_: &str| g;
        let c = compile(
            i,
            l,
            &Stage {
                actors: &actors,
                acting: &[],
                body: &bf,
                gait: &gf,
            },
        )
        .unwrap();
        let (mut tracks, mut acting) = (actors, vec![]);
        merge(&c, &mut tracks, &mut acting);
        let doc = scene(tracks, acting, props);
        crate::movie::validate(&doc).unwrap();
        (doc, c)
    }

    #[test]
    fn mara_body_and_gait_are_measured_from_the_rig() {
        let b = mara_body();
        assert!(
            b.shoulder > b.chest * 0.9 && b.chest > b.hips && b.hips > b.ankle,
            "{b:?}"
        );
        assert!(b.arm > 0.25 && b.leg() > b.arm, "{b:?}");
        assert!(b.shoulder_x > 0.05 && b.hip_x > 0.03, "{b:?}");
        let doc = scene(vec![still("Mara", 0., 0., 0.)], vec![], &[]);
        let g = gait(&doc, "Mara", "Walk", "Run").unwrap();
        assert!(g.walk > 0.2 && g.walk < 3. && g.run > g.walk, "{g:?}");
        assert!(gait(&doc, "Mara", "Walk", "Sprint")
            .unwrap_err()
            .contains("Sprint"));
        assert!(body(&doc, "Ghost").is_err());
    }

    #[test]
    fn handoff_hands_meet_on_the_drawn_prop_without_a_jump() {
        let b = mara_body();
        let d = (b.arm * 1.5).clamp(0.5, 1.5);
        let actors = vec![still("Mara", 0., 0., 0.), still("Elias", 0., d, 180.)];
        let p = |actor: &str| Participant {
            actor: actor.into(),
            arm: None,
            pole: None,
            grip: None,
            carry: None,
            palm: None,
            fingers: None,
        };
        let h = Handoff {
            prop: "Photo".into(),
            giver: p("Mara"),
            receiver: p("Elias"),
            start: 0.5,
            transfer: 3.,
            phases: Phases {
                anticipation: 0.3,
                approach: 0.8,
                sustain: 0.6,
                release: 0.5,
            },
            meet: None,
            radius: 0.005,
            fps: 20.,
        };
        let (doc, _) = build(actors, &[Interaction::Handoff(h)], &[], &["Photo"]);
        let times: Vec<f32> = (0..12).map(|i| 2.7 + 0.05 * i as f32).collect();
        let m = crate::contact::measure(&doc, &times).unwrap();
        for t in &times {
            let at: Vec<_> = m.iter().filter(|x| (x.time - t).abs() < 1e-6).collect();
            assert_eq!(at.len(), 2, "both hands hold the prop at {t}");
            for x in &at {
                assert!(x.miss < 0.01, "{} misses by {} at {t}", x.actor, x.miss);
            }
            let span = (Vec3::from_array(at[0].socket) - Vec3::from_array(at[1].socket)).length();
            assert!((span - 0.1).abs() < 0.015, "grip span {span} at {t}");
        }
        let gap = (joints(&doc, "Mara", &["Hand.L"], &[3.]).unwrap()[0][0]
            - joints(&doc, "Elias", &["Hand.L"], &[3.]).unwrap()[0][0])
            .length();
        assert!(gap < 0.3, "drawn wrists {gap} m apart at the transfer");
        // One prop with a continuous drawn transform through the whole handoff.
        let world = LuroWorld::from_scene(&doc);
        let track = doc.cinematic_track.as_ref();
        let at = |t: f32| crate::attach::locate(&world, track, "Photo", t).unwrap();
        let mut last = at(0.).w_axis.truncate();
        for i in 1..=6000 {
            let q = at(i as f32 * 0.001).w_axis.truncate();
            assert!((q - last).length() < 0.003, "prop jump at {} ms", i);
            last = q;
        }
        assert_eq!(doc.entities.iter().filter(|e| e.name == "Photo").count(), 1);
        let only = |t: f32| {
            let m = crate::contact::measure(&doc, &[t]).unwrap();
            m.iter().map(|x| x.actor.clone()).collect::<Vec<_>>()
        };
        assert_eq!(only(1.5), vec!["Mara".to_string()], "giver carries first");
        assert_eq!(
            only(4.6),
            vec!["Elias".to_string()],
            "receiver carries after"
        );
        // Seek-stable: the same drawn hands in any query order.
        let a = crate::contact::measure(&doc, &[3.]).unwrap();
        let b = crate::contact::measure(&doc, &[4.6, 1.5, 3.]).unwrap();
        assert!(a.iter().all(|x| b.contains(x)));
    }

    /// An `already_held` handoff: the giver's drawn hand is on the single prop from frame
    /// zero (the default handoff leaves it in the air until its hand blends in), both hold
    /// it at the transfer and the receiver keeps it until the end of the shot.
    #[test]
    fn already_held_handoff_drawn_hand_holds_the_prop_from_frame_zero_to_the_end() {
        let b = mara_body();
        let d = (b.arm * 1.5).clamp(0.5, 1.5);
        let actors = vec![still("Mara", 0., 0., 0.), still("Elias", 0., d, 180.)];
        let p = |actor: &str| Participant {
            actor: actor.into(),
            arm: None,
            pole: None,
            grip: None,
            carry: None,
            palm: None,
            fingers: None,
        };
        let h = Handoff {
            prop: "Photo".into(),
            giver: p("Mara"),
            receiver: p("Elias"),
            start: 0.5,
            transfer: 3.,
            phases: Phases {
                anticipation: 0.3,
                approach: 0.8,
                sustain: 0.6,
                release: 0.5,
            },
            meet: None,
            radius: 0.005,
            fps: 20.,
        };
        let (bf, gf) = (|_: &str| Some(b), |_: &str| None);
        let c = compile_with(
            &[Interaction::Handoff(h.clone())],
            &[],
            &Stage {
                actors: &actors,
                acting: &[],
                body: &bf,
                gait: &gf,
            },
            &Options {
                already_held: vec![0],
            },
        )
        .unwrap();
        let (mut tracks, mut acting) = (actors.clone(), vec![]);
        merge(&c, &mut tracks, &mut acting);
        let doc = scene(tracks, acting, &["Photo"]);
        crate::movie::validate(&doc).unwrap();
        let holds = |doc: &SceneDocument, t: f32| crate::contact::measure(doc, &[t]).unwrap();
        for t in [0., 0.1, 0.5] {
            let m = holds(&doc, t);
            assert_eq!(m.len(), 1, "one hand on the prop at {t}");
            assert_eq!(m[0].actor, "Mara");
            assert!(m[0].miss < 0.01, "giver misses by {} at {t}", m[0].miss);
        }
        let m = holds(&doc, 3.);
        assert_eq!(m.len(), 2, "both hands at the transfer");
        assert!(m.iter().all(|x| x.miss < 0.01));
        let back = c.phases[0].times["receiver_carries"];
        for t in [back, back + 0.5, 12.] {
            let m = holds(&doc, t);
            assert_eq!(m.len(), 1, "one hand on the prop at {t}");
            assert_eq!(m[0].actor, "Elias");
            assert!(m[0].miss < 0.01, "receiver misses by {} at {t}", m[0].miss);
        }
        assert_eq!(doc.entities.iter().filter(|e| e.name == "Photo").count(), 1);
        let world = LuroWorld::from_scene(&doc);
        let track = doc.cinematic_track.as_ref();
        let at = |t: f32| crate::attach::locate(&world, track, "Photo", t).unwrap();
        let mut last = at(0.).w_axis.truncate();
        for i in 1..=6000 {
            let q = at(i as f32 * 0.001).w_axis.truncate();
            assert!((q - last).length() < 0.003, "prop jump at {} ms", i);
            last = q;
        }
        // Control: the default handoff has no hand on the prop at 0.1 s.
        let (plain, _) = build(actors, &[Interaction::Handoff(h)], &[], &["Photo"]);
        assert!(holds(&plain, 0.1).is_empty());
    }

    #[test]
    fn sitting_plants_the_feet_and_lowers_the_hips_onto_the_seat() {
        let b = mara_body();
        let seat = [0., b.ankle + b.shin, 0.];
        let stand_z = b.thigh * SEAT_FRONT;
        let l = Locomotion {
            actor: "Mara".into(),
            start: 0.5,
            moves: vec![
                Move::Sit(Sit {
                    seat: Seat {
                        position: seat,
                        yaw: 0.,
                    },
                    duration: 1.4,
                    hold: 1.,
                }),
                Move::Stand(Stand {
                    duration: 1.4,
                    hold: 0.5,
                }),
            ],
            clips: Clips::default(),
            rate: 20.,
            plant_feet: false,
        };
        let (doc, _) = build(vec![still("Mara", 0., stand_z, 0.)], &[], &[l], &[]);
        let bones = ["Foot.L", "Foot.R", "Thigh.L", "Thigh.R", "Shin.L"];
        let times: Vec<f32> = (0..=86).map(|i| 0.5 + 0.05 * i as f32).collect();
        let j = joints(&doc, "Mara", &bones, &times).unwrap();
        for (i, t) in times.iter().enumerate().filter(|(_, &t)| t <= 4.3) {
            for f in 0..2 {
                let slide = (j[i][f] - j[0][f]).length();
                assert!(slide < 0.01, "foot {f} slides {slide} m at {t}");
            }
        }
        let seated = times.iter().position(|&t| (t - 2.4).abs() < 1e-3).unwrap();
        let hips = (j[seated][2].y + j[seated][3].y) * 0.5;
        assert!(
            (hips - (seat[1] + HIP_ABOVE_SEAT)).abs() < 0.03,
            "hips {hips} on the seat"
        );
        let thigh = j[seated][4] - j[seated][2];
        let shin = j[seated][0] - j[seated][4];
        let bend = thigh.angle_between(shin).to_degrees();
        assert!(bend > 45., "knee bend {bend}");
        let standing = (j[86][2].y + j[86][3].y) * 0.5;
        assert!(
            (standing - b.hips).abs() < 0.06,
            "standing again {standing}"
        );
        let plain = scene(vec![still("Mara", 0., stand_z, 0.)], vec![], &[]);
        let rest = joints(&plain, "Mara", &["Thigh.L"], &[2.4]).unwrap()[0][0];
        assert!(rest.y - j[seated][2].y > 0.2, "actual bone change");
    }

    #[test]
    fn backpedal_steps_keep_stance_feet_planted_while_facing_forward() {
        let l = Locomotion {
            actor: "Mara".into(),
            start: 0.5,
            moves: vec![
                Move::Backpedal(Backpedal {
                    to: [0., 0.8],
                    speed: 0.8,
                }),
                Move::Wait(Wait { duration: 0.5 }),
            ],
            clips: Clips::default(),
            rate: 20.,
            plant_feet: false,
        };
        let (doc, c) = build(vec![still("Mara", 0., 2., 0.)], &[], &[l], &[]);
        let mut checked = 0;
        for (n, limb) in [("Foot.L", Limb::LeftLeg), ("Foot.R", Limb::RightLeg)] {
            let keys: Vec<_> = c
                .reach
                .iter()
                .filter(|(_, k)| k.limb == limb && k.weight == 1.)
                .map(|(_, k)| k)
                .collect();
            for w in keys.windows(2).filter(|w| w[0].target == w[1].target) {
                let times: Vec<f32> = (0..=4)
                    .map(|i| w[0].time + (w[1].time - w[0].time) * i as f32 / 4.)
                    .collect();
                let target = Vec3::from_array(w[0].target.position);
                for p in joints(&doc, "Mara", &[n], &times).unwrap() {
                    let off = (p[0] - target).length();
                    assert!(off < 0.01, "{n} {off} m off its plant");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20);
        let world = LuroWorld::from_scene(&doc);
        let track = doc.cinematic_track.as_ref();
        for t in [1., 1.5, 2.] {
            let m = crate::attach::locate(&world, track, "Mara", t).unwrap();
            assert!(
                (m.z_axis.truncate().normalize() - Vec3::Z).length() < 1e-3,
                "faces forward"
            );
        }
        let z = |t: f32| {
            crate::attach::locate(&world, track, "Mara", t)
                .unwrap()
                .w_axis
                .z
        };
        assert!(z(2.) < z(1.) - 0.3, "moves backward");
    }
}
