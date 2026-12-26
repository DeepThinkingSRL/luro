//! Scene geometry for the opt-in intelligent director of `luro_direct_3d`.
//!
//! Static scene meshes become occluders the camera may neither enter nor look through:
//! `builtin://cube` entities are exact oriented boxes (the unit cube under the entity's
//! world transform, as the renderer draws it) and other built-in static meshes use the
//! renderer's own triangles under the same transform. Skinned characters, project GLBs and
//! procedural terrain are not modelled; they are listed in `ignored` so reports stay honest.
//! Actor faces are measured from the final drawn pose (the head bone of the shared pose
//! function) at fixed timeline samples. Everything is deterministic and bounded.
use glam::{Mat4, Vec3};
use luro_core::{ActorTrack, CinematicKeyframe, CinematicTrack, GlobalTransform, SceneDocument};

/// Triangle budget over all mesh occluders; meshes past it are ignored and reported.
pub const MAX_TRIANGLES: usize = 200_000;
/// Static entities considered as occluders, in scene order.
pub const MAX_OCCLUDERS: usize = 1024;
/// Seconds between measured face samples.
pub const FACE_STEP: f32 = 0.25;
const MAX_FACE_SAMPLES: usize = 241;
/// Eye level above the drawn head joint, in metres of the actor scale.
pub const EYE_ABOVE_HEAD_JOINT: f32 = 0.06;

#[derive(Debug, Clone)]
pub enum Shape {
    /// World transform of the unit cube `[-0.5, 0.5]^3`, its inverse and axis scales.
    Box {
        inverse: Mat4,
        scale: Vec3,
    },
    /// World-space triangles with their bounds.
    Mesh {
        triangles: Vec<[Vec3; 3]>,
        min: Vec3,
        max: Vec3,
    },
}

#[derive(Debug, Clone)]
pub struct Occluder {
    pub name: String,
    pub shape: Shape,
}

impl Occluder {
    /// An exact box: the unit cube transformed by `world` (`None` when degenerate).
    pub fn cube(name: impl Into<String>, world: Mat4) -> Option<Self> {
        let scale = Vec3::new(
            world.x_axis.truncate().length(),
            world.y_axis.truncate().length(),
            world.z_axis.truncate().length(),
        );
        if !world.is_finite() || scale.min_element() < 1e-5 {
            return None;
        }
        Some(Self {
            name: name.into(),
            shape: Shape::Box {
                inverse: world.inverse(),
                scale,
            },
        })
    }

    /// Indexed local triangles moved to world space by `world`.
    pub fn mesh(
        name: impl Into<String>,
        world: Mat4,
        positions: &[[f32; 3]],
        indices: &[u32],
    ) -> Option<Self> {
        let p = |i: u32| {
            positions
                .get(i as usize)
                .map(|v| world.transform_point3(Vec3::from_array(*v)))
        };
        let triangles: Vec<[Vec3; 3]> = indices
            .chunks_exact(3)
            .filter_map(|c| Some([p(c[0])?, p(c[1])?, p(c[2])?]))
            .filter(|t| t.iter().all(|v| v.is_finite()))
            .collect();
        let first = triangles.first()?[0];
        let (min, max) = triangles
            .iter()
            .flatten()
            .fold((first, first), |(a, b), v| (a.min(*v), b.max(*v)));
        Some(Self {
            name: name.into(),
            shape: Shape::Mesh {
                triangles,
                min,
                max,
            },
        })
    }

    pub fn triangle_count(&self) -> usize {
        match &self.shape {
            Shape::Box { .. } => 12,
            Shape::Mesh { triangles, .. } => triangles.len(),
        }
    }

    /// Whether the segment `a b` touches the surface or interior.
    pub fn hits(&self, a: Vec3, b: Vec3) -> bool {
        match &self.shape {
            Shape::Box { inverse, .. } => segment_box(
                inverse.transform_point3(a),
                inverse.transform_point3(b),
                Vec3::splat(-0.5),
                Vec3::splat(0.5),
            ),
            Shape::Mesh {
                triangles,
                min,
                max,
            } => {
                segment_box(a, b, *min - 1e-4, *max + 1e-4)
                    && triangles.iter().any(|t| segment_triangle(a, b, t))
            }
        }
    }

    /// Whether `p` lies inside the shape or closer than `clearance` metres to it.
    pub fn encloses(&self, p: Vec3, clearance: f32) -> bool {
        match &self.shape {
            Shape::Box { inverse, scale, .. } => {
                let l = inverse.transform_point3(p);
                let pad = Vec3::splat(clearance) / *scale;
                (l.abs() - pad).cmple(Vec3::splat(0.5)).all()
            }
            Shape::Mesh {
                triangles,
                min,
                max,
            } => {
                p.cmpge(*min - clearance).all()
                    && p.cmple(*max + clearance).all()
                    && triangles
                        .iter()
                        .any(|t| closest_on_triangle(p, t).distance(p) < clearance)
            }
        }
    }
}

/// Segment against an axis-aligned box (slab test).
fn segment_box(a: Vec3, b: Vec3, lo: Vec3, hi: Vec3) -> bool {
    let d = b - a;
    let (mut t0, mut t1) = (0f32, 1f32);
    for k in 0..3 {
        if d[k].abs() < 1e-9 {
            if a[k] < lo[k] || a[k] > hi[k] {
                return false;
            }
            continue;
        }
        let (mut u, mut v) = ((lo[k] - a[k]) / d[k], (hi[k] - a[k]) / d[k]);
        if u > v {
            std::mem::swap(&mut u, &mut v);
        }
        t0 = t0.max(u);
        t1 = t1.min(v);
        if t0 > t1 {
            return false;
        }
    }
    true
}

/// Moller-Trumbore intersection restricted to the segment.
fn segment_triangle(a: Vec3, b: Vec3, t: &[Vec3; 3]) -> bool {
    let d = b - a;
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = d.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-12 {
        return false;
    }
    let inv = 1. / det;
    let s = a - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = d.dot(q) * inv;
    if v < 0. || u + v > 1. {
        return false;
    }
    (0.0..=1.0).contains(&(e2.dot(q) * inv))
}

/// Closest point of a triangle to `p` (Ericson, Real-Time Collision Detection 5.1.5).
fn closest_on_triangle(p: Vec3, t: &[Vec3; 3]) -> Vec3 {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0. && d2 <= 0. {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0. && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0. && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && d4 - d3 >= 0. && d5 - d6 >= 0. {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1. / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Occluders, measured faces and what could not be modelled.
#[derive(Debug, Clone, Default)]
pub struct Geometry {
    pub occluders: Vec<Occluder>,
    /// Measured eye points per actor, in the order of the actor list: `(time, world point)`.
    pub faces: Vec<Vec<(f32, Vec3)>>,
    /// Static meshes that are drawn but not tested, with the reason.
    pub ignored: Vec<String>,
}

impl Geometry {
    /// First occluder the segment touches.
    pub fn obstruction(&self, a: Vec3, b: Vec3) -> Option<&str> {
        self.occluders
            .iter()
            .find(|o| o.hits(a, b))
            .map(|o| o.name.as_str())
    }

    /// First occluder that contains `p` or is closer than `clearance`.
    pub fn enclosing(&self, p: Vec3, clearance: f32) -> Option<&str> {
        self.occluders
            .iter()
            .find(|o| o.encloses(p, clearance))
            .map(|o| o.name.as_str())
    }

    /// Measured eye point of actor `i` at `t`, linearly interpolated between samples.
    pub fn face(&self, i: usize, t: f32) -> Option<Vec3> {
        let s = self.faces.get(i)?;
        let k = s.partition_point(|(st, _)| *st <= t);
        match (k.checked_sub(1).and_then(|j| s.get(j)), s.get(k)) {
            (Some(a), Some(b)) => {
                let u = ((t - a.0) / (b.0 - a.0).max(1e-6)).clamp(0., 1.);
                Some(a.1.lerp(b.1, u))
            }
            (Some(a), None) => Some(a.1),
            (None, Some(b)) => Some(b.1),
            (None, None) => None,
        }
    }
}

/// The renderer's mesh for a static built-in URI, with the same parameters it uploads.
fn builtin_mesh(uri: &str) -> Option<luro_render::mesh::MeshData> {
    use luro_render::mesh::*;
    Some(match uri {
        "builtin://plane" | "builtin://water" => plane(),
        "builtin://sphere" => sphere(20, 14),
        "builtin://capsule" => capsule(0.35, 0.5, 18, 7),
        "builtin://pyramid" => pyramid(),
        "builtin://pine_tree" => stylized_pine_tree(),
        "builtin://crystal" => stylized_crystal(),
        "builtin://ruin_arch" => stylized_ruin_arch(),
        "builtin://sentinel" => stylized_sentinel(),
        "builtin://house" => stylized_house(),
        "builtin://tower" => stylized_tower(),
        "builtin://rock" => stylized_rock(),
        "builtin://chest" => stylized_chest(),
        "builtin://crate_wood" => stylized_crate(),
        _ => return None,
    })
}

/// Occluders and measured actor faces of `doc` for the directed `actors`.
///
/// Actor entities and entities worn as attachments move with the take and are not static;
/// other actors are handled as bodies by the director itself.
pub fn from_scene(
    doc: &SceneDocument,
    actors: &[ActorTrack],
    duration: f32,
) -> Result<Geometry, String> {
    let mut geometry = static_occluders(doc, actors);
    geometry.faces = measure_faces(doc, actors, duration);
    Ok(geometry)
}

/// Static occluders of `doc` and what was ignored, without measuring faces. Actor entities
/// of `actors` and worn attachments move with the take and are left out.
pub fn static_occluders(doc: &SceneDocument, actors: &[ActorTrack]) -> Geometry {
    let world = luro_core::LuroWorld::from_scene(doc);
    let moving = |name: &str| {
        actors.iter().any(|a| a.target == name) || doc.attachments.iter().any(|a| a.entity == name)
    };
    let mut geometry = Geometry::default();
    let mut triangles = 0usize;
    for bp in &doc.entities {
        let Some(mesh) = &bp.mesh else { continue };
        if moving(&bp.name) {
            continue;
        }
        if geometry.occluders.len() >= MAX_OCCLUDERS {
            geometry
                .ignored
                .push(format!("{}: over {MAX_OCCLUDERS} occluders", bp.name));
            continue;
        }
        let global = world
            .entity_by_uuid(bp.uuid)
            .and_then(|e| world.ecs.get::<&GlobalTransform>(e).ok().map(|g| g.0))
            .unwrap_or_else(|| bp.transform.to_matrix());
        let uri = mesh.mesh_uri.as_str();
        let occluder = if uri == "builtin://cube" {
            Occluder::cube(&bp.name, global)
        } else if let Some(data) = builtin_mesh(uri) {
            let positions: Vec<[f32; 3]> = data.vertices.iter().map(|v| v.position).collect();
            Occluder::mesh(&bp.name, global, &positions, &data.indices)
        } else {
            geometry
                .ignored
                .push(format!("{}: {uri} is not a modelled static mesh", bp.name));
            continue;
        };
        let Some(occluder) = occluder else {
            geometry
                .ignored
                .push(format!("{}: degenerate transform", bp.name));
            continue;
        };
        if triangles + occluder.triangle_count() > MAX_TRIANGLES {
            geometry.ignored.push(format!(
                "{}: over the {MAX_TRIANGLES} triangle budget",
                bp.name
            ));
            continue;
        }
        triangles += occluder.triangle_count();
        geometry.occluders.push(occluder);
    }
    geometry
}

/// Eye points of each directed actor from the final drawn pose, every [`FACE_STEP`] seconds.
/// Actors without a loadable rig or drawn pose get no samples (the director then uses its
/// classic head height).
pub fn measure_faces(
    doc: &SceneDocument,
    actors: &[ActorTrack],
    duration: f32,
) -> Vec<Vec<(f32, Vec3)>> {
    if actors.is_empty() || !(duration.is_finite() && duration > 0.) {
        return vec![Vec::new(); actors.len()];
    }
    let mut probe = doc.clone();
    let still = |time: f32| CinematicKeyframe {
        time,
        camera_pos: [0., 1.5, 5.],
        camera_target: [0., 1., 0.],
        fov_degrees: 40.,
        weather: None,
        subtitle: String::new(),
    };
    let mut track = probe
        .cinematic_track
        .take()
        .unwrap_or_else(CinematicTrack::preset_boss_reveal);
    track.keyframes = vec![still(0.), still(duration)];
    track.actors = actors.to_vec();
    track.cuts.clear();
    probe.cinematic_track = Some(track);
    let world = luro_core::LuroWorld::from_scene(&probe);
    let mut cache = luro_render::attach::RigCache::new();
    let mut clips = luro_render::attach::MotionClips::new();
    let count = ((duration / FACE_STEP).ceil() as usize + 1).min(MAX_FACE_SAMPLES);
    let times: Vec<f32> = (0..count)
        .map(|i| (i as f32 * duration / (count - 1).max(1) as f32).min(duration))
        .collect();
    actors
        .iter()
        .map(|actor| {
            let mut out = Vec::new();
            for &t in &times {
                let Some((uri, model, pose)) = luro_render::attach::drawn_pose(
                    &world,
                    t,
                    &mut cache,
                    &mut clips,
                    &actor.target,
                ) else {
                    return Vec::new();
                };
                let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()) else {
                    return Vec::new();
                };
                let bone = rig
                    .bones
                    .iter()
                    .find(|b| b.name == "Head")
                    .or_else(|| {
                        rig.bones
                            .iter()
                            .find(|b| b.name.to_ascii_lowercase().ends_with("head"))
                    })
                    .map(|b| b.name.clone());
                let Some(head) =
                    bone.and_then(|b| luro_render::attach::bone_world(rig, Some(&pose), &b))
                else {
                    return Vec::new();
                };
                let joint = (model * head).w_axis.truncate();
                let up = model.y_axis.truncate().length() * EYE_ABOVE_HEAD_JOINT;
                out.push((t, joint + Vec3::Y * up));
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Quat;

    #[test]
    fn boxes_use_the_full_world_transform() {
        // A 0.4 x 3 x 0.4 pillar at x = 2, rotated 45 degrees about Y.
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(0.4, 3., 0.4),
            Quat::from_rotation_y(45f32.to_radians()),
            Vec3::new(2., 1.5, 0.),
        );
        let pillar = Occluder::cube("Pillar", world).unwrap();
        assert!(pillar.hits(Vec3::new(2., 1., -5.), Vec3::new(2., 1., 5.)));
        // The rotated corner reaches 0.283 m from the axis; 0.25 m off along X still hits.
        assert!(pillar.hits(Vec3::new(2.25, 1., -5.), Vec3::new(2.25, 1., 5.)));
        assert!(!pillar.hits(Vec3::new(2.3, 1., -5.), Vec3::new(2.3, 1., 5.)));
        assert!(
            !pillar.hits(Vec3::new(2., 3.2, -5.), Vec3::new(2., 3.2, 5.)),
            "above the top"
        );
        assert!(
            !pillar.hits(Vec3::new(2., 1., -5.), Vec3::new(2., 1., -1.)),
            "stops short"
        );
        assert!(pillar.encloses(Vec3::new(2., 1., 0.), 0.));
        assert!(pillar.encloses(Vec3::new(2., 1., 0.4), 0.2));
        assert!(!pillar.encloses(Vec3::new(2., 1., 0.6), 0.2));
        assert!(Occluder::cube("Flat", Mat4::from_scale(Vec3::new(1., 0., 1.))).is_none());
    }

    #[test]
    fn mesh_triangles_block_and_enclose() {
        let plane = luro_render::mesh::plane();
        let positions: Vec<[f32; 3]> = plane.vertices.iter().map(|v| v.position).collect();
        // A 4 m square wall facing +Z at z = 1, made by rotating the ground plane upright.
        let world = Mat4::from_scale_rotation_translation(
            Vec3::new(4., 1., 4.),
            Quat::from_rotation_x(90f32.to_radians()),
            Vec3::new(0., 1., 1.),
        );
        let wall = Occluder::mesh("Wall", world, &positions, &plane.indices).unwrap();
        assert_eq!(wall.triangle_count(), 2);
        assert!(wall.hits(Vec3::new(0., 1., 3.), Vec3::new(0., 1., 0.)));
        assert!(
            !wall.hits(Vec3::new(3., 1., 3.), Vec3::new(3., 1., 0.)),
            "beside the wall"
        );
        assert!(wall.encloses(Vec3::new(0., 1., 1.1), 0.2));
        assert!(!wall.encloses(Vec3::new(0., 1., 1.5), 0.2));
        let geo = Geometry {
            occluders: vec![wall],
            faces: vec![vec![(0., Vec3::ZERO), (1., Vec3::X)]],
            ignored: vec![],
        };
        assert_eq!(
            geo.obstruction(Vec3::new(0., 1., 3.), Vec3::new(0., 1., 0.)),
            Some("Wall")
        );
        assert_eq!(geo.face(0, 0.5), Some(Vec3::new(0.5, 0., 0.)));
        assert_eq!(geo.face(0, 9.), Some(Vec3::X));
        assert_eq!(geo.face(1, 0.), None);
    }
}
