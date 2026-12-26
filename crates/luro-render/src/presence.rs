//! Applies the optional presence layer (`luro_core::presence`) inside the shared body pose.
//!
//! Body offsets (breathing, weight transfer, micro-movement and emotional body language)
//! turn the pelvis, spine, chest, neck, head and shoulders after the motion layers and
//! before footing and reach IK, so authored plants, reaches, grasps and hands keep the last
//! word. The actor root never moves; the feet are put back where the animation placed them
//! with the same two-bone IK used for reaches, keeping their animated orientation.
//! Looks turn the eyes first (real eye joints when present) and the neck and head after
//! the cue's lead, limited in angle, before the authored acting gaze, which keeps priority.
//! Rigs without eye joints turn the head only, on its own delayed schedule. The facial
//! response is mixed into the shared face pass; mouth bone shapes from lip sync and every
//! blink are kept exactly. Everything is a pure function of timeline time.
use crate::acting::{mouth_emotion, norm, Pose};
use crate::morph::FaceMorphs;
use crate::skeleton::SkinnedAsset;
use glam::{EulerRot, Quat, Vec3};
use luro_core::acting::{ActingTrack, FaceWeights, Limb, MouthShape};
use luro_core::facial::{mix, FacialTrack};
use luro_core::presence::{BodyOffsets, LookCue};
use luro_core::{LuroWorld, PresenceTrack, SceneDocument};

/// Leg length (thigh plus shin) of a 1.7 m adult in metres; pelvis displacements are
/// authored for it and scaled by the rig's own legs.
const REFERENCE_LEG: f32 = 0.85;

/// Bones the presence layer drives on one rig, found by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PresenceBones {
    pub pelvis: Option<usize>,
    pub spine: Option<usize>,
    pub chest: Option<usize>,
    pub neck: Option<usize>,
    pub head: Option<usize>,
    /// `[left, right]` clavicle or shoulder joints.
    pub shoulders: [Option<usize>; 2],
    /// `[left, right]` upper arms, moved instead when a rig has no shoulder joints.
    pub upper_arms: [Option<usize>; 2],
    /// `[left, right]` eye joints.
    pub eyes: [Option<usize>; 2],
    /// `[left, right]` thigh, shin and foot.
    pub legs: [Option<[usize; 3]>; 2],
}

impl PresenceBones {
    fn torso(&self) -> bool {
        self.pelvis.is_some() || self.spine.is_some() || self.chest.is_some()
    }
}

impl SkinnedAsset {
    fn presence_bone(&self, names: &[&str]) -> Option<usize> {
        names
            .iter()
            .find_map(|n| self.bones.iter().position(|b| norm(&b.name) == *n))
    }

    /// The bones of this rig that the presence layer can drive.
    pub fn presence_bones(&self) -> PresenceBones {
        let find = |names: &[&str]| self.presence_bone(names);
        PresenceBones {
            pelvis: find(&["hips", "pelvis"]),
            spine: find(&["spine"]),
            chest: find(&["chest", "upperchest", "spine2", "spine1"]),
            neck: find(&["neck"]),
            head: find(&["head"]),
            shoulders: [
                find(&["shoulder.l", "leftshoulder", "clavicle.l"]),
                find(&["shoulder.r", "rightshoulder", "clavicle.r"]),
            ],
            upper_arms: [
                self.chain(Limb::LeftArm).map(|c| c[0]),
                self.chain(Limb::RightArm).map(|c| c[0]),
            ],
            eyes: [find(&["eye.l", "lefteye"]), find(&["eye.r", "righteye"])],
            legs: [self.chain(Limb::LeftLeg), self.chain(Limb::RightLeg)],
        }
    }

    /// Fails when the layer needs bones this rig does not have. Missing eye joints are not
    /// an error: looks then turn the head only.
    pub fn check_presence(&self, layer: &PresenceTrack) -> Result<(), String> {
        let b = self.presence_bones();
        let body = layer.breathing.is_some()
            || layer.weight_shift.is_some()
            || layer.micro.is_some()
            || layer.beats.iter().any(|x| x.body);
        if body && !b.torso() {
            return Err(format!(
                "{} has no Hips, Spine or Chest bone for the presence body of {}",
                self.name, layer.target
            ));
        }
        if layer.beats.iter().any(|x| x.face) && self.presence_bone(&["mouth"]).is_none() {
            return Err(format!(
                "{} has no Mouth bone for the facial beats of {}; set face to false",
                self.name, layer.target
            ));
        }
        if !layer.looks.is_empty() && b.head.is_none() {
            return Err(format!(
                "{} has no Head bone for the looks of {}",
                self.name, layer.target
            ));
        }
        Ok(())
    }

    /// Face pass with the presence face mixed on top of the acting face (and the facial
    /// layer when present). Blinks are unchanged and lip-synced mouth bone shapes are kept.
    pub(crate) fn act_presence_face(
        &self,
        pose: &mut [glam::Mat4],
        acting: &ActingTrack,
        facial: Option<&FacialTrack>,
        layer: &PresenceTrack,
        time: f32,
    ) -> FaceMorphs {
        let (face, blink, mouth, closure, eye) = match facial {
            Some(f) => {
                let s = f.sample(time);
                let (mouth, closure) = match f.speech(&acting.visemes, time) {
                    Some(speech) => (Some(speech.mouth), speech.closure),
                    None => (acting.mouth(time), 0.),
                };
                (
                    mix(acting.face(time), s.face),
                    acting.blink(time).max(s.blink),
                    mouth,
                    closure,
                    s.eye,
                )
            }
            None => (
                acting.face(time),
                acting.blink(time),
                acting.mouth(time),
                0.,
                [0.; 2],
            ),
        };
        let mixed = mix(face, layer.sample(time).face);
        let mouth = mouth.map(|m| keep_lips(m, face, mixed, closure));
        self.act_face_with(pose, mixed, blink, mouth, closure, eye)
    }
}

/// Mouth shape that, under the `after` face, draws exactly what `m` draws under `before`.
fn keep_lips(m: MouthShape, before: FaceWeights, after: FaceWeights, closure: f32) -> MouthShape {
    let (wb, hb) = mouth_emotion(before, closure);
    let (wa, ha) = mouth_emotion(after, closure);
    MouthShape {
        width: m.width * wb / wa,
        height: m.height * hb / ha,
        jaw: m.jaw,
    }
}

/// Applies body offsets to `pose`, keeping the feet where they were.
pub(crate) fn apply_body(pose: &mut Pose<'_>, bones: &PresenceBones, body: &BodyOffsets) {
    // Feet and their orientation before any change, restored at the end.
    let feet: Vec<([usize; 3], Vec3, Quat)> = bones
        .legs
        .iter()
        .flatten()
        .map(|&c| (c, pose.pos(c[2]), pose.rot(c[2])))
        .collect();
    let leg = feet
        .first()
        .map(|(c, ..)| {
            (pose.pos(c[1]) - pose.pos(c[0])).length() + (pose.pos(c[2]) - pose.pos(c[1])).length()
        })
        .filter(|l| *l > 1e-3)
        .unwrap_or(REFERENCE_LEG);
    if let Some(p) = bones.pelvis {
        if body.pelvis_shift != Vec3::ZERO {
            pose.translate(p, body.pelvis_shift * (leg / REFERENCE_LEG));
        }
        if body.pelvis != Vec3::ZERO {
            pose.turn(p, euler(body.pelvis));
        }
    }
    // A missing joint passes its share to its neighbour so the silhouette still reads.
    let pair = |pose: &mut Pose<'_>, a: Option<usize>, va: Vec3, b: Option<usize>, vb: Vec3| match (
        a, b,
    ) {
        (Some(a), Some(b)) => {
            pose.turn(a, euler(va));
            pose.turn(b, euler(vb));
        }
        (Some(i), None) | (None, Some(i)) => pose.turn(i, euler(va + vb)),
        (None, None) => {}
    };
    pair(pose, bones.spine, body.spine, bones.chest, body.chest);
    pair(pose, bones.neck, body.neck, bones.head, body.head);
    for (side, sign) in [(0usize, 1f32), (1, -1.)] {
        let (lift, forward) = (body.shoulder_lift[side], body.shoulder_forward[side]);
        if lift == 0. && forward == 0. {
            continue;
        }
        if let Some(s) = bones.shoulders[side] {
            // Left is +X: a positive roll about Z lifts it, a negative yaw brings it forward.
            pose.turn(
                s,
                Quat::from_rotation_z(sign * lift) * Quat::from_rotation_y(-sign * forward),
            );
        } else if let Some(u) = bones.upper_arms[side] {
            // No clavicle: move the arm root by the arc a 0.15 leg-length clavicle would draw.
            let reach = 0.15 * leg;
            pose.translate(u, Vec3::new(0., lift, forward) * reach);
        }
    }
    for (chain, foot, rot) in feet {
        let pole = pose.pos(chain[1]) + Vec3::Z * leg;
        pose.two_bone(chain, foot, Some(pole), 1.);
        pose.set_rot(chain[2], rot);
    }
}

/// Turns eyes (weight `eyes`) and neck and head (weight `head`) toward rig-space `target`.
pub(crate) fn apply_look(
    pose: &mut Pose<'_>,
    bones: &PresenceBones,
    target: Vec3,
    eyes: f32,
    head: f32,
    cue: &LookCue,
) {
    let Some(h) = bones.head else {
        return;
    };
    let aim = |p: &Pose<'_>, i: usize| -> Option<(Vec3, f32)> {
        let want = (target - p.pos(i)).try_normalize()?;
        let (axis, angle) = Quat::from_rotation_arc(p.forward(i), want).to_axis_angle();
        (axis.is_finite() && angle.is_finite()).then_some((axis, angle))
    };
    let has_eyes = bones.eyes.iter().any(Option::is_some);
    let share = if has_eyes { cue.head_share } else { 1. };
    if head > 1e-6 {
        if let Some((axis, angle)) = aim(pose, h) {
            let total = (angle * share).min(cue.max_head.to_radians()) * head.min(1.);
            match bones.neck {
                Some(n) => {
                    pose.turn(n, Quat::from_axis_angle(axis, total * 0.35));
                    if let Some((axis, left)) = aim(pose, h) {
                        pose.turn(h, Quat::from_axis_angle(axis, (total * 0.65).min(left)));
                    }
                }
                None => pose.turn(h, Quat::from_axis_angle(axis, total)),
            }
        }
    }
    if eyes > 1e-6 {
        for &e in bones.eyes.iter().flatten() {
            if let Some((axis, angle)) = aim(pose, e) {
                let turn = angle.min(cue.max_eye.to_radians()) * eyes.min(1.);
                pose.turn(e, Quat::from_axis_angle(axis, turn));
            }
        }
    }
}

fn euler(v: Vec3) -> Quat {
    Quat::from_euler(EulerRot::YXZ, v.y, v.x, v.z)
}

/// What the presence layer of one actor can drive on its rig.
#[derive(Debug, Clone, PartialEq)]
pub struct PresenceCoverage {
    pub target: String,
    pub rig: String,
    /// Real eye joints lead the looks; without them the head turns alone.
    pub eyes: bool,
    pub head: bool,
    pub neck: bool,
    /// Torso joints found among pelvis, spine and chest.
    pub torso: Vec<&'static str>,
    /// `joints`, `upper_arm_fallback` or `none`.
    pub shoulders: &'static str,
    /// Feet held in place by IK (0 to 2).
    pub feet: usize,
    pub notes: Vec<String>,
}

/// Coverage of every presence layer of the scene's cinematic track.
pub fn coverage(doc: &SceneDocument) -> Result<Vec<PresenceCoverage>, String> {
    let Some(track) = &doc.cinematic_track else {
        return Ok(vec![]);
    };
    let world = LuroWorld::from_scene(doc);
    let mut out = Vec::new();
    for layer in &track.presence {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == layer.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Presence actor {} requires a skinned mesh", layer.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        let b = rig.presence_bones();
        let torso = [("pelvis", b.pelvis), ("spine", b.spine), ("chest", b.chest)]
            .into_iter()
            .filter_map(|(n, i)| i.map(|_| n))
            .collect();
        let shoulders = if b.shoulders.iter().all(Option::is_some) {
            "joints"
        } else if b.upper_arms.iter().all(Option::is_some) {
            "upper_arm_fallback"
        } else {
            "none"
        };
        let eyes = b.eyes.iter().any(Option::is_some);
        let mut notes = Vec::new();
        if !eyes && !layer.looks.is_empty() {
            notes.push(
                "no eye joints: looks turn neck and head only (head_share 1), still after lead"
                    .into(),
            );
        }
        if shoulders == "upper_arm_fallback" {
            notes.push("no shoulder joints: shoulder lift moves the upper arms".into());
        }
        if b.legs.iter().any(Option::is_none) {
            notes.push("a leg chain is missing: that foot is not held by IK".into());
        }
        out.push(PresenceCoverage {
            target: layer.target.clone(),
            rig: rig.name.clone(),
            eyes,
            head: b.head.is_some(),
            neck: b.neck.is_some(),
            torso,
            shoulders,
            feet: b.legs.iter().flatten().count(),
            notes,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use glam::Mat4;
    use luro_core::acting::{Anchor, GazeKey, Viseme, VisemeKey};
    use luro_core::presence::{Breath, Emotion, EmotionBeat, MicroMotion, WeightShift};
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, PlayerMotion, SceneMode,
    };

    const URI: &str = "builtin://mara";

    fn mara() -> SkinnedAsset {
        SkinnedAsset::load_character(URI).unwrap()
    }

    fn acting() -> ActingTrack {
        ActingTrack {
            target: "Clerk".into(),
            ..Default::default()
        }
    }

    fn film(p: Option<PresenceTrack>, acting: ActingTrack) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = [0., 8.]
            .map(|time| CinematicKeyframe {
                time,
                camera_pos: [0., 1.6, 2.5],
                camera_target: [0., 1.3, 0.],
                fov_degrees: 35.,
                weather: None,
                subtitle: String::new(),
            })
            .to_vec();
        t.cuts.clear();
        t.effects.clear();
        t.score = Default::default();
        t.actors = vec![ActorTrack {
            target: "Clerk".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0., 0.85, 0.],
                yaw: 0.,
                clip: String::new(),
                speed: 1.,
                ease: false,
            }],
        }];
        t.acting = vec![acting];
        t.presence = p.into_iter().collect();
        t
    }

    fn living() -> PresenceTrack {
        PresenceTrack {
            target: "Clerk".into(),
            seed: 3,
            intensity: 1.,
            start: 0.5,
            end: Some(7.),
            fade: 0.5,
            breathing: Some(Breath {
                rate: 15.,
                depth: 1.,
                asymmetry: 0.4,
            }),
            weight_shift: Some(WeightShift {
                period: 6.,
                amount: 0.8,
            }),
            micro: Some(MicroMotion { amount: 0.5 }),
            beats: vec![],
            looks: vec![],
        }
    }

    fn quiet() -> PresenceTrack {
        PresenceTrack {
            breathing: None,
            weight_shift: None,
            micro: None,
            ..living()
        }
    }

    fn beat(emotion: Emotion) -> EmotionBeat {
        EmotionBeat {
            emotion,
            start: 1.5,
            attack: 0.3,
            hold: 3.,
            release: 0.5,
            intensity: 1.,
            face: true,
            body: true,
        }
    }

    /// Drawn skinning pose, morphs and model matrix through the shared body pose.
    fn frame(rig: &SkinnedAsset, track: &CinematicTrack, t: f32) -> (Vec<Mat4>, FaceMorphs, Mat4) {
        let world = LuroWorld::new("Presence", SceneMode::D3);
        let sample = track.actors[0]
            .sample_with_crossfade(t, Vec3::ONE, 0.1)
            .unwrap();
        let locate = |_: &str, _: f32| -> Option<Mat4> { None };
        let ctx = ActingContext {
            model: sample.model,
            locate: &locate,
            world: &world,
        };
        let (pose, morphs) = body_pose(
            rig,
            URI,
            &mut MotionClips::new(),
            PlayerMotion::default(),
            Some(&sample),
            ("Clerk", t, Some(track)),
            Some(&ctx),
            None,
        );
        (pose, morphs, sample.model)
    }

    fn index(rig: &SkinnedAsset, name: &str) -> usize {
        rig.bones
            .iter()
            .position(|b| b.name == name)
            .unwrap_or_else(|| panic!("no bone {name}"))
    }

    fn bind(rig: &SkinnedAsset, i: usize) -> Vec3 {
        rig.bones[i]
            .inverse_bind_matrix
            .inverse()
            .transform_point3(Vec3::ZERO)
    }

    /// World position of a joint in a drawn pose.
    fn joint(rig: &SkinnedAsset, pose: &[Mat4], model: Mat4, name: &str) -> Vec3 {
        let i = index(rig, name);
        model.transform_point3(pose[i].transform_point3(bind(rig, i)))
    }

    /// World direction a bone faces in a drawn pose: a bind point 0.2 m in front of its
    /// joint (rigs face +Z), skinned by that bone.
    fn facing(rig: &SkinnedAsset, pose: &[Mat4], model: Mat4, name: &str) -> Vec3 {
        let i = index(rig, name);
        let front = model.transform_point3(pose[i].transform_point3(bind(rig, i) + Vec3::Z * 0.2));
        (front - joint(rig, pose, model, name)).normalize()
    }

    fn max_diff(a: &Mat4, b: &Mat4) -> f32 {
        (*a - *b)
            .to_cols_array()
            .iter()
            .fold(0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn breathing_and_weight_shift_move_drawn_bones_while_root_and_feet_stay() {
        let rig = mara();
        let (plain, live) = (film(None, acting()), film(Some(living()), acting()));
        let mut neck = Vec::new();
        let mut hips = 0f32;
        let mut shoulders = 0f32;
        for i in 0..24 {
            let t = 1. + i as f32 * 0.25;
            let (a, _, ma) = frame(&rig, &plain, t);
            let (b, _, mb) = frame(&rig, &live, t);
            assert_eq!(ma, mb, "the actor root never moves");
            for foot in ["Foot.L", "Foot.R"] {
                let d = (joint(&rig, &a, ma, foot) - joint(&rig, &b, mb, foot)).length();
                assert!(d < 0.002, "{foot} slides {d} m at {t}");
            }
            neck.push(joint(&rig, &b, mb, "Neck") - joint(&rig, &a, ma, "Neck"));
            hips = hips.max(
                (joint(&rig, &b, mb, "Hips") - joint(&rig, &a, ma, "Hips"))
                    .x
                    .abs(),
            );
            let lift = |n: &str| joint(&rig, &b, mb, n).y - joint(&rig, &a, ma, n).y;
            shoulders = shoulders.max((lift("UpperArm.L") - lift("UpperArm.R")).abs());
        }
        let largest = neck.iter().map(|v| v.length()).fold(0f32, f32::max);
        assert!(
            largest > 0.003,
            "chest and spine visibly move the neck: {largest}"
        );
        let spread = neck
            .iter()
            .flat_map(|a| neck.iter().map(move |b| (*a - *b).length()))
            .fold(0f32, f32::max);
        assert!(spread > 0.002, "motion changes over time: {spread}");
        assert!(hips > 0.002, "weight transfer shifts the pelvis: {hips}");
        assert!(shoulders > 0.0005, "uneven shoulders: {shoulders}");
    }

    #[test]
    fn identity_outside_the_window_and_seek_stable_replay() {
        let rig = mara();
        let mut layer = living();
        layer.beats.push(beat(Emotion::Fear));
        let (plain, live) = (film(None, acting()), film(Some(layer), acting()));
        for t in [0., 0.3, 7., 7.6] {
            let (a, ma, _) = frame(&rig, &plain, t);
            let (b, mb, _) = frame(&rig, &live, t);
            assert!(a == b && ma == mb, "identity at {t}");
        }
        let (first, _, _) = frame(&rig, &live, 3.3);
        assert!(first != frame(&rig, &plain, 3.3).0);
        let _ = frame(&rig, &live, 6.2);
        let _ = frame(&rig, &live, 0.9);
        assert!(
            frame(&rig, &live, 3.3).0 == first,
            "seeking replays bit for bit"
        );
        // No discontinuity: neighbouring frames stay close at the fade edges and beat ramps.
        for t in [0.5, 0.75, 1.5, 1.65, 4.8, 6.5, 6.9] {
            let (a, _, m) = frame(&rig, &live, t);
            let (b, _, _) = frame(&rig, &live, t + 1. / 120.);
            let d = (joint(&rig, &a, m, "Head") - joint(&rig, &b, m, "Head")).length();
            assert!(d < 0.004, "head jumps {d} m at {t}");
        }
    }

    #[test]
    fn beats_draw_distinct_faces_and_bodies_while_lips_and_blinks_hold() {
        let rig = mara();
        let mut speech = acting();
        speech.visemes = vec![
            VisemeKey {
                time: 0.,
                viseme: Viseme::A,
                weight: 1.,
            },
            VisemeKey {
                time: 2.5,
                viseme: Viseme::Mbp,
                weight: 1.,
            },
            VisemeKey {
                time: 3.5,
                viseme: Viseme::O,
                weight: 1.,
            },
        ];
        speech.blinks = vec![3.];
        let plain = film(None, speech.clone());
        let with = |e: Emotion| {
            let mut p = quiet();
            p.beats = vec![beat(e)];
            film(Some(p), speech.clone())
        };
        let (mouth, brow, eye) = (
            index(&rig, "Mouth"),
            index(&rig, "Brow.L"),
            index(&rig, "Eye.L"),
        );
        let fear = with(Emotion::Fear);
        let anger = with(Emotion::Anger);
        for t in [2.2, 2.6, 3.8] {
            let (a, am, _) = frame(&rig, &plain, t);
            let (f, fm, _) = frame(&rig, &fear, t);
            let (g, _, _) = frame(&rig, &anger, t);
            // Mouth relative to the head: the body may lean, the lips may not change shape.
            let head = index(&rig, "Head");
            let lips = |p: &[Mat4]| p[head].inverse() * p[mouth];
            assert!(
                max_diff(&lips(&a), &lips(&f)) < 1e-4,
                "lip sync kept at {t}"
            );
            assert!((am.jaw - fm.jaw).abs() < 1e-6);
            let brows = |p: &[Mat4]| p[head].inverse() * p[brow];
            assert!(
                max_diff(&brows(&a), &brows(&f)) > 1e-3,
                "fear moves the brows at {t}"
            );
            assert!(
                max_diff(&brows(&f), &brows(&g)) > 1e-3,
                "fear and anger differ at {t}"
            );
        }
        let (blink, morphs, _) = frame(&rig, &fear, 3.);
        assert!(
            blink[eye].y_axis.length() < 0.2 && morphs.blink == 1.,
            "blink kept"
        );
        let neck = |track: &CinematicTrack| {
            let (p, _, m) = frame(&rig, track, 3.2);
            joint(&rig, &p, m, "Neck")
        };
        let head = |track: &CinematicTrack| {
            let (p, _, m) = frame(&rig, track, 3.2);
            joint(&rig, &p, m, "Head")
        };
        let base = neck(&plain);
        assert!(neck(&fear).z < base.z - 0.003, "fear withdraws");
        assert!(neck(&anger).z > base.z + 0.003, "anger leans in");
        assert!(
            head(&with(Emotion::Sadness)).y < head(&plain).y - 0.005,
            "sadness slumps"
        );
        let nervous = frame(&rig, &with(Emotion::Nervous), 3.2);
        let p = frame(&rig, &plain, 3.2);
        let lift = |n: &str| joint(&rig, &nervous.0, nervous.2, n).y - joint(&rig, &p.0, p.2, n).y;
        assert!(
            lift("UpperArm.L") > lift("UpperArm.R") + 0.002,
            "nervous asymmetry"
        );
        let surprise = with(Emotion::Surprise);
        let back = |t: f32| {
            let (s, _, m) = frame(&rig, &surprise, t);
            let (q, _, _) = frame(&rig, &plain, t);
            joint(&rig, &s, m, "Neck").z - joint(&rig, &q, m, "Neck").z
        };
        assert!(
            back(1.8) < back(3.) - 0.003 && back(3.) < 0.,
            "recoil then settle"
        );
    }

    fn look(target: Vec3) -> LookCue {
        LookCue {
            start: 1.,
            end: 4.,
            target: Anchor {
                position: target.to_array(),
                relative_to: None,
            },
            weight: 1.,
            eye_time: 0.1,
            lead: 0.3,
            head_time: 0.5,
            head_share: 0.75,
            max_eye: 25.,
            max_head: 60.,
        }
    }

    fn angle(a: Vec3, b: Vec3) -> f32 {
        a.angle_between(b).to_degrees()
    }

    #[test]
    fn eyes_lead_then_head_follows_within_limits_with_fallback_and_gaze_priority() {
        let rig = mara();
        let plain = film(None, acting());
        let (p0, _, m) = frame(&rig, &plain, 1.);
        let target = joint(&rig, &p0, m, "Head") + Vec3::new(0.8, 0.05, 0.8);
        let mut layer = quiet();
        layer.looks = vec![look(target)];
        let live = film(Some(layer.clone()), acting());
        let to = |pose: &[Mat4], bone: &str| target - joint(&rig, pose, m, bone);
        // Eyes on the way before the head has started.
        let (a, _, _) = frame(&rig, &plain, 1.15);
        let (b, _, _) = frame(&rig, &live, 1.15);
        let eye_gain = angle(facing(&rig, &a, m, "Eye.L"), to(&a, "Eye.L"))
            - angle(facing(&rig, &b, m, "Eye.L"), to(&b, "Eye.L"));
        assert!(eye_gain > 5., "eyes lead: {eye_gain}");
        assert!(
            angle(facing(&rig, &a, m, "Head"), facing(&rig, &b, m, "Head")) < 0.2,
            "head waits"
        );
        // Head follows within its limit.
        let (a, _, _) = frame(&rig, &plain, 2.5);
        let (b, _, _) = frame(&rig, &live, 2.5);
        let head_gain = angle(facing(&rig, &a, m, "Head"), to(&a, "Head"))
            - angle(facing(&rig, &b, m, "Head"), to(&b, "Head"));
        assert!(head_gain > 20., "head follows: {head_gain}");
        assert!(angle(facing(&rig, &a, m, "Head"), facing(&rig, &b, m, "Head")) <= 60.5);
        let eye_in_head = angle(facing(&rig, &b, m, "Head"), facing(&rig, &b, m, "Eye.L"));
        assert!(eye_in_head <= 25.5 + 1., "eye limit: {eye_in_head}");
        // A rig without eye joints: nothing moves early, then the head takes the whole turn.
        let mut blind = mara();
        for b in &mut blind.bones {
            if b.name.starts_with("Eye.") {
                b.name = b.name.replace("Eye.", "EyeSocket.");
            }
        }
        assert_eq!(blind.presence_bones().eyes, [None, None]);
        blind.check_presence(&layer).unwrap();
        assert!(
            frame(&blind, &live, 1.15).0 == frame(&blind, &plain, 1.15).0,
            "fallback keeps the lead"
        );
        let (c, _, _) = frame(&blind, &live, 2.5);
        let blind_left = angle(facing(&blind, &c, m, "Head"), to(&c, "Head"));
        let eyed_left = angle(facing(&rig, &b, m, "Head"), to(&b, "Head"));
        assert!(
            blind_left < eyed_left - 3.,
            "head covers the eyes' share: {blind_left} {eyed_left}"
        );
        // Authored acting gaze at full weight keeps priority over the look.
        let mut gazing = acting();
        gazing.gaze = vec![GazeKey {
            time: 0.,
            target: Anchor {
                position: [-1., 1.4, 1.],
                relative_to: None,
            },
            weight: 1.,
        }];
        let g0 = frame(&rig, &film(None, gazing.clone()), 2.5).0;
        let g1 = frame(&rig, &film(Some(layer), gazing), 2.5).0;
        assert!(g0 == g1, "acting gaze wins");
    }

    /// Attachments and the pose, motion-quality and preflight audits read
    /// `attach::drawn_pose`; it must be exactly the pose the renderer draws.
    #[test]
    fn audit_and_attachment_pose_is_the_drawn_presence_pose() {
        let mut doc = SceneDocument::new("Presence", SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Clerk");
        e.mesh = Some(luro_core::MeshComponent::primitive(URI, [1.; 4]));
        doc.entities.push(e);
        let mut layer = living();
        layer.beats.push(beat(Emotion::Surprise));
        doc.cinematic_track = Some(film(Some(layer), acting()));
        let world = LuroWorld::from_scene(&doc);
        let (mut cache, mut clips) = (crate::attach::RigCache::new(), MotionClips::new());
        let rig = mara();
        let track = doc.cinematic_track.clone().unwrap();
        for t in [1.2, 1.8, 3.7] {
            let (_, model, pose) =
                crate::attach::drawn_pose(&world, t, &mut cache, &mut clips, "Clerk").unwrap();
            let (drawn, _, m) = frame(&rig, &track, t);
            assert_eq!(model, m);
            assert!(pose == drawn, "audit pose equals drawn pose at {t}");
            assert!(drawn != frame(&rig, &film(None, acting()), t).0);
        }
    }

    /// A scene whose clerk is an imported project GLB (not a bundled `builtin://` actor)
    /// directed by a single key with no clip, next to a static prop.
    fn imported(layer: Option<PresenceTrack>) -> SceneDocument {
        let root =
            std::env::temp_dir().join(format!("luro_presence_glb_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("assets/models")).unwrap();
        let bytes = crate::library::get(URI).unwrap().bytes;
        std::fs::write(root.join("assets/models/clerk.glb"), bytes).unwrap();
        let mut doc = SceneDocument::new("Lobby", SceneMode::D3);
        doc.asset_root = Some(root);
        let mut clerk = luro_core::EntityBlueprint::new("Clerk");
        clerk.mesh = Some(luro_core::MeshComponent::primitive(
            "assets/models/clerk.glb",
            [1.; 4],
        ));
        doc.entities.push(clerk);
        let mut desk = luro_core::EntityBlueprint::new("Desk");
        desk.mesh = Some(luro_core::MeshComponent::primitive("builtin://cube", [1.; 4]));
        doc.entities.push(desk);
        doc.cinematic_track = Some(film(layer, acting()));
        doc
    }

    fn startled() -> PresenceTrack {
        let mut layer = living();
        layer.beats.push(beat(Emotion::Surprise));
        layer
    }

    /// Cinema 30-35 regression: presence on an imported skinned GLB with no clip used to be
    /// drawn as a static mesh. It must be drawn (and audited) with the presence pose, while
    /// the same GLB without presence keeps its legacy static draw.
    #[test]
    fn imported_glb_presence_without_clip_is_drawn_with_the_presence_pose() {
        let rig = mara();
        let doc = imported(Some(startled()));
        let world = LuroWorld::from_scene(&doc);
        let track = doc.cinematic_track.clone().unwrap();
        let (mut cache, mut clips) = (crate::attach::RigCache::new(), MotionClips::new());
        for t in [0., 1.8, 3.7] {
            let (uri, model, pose) =
                crate::attach::drawn_pose(&world, t, &mut cache, &mut clips, "Clerk")
                    .expect("an imported GLB with presence is posed, not static");
            assert!(uri.ends_with("assets/models/clerk.glb"), "{uri}");
            let (drawn, _, m) = frame(&rig, &track, t);
            assert_eq!(model, m);
            assert!(pose == drawn, "drawn pose is the presence pose at {t}");
        }
        let plain = LuroWorld::from_scene(&imported(None));
        for t in [0., 1.8] {
            assert!(
                crate::attach::drawn_pose(&plain, t, &mut cache, &mut clips, "Clerk").is_none(),
                "without presence the imported GLB stays static at {t}"
            );
        }
        assert!(crate::attach::drawn_pose(&world, 1.8, &mut cache, &mut clips, "Desk").is_none());
    }

    /// The same regression through the real offscreen renderer: the exported frame of the
    /// presence scene must differ from the base scene. Skipped when no GPU adapter exists.
    #[test]
    fn imported_glb_presence_changes_rendered_pixels() {
        let cam = crate::ViewportCamera {
            position: Vec3::new(0., 1.45, 1.7),
            target: Vec3::new(0., 1.2, 0.),
            fov_degrees: 40.,
            ..Default::default()
        };
        let render = |doc: &SceneDocument| {
            let world = LuroWorld::from_scene(doc);
            crate::wgpu_renderer::render_frames(
                &world,
                None,
                &[(&cam, world.post_process)],
                &[],
                160,
                120,
                &[1.8],
                None,
            )
        };
        let (Ok(base), Ok(live)) = (render(&imported(None)), render(&imported(Some(startled()))))
        else {
            return;
        };
        assert!(base != live, "presence must change the exported frame");
    }

    #[test]
    fn checks_and_coverage_report_rig_support() {
        let hero = SkinnedAsset::procedural_rigged_hero();
        assert!(hero.check_presence(&living()).unwrap_err().contains("Hips"));
        let mut faces = quiet();
        faces.beats = vec![EmotionBeat {
            body: false,
            ..beat(Emotion::Fear)
        }];
        assert!(hero.check_presence(&faces).unwrap_err().contains("Mouth"));
        faces.beats[0].face = false;
        hero.check_presence(&faces).unwrap();
        let rig = mara();
        rig.check_presence(&living()).unwrap();
        let b = rig.presence_bones();
        assert!(b.eyes.iter().all(Option::is_some) && b.legs.iter().all(Option::is_some));
        let mut doc = SceneDocument::new("Presence", SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("Clerk");
        e.mesh = Some(luro_core::MeshComponent::primitive(URI, [1.; 4]));
        doc.entities.push(e);
        doc.cinematic_track = Some(film(Some(living()), acting()));
        let c = coverage(&doc).unwrap();
        assert_eq!(c.len(), 1);
        assert!(c[0].eyes && c[0].head && c[0].feet == 2, "{c:?}");
        crate::movie::validate(&doc).unwrap();
        doc.cinematic_track.as_mut().unwrap().presence[0].intensity = 9.;
        assert!(crate::movie::validate(&doc).is_err());
    }
}
