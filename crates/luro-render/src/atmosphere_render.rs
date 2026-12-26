//! Render-side helpers of the optional stage atmosphere (`SceneDocument.cinema_atmosphere`,
//! Cinema 43). Particle volumes are sampled from timeline time by `luro_core::atmosphere`
//! and drawn by `wgpu_renderer` as world-space quads in the ordinary additive particle pass,
//! which is depth tested against the scene, so walls and actors hide particles behind them
//! and nothing is drawn as a screen overlay. Rain streaks are quads stretched from tail to
//! head and turned toward the camera; motes are camera-facing squares. Depth fog is applied
//! in the post-process pass from the scene depth. Without an atmosphere the fog uniforms
//! are zero and no quad is produced, so the renderer keeps its legacy path.
use glam::Vec3;
use luro_core::atmosphere::StageAtmosphere;
use luro_core::{LuroWorld, SceneMode};

/// The atmosphere that applies to this frame, if any (3D scenes only).
pub fn active(world: &LuroWorld, cursor: Option<f32>) -> Option<&StageAtmosphere> {
    if world.mode != SceneMode::D3 {
        return None;
    }
    world
        .cinema_atmosphere
        .as_ref()
        .filter(|a| a.active(cursor))
}

/// `[color, density]` and `[start, base_height, height_falloff, max_opacity]`; a zero
/// density skips the stage fog in the post-process shader.
pub fn fog_uniforms(atmosphere: Option<&StageAtmosphere>) -> [[f32; 4]; 2] {
    let Some(f) = atmosphere.and_then(|a| a.fog.as_ref()) else {
        return [[0.; 4]; 2];
    };
    [
        [f.color[0], f.color[1], f.color[2], f.density],
        [f.start, f.base_height, f.height_falloff, f.max_opacity],
    ]
}

/// A world-space quad: `[tail - side, tail + side, head + side, head - side]` for streaks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub corners: [Vec3; 4],
    pub color: [f32; 4],
}

/// Quads of every visible particle at timeline `time`, seen from `eye` with the camera
/// `right` and `up` axes (used for motes).
pub fn quads(
    atmosphere: &StageAtmosphere,
    time: f32,
    eye: Vec3,
    right: Vec3,
    up: Vec3,
) -> Vec<Quad> {
    atmosphere
        .sample(time)
        .into_iter()
        .filter(|p| p.color[3] > 0.)
        .map(|p| {
            let axis = p.head - p.tail;
            if axis.length_squared() < 1e-8 {
                let (r, u) = (right * p.size, up * p.size);
                Quad {
                    corners: [
                        p.head - r - u,
                        p.head + r - u,
                        p.head + r + u,
                        p.head - r + u,
                    ],
                    color: p.color,
                }
            } else {
                let side = axis.cross(p.head - eye).try_normalize().unwrap_or(right) * p.size;
                Quad {
                    corners: [p.tail - side, p.tail + side, p.head + side, p.head - side],
                    color: p.color,
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::{
        ActorKey, ActorTrack, CinematicKeyframe, CinematicTrack, EntityBlueprint, MeshComponent,
        SceneDocument, Transform3D,
    };
    use serde_json::json;

    const DARK: [f32; 3] = [0.03, 0.03, 0.04];
    const EYE: [f32; 3] = [0., 1.5, 4.];
    const LOOK: [f32; 3] = [0., 1.5, -2.];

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

    fn key(time: f32) -> CinematicKeyframe {
        CinematicKeyframe {
            time,
            camera_pos: EYE,
            camera_target: LOOK,
            fov_degrees: 40.,
            weather: None,
            subtitle: String::new(),
        }
    }

    fn rain(seed: u32) -> StageAtmosphere {
        serde_json::from_value(json!({"seed":seed,"volumes":[{"name":"Storm","kind":"rain",
            "min":[-1.8,0.0,-3.4],"max":[1.8,3.6,-1.2],"count":3000,"wind":[0.8,0.0,0.2],
            "size":0.012,"color":[0.85,0.9,1.0,0.9]}]}))
        .unwrap()
    }

    fn fog(falloff: f32, start: f32) -> StageAtmosphere {
        serde_json::from_value(json!({"fog":{"density":0.15,"color":[0.8,0.8,0.82],
            "height_falloff":falloff,"start":start}}))
        .unwrap()
    }

    /// A room wall at z = -1 with a 1.2 x 1.2 m window (x -0.6 to 0.6, y 0.9 to 2.1), open
    /// or sealed by an opaque pane, a backdrop at z = -5 seen through it, optionally Mara
    /// standing inside the room in front of the window, and the camera inside the room.
    fn room(
        open: bool,
        backdrop: [f32; 3],
        mara: bool,
        atmosphere: Option<StageAtmosphere>,
    ) -> SceneDocument {
        let wall = [0.5, 0.45, 0.4];
        let mut e = vec![
            cube("WallL", [-2.3, 2., -1.], [3.4, 4., 0.1], wall),
            cube("WallR", [2.3, 2., -1.], [3.4, 4., 0.1], wall),
            cube("Sill", [0., 0.45, -1.], [1.2, 0.9, 0.1], wall),
            cube("Lintel", [0., 3.05, -1.], [1.2, 1.9, 0.1], wall),
            cube("Backdrop", [0., 2., -5.], [14., 8., 0.1], backdrop),
        ];
        if !open {
            e.push(cube("Pane", [0., 1.5, -1.], [1.2, 1.2, 0.1], wall));
        }
        let mut actors = vec![];
        if mara {
            let mut m = EntityBlueprint::new("Mara");
            m.transform = Transform3D::from_xyz(0., 0.85, 0.3);
            m.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
            e.push(m);
            actors.push(ActorTrack {
                target: "Mara".into(),
                keys: vec![ActorKey {
                    time: 0.,
                    position: [0., 0.85, 0.3],
                    yaw: 0.,
                    clip: "Idle".into(),
                    speed: 1.,
                    ease: false,
                }],
            });
        }
        let mut d = SceneDocument::default_starter(SceneMode::D3);
        d.entities.retain(|e| e.tag.as_deref() != Some("Player"));
        d.entities.extend(e);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = vec![key(0.), key(2.)];
        t.actors = actors;
        t.cuts.clear();
        t.effects.clear();
        d.cinematic_track = Some(t);
        d.cinema_atmosphere = atmosphere;
        d
    }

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
        shots(d, &[1.]).remove(0)
    }

    fn diff_mask(a: &image::RgbaImage, b: &image::RgbaImage, threshold: u8) -> Vec<bool> {
        a.pixels()
            .zip(b.pixels())
            .map(|(p, q)| (0..3).any(|c| p.0[c].abs_diff(q.0[c]) > threshold))
            .collect()
    }

    fn count(m: &[bool]) -> usize {
        m.iter().filter(|&&v| v).count()
    }

    /// Pixels within `r` of a set pixel (dilate) or with every neighbour set (erode).
    fn grow(m: &[bool], w: u32, r: i32, all: bool) -> Vec<bool> {
        let h = m.len() as i32 / w as i32;
        (0..m.len() as i32)
            .map(|i| {
                let (x, y) = (i % w as i32, i / w as i32);
                let mut hits = (-r..=r)
                    .flat_map(|dy| (-r..=r).map(move |dx| (x + dx, y + dy)))
                    .map(|(px, py)| {
                        px >= 0
                            && py >= 0
                            && px < w as i32
                            && py < h
                            && m[(py * w as i32 + px) as usize]
                    });
                if all {
                    hits.all(|v| v)
                } else {
                    hits.any(|v| v)
                }
            })
            .collect()
    }

    fn mean_diff(a: &image::RgbaImage, b: &image::RgbaImage, mask: &[bool]) -> f32 {
        let (mut s, mut n) = (0f32, 0f32);
        for ((p, q), &m) in a.pixels().zip(b.pixels()).zip(mask) {
            if m {
                n += 1.;
                s += (0..3).map(|c| p.0[c].abs_diff(q.0[c]) as f32).sum::<f32>();
            }
        }
        s / n.max(1.)
    }

    // ---------- pure ----------

    #[test]
    fn absent_atmosphere_is_inert_and_streak_quads_match_the_particles() {
        assert_eq!(fog_uniforms(None), [[0.; 4]; 2]);
        assert_eq!(fog_uniforms(Some(&rain(1))), [[0.; 4]; 2]);
        let f = fog_uniforms(Some(&fog(0.5, 2.)));
        assert_eq!(f[0][3], 0.15);
        assert_eq!(f[1], [2., 0., 0.5, 1.]);
        let a = rain(1);
        let eye = Vec3::from_array(EYE);
        let q = quads(&a, 1., eye, Vec3::X, Vec3::Y);
        let ps = a.sample(1.);
        assert_eq!(q.len(), ps.iter().filter(|p| p.color[3] > 0.).count());
        assert!(q.len() > 2500);
        let v = &a.volumes[0];
        for quad in &q {
            let width = (quad.corners[1] - quad.corners[0]).length();
            assert!((width - 0.024).abs() < 1e-4, "{width}");
            for c in quad.corners {
                assert!(c.cmpge(v.lo() - 0.013).all() && c.cmple(v.hi() + 0.013).all());
            }
        }
        let mut world = LuroWorld::from_scene(&room(true, DARK, false, Some(rain(1))));
        assert!(active(&world, None).is_none() && active(&world, Some(0.)).is_some());
        world.mode = SceneMode::D2;
        assert!(active(&world, Some(0.)).is_none());
    }

    #[test]
    fn movie_validation_refuses_invalid_atmospheres() {
        let mut d = room(true, DARK, false, Some(rain(1)));
        crate::movie::validate(&d).unwrap();
        d.cinema_atmosphere.as_mut().unwrap().volumes[0].count = 0;
        assert!(crate::movie::validate(&d).is_err());
        d.cinema_atmosphere = Some(StageAtmosphere::default());
        assert!(crate::movie::validate(&d).is_err());
        d.cinema_atmosphere = Some(fog(0., 0.));
        d.cinema_atmosphere
            .as_mut()
            .unwrap()
            .fog
            .as_mut()
            .unwrap()
            .density = f32::NAN;
        assert!(crate::movie::validate(&d).is_err());
    }

    // ---------- real WGPU pixels ----------

    #[test]
    fn rain_outside_the_window_is_seen_only_through_the_opening_and_never_over_the_room() {
        let w = shot(&room(true, DARK, false, None)).width();
        let window = diff_mask(
            &shot(&room(true, [0.9, 0.05, 0.05], false, None)),
            &shot(&room(true, [0.05, 0.05, 0.9], false, None)),
            20,
        );
        assert!(
            count(&window) > 1500,
            "the window shows the backdrop: {}",
            count(&window)
        );
        let dry = shot(&room(true, DARK, false, None));
        let wet = shot(&room(true, DARK, false, Some(rain(1))));
        let drops = diff_mask(&dry, &wet, 6);
        let n = count(&drops);
        assert!(n > 150, "rain is drawn through the open window: {n}");
        let near_window = grow(&window, w, 2, false);
        let stray = drops
            .iter()
            .zip(&near_window)
            .filter(|(d, w)| **d && !**w)
            .count();
        assert!(
            stray * 100 <= n,
            "rain over the dry interior: {stray} of {n}"
        );
        // Occluder control: the same rain behind a sealed window draws nothing.
        let sealed_dry = shot(&room(false, DARK, false, None));
        let sealed_wet = shot(&room(false, DARK, false, Some(rain(1))));
        assert!(
            count(&diff_mask(&sealed_dry, &sealed_wet, 6)) < 5,
            "walls occlude rain"
        );
    }

    #[test]
    fn an_actor_in_front_of_the_window_hides_the_rain_on_her_face_and_body() {
        let w = shot(&room(true, DARK, false, None)).width();
        let window = diff_mask(
            &shot(&room(true, [0.9, 0.05, 0.05], false, None)),
            &shot(&room(true, [0.05, 0.05, 0.9], false, None)),
            20,
        );
        // Her body over the window: pixels that follow the backdrop color without her but
        // not with her (her shadow on the backdrop still follows its color, so it is excluded).
        let behind_her = diff_mask(
            &shot(&room(true, [0.9, 0.05, 0.05], true, None)),
            &shot(&room(true, [0.05, 0.05, 0.9], true, None)),
            20,
        );
        let body: Vec<bool> = window
            .iter()
            .zip(&behind_her)
            .map(|(w, b)| *w && !*b)
            .collect();
        assert!(
            count(&body) > 100,
            "Mara stands in front of the window: {}",
            count(&body)
        );
        let dry = shot(&room(true, DARK, true, None));
        let wet = shot(&room(true, DARK, true, Some(rain(1))));
        let drops = diff_mask(&dry, &wet, 6);
        assert!(count(&drops) > 100, "rain still visible around her");
        let on = |r: i32| {
            let core = grow(&body, w, r, true);
            drops.iter().zip(&core).filter(|(d, m)| **d && **m).count()
        };
        let (r1, r4) = (on(1), on(4));
        let interior = count(&grow(&body, w, 4, true));
        assert!(
            interior > 50,
            "her silhouette interior is measured: {interior}"
        );
        assert_eq!(
            r4, 0,
            "depth occlusion: no rain inside Mara ({r1} rim pixels)"
        );
        // Antialiasing and bloom sample neighbours across the silhouette edge only.
        assert!(r1 * 50 <= count(&body), "rain on Mara's rim: {r1}");
    }

    /// The scene of `crates/luro-mcp/studio/hotel-storm.json` (meshes, cameras, actors, stage
    /// and atmosphere of the saving request; the point lamp is omitted).
    fn hotel_storm(facade: Option<[f32; 4]>, volumes: &[&str]) -> SceneDocument {
        let ex: serde_json::Value =
            serde_json::from_str(include_str!("../../luro-mcp/studio/hotel-storm.json")).unwrap();
        let reqs = ex["requests"].as_array().unwrap();
        let f = |v: &serde_json::Value| v.as_f64().unwrap() as f32;
        let f3 = |v: &serde_json::Value| [f(&v[0]), f(&v[1]), f(&v[2])];
        let mut d = SceneDocument::default_starter(SceneMode::D3);
        for r in reqs.iter().filter(|r| r["tool"] == "luro_spawn_entity") {
            let a = &r["arguments"];
            let Some(uri) = a["mesh_uri"].as_str() else {
                continue;
            };
            let name = a["name"].as_str().unwrap();
            let mut e = EntityBlueprint::new(name);
            let p = f3(&a["position"]);
            e.transform = Transform3D::from_xyz(p[0], p[1], p[2]);
            if a["scale"].is_array() {
                e.transform.scale = Vec3::from_array(f3(&a["scale"]));
            }
            let mut color = a["base_color"]
                .as_array()
                .map(|c| [f(&c[0]), f(&c[1]), f(&c[2]), f(&c[3])])
                .unwrap_or([1.; 4]);
            if name == "NightFacade" {
                color = facade.unwrap_or(color);
            }
            e.mesh = Some(MeshComponent::primitive(uri, color));
            d.entities.push(e);
        }
        let save = &reqs.last().unwrap()["arguments"];
        assert_eq!(save["preview"], false);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = save["cameras"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| CinematicKeyframe {
                time: f(&c["time"]),
                camera_pos: f3(&c["camera_pos"]),
                camera_target: f3(&c["camera_target"]),
                fov_degrees: f(&c["fov_degrees"]),
                weather: None,
                subtitle: String::new(),
            })
            .collect();
        t.actors = save["actors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| ActorTrack {
                target: a["target"].as_str().unwrap().into(),
                keys: a["keys"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|k| ActorKey {
                        time: f(&k["time"]),
                        position: f3(&k["position"]),
                        yaw: f(&k["yaw"]),
                        clip: "Idle".into(),
                        speed: 1.,
                        ease: false,
                    })
                    .collect(),
            })
            .collect();
        t.cuts.clear();
        t.effects.clear();
        d.cinematic_track = Some(t);
        d.cinema_stage = Some(serde_json::from_value(save["stage"].clone()).unwrap());
        let mut a: StageAtmosphere = serde_json::from_value(save["atmosphere"].clone()).unwrap();
        a.volumes.retain(|v| volumes.contains(&v.name.as_str()));
        d.cinema_atmosphere = Some(a);
        d
    }

    #[test]
    fn hotel_storm_example_keeps_the_room_and_faces_dry() {
        let frame = |d: &SceneDocument| shots(d, &[3.]).remove(0);
        let seal = |mut d: SceneDocument| {
            d.entities.push(cube(
                "Pane",
                [1.5, 1.6, 2.2],
                [1.2, 1.2, 0.2],
                [0.9, 0.9, 0.9],
            ));
            d
        };
        let dry = frame(&hotel_storm(None, &[]));
        let w = dry.width();
        // Everything seen through the opening (facade and outdoor starter props), nothing else.
        let window = diff_mask(&dry, &frame(&seal(hotel_storm(None, &[]))), 20);
        assert!(
            count(&window) > 500,
            "the window is in frame: {}",
            count(&window)
        );
        let wet = frame(&hotel_storm(None, &["Rain"]));
        let drops = diff_mask(&dry, &wet, 6);
        let n = count(&drops);
        assert!(n > 100, "rain is visible through the window: {n}");
        let near = grow(&window, w, 2, false);
        let stray = drops.iter().zip(&near).filter(|(d, w)| **d && !**w).count();
        assert!(
            stray * 100 <= n,
            "rain drawn inside the dry room or on Mara: {stray} of {n}"
        );
        let sealed_dry = frame(&seal(hotel_storm(None, &[])));
        let sealed_wet = frame(&seal(hotel_storm(None, &["Rain"])));
        let leaked = count(&diff_mask(&sealed_dry, &sealed_wet, 6));
        assert!(
            leaked < 5,
            "closing the window keeps every drop outside: {leaked}"
        );
        let dusty = frame(&hotel_storm(None, &["Dust"]));
        assert!(
            count(&diff_mask(&dry, &dusty, 4)) > 10,
            "dust motes are drawn in the lamp corner"
        );
    }

    #[test]
    fn particles_seek_exactly_move_with_time_and_follow_the_seed() {
        let d = room(true, DARK, false, Some(rain(1)));
        let alone = shots(&d, &[1.]);
        let batch = shots(&d, &[0.5, 1., 2.]);
        assert!(
            alone[0] == batch[1],
            "a frame does not depend on earlier frames"
        );
        assert!(batch[0] != batch[1] && batch[1] != batch[2], "rain moves");
        let reseeded = shots(&room(true, DARK, false, Some(rain(2))), &[1.]);
        assert!(reseeded[0] != alone[0], "the seed changes the pattern");
    }

    #[test]
    fn depth_fog_grows_with_distance_thins_with_height_and_respects_start() {
        let none = shot(&room(true, DARK, false, None));
        let w = none.width();
        let window = diff_mask(
            &shot(&room(true, [0.9, 0.05, 0.05], false, None)),
            &shot(&room(true, [0.05, 0.05, 0.9], false, None)),
            20,
        );
        let wall = grow(&window, w, 6, false)
            .iter()
            .map(|v| !v)
            .collect::<Vec<_>>();
        let window_core = grow(&window, w, 2, true);
        let uniform = shot(&room(true, DARK, false, Some(fog(0., 0.))));
        let (near, far) = (
            mean_diff(&none, &uniform, &wall),
            mean_diff(&none, &uniform, &window_core),
        );
        assert!(near > 5., "fog changes the near wall: {near}");
        assert!(
            far > near * 1.2,
            "the far backdrop is fogged more: {near} {far}"
        );
        assert!(
            shot(&room(true, DARK, false, Some(fog(0., 900.)))) == none,
            "fog starting beyond the set changes nothing"
        );
        let rows = |img: &image::RgbaImage, lo: u32, hi: u32| {
            let mask: Vec<bool> = (0..img.height())
                .flat_map(|y| (0..w).map(move |_| y >= lo && y < hi))
                .zip(&wall)
                .map(|(r, m)| r && *m)
                .collect();
            mean_diff(&none, img, &mask)
        };
        let h = none.height();
        let falloff = shot(&room(true, DARK, false, Some(fog(1.2, 0.))));
        let ratio =
            |img: &image::RgbaImage| rows(img, h * 2 / 3, h) / rows(img, 0, h / 3).max(0.01);
        assert!(
            ratio(&falloff) > ratio(&uniform) * 1.5,
            "height falloff thins fog upward: {} vs {}",
            ratio(&falloff),
            ratio(&uniform)
        );
    }
}
