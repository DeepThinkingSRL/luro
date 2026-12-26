//! Optional additive facial layer (`luro_core::facial`) applied in the shared face pass.
//!
//! Layer emotions and microexpressions are mixed into the acting face weights, layer
//! blinks combine with acting blinks, eye darts turn the eyes after gaze, and speech
//! dynamics replace the acting mouth for imported visemes. Every output goes through the
//! same bones and morph channels as the acting face (Mouth, Eye, Brow bones and Blink,
//! Smile, JawOpen morphs), so rigs with few or no morphs still show the bone shapes.
use crate::acting::norm;
use crate::morph::FaceMorphs;
use crate::SkinnedAsset;
use glam::Mat4;
use luro_core::acting::ActingTrack;
use luro_core::facial::{mix, FacialTrack};

impl SkinnedAsset {
    /// Face pass with the layer of the same actor on top of its acting track.
    pub fn act_facial(
        &self,
        pose: &mut [Mat4],
        acting: &ActingTrack,
        layer: &FacialTrack,
        time: f32,
    ) -> FaceMorphs {
        let s = layer.sample(time);
        let face = mix(acting.face(time), s.face);
        let blink = acting.blink(time).max(s.blink);
        let (mouth, closure) = match layer.speech(&acting.visemes, time) {
            Some(speech) => (Some(speech.mouth), speech.closure),
            None => (acting.mouth(time), 0.),
        };
        self.act_face_with(pose, face, blink, mouth, closure, s.eye)
    }

    /// Fails when the layer needs face bones this rig does not have.
    pub fn check_facial(&self, layer: &FacialTrack) -> Result<(), String> {
        let has = |names: &[&str]| {
            self.bones
                .iter()
                .any(|b| names.contains(&norm(&b.name).as_str()))
        };
        let mouth = !layer.emotions.is_empty() || !layer.micro.is_empty() || layer.speech.is_some();
        if mouth && !has(&["mouth"]) {
            return Err(format!(
                "{} has no Mouth bone for the facial layer of {}",
                self.name, layer.target
            ));
        }
        let eyes = !layer.darts.is_empty() || !layer.blinks.is_empty();
        if eyes && !has(&["eye.l", "eye.r", "lefteye", "righteye"]) {
            return Err(format!(
                "{} has no Eye bones for the eye darts and blinks of {}",
                self.name, layer.target
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attach::{body_pose, ActingContext, MotionClips};
    use crate::morph;
    use glam::Vec3;
    use luro_core::acting::{Alignment, Expression};
    use luro_core::facial::{
        visemes_from_alignment_articulated, Articulation, BlinkCue, EmotionCue, EyeDart, MicroCue,
        SpeechDynamics,
    };
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, LuroWorld,
        MeshComponent, PlayerMotion, SceneDocument, SceneMode,
    };

    const RIGS: [&str; 2] = ["builtin://elias", "builtin://mara"];

    /// Synthetic character timing for tests only: "[pausa] Mamá, ven."
    fn line() -> Alignment {
        let e: [(&str, f32, f32); 14] = [
            ("[", 0.2, 0.25),
            ("pausa", 0.25, 0.5),
            ("]", 0.5, 0.55),
            (" ", 0.55, 0.8),
            ("M", 0.8, 0.88),
            ("a", 0.88, 1.02),
            ("m", 1.02, 1.1),
            ("á", 1.1, 1.3),
            (",", 1.3, 1.7),
            (" ", 1.7, 1.72),
            ("v", 1.72, 1.8),
            ("e", 1.8, 1.95),
            ("n", 1.95, 2.05),
            (".", 2.05, 2.2),
        ];
        Alignment {
            characters: e.iter().map(|x| x.0.to_string()).collect(),
            character_start_times_seconds: e.iter().map(|x| x.1).collect(),
            character_end_times_seconds: e.iter().map(|x| x.2).collect(),
        }
    }

    fn layer() -> FacialTrack {
        use Expression::*;
        FacialTrack {
            target: "Elias".into(),
            emotions: vec![
                EmotionCue {
                    expression: Sad,
                    start: 0.3,
                    end: 2.6,
                    weight: 0.5,
                    attack: 0.4,
                    release: 0.5,
                },
                EmotionCue {
                    expression: Smile,
                    start: 1.9,
                    end: 2.8,
                    weight: 0.4,
                    attack: 0.3,
                    release: 0.4,
                },
            ],
            micro: vec![MicroCue {
                time: 0.9,
                expression: Angry,
                weight: 0.45,
                onset: 0.05,
                hold: 0.08,
                release: 0.16,
            }],
            darts: vec![EyeDart {
                time: 1.,
                yaw: 8.,
                pitch: -3.,
                hold: 0.25,
                saccade: 0.035,
            }],
            blinks: vec![BlinkCue {
                time: 2.9,
                weight: 1.,
                close: 0.07,
                release: 0.15,
            }],
            speech: Some(SpeechDynamics::default()),
        }
    }

    /// A 4 s close-up of the actor standing at [0, 0.85, 0] facing +Z.
    fn film(with_layer: bool) -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = [0., 4.]
            .map(|time| CinematicKeyframe {
                time,
                camera_pos: [0., 1.6, 0.7],
                camera_target: [0., 1.57, 0.],
                fov_degrees: 28.,
                weather: None,
                subtitle: String::new(),
            })
            .to_vec();
        t.cuts.clear();
        t.effects.clear();
        t.score = Default::default();
        t.actors = vec![ActorTrack {
            target: "Elias".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0., 0.85, 0.],
                yaw: 0.,
                clip: String::new(),
                speed: 1.,
                ease: false,
            }],
        }];
        let (visemes, _) =
            visemes_from_alignment_articulated(&line(), 0.5, &Articulation::default()).unwrap();
        t.acting = vec![ActingTrack {
            target: "Elias".into(),
            visemes,
            ..Default::default()
        }];
        if with_layer {
            t.facial = vec![layer()];
        }
        t
    }

    /// Drawn skinning pose and morph weights through the shared body pose.
    fn frame(
        rig: &SkinnedAsset,
        uri: &str,
        track: &CinematicTrack,
        t: f32,
    ) -> (Vec<Mat4>, FaceMorphs, Mat4) {
        let world = LuroWorld::new("Facial", SceneMode::D3);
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
            uri,
            &mut MotionClips::new(),
            PlayerMotion::default(),
            Some(&sample),
            ("Elias", t, Some(track)),
            Some(&ctx),
            None,
        );
        (pose, morphs, sample.model)
    }

    /// World positions of every drawn vertex: morphs, then linear blend skinning.
    fn drawn(rig: &SkinnedAsset, uri: &str, track: &CinematicTrack, t: f32) -> Vec<Vec3> {
        let (pose, morphs, model) = frame(rig, uri, track, t);
        let targets = morph::load(uri).unwrap_or_default();
        let base = morph::apply(&rig.vertices, &targets, &morphs);
        rig.vertices
            .iter()
            .zip(base)
            .map(|(v, p)| {
                let p = Vec3::from(p);
                let mut out = Vec3::ZERO;
                for k in 0..4 {
                    if v.weights[k] > 0. {
                        out += pose[v.joints[k] as usize].transform_point3(p) * v.weights[k];
                    }
                }
                model.transform_point3(out)
            })
            .collect()
    }

    fn bone(rig: &SkinnedAsset, names: &[&str]) -> usize {
        rig.bones
            .iter()
            .position(|b| names.contains(&norm(&b.name).as_str()))
            .unwrap_or_else(|| panic!("{} has none of {names:?}", rig.name))
    }

    /// Vertical extent of the lips: vertices bound to the Mouth bone or moved by a jaw morph.
    fn mouth_set(rig: &SkinnedAsset, uri: &str) -> Vec<usize> {
        let mouth = bone(rig, &["mouth"]) as u16;
        let jaw: Vec<usize> = morph::load(uri)
            .unwrap_or_default()
            .iter()
            .filter(|t| t.name.to_ascii_lowercase().contains("jaw"))
            .flat_map(|t| t.deltas.iter().map(|d| d.0 as usize))
            .collect();
        (0..rig.vertices.len())
            .filter(|&i| {
                let v = &rig.vertices[i];
                (0..4).any(|k| v.joints[k] == mouth && v.weights[k] > 0.3) || jaw.contains(&i)
            })
            .collect()
    }
    fn opening(points: &[Vec3], set: &[usize]) -> f32 {
        let ys = set.iter().map(|&i| points[i].y);
        ys.clone().fold(f32::MIN, f32::max) - ys.fold(f32::MAX, f32::min)
    }

    #[test]
    fn bundled_elias_and_mara_show_layered_performance_closures_and_recover_neutral() {
        let (plain, acted) = (film(false), film(true));
        for uri in RIGS {
            let rig = SkinnedAsset::load_character(uri).unwrap();
            rig.check_facial(&layer()).unwrap();
            let set = mouth_set(&rig, uri);
            assert!(set.len() > 8, "{uri}: {} lip vertices", set.len());
            let eye = bone(&rig, &["eye.l", "lefteye"]);
            let at = |track: &CinematicTrack, t: f32| drawn(&rig, uri, track, t);
            // Visible difference: sadness, a brief anger and an eye dart on the same take.
            let (a, b) = (at(&plain, 1.), at(&acted, 1.));
            let moved = a
                .iter()
                .zip(&b)
                .map(|(p, q)| p.distance(*q))
                .fold(0f32, f32::max);
            assert!(moved > 0.001, "{uri}: layer moves the face by {moved} m");
            let dart = (
                frame(&rig, uri, &plain, 1.1).0[eye],
                frame(&rig, uri, &acted, 1.1).0[eye],
            );
            assert!(
                dart.0.z_axis.truncate().angle_between(dart.1.z_axis.truncate()) > 4f32.to_radians(),
                "{uri}: eye dart"
            );
            // Bilabial closures land at the imported onsets (m of "Mamá" at 1.52 s and v of
            // "ven" after the pause at 2.22 s) and the vowels between them open.
            let rest = opening(&at(&acted, 0.1), &set);
            let open = opening(&at(&acted, 1.47), &set);
            for t in [1.31, 1.52, 2.22] {
                let shut = opening(&at(&acted, t), &set);
                assert!(
                    shut < rest && shut < open * 0.6,
                    "{uri} at {t}: shut {shut}, rest {rest}, open {open}"
                );
            }
            // Silence: the tag and the pause never move the jaw.
            let jaw = |t: f32| frame(&rig, uri, &acted, t).1.jaw;
            assert_eq!(
                jaw(0.9),
                jaw(0.1),
                "{uri}: no speech inside the bracketed tag"
            );
            let pause = opening(&at(&acted, 2.05), &set);
            assert!(
                (pause - rest).abs() < 0.15 * rest,
                "{uri}: pause {pause} vs rest {rest}"
            );
            // Layer blink closes the lids fully and releases.
            let (pose, morphs, _) = frame(&rig, uri, &acted, 2.9);
            assert!(
                pose[eye].y_axis.length() < 0.25 && morphs.blink == 1.,
                "{uri}: blink"
            );
            // Neutral recovery: once every cue has ended the drawn face is the plain take.
            assert_eq!(at(&acted, 3.6), at(&plain, 3.6), "{uri}: recovers neutral");
            // Seeking: any order of evaluation gives the same frame.
            let first = at(&acted, 1.52);
            let _ = at(&acted, 3.);
            assert_eq!(at(&acted, 1.52), first);
        }
    }

    #[test]
    fn rigs_without_face_bones_and_bad_layers_are_refused() {
        let hero = SkinnedAsset::procedural_rigged_hero();
        assert!(hero.check_facial(&layer()).is_err());
        let blink_only = FacialTrack {
            target: "Elias".into(),
            blinks: layer().blinks,
            ..Default::default()
        };
        assert!(hero.check_facial(&blink_only).is_err());
        let elias = SkinnedAsset::load_character("builtin://elias").unwrap();
        assert!(elias.check_facial(&blink_only).is_ok());
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Elias");
        e.mesh = Some(MeshComponent::primitive("builtin://hero", [1.; 4]));
        doc.entities.push(e);
        doc.cinematic_track = Some(film(true));
        assert!(
            crate::movie::validate(&doc).is_err(),
            "hero has no Mouth bone"
        );
        doc.entities.last_mut().unwrap().mesh =
            Some(MeshComponent::primitive("builtin://elias", [1.; 4]));
        crate::movie::validate(&doc).unwrap();
        let mut t = film(true);
        t.facial[0].darts[0].yaw = 40.;
        doc.cinematic_track = Some(t);
        assert!(crate::movie::validate(&doc).is_err());
    }

    #[test]
    fn layered_storyboards_validate_render_and_are_seek_stable() {
        let rig = SkinnedAsset::load_character("builtin://elias").unwrap();
        let (pose, _, model) = frame(&rig, "builtin://elias", &film(false), 0.);
        let head = bone(&rig, &["head"]);
        let pivot = rig.bones[head]
            .inverse_bind_matrix
            .inverse()
            .transform_point3(Vec3::ZERO);
        // Head joint of the drawn pose for the documented close-up camera.
        let head = model.transform_point3(pose[head].transform_point3(pivot));
        assert!((head - Vec3::new(0., 1.54, 0.)).length() < 0.02, "{head}");
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Elias");
        e.mesh = Some(MeshComponent::primitive("builtin://elias", [1.; 4]));
        doc.entities.push(e);
        doc.cinematic_track = Some(film(false));
        use crate::movie::{storyboard_for, Framing, VideoFormat};
        let shots = |doc: &SceneDocument, times: &[f32]| {
            storyboard_for(doc, times, VideoFormat::Horizontal, Framing::Native).unwrap()
        };
        let plain = shots(&doc, &[1., 1.52, 3.6]);
        doc.cinematic_track = Some(film(true));
        crate::movie::validate(&doc).unwrap();
        let acted = shots(&doc, &[1., 1.52, 3.6]);
        assert!(acted.len() == 3 && plain.len() == 3);
        assert!(plain[2] == acted[2], "neutral recovery in pixels");
        let seek = shots(&doc, &[3.6, 1.]);
        assert!(seek[1] == acted[0], "seek-stable frames");
    }
}
