//! Render-side parameters of the optional photographic stage (`SceneDocument.cinema_stage`,
//! Cinema 41 and 42). The light rig replaces the scene sun with its key (which drives the
//! cascaded shadow map), adds a shadowless directional fill and rim and an ambient level;
//! the mirror is drawn by `wgpu_renderer` as a second scene pass from the camera reflected
//! in the mirror plane, shown only on the mirror rectangle. Without a stage every value
//! here is zero and the renderer keeps its legacy path.
use crate::mesh::{MeshData, Vertex3D};
use glam::Vec3;
use luro_core::stage::CinemaStage;
use luro_core::{LuroWorld, SceneMode};

/// Mesh key of the unit quad drawn as the mirror surface.
pub const MIRROR_MESH: &str = "runtime://mirror_quad";
/// Material key whose bind group samples the reflection target.
pub const MIRROR_MATERIAL: &str = "runtime://mirror";
/// `material_flags.w` of the mirror surface in `shaders.wgsl`.
pub const MIRROR_SURFACE_MODE: f32 = 6.0;
/// The legacy shader scales the sun radiance by this factor; rig lights use the same scale.
const RADIANCE_SCALE: f32 = 1.45;

/// The stage that applies to this frame, if any (3D scenes only).
pub fn active(world: &LuroWorld, cursor: Option<f32>) -> Option<&CinemaStage> {
    if world.mode != SceneMode::D3 {
        return None;
    }
    world.cinema_stage.as_ref().filter(|s| s.active(cursor))
}

/// Per-frame light values. `Default` is the legacy frame (nothing overridden).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StageLights {
    /// Key travel direction and `[r, g, b, intensity]`, replacing the scene sun.
    pub key: Option<(Vec3, [f32; 4])>,
    /// `Some(false)` turns the shadow map off.
    pub shadows: Option<bool>,
    pub softness: f32,
    /// `1 - shadow_strength` (0 keeps full shadows).
    pub shadow_fade: f32,
    /// `bias - 1` (0 keeps the legacy bias).
    pub bias_extra: f32,
    /// `[direction toward the light, enabled]` and `[radiance, 0]`.
    pub fill: [[f32; 4]; 2],
    pub rim: [[f32; 4]; 2],
    /// `[color * level, 1 + level]`; `w` 0 keeps the legacy ambient.
    pub ambient: [f32; 4],
}

pub fn lights(stage: Option<&CinemaStage>) -> StageLights {
    let Some(rig) = stage.and_then(|s| s.light_rig.as_ref()) else {
        return StageLights::default();
    };
    let r = rig.resolve();
    let soft = |l: luro_core::stage::DirLight| {
        let to = -l.direction;
        let k = l.intensity * RADIANCE_SCALE;
        [
            [to.x, to.y, to.z, 1.],
            [l.color[0] * k, l.color[1] * k, l.color[2] * k, 0.],
        ]
    };
    StageLights {
        key: Some((
            r.key.direction,
            [
                r.key.color[0],
                r.key.color[1],
                r.key.color[2],
                r.key.intensity,
            ],
        )),
        shadows: Some(r.shadows),
        softness: r.softness,
        shadow_fade: 1. - r.shadow_strength,
        bias_extra: r.bias - 1.,
        fill: soft(r.fill),
        rim: soft(r.rim),
        ambient: [
            r.ambient[0] * r.ambient_level,
            r.ambient[1] * r.ambient_level,
            r.ambient[2] * r.ambient_level,
            1. + r.ambient_level,
        ],
    }
}

/// Unit quad from -0.5 to 0.5 in local XY facing local +Z, with uv 0 to 1.
pub fn mirror_quad() -> MeshData {
    let v = |x: f32, y: f32, u: f32, w: f32| Vertex3D {
        position: [x, y, 0.],
        normal: [0., 0., 1.],
        uv: [u, w],
        color: [1.; 4],
    };
    MeshData {
        vertices: vec![
            v(-0.5, -0.5, 0., 1.),
            v(0.5, -0.5, 1., 1.),
            v(0.5, 0.5, 1., 0.),
            v(-0.5, 0.5, 0., 0.),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::stage::{
        KeyLight, PhotoLightRig, PlanarMirror, RigPreset, SoftLight, StageScope,
    };
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, MeshComponent,
        SceneDocument, Transform3D,
    };

    // ---------- scene builders (the minimal hotel set of the studio guide) ----------

    fn cube(name: &str, pos: [f32; 3], scale: [f32; 3], color: [f32; 3]) -> EntityBlueprint {
        let mut e = EntityBlueprint::new(name);
        e.transform = Transform3D::from_xyz(pos[0], pos[1], pos[2]);
        e.transform.scale = Vec3::from_array(scale);
        e.mesh = Some(MeshComponent::primitive(
            "builtin://cube",
            [color[0], color[1], color[2], 1.],
        ));
        e
    }

    fn actor(name: &str, pos: [f32; 3]) -> EntityBlueprint {
        let mut e = EntityBlueprint::new(name);
        e.transform = Transform3D::from_xyz(pos[0], pos[1], pos[2]);
        e.mesh = Some(MeshComponent::primitive(
            &format!("builtin://{}", name.to_lowercase()),
            [1.; 4],
        ));
        e
    }

    fn key(time: f32, pos: [f32; 3], target: [f32; 3]) -> CinematicKeyframe {
        CinematicKeyframe {
            time,
            camera_pos: pos,
            camera_target: target,
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        }
    }

    fn pose(time: f32, x: f32, z: f32) -> ActorKey {
        ActorKey {
            time,
            position: [x, 0.85, z],
            yaw: 0.,
            clip: "Idle".into(),
            speed: 1.,
            ease: false,
        }
    }

    fn doc(
        entities: Vec<EntityBlueprint>,
        keys: Vec<CinematicKeyframe>,
        actors: Vec<ActorTrack>,
        stage: Option<CinemaStage>,
    ) -> SceneDocument {
        let mut d = SceneDocument::default_starter(SceneMode::D3);
        d.entities.retain(|e| e.tag.as_deref() != Some("Player"));
        d.entities.extend(entities);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = keys;
        t.actors = actors;
        t.cuts.clear();
        t.effects.clear();
        d.cinematic_track = Some(t);
        d.cinema_stage = stage;
        d
    }

    const MIRROR: [f32; 3] = [0., 1.5, -2.];

    fn mirror(exclude: &[&str], tint: [f32; 3]) -> CinemaStage {
        CinemaStage {
            mirror: Some(PlanarMirror {
                tint,
                exclude: exclude.iter().map(|s| s.to_string()).collect(),
                ..PlanarMirror::new(MIRROR, 0., 1.6, 1.8)
            }),
            ..Default::default()
        }
    }

    /// Wall behind the mirror, a red prop behind the camera (seen only in the mirror), a
    /// green box behind the wall (never reflected) and a blue box in direct view.
    fn hotel(stage: Option<CinemaStage>, mara: bool) -> SceneDocument {
        let mut e = vec![
            cube("Wall", [0., 1.5, -2.06], [6., 3., 0.1], [0.55, 0.5, 0.45]),
            cube("Prop", [0., 1.5, 4.5], [0.6, 0.6, 0.6], [0.9, 0.05, 0.05]),
            cube("Hidden", [0., 1.5, -3.], [0.5, 0.5, 0.5], [0.05, 0.9, 0.05]),
            cube(
                "Ghost",
                [-0.35, 1.2, 1.2],
                [0.35, 0.35, 0.35],
                [0.05, 0.1, 0.9],
            ),
        ];
        let mut actors = vec![];
        if mara {
            e.push(actor("Mara", [0.4, 0.85, 4.3]));
            actors.push(ActorTrack {
                target: "Mara".into(),
                keys: vec![pose(0., 0.5, 4.3), pose(2., -0.5, 4.3)],
            });
        }
        let keys = vec![
            key(0., [0., 1.5, 3.], MIRROR),
            key(2., [0.8, 1.5, 3.], MIRROR),
        ];
        doc(e, keys, actors, stage)
    }

    fn portrait(rig: Option<PhotoLightRig>, mara: bool) -> SceneDocument {
        let e = if mara {
            vec![actor("Mara", [0., 0.85, 0.])]
        } else {
            vec![]
        };
        let stage = rig.map(|r| CinemaStage {
            light_rig: Some(r),
            ..Default::default()
        });
        doc(
            e,
            vec![
                key(0., [0., 1., 2.4], [0., 0.6, 0.]),
                key(2., [0., 1., 2.4], [0., 0.6, 0.]),
            ],
            vec![],
            stage,
        )
    }

    // ---------- pixel helpers ----------

    fn shots(d: &SceneDocument, times: &[f32]) -> Vec<image::RgbaImage> {
        crate::movie::validate(d).unwrap();
        crate::movie::storyboard(d, times)
            .unwrap()
            .iter()
            .take(times.len())
            .map(|png| image::load_from_memory(png).unwrap().to_rgba8())
            .collect()
    }

    fn shot(d: &SceneDocument) -> image::RgbaImage {
        shots(d, &[0.]).remove(0)
    }

    /// Count and mean x of pixels matching `f`.
    fn count(img: &image::RgbaImage, f: impl Fn([u8; 4]) -> bool) -> (usize, f32) {
        let (mut n, mut sx) = (0usize, 0f32);
        for (x, _, p) in img.enumerate_pixels() {
            if f(p.0) {
                n += 1;
                sx += x as f32;
            }
        }
        (n, if n > 0 { sx / n as f32 } else { -1. })
    }

    fn dominant(c: usize) -> impl Fn([u8; 4]) -> bool {
        move |p: [u8; 4]| {
            let v = p[c] as f32;
            v > 70. && (0..3).filter(|&o| o != c).all(|o| v > 2. * p[o] as f32)
        }
    }

    fn diff_mask(a: &image::RgbaImage, b: &image::RgbaImage, threshold: u8) -> Vec<bool> {
        a.pixels()
            .zip(b.pixels())
            .map(|(p, q)| (0..3).any(|c| p.0[c].abs_diff(q.0[c]) > threshold))
            .collect()
    }

    fn masked_mean(img: &image::RgbaImage, mask: &[bool]) -> [f32; 3] {
        let mut s = [0f32; 3];
        let mut n = 0f32;
        for (p, &m) in img.pixels().zip(mask) {
            if m {
                n += 1.;
                for c in 0..3 {
                    s[c] += p.0[c] as f32;
                }
            }
        }
        s.map(|v| v / n.max(1.))
    }

    // ---------- pure ----------

    #[test]
    fn legacy_frames_override_nothing_and_rigs_map_to_uniforms() {
        assert_eq!(lights(None), StageLights::default());
        let mirror_only = mirror(&[], [1.; 3]);
        assert_eq!(lights(Some(&mirror_only)), StageLights::default());
        let rig = PhotoLightRig {
            preset: RigPreset::CoolNight,
            key: KeyLight {
                shadow_strength: Some(0.25),
                bias: Some(2.),
                ..Default::default()
            },
            rim: SoftLight {
                intensity: Some(0.),
                ..Default::default()
            },
            ..Default::default()
        };
        let r = rig.resolve();
        let stage = CinemaStage {
            light_rig: Some(rig),
            ..Default::default()
        };
        let l = lights(Some(&stage));
        assert_eq!(l.key.unwrap().0, r.key.direction);
        assert_eq!(l.key.unwrap().1[3], r.key.intensity);
        assert_eq!(l.shadows, Some(true));
        assert!((l.shadow_fade - 0.75).abs() < 1e-6);
        assert!((l.bias_extra - 1.).abs() < 1e-6);
        assert_eq!(l.softness, r.softness);
        assert!(
            (Vec3::new(l.fill[0][0], l.fill[0][1], l.fill[0][2]) + r.fill.direction).length()
                < 1e-6
        );
        assert_eq!(l.fill[0][3], 1.);
        assert_eq!(&l.rim[1][..3], &[0., 0., 0.]);
        assert!((l.ambient[2] - r.ambient[2] * r.ambient_level).abs() < 1e-6);
        assert!(l.ambient[3] > 0.5);
        // Scope: a cinematic stage waits for the cursor; `always` also applies in play.
        let mut world = LuroWorld::from_scene(&portrait(Some(PhotoLightRig::default()), false));
        assert!(active(&world, None).is_none() && active(&world, Some(0.)).is_some());
        world.cinema_stage.as_mut().unwrap().scope = StageScope::Always;
        assert!(active(&world, None).is_some());
        world.mode = SceneMode::D2;
        assert!(active(&world, Some(0.)).is_none());
        let q = mirror_quad();
        assert_eq!((q.vertices.len(), q.indices.len()), (4, 6));
    }

    #[test]
    fn movie_validation_refuses_invalid_stages() {
        let mut d = hotel(Some(mirror(&["Nobody"], [1.; 3])), false);
        let err = crate::movie::validate(&d).unwrap_err();
        assert!(err.contains("Nobody"), "{err}");
        d.cinema_stage = Some(CinemaStage {
            light_rig: Some(PhotoLightRig {
                key: KeyLight {
                    softness: Some(f32::NAN),
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(crate::movie::validate(&d).is_err());
        d.cinema_stage = Some(CinemaStage::default());
        assert!(crate::movie::validate(&d).is_err());
        d.cinema_stage = Some(mirror(&["Prop"], [1.; 3]));
        crate::movie::validate(&d).unwrap();
    }

    // ---------- Cinema 42: real WGPU pixels ----------

    #[test]
    fn mirror_reflects_real_geometry_from_the_camera_and_clips_behind_the_plane() {
        let none = shot(&hotel(None, false));
        let with = shot(&hotel(Some(mirror(&[], [1.; 3])), false));
        let (red_none, _) = count(&none, dominant(0));
        let (red, _) = count(&with, dominant(0));
        assert!(red_none < 5, "the prop is behind the camera: {red_none}");
        assert!(
            red > 40,
            "the mirror shows the prop behind the camera: {red}"
        );
        let (green, _) = count(&with, dominant(1));
        assert!(
            green < 5,
            "geometry behind the mirror plane is clipped: {green}"
        );
        let (blue_none, _) = count(&none, dominant(2));
        let (blue, _) = count(&with, dominant(2));
        assert!(
            blue_none > 40 && blue > blue_none + 20,
            "direct {blue_none}, with reflection {blue}"
        );
    }

    #[test]
    fn exclusion_removes_only_the_reflection_and_the_direct_view_is_preserved() {
        let none = shot(&hotel(None, false));
        let excluded = shot(&hotel(Some(mirror(&["Prop", "Ghost"], [1.; 3])), false));
        assert!(
            count(&excluded, dominant(0)).0 < 5,
            "excluded prop has no reflection"
        );
        let (blue_none, _) = count(&none, dominant(2));
        let (blue, _) = count(&excluded, dominant(2));
        assert!(
            blue.abs_diff(blue_none) * 10 <= blue_none,
            "an excluded entity stays in direct view: {blue_none} vs {blue}"
        );
        // Outside the mirror (found as the pixels a black and a white mirror change) the
        // image matches the scene without a mirror.
        let white = shot(&hotel(Some(mirror(&[], [1.; 3])), false));
        let black = shot(&hotel(Some(mirror(&[], [0.; 3])), false));
        let surface = diff_mask(&white, &black, 8);
        let (w, h) = white.dimensions();
        let near = |x: u32, y: u32| {
            let r = 12i32;
            (-r..=r).any(|dy| {
                (-r..=r).any(|dx| {
                    let (px, py) = (x as i32 + dx, y as i32 + dy);
                    px >= 0
                        && py >= 0
                        && (px as u32) < w
                        && (py as u32) < h
                        && surface[(py as u32 * w + px as u32) as usize]
                })
            })
        };
        assert!(
            surface.iter().filter(|&&m| m).count() > 2000,
            "the mirror covers a real area"
        );
        let (mut outside, mut changed) = (0usize, 0usize);
        for (x, y, p) in white.enumerate_pixels() {
            if near(x, y) {
                continue;
            }
            outside += 1;
            let q = none.get_pixel(x, y);
            if (0..3).any(|c| p.0[c].abs_diff(q.0[c]) > 6) {
                changed += 1;
            }
        }
        assert!(
            changed * 50 < outside,
            "direct view changed outside the mirror: {changed} of {outside}"
        );
    }

    #[test]
    fn camera_movement_moves_the_reflection() {
        let frames = shots(&hotel(Some(mirror(&[], [1.; 3])), false), &[0., 2.]);
        let (n0, x0) = count(&frames[0], dominant(0));
        let (n1, x1) = count(&frames[1], dominant(0));
        assert!(n0 > 20 && n1 > 20, "{n0} {n1}");
        assert!(
            (x0 - x1).abs() > 3.,
            "reflection follows the viewpoint: {x0} {x1}"
        );
    }

    #[test]
    fn posed_skinned_actor_is_reflected_moves_and_can_be_excluded() {
        let with = shots(&hotel(Some(mirror(&[], [1.; 3])), true), &[0., 2.]);
        let without = shots(&hotel(Some(mirror(&["Mara"], [1.; 3])), true), &[0., 2.]);
        let m0 = diff_mask(&with[0], &without[0], 10);
        let m1 = diff_mask(&with[1], &without[1], 10);
        let (c0, c1) = (
            m0.iter().filter(|&&m| m).count(),
            m1.iter().filter(|&&m| m).count(),
        );
        assert!(
            c0 > 30 && c1 > 30,
            "Mara appears in the reflection: {c0} {c1}"
        );
        assert_ne!(m0, m1, "the reflected pose follows the animated actor");
        // No direct pixels of Mara: she stands behind the camera.
        let direct = shot(&hotel(None, true));
        let legacy = shot(&hotel(None, false));
        assert!(
            diff_mask(&direct, &legacy, 10)
                .iter()
                .filter(|&&m| m)
                .count()
                < 20
        );
    }

    // ---------- Cinema 41: real WGPU pixels ----------

    fn rig(f: impl FnOnce(&mut PhotoLightRig)) -> Option<PhotoLightRig> {
        let mut r = PhotoLightRig {
            fill: SoftLight {
                intensity: Some(0.),
                ..Default::default()
            },
            rim: SoftLight {
                intensity: Some(0.),
                ..Default::default()
            },
            ..Default::default()
        };
        f(&mut r);
        Some(r)
    }

    #[test]
    fn rig_lights_skinned_characters_and_draws_controllable_shadows() {
        let mask = {
            let a = shot(&portrait(rig(|_| {}), true));
            let b = shot(&portrait(rig(|_| {}), false));
            diff_mask(&a, &b, 10)
        };
        assert!(
            mask.iter().filter(|&&m| m).count() > 200,
            "Mara is on screen"
        );
        let dim = shot(&portrait(rig(|r| r.key.intensity = Some(0.5)), true));
        let bright = shot(&portrait(rig(|r| r.key.intensity = Some(8.)), true));
        let (d, b) = (masked_mean(&dim, &mask), masked_mean(&bright, &mask));
        assert!(
            b.iter().sum::<f32>() > d.iter().sum::<f32>() + 30.,
            "key lights Mara: {d:?} {b:?}"
        );
        let rimmed = shot(&portrait(rig(|r| r.rim.intensity = Some(8.)), true));
        let unrimmed = shot(&portrait(rig(|_| {}), true));
        assert!(
            masked_mean(&rimmed, &mask) != masked_mean(&unrimmed, &mask),
            "rim reaches Mara"
        );
        // Shadows: strength 0 equals no shadow map; full shadows darken the floor near Mara.
        let off = shot(&portrait(rig(|r| r.key.shadows = Some(false)), true));
        let faded = shot(&portrait(rig(|r| r.key.shadow_strength = Some(0.)), true));
        assert!(off == faded, "shadow_strength 0 matches shadows off");
        let on = shot(&portrait(rig(|r| r.key.shadow_strength = Some(1.)), true));
        let shadow = diff_mask(&on, &off, 6);
        let floor = shadow
            .iter()
            .zip(&mask)
            .filter(|(s, m)| **s && !**m)
            .count();
        assert!(floor > 50, "Mara casts a drawn shadow on the set: {floor}");
        assert!(
            masked_mean(&on, &shadow).iter().sum::<f32>()
                < masked_mean(&off, &shadow).iter().sum::<f32>()
        );
        let soft = shot(&portrait(rig(|r| r.key.softness = Some(1.)), true));
        assert!(soft != on, "softness changes the shadow edge");
    }

    #[test]
    fn warm_and_cool_presets_change_the_image_in_their_direction() {
        let mean = |img: &image::RgbaImage| masked_mean(img, &vec![true; img.pixels().len()]);
        let warm = mean(&shot(&portrait(
            Some(PhotoLightRig {
                preset: RigPreset::WarmPractical,
                ..Default::default()
            }),
            true,
        )));
        let cool = mean(&shot(&portrait(
            Some(PhotoLightRig {
                preset: RigPreset::CoolNight,
                ..Default::default()
            }),
            true,
        )));
        assert!(
            warm[0] / warm[2].max(1.) > cool[0] / cool[2].max(1.),
            "{warm:?} {cool:?}"
        );
        let legacy = shot(&portrait(None, true));
        let neutral = shot(&portrait(Some(PhotoLightRig::default()), true));
        assert!(
            legacy != neutral,
            "the rig replaces the scene lighting while active"
        );
    }
}
