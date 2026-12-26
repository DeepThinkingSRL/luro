//! Opt-in dynamic lower garment fit (`CinematicTrack.garments`, Cinema 47c).
//!
//! Skinning a long coat to the thighs makes its lower panels rotate with each leg: when a
//! thigh lifts, triangles flare out angularly at the hem and the trousers still poke through
//! where the panels open. For an actor listed in the track's garments, every frame:
//!
//! 1. the selected lower band of the garment (glTF materials by index or name, between
//!    `above_hip` above the hip joints and the hem or `below_hip`, without vertices weighted
//!    to the arm chains, so sleeves and upper parts are untouched) is rebuilt from its rest
//!    shape carried rigidly by the posed pelvis, dropping inherited thigh rotations;
//! 2. the final skinned leg vertices (after IK, footing and stride) are brought into the
//!    pelvis bind frame and binned by depth below the band top and angle around the pelvis
//!    axis; where a leg reaches past the innermost shell (less `clearance`, or past its own
//!    rest radius when it already did at rest) the band is widened by that amount;
//! 3. the widening is dilated, carried down toward the hem (a pushed panel keeps hanging
//!    out), blurred around and along the band, capped at `max_flare`, sampled bilinearly per
//!    vertex and applied radially to every shell alike, so layers keep their order and no
//!    seam opens; the hem is lifted a little to keep the waist-to-hem length;
//! 4. the fit eases in over `anchor` metres below the band top so the waist stays attached
//!    and is blended with the original skinning by `strength`;
//! 5. each fitted point is turned back into a bind-space position (and normal) through the
//!    inverse of the vertex's own blended skin matrix, so ordinary linear blend skinning with
//!    the same pose (GPU vertex shader, shadow and mirror passes, CPU audits) yields it.
//!
//! It is a pure function of the final pose: deterministic per seek, no simulation or cache of
//! past frames. Work per frame is bounded by the band vertices, at most [`MAX_LEG_POINTS`]
//! leg vertices and a fixed grid. Source assets and shared buffers are never modified.
use crate::material_render::{primitive_ranges, PrimitiveRange};
use crate::skeleton::SkinnedVertex;
use crate::SkinnedAsset;
use glam::{Mat3, Mat4, Vec3};
use luro_core::acting::Limb;
use luro_core::garment::{GarmentFitTrack, GarmentMaterial};
use luro_core::CinematicTrack;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, OnceLock};

/// Angular bins around the pelvis axis.
const ANGLES: usize = 48;
/// Depth bins from the band top to the hem.
const LEVELS: usize = 16;
/// Leg vertices tested per frame; more are subsampled evenly.
pub const MAX_LEG_POINTS: usize = 1500;
/// Garment band vertices fitted per actor.
pub const MAX_BAND_VERTICES: usize = 20_000;
/// Leg vertices up to this far below the hem are watched (a lifting knee enters the band).
const KNEE_MARGIN: f32 = 0.35;
/// Share of skin weight on arm chains above which a garment vertex is a sleeve.
const SLEEVE_WEIGHT: f32 = 0.3;
/// Share of skin weight on the leg chains from which a vertex is a leg vertex.
const LEG_WEIGHT: f32 = 0.2;
/// Fraction of the widening kept per depth bin as it is carried toward the hem.
const CARRY: f32 = 0.93;
/// Over-reach applied to the measured need, compensating the final smoothing.
const GAIN: f32 = 1.15;
/// Prepared selections kept (keyed by model and settings).
const PREPARED_CACHE: usize = 32;

/// Rest data of one actor's fitted band, computed once per model and settings.
#[derive(Debug, Clone)]
pub struct Prepared {
    hips: usize,
    /// Bind-space midpoint of the two hip joints.
    center: Vec3,
    /// Bind height of the band top and band height, metres.
    top: f32,
    height: f32,
    band: Vec<u32>,
    legs: Vec<u32>,
    /// Innermost garment radius per bin (rest).
    inner: Vec<f32>,
    /// Outermost leg radius per bin (rest).
    rest_legs: Vec<f32>,
    /// Convex hull radius of `inner` per bin, level by level.
    inner_hull: Vec<f32>,
    /// Convex hull polygon of `inner`, per level.
    inner_polys: Vec<Vec<glam::Vec2>>,
    /// Per band vertex, 0 at a border with excluded garment vertices up to 1 four edges away.
    free: Vec<f32>,
}

/// Bind-space replacement of one vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Override {
    pub index: u32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// Result of fitting one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fitted {
    pub overrides: Vec<Override>,
    /// Largest radial widening applied, metres.
    pub max_widening: f32,
    /// Band vertices left on their original skinning (singular skin matrix).
    pub skipped: usize,
}

fn matches(list: &[GarmentMaterial], r: &PrimitiveRange) -> bool {
    list.iter().any(|m| match m {
        GarmentMaterial::Index(i) => r.material_index == Some(*i),
        GarmentMaterial::Name(n) => r.material_name.as_deref() == Some(n.as_str()),
    })
}

/// Bones at or below any of `roots`.
fn below(rig: &SkinnedAsset, roots: &[usize]) -> Vec<bool> {
    (0..rig.bones.len())
        .map(|mut i| {
            for _ in 0..=rig.bones.len() {
                if roots.contains(&i) {
                    return true;
                }
                match rig.bones[i].parent {
                    Some(p) => i = p,
                    None => return false,
                }
            }
            false
        })
        .collect()
}

fn share(v: &SkinnedVertex, set: &[bool]) -> f32 {
    let (mut on, mut all) = (0f32, 0f32);
    for k in 0..4 {
        let w = v.weights[k];
        if w > 0. {
            all += w;
            if set.get(v.joints[k] as usize).copied().unwrap_or(false) {
                on += w;
            }
        }
    }
    if all > 1e-6 {
        on / all
    } else {
        0.
    }
}

/// Normalized blended skin matrix of a vertex, as the GPU vertex shader builds it.
fn blend(pose: &[Mat4], v: &SkinnedVertex) -> Mat4 {
    let (mut acc, mut sum) = (Mat4::ZERO, 0f32);
    for k in 0..4 {
        let w = v.weights[k];
        if w > 0. {
            if let Some(m) = pose.get(v.joints[k] as usize) {
                acc += *m * w;
                sum += w;
            }
        }
    }
    if sum > 1e-6 {
        acc * (1. / sum)
    } else {
        Mat4::IDENTITY
    }
}

fn bin(height: f32, depth: f32, angle: f32) -> (f32, f32) {
    let l = (depth / height).clamp(0., 1.) * (LEVELS - 1) as f32;
    let a = (angle + PI) / TAU * ANGLES as f32;
    (l, a.rem_euclid(ANGLES as f32))
}

/// Angle of the centre of angular bin `a`.
fn angle_of(a: usize) -> f32 {
    (a as f32 + 0.5) / ANGLES as f32 * TAU - PI
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// Radius, at every bin centre, of the convex hull of one level's polar samples `r`: the
/// shape of fabric pulled taut around what it must enclose.
fn hull(r: &[f32]) -> Vec<f32> {
    let h = hull_poly(r);
    if h.len() < 3 {
        return r.to_vec();
    }
    (0..ANGLES)
        .map(|a| radius(&h, angle_of(a)).max(r[a]))
        .collect()
}

/// Direction of angle `t` around the pelvis axis in the horizontal (x, z) plane.
fn dir(t: f32) -> glam::Vec2 {
    glam::Vec2::new(t.sin(), t.cos())
}

/// Distance from the axis to the convex polygon `h` along angle `t` (0 if none).
fn radius(h: &[glam::Vec2], t: f32) -> f32 {
    let d = dir(t);
    let mut best = 0f32;
    for k in 0..h.len() {
        let (p, q) = (h[k], h[(k + 1) % h.len()]);
        let e = q - p;
        let den = d.perp_dot(e);
        if den.abs() < 1e-12 {
            continue;
        }
        let s = p.perp_dot(e) / den;
        let u = p.perp_dot(d) / den;
        if (-1e-5..=1. + 1e-5).contains(&u) && s > 0. {
            best = best.max(s);
        }
    }
    best
}

/// Convex hull (counter-clockwise) of one level's polar samples `r` at the bin centres.
fn hull_poly(r: &[f32]) -> Vec<glam::Vec2> {
    use glam::Vec2;
    let pts: Vec<Vec2> = (0..ANGLES)
        .map(|a| dir(angle_of(a)) * r[a].max(1e-4))
        .collect();
    let mut idx: Vec<usize> = (0..ANGLES).collect();
    idx.sort_by(|&i, &j| {
        pts[i]
            .x
            .total_cmp(&pts[j].x)
            .then(pts[i].y.total_cmp(&pts[j].y))
    });
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a - o).perp_dot(b - o);
    let chain = |order: &mut dyn Iterator<Item = &usize>| {
        let mut h: Vec<Vec2> = Vec::new();
        for &i in order {
            while h.len() >= 2 && cross(h[h.len() - 2], h[h.len() - 1], pts[i]) <= 0. {
                h.pop();
            }
            h.push(pts[i]);
        }
        h.pop();
        h
    };
    let mut h = chain(&mut idx.iter());
    h.extend(chain(&mut idx.iter().rev()));
    h
}

fn cell(l: f32, a: f32) -> usize {
    (l.round() as usize).min(LEVELS - 1) * ANGLES + (a.floor() as usize) % ANGLES
}

impl Prepared {
    /// Selects the band and leg vertices of `rig` for `s` (see the module docs).
    pub fn new(
        rig: &SkinnedAsset,
        ranges: &[PrimitiveRange],
        s: &GarmentFitTrack,
    ) -> Result<Self, String> {
        let l = rig
            .chain(Limb::LeftLeg)
            .ok_or("no left leg chain (thigh, shin, foot)")?;
        let r = rig
            .chain(Limb::RightLeg)
            .ok_or("no right leg chain (thigh, shin, foot)")?;
        let hips = rig.bones[l[0]]
            .parent
            .filter(|p| rig.bones[r[0]].parent == Some(*p))
            .ok_or("the thighs need a common pelvis parent")?;
        let joint = |i: usize| rig.bones[i].inverse_bind_matrix.inverse().w_axis.truncate();
        let center = (joint(l[0]) + joint(r[0])) * 0.5;
        let legs_set = below(rig, &[l[0], r[0]]);
        let arms: Vec<usize> = [Limb::LeftArm, Limb::RightArm]
            .iter()
            .filter_map(|&a| rig.chain(a).map(|c| c[0]))
            .collect();
        let arm_set = below(rig, &arms);
        let select = |list: &[GarmentMaterial]| {
            let mut out = HashSet::new();
            for r in ranges.iter().filter(|r| matches(list, r)) {
                let (a, b) = (r.start as usize, (r.start + r.count) as usize);
                out.extend(rig.indices.get(a..b).unwrap_or_default().iter().copied());
            }
            out
        };
        let garment = select(&s.garment);
        if garment.is_empty() {
            return Err("no primitive uses the garment materials".into());
        }
        let y = |v: u32| rig.vertices[v as usize].base.position[1];
        let candidates: Vec<u32> = {
            let mut c: Vec<u32> = garment
                .iter()
                .copied()
                .filter(|&v| share(&rig.vertices[v as usize], &arm_set) < SLEEVE_WEIGHT)
                .collect();
            c.sort_unstable();
            c
        };
        let top = center.y + s.above_hip;
        let lowest = candidates
            .iter()
            .map(|&v| y(v))
            .fold(f32::INFINITY, f32::min);
        let below_hip = s.below_hip.unwrap_or(center.y - lowest).max(0.05);
        let bottom = center.y - below_hip;
        let band: Vec<u32> = candidates
            .into_iter()
            .filter(|&v| (bottom - 1e-4..=top).contains(&y(v)))
            .collect();
        if band.is_empty() {
            return Err("no garment vertex lies in the band below the hips".into());
        }
        if band.len() > MAX_BAND_VERTICES {
            return Err(format!(
                "the garment band has {} vertices; at most {MAX_BAND_VERTICES} are fitted",
                band.len()
            ));
        }
        let leg_source: Vec<u32> = if s.legs.is_empty() {
            (0..rig.vertices.len() as u32)
                .filter(|v| !garment.contains(v))
                .collect()
        } else {
            let mut l: Vec<u32> = select(&s.legs).into_iter().collect();
            l.sort_unstable();
            l
        };
        let legs: Vec<u32> = leg_source
            .into_iter()
            .filter(|&v| {
                share(&rig.vertices[v as usize], &legs_set) >= LEG_WEIGHT
                    && (bottom - KNEE_MARGIN..=top).contains(&y(v))
            })
            .collect();
        if legs.is_empty() {
            return Err("no leg vertices weighted to the thighs and shins near the band".into());
        }
        let step = legs.len().div_ceil(MAX_LEG_POINTS).max(1);
        let legs: Vec<u32> = legs.into_iter().step_by(step).collect();
        let height = (top - bottom).max(0.05);
        let mut p = Self {
            hips,
            center,
            top,
            height,
            band,
            legs,
            inner: vec![f32::INFINITY; LEVELS * ANGLES],
            rest_legs: vec![0.; LEVELS * ANGLES],
            inner_hull: Vec::new(),
            inner_polys: Vec::new(),
            free: Vec::new(),
        };
        // Graph distance from the band border inside the garment mesh.
        let slot: HashMap<u32, usize> = p.band.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let mut next: Vec<Vec<usize>> = vec![Vec::new(); p.band.len()];
        let mut hops = vec![u32::MAX; p.band.len()];
        for r in ranges.iter().filter(|r| matches(&s.garment, r)) {
            let (a, b) = (r.start as usize, (r.start + r.count) as usize);
            for t in rig.indices.get(a..b).unwrap_or_default().chunks_exact(3) {
                for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                    match (slot.get(&x), slot.get(&y)) {
                        (Some(&i), Some(&j)) => {
                            next[i].push(j);
                            next[j].push(i);
                        }
                        (Some(&i), None) | (None, Some(&i)) => hops[i] = 0,
                        _ => {}
                    }
                }
            }
        }
        let mut queue: std::collections::VecDeque<usize> =
            (0..hops.len()).filter(|&i| hops[i] == 0).collect();
        while let Some(i) = queue.pop_front() {
            for &j in &next[i] {
                if hops[j] == u32::MAX {
                    hops[j] = hops[i] + 1;
                    queue.push_back(j);
                }
            }
        }
        p.free = hops
            .iter()
            .map(|&h| {
                if h == u32::MAX {
                    1.
                } else {
                    smoothstep(h as f32 / 4.)
                }
            })
            .collect();
        for &v in &p.band {
            let d = Vec3::from_array(rig.vertices[v as usize].base.position) - center;
            let (l, a) = bin(height, top - d.y - center.y, d.x.atan2(d.z));
            let c = cell(l, a);
            p.inner[c] = p.inner[c].min(Vec3::new(d.x, 0., d.z).length());
        }
        // Bins without a garment vertex interpolate their level's filled bins around the
        // axis; levels without any vertex interpolate the filled levels above and below.
        for l in 0..LEVELS {
            let row: Vec<f32> = p.inner[l * ANGLES..(l + 1) * ANGLES].to_vec();
            let filled: Vec<usize> = (0..ANGLES).filter(|&a| row[a].is_finite()).collect();
            if filled.is_empty() {
                continue;
            }
            for a in 0..ANGLES {
                if row[a].is_finite() {
                    continue;
                }
                let prev = *filled
                    .iter()
                    .rev()
                    .find(|&&f| f < a)
                    .unwrap_or(filled.last().unwrap());
                let next = *filled.iter().find(|&&f| f > a).unwrap_or(&filled[0]);
                let span = (next + ANGLES - prev) % ANGLES;
                let u = ((a + ANGLES - prev) % ANGLES) as f32 / span.max(1) as f32;
                p.inner[l * ANGLES + a] = row[prev] * (1. - u) + row[next] * u;
            }
        }
        let rows: Vec<usize> = (0..LEVELS)
            .filter(|&l| p.inner[l * ANGLES].is_finite())
            .collect();
        if let (Some(&lo), Some(&hi)) = (rows.first(), rows.last()) {
            for l in 0..LEVELS {
                if p.inner[l * ANGLES].is_finite() {
                    continue;
                }
                let a0 = *rows.iter().rev().find(|&&r| r < l).unwrap_or(&lo);
                let b0 = *rows.iter().find(|&&r| r > l).unwrap_or(&hi);
                let u = if b0 > a0 {
                    (l - a0) as f32 / (b0 - a0) as f32
                } else {
                    0.
                };
                for a in 0..ANGLES {
                    p.inner[l * ANGLES + a] =
                        p.inner[a0 * ANGLES + a] * (1. - u) + p.inner[b0 * ANGLES + a] * u;
                }
            }
        }
        for _ in 0..ANGLES {
            let prev = p.inner.clone();
            let mut empty = false;
            for l in 0..LEVELS {
                for a in 0..ANGLES {
                    if prev[l * ANGLES + a].is_finite() {
                        continue;
                    }
                    let mut best = f32::INFINITY;
                    for (dl, da) in [(0i32, 1i32), (0, -1), (1, 0), (-1, 0)] {
                        let ll = l as i32 + dl;
                        if (0..LEVELS as i32).contains(&ll) {
                            let aa = (a as i32 + da).rem_euclid(ANGLES as i32) as usize;
                            best = best.min(prev[ll as usize * ANGLES + aa]);
                        }
                    }
                    p.inner[l * ANGLES + a] = best;
                    empty |= !best.is_finite();
                }
            }
            if !empty {
                break;
            }
        }
        for &v in &p.legs {
            let d = Vec3::from_array(rig.vertices[v as usize].base.position) - center;
            let depth = top - d.y - center.y;
            if (0. ..=height).contains(&depth) {
                let (l, a) = bin(height, depth, d.x.atan2(d.z));
                let c = cell(l, a);
                p.rest_legs[c] = p.rest_legs[c].max(Vec3::new(d.x, 0., d.z).length());
            }
        }
        for r in p.inner.iter_mut().filter(|r| !r.is_finite()) {
            *r = 0.;
        }
        p.inner_hull = p.inner.chunks(ANGLES).flat_map(hull).collect();
        p.inner_polys = p.inner.chunks(ANGLES).map(hull_poly).collect();
        Ok(p)
    }

    /// Band vertex indices (ascending).
    pub fn band(&self) -> &[u32] {
        &self.band
    }

    /// Bind-space overrides of the band for the final skin `pose` (rig space).
    pub fn fit(&self, rig: &SkinnedAsset, s: &GarmentFitTrack, pose: &[Mat4]) -> Fitted {
        let mut out = Fitted::default();
        let Some(ph) = pose.get(self.hips).copied() else {
            return out;
        };
        let inv = ph.inverse();
        if !inv.is_finite() {
            return out;
        }
        let n = LEVELS * ANGLES;
        let at = |g: &[f32], l: usize, a: i32| g[l * ANGLES + a.rem_euclid(ANGLES as i32) as usize];
        // 1. How far each leg reaches past the innermost shell, in the pelvis bind frame.
        let mut need = vec![0f32; n];
        for &v in &self.legs {
            let sv = &rig.vertices[v as usize];
            let p = Vec3::from_array(sv.base.position);
            let q = inv.transform_point3(blend(pose, sv).transform_point3(p));
            let d = q - self.center;
            let depth = self.top - q.y;
            if !d.is_finite() || !(0. ..=self.height).contains(&depth) {
                continue;
            }
            let (l, a) = bin(self.height, depth, d.x.atan2(d.z));
            let c = cell(l, a);
            let limit = (self.inner[c] - s.clearance).max(self.rest_legs[c]);
            need[c] = need[c].max(Vec3::new(d.x, 0., d.z).length() - limit);
        }
        // 2. Dilate, then carry down toward the hem: a pushed panel keeps hanging out.
        let mut grown = vec![0f32; n];
        for l in 0..LEVELS {
            for a in 0..ANGLES {
                let mut m = 0f32;
                for ll in l.saturating_sub(1)..=(l + 1).min(LEVELS - 1) {
                    for da in -1..=1 {
                        m = m.max(at(&need, ll, a as i32 + da));
                    }
                }
                grown[l * ANGLES + a] = m * GAIN;
            }
        }
        for l in 1..LEVELS {
            for a in 0..ANGLES {
                let up = grown[(l - 1) * ANGLES + a] * CARRY;
                let c = &mut grown[l * ANGLES + a];
                *c = c.max(up);
            }
        }
        // 3. Taut convex envelope per level, minus the rest envelope.
        let mut widen = vec![0f32; n];
        for l in 0..LEVELS {
            let row = l * ANGLES..(l + 1) * ANGLES;
            if grown[row.clone()].iter().all(|&g| g <= 0.) {
                continue;
            }
            let req: Vec<f32> = row.clone().map(|i| self.inner[i] + grown[i]).collect();
            for (k, h) in hull(&req).into_iter().enumerate() {
                let i = l * ANGLES + k;
                widen[i] = (h - self.inner_hull[i]).max(0.);
            }
        }
        // 4. Round the corners around and along the band, then bound it.
        for _ in 0..2 {
            let p = widen.clone();
            for l in 0..LEVELS {
                for a in 0..ANGLES {
                    let i = l * ANGLES + a;
                    widen[i] = 0.25 * at(&p, l, a as i32 - 1)
                        + 0.5 * p[i]
                        + 0.25 * at(&p, l, a as i32 + 1);
                }
            }
        }
        let p = widen.clone();
        for l in 0..LEVELS {
            for a in 0..ANGLES {
                let (up, dn) = (l.saturating_sub(1), (l + 1).min(LEVELS - 1));
                let i = l * ANGLES + a;
                widen[i] = 0.25 * p[up * ANGLES + a] + 0.5 * p[i] + 0.25 * p[dn * ANGLES + a];
            }
        }
        // Final taut envelope per level: hull of the smoothed requirement, capped.
        let polys: Vec<Option<Vec<glam::Vec2>>> = (0..LEVELS)
            .map(|l| {
                let row = l * ANGLES..(l + 1) * ANGLES;
                if widen[row.clone()].iter().all(|&w| w <= 0.) {
                    return None;
                }
                let req: Vec<f32> = row.map(|i| self.inner[i] + widen[i]).collect();
                Some(hull_poly(&req)).filter(|h| h.len() >= 3)
            })
            .collect();
        const FINE: usize = 4 * ANGLES;
        let fine: Vec<Option<Vec<f32>>> = polys
            .iter()
            .enumerate()
            .map(|(l, h)| {
                let h = h.as_ref()?;
                let mut r: Vec<f32> = (0..FINE)
                    .map(|j| {
                        let t = (j as f32 + 0.5) / FINE as f32 * TAU - PI;
                        let ri = radius(&self.inner_polys[l], t);
                        (radius(h, t).min(ri + s.max_flare) - ri).max(0.)
                    })
                    .collect();
                for _ in 0..3 {
                    let p = r.clone();
                    for j in 0..FINE {
                        r[j] = (0..9).map(|k| p[(j + FINE + k - 4) % FINE]).sum::<f32>() / 9.;
                    }
                }
                Some(r)
            })
            .collect();
        let lookup = |r: &[f32], t: f32| {
            let x = (t + PI) / TAU * FINE as f32 - 0.5;
            let j = x.floor();
            let u = x - j;
            let j = (j as i32).rem_euclid(FINE as i32) as usize;
            r[j] * (1. - u) + r[(j + 1) % FINE] * u
        };
        let level = |l: usize, t: f32| match &fine[l] {
            Some(h) => lookup(h, t),
            None => 0.,
        };
        let sample = |l: f32, t: f32| {
            let l0 = (l.floor() as usize).min(LEVELS - 1);
            let l1 = (l0 + 1).min(LEVELS - 1);
            let fl = (l - l0 as f32).clamp(0., 1.);
            level(l0, t) * (1. - fl) + level(l1, t) * fl
        };
        // 5. Pelvis-carried rest shape plus the widening, back into bind space.
        let rot = Mat3::from_mat4(ph);
        for (bi, &v) in self.band.iter().enumerate() {
            let sv = &rig.vertices[v as usize];
            let p = Vec3::from_array(sv.base.position);
            let d = p - self.center;
            let depth = self.top - p.y;
            let t = d.x.atan2(d.z);
            let (l, _) = bin(self.height, depth, t);
            let ease = smoothstep(depth / s.anchor) * self.free[bi];
            let w = sample(l, t) * ease;
            let dir = Vec3::new(d.x, 0., d.z).normalize_or_zero();
            let lift = (w * w / (2. * depth.max(0.05))).min(0.5 * w);
            let target = ph.transform_point3(p + dir * w + Vec3::Y * lift);
            let m = blend(pose, sv);
            let k = s.strength * ease;
            let fin = m.transform_point3(p).lerp(target, k);
            let n0 = Vec3::from_array(sv.base.normal);
            let m3 = Mat3::from_mat4(m);
            let nt = rot * n0;
            let nf = (m3 * n0).lerp(nt, k).try_normalize().unwrap_or(nt);
            if m3.determinant().abs() < 1e-4 || !fin.is_finite() {
                out.skipped += 1;
                continue;
            }
            let position = m.inverse().transform_point3(fin);
            let normal = (m3.inverse() * nf).try_normalize().unwrap_or(n0);
            out.max_widening = out.max_widening.max(w * k);
            out.overrides.push(Override {
                index: v,
                position: position.to_array(),
                normal: normal.to_array(),
            });
        }
        out
    }
}

/// Copy of `rig` with the fitted bind positions and normals (for CPU skinning checks).
pub fn apply(rig: &SkinnedAsset, fitted: &Fitted) -> SkinnedAsset {
    let mut out = rig.clone();
    for o in &fitted.overrides {
        if let Some(v) = out.vertices.get_mut(o.index as usize) {
            v.base.position = o.position;
            v.base.normal = o.normal;
        }
    }
    out
}

type Cache = HashMap<String, Result<Arc<Prepared>, String>>;

/// Prepared band of `uri` for `s`, computed once per model, vertex count and settings.
pub fn prepared(
    uri: &str,
    rig: &SkinnedAsset,
    s: &GarmentFitTrack,
) -> Result<Arc<Prepared>, String> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    let key = format!("{uri}\u{1f}{}\u{1f}{s:?}", rig.vertices.len());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(&key).cloned()) {
        return hit;
    }
    let made = primitive_ranges(uri)
        .and_then(|r| Prepared::new(rig, &r, s))
        .map(Arc::new)
        .map_err(|e| format!("garment fit of {} on {uri}: {e}", s.target));
    if let Ok(mut c) = cache.lock() {
        if c.len() >= PREPARED_CACHE {
            c.clear();
        }
        c.insert(key, made.clone());
    }
    made
}

/// Fit of `actor` for its final `pose`, when the track lists it in `garments`.
pub fn fit_actor(
    uri: &str,
    rig: &SkinnedAsset,
    track: Option<&CinematicTrack>,
    actor: &str,
    pose: &[Mat4],
) -> Option<Result<Fitted, String>> {
    let s = track?.garment_for(actor)?;
    Some(prepared(uri, rig, s).map(|p| p.fit(rig, s, pose)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex3D;
    use crate::skeleton::Bone;
    use glam::Quat;

    const BONES: [(&str, Option<usize>, [f32; 3]); 12] = [
        ("Root", None, [0., 0., 0.]),
        ("Hips", Some(0), [0., 1., 0.]),
        ("Thigh.L", Some(1), [0.1, 0.95, 0.]),
        ("Shin.L", Some(2), [0.1, 0.5, 0.]),
        ("Foot.L", Some(3), [0.1, 0.08, 0.]),
        ("Thigh.R", Some(1), [-0.1, 0.95, 0.]),
        ("Shin.R", Some(5), [-0.1, 0.5, 0.]),
        ("Foot.R", Some(6), [-0.1, 0.08, 0.]),
        ("Chest", Some(1), [0., 1.35, 0.]),
        ("UpperArm.L", Some(8), [0.2, 1.45, 0.]),
        ("ForeArm.L", Some(9), [0.25, 1.15, 0.]),
        ("Hand.L", Some(10), [0.25, 0.9, 0.]),
    ];
    const SEG: usize = 24;
    const RINGS: usize = 8;

    #[derive(Default)]
    struct B {
        v: Vec<SkinnedVertex>,
        i: Vec<u32>,
        ranges: Vec<PrimitiveRange>,
    }

    impl B {
        fn vert(&mut self, p: Vec3, j: [(u16, f32); 2]) -> u32 {
            self.v.push(SkinnedVertex {
                base: Vertex3D {
                    position: p.to_array(),
                    normal: Vec3::new(p.x, 0., p.z).normalize_or_zero().to_array(),
                    uv: [0.; 2],
                    color: [1.; 4],
                },
                joints: [j[0].0, j[1].0, 0, 0],
                weights: [j[0].1, j[1].1, 0., 0.],
            });
            self.v.len() as u32 - 1
        }

        /// Returns the first vertex of every ring.
        fn tube(
            &mut self,
            (cx, rx, rz): (f32, f32, f32),
            (top, bottom): (f32, f32),
            rings: usize,
            j: &dyn Fn(Vec3) -> [(u16, f32); 2],
        ) -> Vec<u32> {
            let base = self.v.len() as u32;
            let mut starts = Vec::new();
            for r in 0..=rings {
                let y = top + (bottom - top) * r as f32 / rings as f32;
                starts.push(self.v.len() as u32);
                for s in 0..SEG {
                    let a = TAU * s as f32 / SEG as f32;
                    let p = Vec3::new(cx + rx * a.cos(), y, rz * a.sin());
                    self.vert(p, j(p));
                }
            }
            for r in 0..rings {
                for s in 0..SEG {
                    let a = base + (r * SEG + s) as u32;
                    let b = base + (r * SEG + (s + 1) % SEG) as u32;
                    let (c, d) = (a + SEG as u32, b + SEG as u32);
                    self.i.extend([a, c, b, b, c, d]);
                }
            }
            starts
        }

        fn close(&mut self, start: usize, material: u32, name: &str) {
            self.ranges.push(PrimitiveRange {
                start: start as u32,
                count: (self.i.len() - start) as u32,
                material_index: Some(material),
                material_name: Some(name.into()),
                base_color: [1.; 4],
            });
        }
    }

    struct Fixture {
        rig: SkinnedAsset,
        ranges: Vec<PrimitiveRange>,
        /// First vertex of the inner and outer hem rings.
        hem: [u32; 2],
        cuff: u32,
        coat: std::ops::Range<u32>,
    }

    /// Trousers (6) over both legs and a coat (4) of two shells from 0.15 m above the hips
    /// to a hem 0.433 m below them, plus a sleeve cuff (also 4) on the left forearm. With
    /// `thigh_weighted` the lower side panels follow the thighs (the reported flare).
    fn fixture(thigh_weighted: bool) -> Fixture {
        let bones = BONES
            .iter()
            .map(|&(name, parent, world)| {
                let w = Vec3::from_array(world);
                let pw = parent.map_or(Vec3::ZERO, |p| Vec3::from_array(BONES[p].2));
                Bone {
                    name: name.into(),
                    parent,
                    rest_translation: w - pw,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                    inverse_bind_matrix: Mat4::from_translation(-w),
                }
            })
            .collect();
        let mut b = B::default();
        let s = b.i.len();
        for (cx, thigh, shin) in [(0.1, 2u16, 3u16), (-0.1, 5, 6)] {
            b.tube((cx, 0.065, 0.065), (0.95, 0.1), 12, &|p| {
                if p.y > 0.5 {
                    [(thigh, 1.), (0, 0.)]
                } else {
                    [(shin, 1.), (0, 0.)]
                }
            });
        }
        b.close(s, 6, "Trousers");
        let s = b.i.len();
        let coat_start = b.v.len() as u32;
        let weights = move |p: Vec3| -> [(u16, f32); 2] {
            if thigh_weighted && p.y < 0.9 && p.x.abs() > 0.04 {
                [(if p.x > 0. { 2 } else { 5 }, 0.7), (1, 0.3)]
            } else {
                [(1, 1.), (0, 0.)]
            }
        };
        let inner = b.tube((0., 0.22, 0.17), (1.1, 0.567), RINGS, &weights);
        let outer = b.tube((0., 0.235, 0.185), (1.1, 0.567), RINGS, &weights);
        let coat_end = b.v.len() as u32;
        let cuff = b.vert(Vec3::new(0.25, 0.6, 0.05), [(10, 1.), (0, 0.)]);
        let q = [cuff, b.vert(Vec3::new(0.3, 0.6, 0.05), [(10, 1.), (0, 0.)])];
        let q2 = b.vert(Vec3::new(0.3, 0.7, 0.05), [(10, 1.), (0, 0.)]);
        b.i.extend([q[0], q[1], q2]);
        b.close(s, 4, "Coat");
        Fixture {
            rig: SkinnedAsset {
                name: "garment_test".into(),
                bones,
                vertices: b.v,
                indices: b.i,
                clips: vec![],
            },
            ranges: b.ranges,
            hem: [inner[RINGS], outer[RINGS]],
            cuff,
            coat: coat_start..coat_end,
        }
    }

    fn settings() -> GarmentFitTrack {
        let mut s = GarmentFitTrack::new("Mara", vec![GarmentMaterial::Index(4)]);
        s.legs = vec![GarmentMaterial::Name("Trousers".into())];
        s
    }

    /// Left thigh lifted forward by `left` degrees and right thigh back by `right` degrees.
    fn stride(rig: &SkinnedAsset, left: f32, right: f32) -> Vec<Mat4> {
        let mut pose = vec![Mat4::IDENTITY; rig.bones.len()];
        for (bones, x, deg) in [([2, 3, 4], 0.1, left), ([5, 6, 7], -0.1, -right)] {
            let h = Vec3::new(x, 0.95, 0.);
            let m = Mat4::from_translation(h)
                * Mat4::from_axis_angle(Vec3::X, -deg.to_radians())
                * Mat4::from_translation(-h);
            for i in bones {
                pose[i] = m;
            }
        }
        pose
    }

    fn skinned(rig: &SkinnedAsset, pose: &[Mat4]) -> Vec<Vec3> {
        rig.vertices
            .iter()
            .map(|v| blend(pose, v).transform_point3(Vec3::from_array(v.base.position)))
            .collect()
    }

    fn ray_hits(o: Vec3, d: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
        let (e1, e2) = (b - a, c - a);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-9 {
            return None;
        }
        let s = o - a;
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = d.dot(q) / det;
        let t = e2.dot(q) / det;
        (u >= -1e-4 && v >= -1e-4 && u + v <= 1. + 1e-4 && t > 0.).then_some(t)
    }

    /// Trouser vertices in the band that no coat triangle covers along the horizontal ray
    /// from the pelvis axis through the vertex (the vertex pokes out of every shell).
    fn outside(f: &Fixture, pos: &[Vec3]) -> usize {
        let tris: Vec<[Vec3; 3]> = f
            .rig
            .indices
            .chunks(3)
            .filter(|t| f.coat.contains(&t[0]))
            .map(|t| [0, 1, 2].map(|k| pos[t[k] as usize]))
            .collect();
        let trousers = &f.ranges[0];
        let legs: HashSet<u32> = f.rig.indices
            [trousers.start as usize..(trousers.start + trousers.count) as usize]
            .iter()
            .copied()
            .collect();
        legs.iter()
            .map(|&v| pos[v as usize])
            .filter(|p| (0.6..0.95).contains(&p.y))
            .filter(|p| {
                let flat = Vec3::new(p.x, 0., p.z);
                let Some(d) = flat.try_normalize() else {
                    return false;
                };
                let o = Vec3::new(0., p.y, 0.);
                !tris
                    .iter()
                    .any(|t| ray_hits(o, d, *t).is_some_and(|t| t > flat.length()))
            })
            .count()
    }

    mod real {
        use crate::attach::{drawn_pose, MotionClips, RigCache};
        use crate::gait_audit::{audit, GaitAudit, GaitAuditRequest, MaterialRef};
        use luro_core::garment::{GarmentFitTrack, GarmentMaterial};
        use luro_core::stride::Stride;
        use luro_core::terrain::Grounded;
        use luro_core::{
            ActingTrack, ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, LuroWorld,
            MeshComponent, SceneDocument, SceneMode, Terrain, TerrainActor,
        };

        fn route(target: &str, dx: f32) -> ActorTrack {
            let k = |time: f32, x: f32, z: f32, yaw: f32, clip: &str| ActorKey {
                time,
                position: [x + dx, 0.94, z],
                yaw,
                clip: clip.into(),
                speed: 1.,
                ease: false,
            };
            ActorTrack {
                target: target.into(),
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

        pub(super) fn coat() -> GarmentFitTrack {
            let mut g = GarmentFitTrack::new("Mara", vec![GarmentMaterial::Index(4)]);
            g.legs = vec![GarmentMaterial::Index(6)];
            g.below_hip = Some(0.5);
            g.clearance = 0.06;
            g
        }

        /// The Cinema 47b stride walk of Mara (and a second Mara 3 m aside), optionally fitted.
        pub(super) fn scene(fit: bool, second: bool) -> SceneDocument {
            let names: Vec<&str> = if second {
                vec!["Mara", "Other"]
            } else {
                vec!["Mara"]
            };
            let mut t = CinematicTrack::preset_boss_reveal();
            t.keyframes.truncate(2);
            t.keyframes[0].time = 0.;
            t.keyframes[1].time = 9.5;
            t.cuts.clear();
            t.effects.clear();
            let mut doc = SceneDocument::default_starter(SceneMode::D3);
            let rig = crate::SkinnedAsset::load_character("builtin://mara").unwrap();
            let mut actors = Vec::new();
            for (i, n) in names.iter().enumerate() {
                let mut e = EntityBlueprint::new(*n);
                e.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
                doc.entities.push(e);
                t.actors.push(route(n, 3. * i as f32));
                t.acting.push(ActingTrack {
                    target: n.to_string(),
                    crossfade: Some(0.35),
                    ..Default::default()
                });
                let mut a = TerrainActor::new(*n);
                a.grounded = Some(Grounded {
                    clips: vec!["Walk".into(), "Idle".into()],
                    windows: vec![],
                    ramp: 0.3,
                    smoothing: 0.03,
                    max_offset: 0.25,
                });
                a.stride = Some(Stride::default());
                actors.push(a);
            }
            t.terrain = Some(Terrain {
                surfaces: vec![],
                actors,
            });
            let world = LuroWorld::new("Fit", SceneMode::D3);
            for n in &names {
                let d = crate::footing::detect_footing(
                    &rig,
                    "builtin://mara",
                    &world,
                    &t,
                    &luro_core::AutoFooting {
                        speed: 10.,
                        ..luro_core::AutoFooting::new(n)
                    },
                )
                .unwrap();
                t.footing.push(d.track);
            }
            if fit {
                t.garments = vec![coat()];
            }
            doc.cinematic_track = Some(t);
            doc
        }

        fn request(actor: &str) -> GaitAuditRequest {
            GaitAuditRequest {
                actors: vec![actor.into()],
                start: Some(3.5),
                end: Some(4.75),
                step: 0.125,
                garment: vec![MaterialRef::Index(4)],
                legs: vec![MaterialRef::Index(6)],
                ..Default::default()
            }
        }

        /// The real rig with a two-shell long coat (material 11, hem 0.486 m below the hip
        /// joints) auto-weighted like the reported asset: side panels blend toward their thigh.
        fn with_long_coat(
            rig: &crate::SkinnedAsset,
            ranges: &mut Vec<super::PrimitiveRange>,
        ) -> (crate::SkinnedAsset, u32, std::ops::Range<u32>) {
            use super::{SkinnedVertex, Vec3, Vertex3D, TAU};
            let idx = |n: &str| rig.bones.iter().position(|b| b.name == n).unwrap() as u16;
            let (hips, tl, tr) = (idx("Hips"), idx("Thigh.L"), idx("Thigh.R"));
            let j = |i: u16| {
                rig.bones[i as usize]
                    .inverse_bind_matrix
                    .inverse()
                    .w_axis
                    .truncate()
            };
            let (jl, c) = (j(tl), (j(tl) + j(tr)) * 0.5);
            let mut out = rig.clone();
            let (first, start) = (out.vertices.len() as u32, out.indices.len());
            let (seg, rings, top, hem) = (32usize, 10usize, c.y + 0.1, c.y - 0.486);
            let mut hem_outer = 0;
            for (shell, (rx, rz)) in [(0.23f32, 0.2f32), (0.242, 0.212)].into_iter().enumerate() {
                let base = out.vertices.len() as u32;
                for r in 0..=rings {
                    let y = top + (hem - top) * r as f32 / rings as f32;
                    if r == rings && shell == 1 {
                        hem_outer = out.vertices.len() as u32;
                    }
                    for s in 0..seg {
                        let a = TAU * s as f32 / seg as f32;
                        let p = Vec3::new(c.x + rx * a.cos(), y, c.z + rz * a.sin());
                        let down = ((c.y - y) / 0.35).clamp(0., 1.);
                        let w = 0.75 * down * ((p.x - c.x).abs() / rx).sqrt();
                        let thigh = if (p.x - c.x) * (jl.x - c.x) > 0. {
                            tl
                        } else {
                            tr
                        };
                        let n = Vec3::new(p.x - c.x, 0., p.z - c.z).normalize_or_zero();
                        out.vertices.push(SkinnedVertex {
                            base: Vertex3D {
                                position: p.to_array(),
                                normal: n.to_array(),
                                uv: [0.; 2],
                                color: [1.; 4],
                            },
                            joints: [thigh, hips, 0, 0],
                            weights: [w, 1. - w, 0., 0.],
                        });
                    }
                }
                for r in 0..rings {
                    for s in 0..seg {
                        let a = base + (r * seg + s) as u32;
                        let b = base + (r * seg + (s + 1) % seg) as u32;
                        let k = seg as u32;
                        out.indices.extend([a, a + k, b, b, a + k, b + k]);
                    }
                }
            }
            ranges.push(super::PrimitiveRange {
                start: start as u32,
                count: (out.indices.len() - start) as u32,
                material_index: Some(11),
                material_name: Some("LongCoat".into()),
                base_color: [1.; 4],
            });
            let end = out.vertices.len() as u32;
            (out, hem_outer, first..end)
        }

        #[test]
        fn garment_fit_drapes_a_long_coat_on_the_real_rig_through_the_stride_walk() {
            use super::{apply, ray_hits, skinned, Prepared, Vec3};
            let world = LuroWorld::from_scene(&scene(false, false));
            let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
            let mut ranges = crate::material_render::primitive_ranges("builtin://mara").unwrap();
            let base = crate::SkinnedAsset::load_character("builtin://mara").unwrap();
            let (rig, hem, coat) = with_long_coat(&base, &mut ranges);
            let mut s =
                GarmentFitTrack::new("Mara", vec![GarmentMaterial::Name("LongCoat".into())]);
            s.legs = vec![GarmentMaterial::Index(6)];
            let p = Prepared::new(&rig, &ranges, &s).unwrap();
            let tris: Vec<[u32; 3]> = rig
                .indices
                .chunks_exact(3)
                .filter(|t| coat.contains(&t[0]))
                .map(|t| [t[0], t[1], t[2]])
                .collect();
            let (mut before, mut after, mut widest) = (0usize, 0usize, 0f32);
            for f in 0..=30 {
                let t = 3.5 + f as f32 / 24.;
                let (_, _, pose) = drawn_pose(&world, t, &mut cache, &mut clips, "Mara").unwrap();
                let inv = pose[p.hips].inverse();
                let fit = p.fit(&rig, &s, &pose);
                widest = widest.max(fit.max_widening);
                let count = |pos: Vec<Vec3>| {
                    let q: Vec<Vec3> = pos.iter().map(|&x| inv.transform_point3(x)).collect();
                    let poke = p
                        .legs
                        .iter()
                        .map(|&v| q[v as usize])
                        .filter(|x| (p.top - p.height + 0.02..p.top - 0.05).contains(&x.y))
                        .filter(|x| {
                            let flat = Vec3::new(x.x - p.center.x, 0., x.z - p.center.z);
                            let Some(d) = flat.try_normalize() else {
                                return false;
                            };
                            let o = Vec3::new(p.center.x, x.y, p.center.z);
                            !tris.iter().any(|t| {
                                ray_hits(o, d, t.map(|k| q[k as usize]))
                                    .is_some_and(|h| h > flat.length())
                            })
                        })
                        .count();
                    (poke, q)
                };
                before += count(skinned(&rig, &pose)).0;
                let (poke, q) = count(skinned(&apply(&rig, &fit), &pose));
                after += poke;
                let ring: Vec<Vec3> = (0..32).map(|k| q[(hem + k) as usize]).collect();
                let turns: Vec<f32> = (0..32)
                    .map(|k| {
                        let (a, b, c) = (ring[(k + 31) % 32], ring[k], ring[(k + 1) % 32]);
                        let u = glam::Vec2::new(b.x - a.x, b.z - a.z);
                        u.angle_to(glam::Vec2::new(c.x - b.x, c.z - b.z))
                            .to_degrees()
                    })
                    .collect();
                let sign = turns[0].signum();
                assert!(
                    turns.iter().all(|a| a * sign > -15. && a.abs() < 45.),
                    "hem at {t}: {turns:?}"
                );
            }
            assert!(
                before >= 20,
                "the thigh-weighted long coat is crossed: {before}"
            );
            assert!(
                after * 10 <= before,
                "leg vertices outside the coat {before} -> {after}"
            );
            assert!(widest > 0.02 && widest <= s.max_flare + 1e-4, "{widest}");
        }

        #[test]
        fn garment_fit_uploads_the_fitted_band_to_the_gpu_buffer_and_restores_it() {
            let glb = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/mara.glb");
            let imported = |mut d: SceneDocument| {
                for e in d.entities.iter_mut().filter(|e| e.name == "Mara") {
                    e.mesh = Some(MeshComponent::primitive(glb, [1.; 4]));
                }
                d
            };
            let plain = imported(scene(false, false));
            let mut fitted = imported(scene(true, false));
            fitted.cinematic_track.as_mut().unwrap().garments[0].clearance = 0.1;
            let a = match crate::movie::storyboard(&plain, &[4.5]) {
                Ok(a) => a,
                Err(e) if e.contains("adapter") => {
                    eprintln!("skipped: {e}");
                    return;
                }
                Err(e) => panic!("{e}"),
            };
            assert_eq!(
                a,
                crate::movie::storyboard(&plain, &[4.5]).unwrap(),
                "repeatable"
            );
            // The fitted scene renders through the same validated GPU path.
            assert!(crate::movie::storyboard(&fitted, &[4.5]).is_ok());
            let world = LuroWorld::from_scene(&fitted);
            let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
            let (uri, _, pose) = drawn_pose(&world, 4.5, &mut cache, &mut clips, "Mara").unwrap();
            let rig = cache[&uri].as_ref().unwrap().clone();
            let fit =
                super::super::fit_actor(&uri, &rig, fitted.cinematic_track.as_ref(), "Mara", &pose)
                    .unwrap()
                    .unwrap();
            assert!(fit.max_widening > 0.01, "{}", fit.max_widening);
            use crate::wgpu_renderer::WgpuSceneRenderer as R;
            let (span, part) = R::garment_upload(&rig, None, Some(&fit), None).unwrap();
            let moved = part
                .iter()
                .enumerate()
                .filter(|(i, v)| {
                    let base = rig.vertices[span.start as usize + i].base.position;
                    v.position != base
                })
                .count();
            assert!(moved > 0 && moved <= fit.overrides.len(), "{moved}");
            for o in &fit.overrides {
                let v = &part[(o.index - span.start) as usize];
                assert_eq!((v.position, v.normal), (o.position, o.normal));
            }
            // When the fit stops, the same range is written back from the rest positions.
            let (back, rest) = R::garment_upload(&rig, None, None, Some(span.clone())).unwrap();
            assert_eq!(back, span);
            assert!(rest
                .iter()
                .enumerate()
                .all(|(i, v)| v.position == rig.vertices[span.start as usize + i].base.position));
            assert!(R::garment_upload(&rig, None, None, None).is_none());
        }

        fn peak_pairs(r: &GaitAudit) -> usize {
            let a = &r.coverage.actors_audited[0];
            a.garment_check.as_ref().unwrap().surface.peak_new_pairs
        }

        fn peak_crossing(r: &GaitAudit) -> f32 {
            r.findings
                .iter()
                .filter(|f| f.code == "garment_leg_crossing")
                .map(|f| f.peak_m)
                .fold(0., f32::max)
        }

        #[test]
        fn garment_fit_bundled_jacket_is_audited_as_drawn_without_deeper_crossings() {
            let plain = audit(&scene(false, false), &request("Mara")).unwrap();
            let fitted = audit(&scene(true, false), &request("Mara")).unwrap();
            let (p, f) = (peak_pairs(&plain), peak_pairs(&fitted));
            let (cp, cf) = (peak_crossing(&plain), peak_crossing(&fitted));
            let rest = |r: &GaitAudit| {
                let a = &r.coverage.actors_audited[0];
                a.garment_check.as_ref().unwrap().surface.rest_pairs
            };
            assert_eq!(rest(&plain), rest(&fitted), "the rest pose is unchanged");
            // Pair counts are not compared: the jacket already interpenetrates at rest, so
            // pair identities shift with any movement ({p} -> {f} here).
            assert!(
                p > 0 && f > 0,
                "the jacket and trousers interpenetrate: {p} -> {f}"
            );
            assert!(
                cf <= cp + 1e-3 && fitted != plain,
                "leg crossing peak {cp:.3} -> {cf:.3} m"
            );
        }

        #[test]
        fn garment_fit_real_seek_is_deterministic_and_does_not_leak_to_other_actors() {
            let doc = scene(true, true);
            let world = LuroWorld::from_scene(&doc);
            let track = doc.cinematic_track.as_ref();
            let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
            let mut at = |t: f32, who: &str| {
                let (uri, _, pose) = drawn_pose(&world, t, &mut cache, &mut clips, who).unwrap();
                let rig = cache[&uri].as_ref().unwrap().clone();
                super::super::fit_actor(&uri, &rig, track, who, &pose)
            };
            let first = at(4.125, "Mara").unwrap().unwrap();
            let _ = at(7.0, "Mara");
            assert_eq!(at(4.125, "Mara").unwrap().unwrap(), first, "seek-stable");
            assert!(first.max_widening > 0., "{}", first.max_widening);
            assert!(
                at(4.125, "Other").is_none(),
                "the other actor is not fitted"
            );
            // The audit of the other actor sharing the GLB is unchanged.
            let a = audit(&scene(false, true), &request("Other")).unwrap();
            let b = audit(&doc, &request("Other")).unwrap();
            assert_eq!(a, b);
        }
    }

    #[test]
    fn garment_fit_widens_the_coat_around_both_thighs_and_removes_crossings() {
        let f = fixture(false);
        let s = settings();
        let p = Prepared::new(&f.rig, &f.ranges, &s).unwrap();
        let pose = stride(&f.rig, 32., 18.);
        let before = outside(&f, &skinned(&f.rig, &pose));
        let fitted = p.fit(&f.rig, &s, &pose);
        let after = outside(&f, &skinned(&apply(&f.rig, &fitted), &pose));
        assert!(before >= 20, "the rigid coat is crossed: {before}");
        assert!(after * 20 <= before, "crossings {before} -> {after}");
        assert!(fitted.max_widening > 0.05 && fitted.max_widening <= s.max_flare + 1e-4);
        assert_eq!(fitted.skipped, 0);
        // Layers keep their order: the outer hem stays outside the inner hem.
        let pos = skinned(&apply(&f.rig, &fitted), &pose);
        for k in 0..SEG as u32 {
            let (i, o) = (pos[(f.hem[0] + k) as usize], pos[(f.hem[1] + k) as usize]);
            let r = |p: Vec3| Vec3::new(p.x, 0., p.z).length();
            assert!(r(o) > r(i) + 0.005, "shell order at {k}");
        }
    }

    #[test]
    fn garment_fit_keeps_a_smooth_hem_without_rigid_triangle_flares() {
        let f = fixture(true);
        let s = settings();
        let p = Prepared::new(&f.rig, &f.ranges, &s).unwrap();
        let pose = stride(&f.rig, 32., 18.);
        let original = skinned(&f.rig, &pose);
        let fitted = p.fit(&f.rig, &s, &pose);
        let pos = skinned(&apply(&f.rig, &fitted), &pose);
        let ring = |pos: &[Vec3], first: u32| -> Vec<Vec3> {
            (0..SEG as u32).map(|k| pos[(first + k) as usize]).collect()
        };
        // Turning angle of the hem polygon seen from above: convex and even.
        let turns = |r: &[Vec3]| -> Vec<f32> {
            (0..SEG)
                .map(|k| {
                    let (a, b, c) = (r[(k + SEG - 1) % SEG], r[k], r[(k + 1) % SEG]);
                    let (u, v) = (b - a, c - b);
                    let (u, v) = (glam::Vec2::new(u.x, u.z), glam::Vec2::new(v.x, v.z));
                    u.angle_to(v).to_degrees()
                })
                .collect()
        };
        let worst = |t: &[f32]| t.iter().map(|a| (a.abs() - 15.).abs()).fold(0., f32::max);
        let before = worst(&turns(&ring(&original, f.hem[1])));
        let fitted_turns = turns(&ring(&pos, f.hem[1]));
        let after = worst(&fitted_turns);
        let sign = fitted_turns[0].signum();
        assert!(
            fitted_turns.iter().all(|t| t * sign > -1. && t.abs() < 45.),
            "convex smooth hem {fitted_turns:?}"
        );
        assert!(after < before, "flare {before:.1} -> {after:.1}");
        // Hem stays near its rest height (no dropping or ballooning upward).
        for k in 0..SEG as u32 {
            let y = pos[(f.hem[1] + k) as usize].y;
            assert!((0.54..=0.62).contains(&y), "hem height {y}");
        }
        // No panel flips relative to the pelvis-carried rest coat.
        for t in f.rig.indices.chunks(3).filter(|t| f.coat.contains(&t[0])) {
            let n = |q: &[Vec3]| {
                let [a, b, c] = [0, 1, 2].map(|k| q[t[k] as usize]);
                (b - a).cross(c - a).normalize_or_zero()
            };
            let rest = skinned(&f.rig, &vec![Mat4::IDENTITY; f.rig.bones.len()]);
            assert!(n(&pos).dot(n(&rest)) > 0.2, "flipped panel {t:?}");
        }
    }

    #[test]
    fn garment_fit_is_identity_at_rest_deterministic_and_leaves_other_vertices() {
        let f = fixture(true);
        let s = settings();
        let p = Prepared::new(&f.rig, &f.ranges, &s).unwrap();
        let rest = vec![Mat4::IDENTITY; f.rig.bones.len()];
        let fitted = p.fit(&f.rig, &s, &rest);
        assert!(!fitted.overrides.is_empty());
        for o in &fitted.overrides {
            let base = Vec3::from_array(f.rig.vertices[o.index as usize].base.position);
            assert!((Vec3::from_array(o.position) - base).length() < 1e-5);
        }
        // Only the lower coat band: no trousers, no cuff (sleeve), no top ring (upper coat).
        let band = p.band();
        assert!(band.iter().all(|v| f.coat.contains(v)));
        assert!(!band.contains(&f.cuff));
        assert!(
            !band.contains(&f.coat.start),
            "the upper coat ring is untouched"
        );
        // Deterministic per seek, independent of evaluation order.
        let a = stride(&f.rig, 32., 18.);
        let b = stride(&f.rig, -10., 25.);
        let first = p.fit(&f.rig, &s, &a);
        let _ = p.fit(&f.rig, &s, &b);
        assert_eq!(p.fit(&f.rig, &s, &a), first);
        // Strength 0 keeps the original skinning.
        let mut off = s.clone();
        off.strength = 0.;
        let orig = skinned(&f.rig, &a);
        let kept = skinned(&apply(&f.rig, &p.fit(&f.rig, &off, &a)), &a);
        for v in band {
            assert!((orig[*v as usize] - kept[*v as usize]).length() < 1e-4);
        }
        // Unknown materials and rigs without legs are refused.
        let mut bad = s.clone();
        bad.garment = vec![GarmentMaterial::Name("Cape".into())];
        assert!(Prepared::new(&f.rig, &f.ranges, &bad).is_err());
    }
}
