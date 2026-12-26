//! Visible ink of pen grips (see `luro_core::ink`), in world space on the paper.
//!
//! For every arm whose pen keys carry `ink`, the final drawn pen tip is sampled at a fixed
//! rate between the first and the last inked key. The tip comes from the same body pose the
//! renderer draws and attachments follow ([`crate::attach::drawn_pose`]) and the same solved
//! tripod pen frame as `pen_socket`, so the ink lies under the drawn pen. Samples where the
//! tip touches the paper become strokes; they are computed once per scene state and memoised
//! per thread, then cut at the timeline time of each frame and drawn as a thin flat ribbon
//! through the ordinary mesh path. There is no screen-space overlay. Nothing is computed or
//! drawn for scenes without ink or without a cinematic cursor.
use crate::attach::{drawn_pose, MotionClips, RigCache};
use crate::mesh::{MeshData, Vertex3D};
use luro_core::acting::Limb;
use luro_core::ink::{self, InkPlan, InkPoint};
use luro_core::{GlobalTransform, LuroWorld, MeshComponent, Name};
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// Strokes written by one arm of one actor over the whole take.
#[derive(Debug, Clone, PartialEq)]
pub struct ActorInk {
    pub actor: String,
    pub plan: InkPlan,
    pub strokes: Vec<Vec<InkPoint>>,
}

/// Whether any acting track of the scene carries pen ink.
pub fn has_ink(world: &LuroWorld) -> bool {
    world
        .cinematic_track
        .as_ref()
        .is_some_and(|t| t.acting.iter().any(|a| !ink::plans(a).is_empty()))
}

/// World position of the drawn pen tip of `actor`'s `limb` at `time`, when that arm holds a
/// pen grip at that time.
pub fn tip(
    world: &LuroWorld,
    actor: &str,
    limb: Limb,
    time: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
) -> Option<[f32; 3]> {
    let track = world.cinematic_track.as_ref()?;
    let pen = track.acting_for(actor)?.reach(limb, time)?.grasp?.pen?;
    let (uri, model, pose) = drawn_pose(world, time, cache, clips, actor)?;
    let rig = cache.get(&uri)?.as_ref().ok()?;
    let h = crate::pen::cached(rig, limb.is_left(), pen.radius, pen.tip)?;
    let m = model * *pose.get(h.hand)? * h.pen_bind;
    Some(m.w_axis.truncate().to_array())
}

/// Every stroke of the scene, sampled from the drawn tip (not memoised).
pub fn compute(world: &LuroWorld, cache: &mut RigCache, clips: &mut MotionClips) -> Vec<ActorInk> {
    let Some(track) = world.cinematic_track.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for acting in &track.acting {
        for plan in ink::plans(acting) {
            let samples: Vec<(f32, [f32; 3], bool)> = ink::sample_times(plan.start, plan.end)
                .into_iter()
                .filter_map(|t| {
                    let on = ink::inking(acting, plan.limb, t);
                    let p = tip(world, &acting.target, plan.limb, t, cache, clips)?;
                    Some((t, p, on))
                })
                .collect();
            out.push(ActorInk {
                actor: acting.target.clone(),
                plan,
                strokes: ink::deposit(&plan.ink, plan.normal, &samples),
            });
        }
    }
    out
}

fn signature(world: &LuroWorld) -> Option<u64> {
    let track = world.cinematic_track.as_ref()?;
    let mut h = DefaultHasher::new();
    format!("{track:?}").hash(&mut h);
    world.scene_name.hash(&mut h);
    let mut query = world
        .ecs
        .query::<(&Name, &GlobalTransform, &MeshComponent)>();
    for (_, (n, g, m)) in query.iter() {
        if track.acting_for(&n.0).is_some() {
            format!("{}{:?}{}", n.0, g.0, crate::model_uri(world, &m.mesh_uri)).hash(&mut h);
        }
    }
    Some(h.finish())
}

thread_local! {
    static STROKES: RefCell<HashMap<u64, Rc<Vec<ActorInk>>>> = RefCell::new(HashMap::new());
}

/// [`compute`], memoised per thread by the track, scene name and acting actors' transforms
/// and meshes. Empty without ink.
pub fn strokes(
    world: &LuroWorld,
    cache: &mut RigCache,
    clips: &mut MotionClips,
) -> Rc<Vec<ActorInk>> {
    if !has_ink(world) {
        return Rc::new(Vec::new());
    }
    let Some(key) = signature(world) else {
        return Rc::new(Vec::new());
    };
    if let Some(s) = STROKES.with(|c| c.borrow().get(&key).cloned()) {
        return s;
    }
    let s = Rc::new(compute(world, cache, clips));
    STROKES.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 16 {
            c.clear();
        }
        c.insert(key, s.clone());
    });
    s
}

/// Polylines written by timeline time `t`, per actor arm.
pub fn written(
    world: &LuroWorld,
    t: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
) -> Vec<(String, InkPlan, Vec<Vec<[f32; 3]>>)> {
    strokes(world, cache, clips)
        .iter()
        .map(|a| (a.actor.clone(), a.plan, ink::visible(&a.strokes, t)))
        .filter(|(.., l)| !l.is_empty())
        .collect()
}

/// Ribbon meshes in world space for the ink written by `t`: `(mesh uri, mesh, colour)`.
pub fn meshes(
    world: &LuroWorld,
    t: f32,
    cache: &mut RigCache,
    clips: &mut MotionClips,
) -> Vec<(String, MeshData, [f32; 4])> {
    written(world, t, cache, clips)
        .into_iter()
        .filter_map(|(actor, plan, lines)| {
            let (pos, indices) = ink::ribbon(&plan.ink, plan.normal, &lines);
            if indices.is_empty() {
                return None;
            }
            let side = if plan.limb.is_left() { "left" } else { "right" };
            let vertices = pos
                .into_iter()
                .map(|position| Vertex3D {
                    position,
                    normal: plan.normal,
                    uv: [0., 0.],
                    color: [1.; 4],
                })
                .collect();
            Some((
                format!("runtime://ink/{actor}/{side}"),
                MeshData { vertices, indices },
                plan.ink.color,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::evaluate;
    use luro_core::acting::{ActingTrack, Anchor, Grasp, ReachKey};
    use luro_core::ink::{PenInk, INK_CONTACT, INK_LIFT, MAX_INK_SAMPLES};
    use luro_core::pen::{PenGrip, PEN_RADIUS, PEN_TIP};
    use luro_core::{
        ActorKey, ActorTrack, BoneAttachment, CinematicTrack, EntityBlueprint, MeshComponent,
        SceneDocument, SceneMode,
    };

    const PAPER: f32 = 1.05;
    const ROOT: [f32; 3] = [0., 0.85, 0.];

    /// Approach, a first stroke, a 2.5 cm lift, a second stroke, a final lift and release.
    fn path() -> Vec<(f32, [f32; 3], bool)> {
        vec![
            (0.0, [-0.14, PAPER + 0.04, 0.30], false),
            (0.6, [-0.14, PAPER + 0.04, 0.30], true),
            (1.0, [-0.14, PAPER, 0.30], true),
            (1.4, [-0.10, PAPER, 0.32], true),
            (1.6, [-0.09, PAPER + 0.025, 0.30], true),
            (1.8, [-0.08, PAPER, 0.27], true),
            (2.2, [-0.04, PAPER, 0.32], true),
            (2.6, [-0.04, PAPER + 0.05, 0.32], true),
            (3.2, [-0.04, PAPER + 0.05, 0.32], false),
        ]
    }

    fn scene(with_ink: bool) -> SceneDocument {
        let mut doc = SceneDocument::new("Desk", SceneMode::D3);
        let mut actor = EntityBlueprint::new("Mara");
        actor.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        let mut pen = EntityBlueprint::new("Mara.pen");
        pen.mesh = Some(MeshComponent::primitive("builtin://lantern", [1.; 4]));
        doc.entities.extend([actor, pen]);
        let rig = crate::SkinnedAsset::load_character("builtin://mara").unwrap();
        let (offset, rotation_degrees) =
            crate::pen::pen_socket_attachment(&rig, "Hand.R", PEN_RADIUS, PEN_TIP).unwrap();
        doc.attachments.push(BoneAttachment {
            entity: "Mara.pen".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset,
            rotation_degrees,
            scale: 1.,
        });
        let ink = with_ink.then_some(PenInk {
            point: [-0.08, PAPER, 0.3],
            width: 0.0009,
            color: [0.03, 0.04, 0.2, 1.],
            contact: INK_CONTACT,
        });
        let pole = Anchor {
            position: [-0.45, 1.0, -0.15],
            relative_to: None,
        };
        let reach = path()
            .into_iter()
            .map(|(time, p, held)| ReachKey {
                time,
                limb: Limb::RightArm,
                target: Anchor {
                    position: p,
                    relative_to: None,
                },
                weight: if held { 1. } else { 0. },
                pole: Some(pole.clone()),
                grip: 0.,
                plant: false,
                grasp: held.then_some(Grasp {
                    pen: Some(PenGrip {
                        ink,
                        ..PenGrip::default()
                    }),
                    ..Grasp::default()
                }),
            })
            .collect();
        let mut track = CinematicTrack::preset_boss_reveal();
        track.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: [0., 4.]
                .map(|time| ActorKey {
                    time,
                    position: ROOT,
                    yaw: 0.,
                    clip: "Idle".into(),
                    speed: 1.,
                    ease: false,
                })
                .to_vec(),
        }];
        track.acting = vec![ActingTrack {
            target: "Mara".into(),
            reach,
            ..Default::default()
        }];
        doc.cinematic_track = Some(track);
        doc
    }

    #[test]
    fn ink_follows_the_drawn_tip_only_in_contact_and_breaks_at_lifts() {
        let doc = scene(true);
        crate::movie::validate(&doc).unwrap();
        let world = LuroWorld::from_scene(&doc);
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        let all = compute(&world, &mut cache, &mut clips);
        assert_eq!(all.len(), 1);
        let a = &all[0];
        assert_eq!((a.actor.as_str(), a.plan.limb), ("Mara", Limb::RightArm));
        let spans: Vec<(f32, f32)> = a
            .strokes
            .iter()
            .map(|s| (s[0].time, s.last().unwrap().time))
            .collect();
        assert_eq!(a.strokes.len(), 2, "the lift splits the ink: {spans:?}");
        assert!(spans[0].0 > 0.85 && spans[0].1 < 1.55, "{spans:?}");
        assert!(spans[1].0 > 1.65 && spans[1].1 < 2.35, "{spans:?}");
        // Each ink point lies under the attached (drawn) pen tip at its time.
        let mut worst = 0f32;
        for p in a.strokes.iter().flatten() {
            let m = evaluate(&world, Some(p.time), 0., &mut cache)["Mara.pen"];
            let t = m.w_axis.truncate();
            let flat = ((t.x - p.position[0]).powi(2) + (t.z - p.position[2]).powi(2)).sqrt();
            worst = worst.max(flat);
            assert!(
                (t.y - PAPER).abs() <= INK_CONTACT + 1e-5,
                "ink in the air at {}",
                p.time
            );
            assert!((p.position[1] - PAPER).abs() < 1e-5);
        }
        assert!(worst < 1e-4, "ink {:.3} mm from the drawn tip", worst * 1e3);
        let length: f32 = a
            .strokes
            .iter()
            .flat_map(|s| s.windows(2))
            .map(|w| {
                let d = [0, 1, 2].map(|i| w[1].position[i] - w[0].position[i]);
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            })
            .sum();
        assert!(length > 0.1, "strokes cover the written path: {length}");
    }

    #[test]
    fn written_ink_is_seekable_and_drawn_as_bounded_ribbons() {
        let world = LuroWorld::from_scene(&scene(true));
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        assert!(
            written(&world, 0.5, &mut cache, &mut clips).is_empty(),
            "before contact"
        );
        let late = written(&world, 3.0, &mut cache, &mut clips);
        let mid = written(&world, 1.9, &mut cache, &mut clips);
        assert_eq!(
            mid,
            written(&world, 1.9, &mut cache, &mut clips),
            "seek-stable"
        );
        let fresh = LuroWorld::from_scene(&scene(true));
        assert_eq!(
            mid,
            written(&fresh, 1.9, &mut RigCache::new(), &mut MotionClips::new()),
            "independent of what was evaluated before"
        );
        assert_eq!(mid[0].2.len(), 2, "second stroke under way at 1.9 s");
        assert_eq!(late[0].2.len(), 2);
        let during = written(&world, 1.2, &mut cache, &mut clips);
        let end = *during[0].2[0].last().unwrap();
        let t = tip(&world, "Mara", Limb::RightArm, 1.2, &mut cache, &mut clips).unwrap();
        assert!(
            ((t[0] - end[0]).powi(2) + (t[2] - end[2]).powi(2)).sqrt() < 0.0015,
            "the line ends under the tip while writing"
        );
        let m = meshes(&world, 3.0, &mut cache, &mut clips);
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].0, "runtime://ink/Mara/right");
        assert!(m[0].1.vertices.len() <= 2 * MAX_INK_SAMPLES);
        assert!(m[0]
            .1
            .vertices
            .iter()
            .all(|v| (v.position[1] - PAPER - INK_LIFT).abs() < 1e-5));
        assert!(meshes(&world, 0.5, &mut cache, &mut clips).is_empty());
    }

    #[test]
    fn storyboard_frames_show_ink_only_after_contact_and_are_seek_stable() {
        // Pen prop matching tools/cinema_pen.py: origin at the single tip vertex, a straight
        // +Y shaft to 0.14 m of radius 0.005 m and a point that tapers over the first
        // 0.014 m. It is written as a temporary project GLB so the ordinary asset path loads
        // and draws it; nothing is committed and the folder is removed afterwards.
        const PEN: &str = "assets/models/writing_pen.glb";
        const LENGTH: f32 = 0.14;
        const RADIUS: f32 = 0.005;
        fn pen_glb() -> Vec<u8> {
            const SIDES: u32 = 16;
            let profile: [(f32, f32); 8] = [
                (0., 0.0004),
                (0.006, RADIUS * 0.55),
                (0.012, RADIUS * 0.92),
                (0.014, RADIUS),
                (0.115, RADIUS),
                (0.117, RADIUS),
                (0.137, RADIUS),
                (LENGTH, RADIUS * 0.6),
            ];
            let (mut pos, mut nrm, mut idx) = (Vec::new(), Vec::new(), Vec::<u32>::new());
            for (h, r) in profile {
                for i in 0..SIDES {
                    let a = std::f32::consts::TAU * i as f32 / SIDES as f32;
                    pos.push([r * a.cos(), h, -r * a.sin()]);
                    nrm.push([a.cos(), 0., -a.sin()]);
                }
            }
            let rows = profile.len() as u32;
            for k in 0..rows - 1 {
                for i in 0..SIDES {
                    let j = (i + 1) % SIDES;
                    let (a, b) = (k * SIDES + i, k * SIDES + j);
                    let (c, d) = ((k + 1) * SIDES + j, (k + 1) * SIDES + i);
                    idx.extend([a, b, c, a, c, d]);
                }
            }
            let tip = pos.len() as u32;
            pos.push([0.; 3]);
            nrm.push([0., -1., 0.]);
            for i in 0..SIDES {
                idx.extend([tip, (i + 1) % SIDES, i]);
            }
            let (top, last) = (pos.len() as u32, (rows - 1) * SIDES);
            pos.push([0., LENGTH, 0.]);
            nrm.push([0., 1., 0.]);
            for i in 0..SIDES {
                idx.extend([top, last + i, last + (i + 1) % SIDES]);
            }
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &pos {
                for k in 0..3 {
                    (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
                }
            }
            let mut bin = Vec::new();
            for v in pos.iter().chain(&nrm) {
                for f in v {
                    bin.extend_from_slice(&f.to_le_bytes());
                }
            }
            for i in &idx {
                bin.extend_from_slice(&i.to_le_bytes());
            }
            let (n, ic) = (pos.len(), idx.len());
            let (pl, il, bl) = (n * 12, ic * 4, bin.len());
            let io = 2 * pl;
            let json = format!(
                r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"name":"WritingPen","mesh":0}}],"materials":[{{"pbrMetallicRoughness":{{"baseColorFactor":[0.04,0.05,0.09,1.0],"metallicFactor":0.1,"roughnessFactor":0.35}}}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"indices":2,"material":0}}]}}],"buffers":[{{"byteLength":{bl}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":{pl},"target":34962}},{{"buffer":0,"byteOffset":{pl},"byteLength":{pl},"target":34962}},{{"buffer":0,"byteOffset":{io},"byteLength":{il},"target":34963}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":{n},"type":"VEC3","min":{lo:?},"max":{hi:?}}},{{"bufferView":1,"componentType":5126,"count":{n},"type":"VEC3"}},{{"bufferView":2,"componentType":5125,"count":{ic},"type":"SCALAR"}}]}}"#
            );
            let mut json = json.into_bytes();
            while json.len() % 4 != 0 {
                json.push(b' ');
            }
            let total = 12 + 8 + json.len() + 8 + bin.len();
            let mut glb = Vec::with_capacity(total);
            glb.extend_from_slice(b"glTF");
            glb.extend_from_slice(&2u32.to_le_bytes());
            glb.extend_from_slice(&(total as u32).to_le_bytes());
            glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
            glb.extend_from_slice(b"JSON");
            glb.extend(json);
            glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
            glb.extend_from_slice(b"BIN\0");
            glb.extend(bin);
            glb
        }
        struct TempProject(std::path::PathBuf);
        impl Drop for TempProject {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let project = TempProject(
            std::env::temp_dir().join(format!("luro_ink_pen_{}", uuid::Uuid::new_v4())),
        );
        std::fs::create_dir_all(project.0.join("assets/models")).unwrap();
        std::fs::write(project.0.join(PEN), pen_glb()).unwrap();
        let close = |mut doc: SceneDocument| {
            doc.asset_root = Some(project.0.clone());
            let pen = doc.entities.iter_mut().find(|e| e.name == "Mara.pen").unwrap();
            pen.mesh = Some(MeshComponent::primitive(PEN, [1.; 4]));
            let track = doc.cinematic_track.as_mut().unwrap();
            track.keyframes = [0., 4.]
                .map(|time| luro_core::CinematicKeyframe {
                    time,
                    camera_pos: [-0.42, 1.36, 0.7],
                    camera_target: [-0.09, 1.07, 0.29],
                    fov_degrees: 30.,
                    weather: None,
                    subtitle: String::new(),
                })
                .to_vec();
            doc
        };
        let (plain, mut inked) = (close(scene(false)), close(scene(true)));
        // The prop is the pen above, resolved in the temporary project and loaded as a mesh
        // (no missing file or builtin fallback).
        let uri = crate::model_uri(&LuroWorld::from_scene(&inked), PEN);
        assert!(uri != PEN && std::path::Path::new(&uri).is_file(), "{uri}");
        let pen = crate::load_gltf_asset(&uri).expect("pen GLB loads").mesh;
        let ys = pen.vertices.iter().map(|v| v.position[1]);
        let (low, high) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        assert!(low.abs() < 1e-6 && (high - LENGTH).abs() < 1e-6, "{low} {high}");
        assert!(pen
            .vertices
            .iter()
            .all(|v| v.position[0].hypot(v.position[2]) <= RADIUS + 1e-6));
        let at_tip = |v: &&Vertex3D| v.position.iter().all(|c| c.abs() < 1e-9);
        assert_eq!(pen.vertices.iter().filter(at_tip).count(), 1, "single tip at origin");
        for k in &mut inked.cinematic_track.as_mut().unwrap().acting[0].reach {
            if let Some(i) = k.grasp.as_mut().and_then(|g| g.pen.as_mut()).and_then(|p| p.ink.as_mut()) {
                (i.width, i.color) = (0.003, [1., 0.85, 0.2, 1.]);
            }
        }
        use crate::movie::{storyboard_for, Framing, VideoFormat};
        let shots = |doc: &SceneDocument, times: &[f32]| {
            storyboard_for(doc, times, VideoFormat::Horizontal, Framing::Native).unwrap()
        };
        let before = shots(&plain, &[0.5, 3.0]);
        let after = shots(&inked, &[0.5, 3.0]);
        assert!(before[0] == after[0], "no ink before the tip touches the paper");
        assert!(before[1] != after[1], "written ink is visible");
        let seek = shots(&inked, &[3.0, 0.5]);
        assert!(seek[0] == after[1] && seek[1] == after[0], "seek-stable");
        // The pen is drawn (not hidden): leaving it undrawn changes a frame where it is in view.
        let mut bare = inked.clone();
        bare.entities.iter_mut().find(|e| e.name == "Mara.pen").unwrap().mesh = None;
        // At 3.0 s the arm is releasing and the pen is below the frame, so check while writing.
        assert!(
            shots(&bare, &[2.0])[0] != shots(&inked, &[2.0])[0],
            "the pen prop is visible"
        );
    }

    /// Same take and camera as the storyboard test above, but the stand-in pen prop (the
    /// full-size builtin lantern used by these fixtures) is left undrawn, so no prop stands
    /// between the camera and the paper. The grip and attachment are unchanged.
    #[test]
    fn storyboard_frames_draw_ink_in_pixels_when_no_prop_hides_the_paper() {
        let close = |mut doc: SceneDocument| {
            doc.entities[1].mesh = None;
            let track = doc.cinematic_track.as_mut().unwrap();
            track.keyframes = [0., 4.]
                .map(|time| luro_core::CinematicKeyframe {
                    time,
                    camera_pos: [-0.42, 1.36, 0.7],
                    camera_target: [-0.09, 1.07, 0.29],
                    fov_degrees: 30.,
                    weather: None,
                    subtitle: String::new(),
                })
                .to_vec();
            doc
        };
        let (plain, inked) = (close(scene(false)), close(scene(true)));
        use crate::movie::{storyboard_for, Framing, VideoFormat};
        let shots = |doc: &SceneDocument, times: &[f32]| {
            storyboard_for(doc, times, VideoFormat::Horizontal, Framing::Native).unwrap()
        };
        let before = shots(&plain, &[0.5, 3.0]);
        let after = shots(&inked, &[0.5, 3.0]);
        assert!(before[0] == after[0], "no ink before the tip touches the paper");
        assert!(before[1] != after[1], "written ink reaches the rendered pixels");
        let seek = shots(&inked, &[3.0, 0.5]);
        assert!(seek[0] == after[1] && seek[1] == after[0], "seek-stable");
    }

    #[test]
    fn scenes_without_ink_draw_nothing_and_ink_never_moves_the_body() {
        let plain = LuroWorld::from_scene(&scene(false));
        let inked = LuroWorld::from_scene(&scene(true));
        let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
        assert!(!has_ink(&plain) && has_ink(&inked));
        assert!(compute(&plain, &mut cache, &mut clips).is_empty());
        assert!(meshes(&plain, 2.0, &mut cache, &mut clips).is_empty());
        for t in [0.3, 1.2, 1.9, 2.8] {
            assert_eq!(
                evaluate(&plain, Some(t), 0., &mut cache)["Mara.pen"],
                evaluate(&inked, Some(t), 0., &mut cache)["Mara.pen"]
            );
        }
    }
}
