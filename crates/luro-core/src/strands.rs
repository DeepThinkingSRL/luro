//! Optional constrained strand dynamics for garment panels, scarves, hair and hanging
//! accessories.
//!
//! Each strand is a chain of named bones simulated as point masses joined by rigid
//! segments. Fixed substeps integrate gravity, wind with deterministic gusts, air drag,
//! damped inertia and a spring toward the animated shape; constraint passes then keep
//! exact segment lengths, limit bending away from the animated shape, couple strands with
//! soft lateral links and push points out of body capsules plus a margin. Every sample
//! integrates a bounded window that ends at the sampled timeline time and starts from the
//! animated shape, so seeking, scrubbing, storyboards and exports at any frame rate give
//! the same pose with no history cache.
//!
//! This is not cloth simulation: there are no triangles, self collision, friction or
//! twist; inside the window the body is approximated by the actor root motion and the pose
//! at the sampled time; links only join points of equal index along two strands.
use crate::secondary::BodyCollider;
use crate::ActorTrack;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const MAX_STRANDS: usize = 16;
pub const MAX_STRAND_BONES: usize = 8;
pub const MAX_LINKS: usize = 32;
pub const MAX_COLLIDERS: usize = 16;
/// Fixed integration substep in seconds.
pub const STEP: f32 = 1. / 240.;
/// Longest history window in seconds integrated before each sample.
pub const MAX_WINDOW: f32 = 3.;
const GRAVITY: f32 = 9.81;

fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 128
}
fn half() -> f32 {
    0.5
}
fn gust_hz() -> f32 {
    0.4
}
fn iterations() -> u32 {
    4
}

/// Starting values for a strand; every value can be overridden per strand.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrandPreset {
    /// Knitted scarf tail: medium mass, soft follow, wide swing.
    #[default]
    Scarf,
    /// Light hair strand or braid: quick, well damped, narrow bend.
    Hair,
    /// Cord with a charm: heavy, loose, swings freely like a pendulum.
    Pendant,
    /// Garment panel strip (coat tail, skirt panel): heavy, catches the air, stiff bend.
    Panel,
}

/// Resolved physical parameters of one strand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrandParams {
    /// Kilograms per moving point.
    pub mass: f32,
    /// Hz of the spring that pulls each point toward the animated shape.
    pub stiffness: f32,
    /// 1/s damping of velocity relative to the animated shape.
    pub damping: f32,
    /// kg/s air drag; divided by the mass it sets how strongly wind and air resistance act.
    pub drag: f32,
    /// Gravity scale.
    pub gravity: f32,
    /// Largest angle in degrees between a simulated segment and its animated direction.
    pub max_bend: f32,
    /// Metres kept between points and body capsules.
    pub margin: f32,
}

impl StrandPreset {
    pub fn params(self) -> StrandParams {
        let p = |mass, stiffness, damping, drag, max_bend, margin| StrandParams {
            mass,
            stiffness,
            damping,
            drag,
            gravity: 1.,
            max_bend,
            margin,
        };
        match self {
            Self::Scarf => p(0.05, 1.2, 4., 0.04, 50., 0.012),
            Self::Hair => p(0.01, 2., 6., 0.02, 35., 0.008),
            Self::Pendant => p(0.08, 0.4, 3., 0.01, 70., 0.006),
            Self::Panel => p(0.12, 1.6, 5., 0.08, 30., 0.015),
        }
    }
}

impl StrandParams {
    /// History integrated before a sample: long enough for the start state to settle.
    pub fn window(&self) -> f32 {
        (10. / self.damping.max(0.1)).clamp(0.75, MAX_WINDOW)
    }
}

/// A chain of bones from root to tip, each the parent of the next. The root bone's joint
/// stays on the body; the joints after it and the tip are simulated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Strand {
    pub bones: Vec<String>,
    #[serde(default)]
    pub preset: StrandPreset,
    /// Kilograms per moving point (0.001 to 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
    /// Optional mass of each moving point, one per bone (0.001 to 5), e.g. a heavy charm.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masses: Vec<f32>,
    /// Hz (0 to 6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f32>,
    /// 1/s (0.5 to 40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damping: Option<f32>,
    /// kg/s (0 to 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<f32>,
    /// Scale (0 to 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity: Option<f32>,
    /// Degrees (1 to 175).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bend: Option<f32>,
    /// Metres (0 to 0.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<f32>,
}

impl Strand {
    pub fn params(&self) -> StrandParams {
        let mut p = self.preset.params();
        for (field, value) in [
            (&mut p.mass, self.mass),
            (&mut p.stiffness, self.stiffness),
            (&mut p.damping, self.damping),
            (&mut p.drag, self.drag),
            (&mut p.gravity, self.gravity),
            (&mut p.max_bend, self.max_bend),
            (&mut p.margin, self.margin),
        ] {
            if let Some(v) = value {
                *field = v;
            }
        }
        p
    }
}

/// Soft distance constraint between points of equal index of two strands, keeping the
/// spacing they have in the animated shape (lateral links of a garment panel or braid).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrandLink {
    pub a: usize,
    pub b: usize,
    /// 0 to 1 share of the spacing error corrected per pass.
    #[serde(default = "half")]
    pub stiffness: f32,
}

/// World-space wind in metres per second with deterministic gusts from timeline time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wind {
    pub velocity: [f32; 3],
    /// 0 to 1 relative gust strength.
    #[serde(default)]
    pub gust: f32,
    /// Gust frequency in Hz (0.02 to 5).
    #[serde(default = "gust_hz")]
    pub frequency: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrandTrack {
    /// An actor target of the same cinematic track.
    pub target: String,
    pub strands: Vec<Strand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<StrandLink>,
    /// Body capsules between named bones that strand points stay out of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colliders: Vec<BodyCollider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<Wind>,
    /// Constraint passes per substep (1 to 8).
    #[serde(default = "iterations")]
    pub iterations: u32,
}

/// A body capsule in the actor's local (rig) frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Capsule {
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
}

fn closest(a: Vec3, b: Vec3, p: Vec3) -> Vec3 {
    let ab = b - a;
    let u = ((p - a).dot(ab) / ab.length_squared().max(1e-8)).clamp(0., 1.);
    a + ab * u
}

/// Deepest entry of any moving point (index 1 onward) into a capsule radius, in metres.
pub fn penetration(points: &[Vec3], capsules: &[Capsule]) -> f32 {
    points
        .iter()
        .skip(1)
        .flat_map(|p| {
            capsules
                .iter()
                .map(move |c| c.radius - (*p - closest(c.a, c.b, *p)).length())
        })
        .fold(0., f32::max)
}

/// Largest absolute difference between segment lengths of two point chains, in metres.
pub fn length_error(points: &[Vec3], rest: &[Vec3]) -> f32 {
    points
        .windows(2)
        .zip(rest.windows(2))
        .map(|(p, r)| ((p[1] - p[0]).length() - (r[1] - r[0]).length()).abs())
        .fold(0., f32::max)
}

/// Puts point `i` on the ray from point `i - 1` toward `to` at `length` and moves every
/// later point by the same offset when `carry` is set, so other segments keep their lengths.
fn place(points: &mut [Vec3], i: usize, to: Vec3, length: f32, carry: bool) {
    let base = points[i - 1];
    let dir = (to - base)
        .try_normalize()
        .or_else(|| (points[i] - base).try_normalize())
        .unwrap_or(Vec3::NEG_Y);
    let delta = base + dir * length - points[i];
    let end = if carry { points.len() } else { i + 1 };
    for p in &mut points[i..end] {
        *p += delta;
    }
}

/// Keeps segment `i` within `limit` radians of its animated direction.
fn bend(points: &mut [Vec3], shape: &[Vec3], i: usize, limit: f32, length: f32, carry: bool) {
    let (Some(d), Some(t)) = (
        (points[i] - points[i - 1]).try_normalize(),
        (shape[i] - shape[i - 1]).try_normalize(),
    ) else {
        return;
    };
    if d.dot(t) >= limit.cos() {
        return;
    }
    let axis = t
        .cross(d)
        .try_normalize()
        .unwrap_or_else(|| t.any_orthonormal_vector());
    let base = points[i - 1];
    place(
        points,
        i,
        base + Quat::from_axis_angle(axis, limit) * t,
        length,
        carry,
    );
}

/// Turns segments about their start until their end points clear every capsule by
/// `margin`; lengths are kept exactly.
fn collide(points: &mut [Vec3], capsules: &[Capsule], margin: f32, lengths: &[f32], carry: bool) {
    for i in 1..points.len() {
        for _ in 0..4 {
            let mut moved = false;
            for c in capsules {
                let p = points[i];
                let near = closest(c.a, c.b, p);
                let need = c.radius + margin;
                let off = p - near;
                if off.length() >= need - 1e-5 {
                    continue;
                }
                let normal = off
                    .try_normalize()
                    .or_else(|| (p - points[i - 1]).cross(c.b - c.a).try_normalize())
                    .unwrap_or(Vec3::Z);
                place(
                    points,
                    i,
                    near + normal * need * 1.001,
                    lengths[i - 1],
                    carry,
                );
                moved = true;
            }
            if !moved {
                break;
            }
        }
    }
}

impl StrandTrack {
    /// Simulated points of every strand at timeline `time`, in the actor's local frame.
    /// `rest[s]` holds the animated joint positions of strand `s` at `time` (root joint,
    /// later joints, tip) and `capsules` the body capsules, both in the actor's frame.
    pub fn simulate(
        &self,
        rest: &[Vec<Vec3>],
        capsules: &[Capsule],
        actor: Option<&ActorTrack>,
        time: f32,
    ) -> Vec<Vec<Vec3>> {
        let n = self.strands.len();
        if rest.len() != n || rest.iter().any(|r| r.len() < 2) {
            return rest.to_vec();
        }
        let params: Vec<StrandParams> = self.strands.iter().map(Strand::params).collect();
        // Inverse mass per point; the root joint is pinned to the body.
        let inv_mass: Vec<Vec<f32>> = self
            .strands
            .iter()
            .zip(&params)
            .zip(rest)
            .map(|((s, p), r)| {
                (0..r.len())
                    .map(|i| match i {
                        0 => 0.,
                        _ => 1. / s.masses.get(i - 1).copied().unwrap_or(p.mass),
                    })
                    .collect()
            })
            .collect();
        let lengths: Vec<Vec<f32>> = rest
            .iter()
            .map(|r| r.windows(2).map(|w| (w[1] - w[0]).length()).collect())
            .collect();
        let links: Vec<(usize, usize, f32, Vec<f32>)> = self
            .links
            .iter()
            .filter(|l| l.a < n && l.b < n && l.a != l.b)
            .map(|l| {
                let m = rest[l.a].len().min(rest[l.b].len());
                let spacing = (0..m).map(|k| (rest[l.a][k] - rest[l.b][k]).length());
                (l.a, l.b, l.stiffness, spacing.collect())
            })
            .collect();
        let model = |t: f32| {
            actor
                .and_then(|a| a.sample(t, Vec3::ONE))
                .map(|s| s.model)
                .unwrap_or(Mat4::IDENTITY)
        };
        let shape = |m: Mat4| -> Vec<Vec<Vec3>> {
            rest.iter()
                .map(|r| r.iter().map(|p| m.transform_point3(*p)).collect())
                .collect()
        };
        let window = params.iter().map(StrandParams::window).fold(0., f32::max);
        let steps = (window / STEP).ceil() as usize;
        let start = time - steps as f32 * STEP;
        let mut m = model(start);
        // The window starts on the animated shape, moving with the body.
        let mut target = shape(m);
        let mut x = target.clone();
        let mut v: Vec<Vec<Vec3>> = x
            .iter()
            .zip(shape(model(start - STEP)))
            .map(|(now, before)| {
                now.iter()
                    .zip(before)
                    .map(|(a, b)| (*a - b) / STEP)
                    .collect()
            })
            .collect();
        let iterations = self.iterations.clamp(1, 8);
        for step in 1..=steps {
            let t = start + step as f32 * STEP;
            m = model(t);
            let next = shape(m);
            let caps: Vec<Capsule> = capsules
                .iter()
                .map(|c| Capsule {
                    a: m.transform_point3(c.a),
                    b: m.transform_point3(c.b),
                    radius: c.radius,
                })
                .collect();
            let old = x.clone();
            for s in 0..n {
                let p = &params[s];
                let spring = (std::f32::consts::TAU * p.stiffness).powi(2);
                for i in 1..x[s].len() {
                    // Drag over mass, capped so the explicit step stays stable.
                    let air = (p.drag * inv_mass[s][i]).min(0.5 / STEP);
                    // The animated shape is the rest equilibrium: only the gravity across the
                    // simulated segment beyond what the animated segment already carries acts,
                    // so a deflected strand swings back like a pendulum and a resting one stays.
                    let g = Vec3::NEG_Y * GRAVITY * p.gravity;
                    let anim = (next[s][i] - next[s][i - 1])
                        .try_normalize()
                        .unwrap_or(Vec3::NEG_Y);
                    let now = (x[s][i] - x[s][i - 1]).try_normalize().unwrap_or(anim);
                    let accel = (anim * anim.dot(g) - now * now.dot(g))
                        - spring * (x[s][i] - next[s][i])
                        + air * (self.air(t, s, i) - v[s][i]);
                    v[s][i] += accel * STEP;
                    x[s][i] += v[s][i] * STEP;
                }
                x[s][0] = next[s][0];
            }
            for _ in 0..iterations {
                for (a, b, w, spacing) in &links {
                    for j in 1..spacing.len() {
                        let (wa, wb) = (inv_mass[*a][j], inv_mass[*b][j]);
                        let d = x[*b][j] - x[*a][j];
                        let dist = d.length();
                        if dist < 1e-6 || wa + wb <= 0. {
                            continue;
                        }
                        let fix = d / dist * ((dist - spacing[j]) * w / (wa + wb));
                        x[*a][j] += fix * wa;
                        x[*b][j] -= fix * wb;
                    }
                }
                for s in 0..n {
                    let limit = params[s].max_bend.to_radians();
                    for i in 1..x[s].len() {
                        // Mass-weighted distance constraint; the root has no inverse mass.
                        let (w0, w1) = (inv_mass[s][i - 1], inv_mass[s][i]);
                        let d = x[s][i] - x[s][i - 1];
                        let dist = d.length();
                        if dist > 1e-9 && w0 + w1 > 0. {
                            let fix = d / dist * ((dist - lengths[s][i - 1]) / (w0 + w1));
                            x[s][i - 1] += fix * w0;
                            x[s][i] -= fix * w1;
                        }
                        bend(&mut x[s], &next[s], i, limit, lengths[s][i - 1], false);
                    }
                    collide(&mut x[s], &caps, params[s].margin, &lengths[s], false);
                }
            }
            for s in 0..n {
                // Exact decay of velocity relative to the body, applied after the
                // constraints so length projection cannot undo it.
                let keep = (-params[s].damping * STEP).exp();
                for i in 0..x[s].len() {
                    let follow = (next[s][i] - target[s][i]) / STEP;
                    v[s][i] = follow + ((x[s][i] - old[s][i]) / STEP - follow) * keep;
                }
            }
            target = next;
        }
        // The drawn shape: exact segment lengths from the root, then segments turned out
        // of the capsules. The integrated state above is not changed by this pass.
        let caps: Vec<Capsule> = capsules
            .iter()
            .map(|c| Capsule {
                a: m.transform_point3(c.a),
                b: m.transform_point3(c.b),
                radius: c.radius,
            })
            .collect();
        let inverse = m.inverse();
        x.into_iter()
            .enumerate()
            .map(|(s, mut p)| {
                for i in 1..p.len() {
                    let to = p[i];
                    place(&mut p, i, to, lengths[s][i - 1], false);
                }
                collide(&mut p, &caps, params[s].margin, &lengths[s], true);
                p.into_iter().map(|q| inverse.transform_point3(q)).collect()
            })
            .collect()
    }

    /// Wind at a strand point; gusts are sines of timeline time, so they are seek-stable.
    fn air(&self, t: f32, s: usize, i: usize) -> Vec3 {
        let Some(w) = &self.wind else {
            return Vec3::ZERO;
        };
        let phase = std::f32::consts::TAU * w.frequency * t + 0.9 * s as f32 + 0.6 * i as f32;
        let gust = 0.6 * phase.sin() + 0.4 * (2.3 * phase + 1.1).sin();
        Vec3::from(w.velocity) * (1. + w.gust * gust)
    }

    pub fn validate(&self) -> Result<(), String> {
        let fail = |what: &str| Err(format!("Invalid strands {what} for {}", self.target));
        if !name_ok(&self.target) {
            return fail("target");
        }
        if self.strands.is_empty()
            || self.strands.len() > MAX_STRANDS
            || self.links.len() > MAX_LINKS
            || self.colliders.len() > MAX_COLLIDERS
        {
            return fail("count (1 to 16 strands, up to 32 links and 16 colliders)");
        }
        if !(1..=8).contains(&self.iterations) {
            return fail("iterations (1 to 8)");
        }
        let within = |v: Option<f32>, lo: f32, hi: f32| v.map_or(true, |v| (lo..=hi).contains(&v));
        let mut seen = std::collections::HashSet::new();
        for s in &self.strands {
            if !(1..=MAX_STRAND_BONES).contains(&s.bones.len())
                || s.bones
                    .iter()
                    .any(|b| !name_ok(b) || !seen.insert(b.as_str()))
            {
                return fail("bones (1 to 8 names per strand, each bone in one strand only)");
            }
            if !(s.masses.is_empty() || s.masses.len() == s.bones.len())
                || s.masses.iter().any(|m| !(0.001..=5.).contains(m))
            {
                return fail("masses (one per bone, 0.001 to 5 kg)");
            }
            if !within(s.mass, 0.001, 5.)
                || !within(s.stiffness, 0., 6.)
                || !within(s.damping, 0.5, 40.)
                || !within(s.drag, 0., 5.)
                || !within(s.gravity, 0., 3.)
                || !within(s.max_bend, 1., 175.)
                || !within(s.margin, 0., 0.1)
            {
                return fail("parameters (mass 0.001 to 5, stiffness 0 to 6, damping 0.5 to 40, drag 0 to 5, gravity 0 to 3, max_bend 1 to 175, margin 0 to 0.1)");
            }
        }
        let mut pairs = std::collections::HashSet::new();
        for l in &self.links {
            let n = self.strands.len();
            if l.a >= n
                || l.b >= n
                || l.a == l.b
                || !(0.0..=1.).contains(&l.stiffness)
                || !pairs.insert((l.a.min(l.b), l.a.max(l.b)))
            {
                return fail("link (two different strand indices once, stiffness 0 to 1)");
            }
        }
        if self
            .colliders
            .iter()
            .any(|c| !name_ok(&c.from) || !name_ok(&c.to) || !(0.01..=1.).contains(&c.radius))
        {
            return fail("collider (bone names, radius 0.01 to 1)");
        }
        if let Some(w) = &self.wind {
            if w.velocity.iter().any(|v| !(-40.0..=40.).contains(v))
                || !(0.0..=1.).contains(&w.gust)
                || !(0.02..=5.).contains(&w.frequency)
            {
                return fail(
                    "wind (velocity components -40 to 40 m/s, gust 0 to 1, frequency 0.02 to 5)",
                );
            }
        }
        Ok(())
    }
}

impl crate::CinematicTrack {
    pub fn strands_for(&self, actor: &str) -> Option<&StrandTrack> {
        self.strands.iter().find(|s| s.target == actor)
    }

    /// Every strand target must be a unique actor of this track.
    pub fn validate_strands(&self) -> Result<(), String> {
        if self.strands.len() > 64 {
            return Err("Use up to 64 strand tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for s in &self.strands {
            if !self.actors.iter().any(|a| a.target == s.target) || !seen.insert(&s.target) {
                return Err(format!(
                    "Strand target {} must be a unique actor of the track",
                    s.target
                ));
            }
            s.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActorKey;

    fn key(time: f32, z: f32, yaw: f32) -> ActorKey {
        ActorKey {
            time,
            position: [0., 0., z],
            yaw,
            clip: String::new(),
            speed: 1.,
            ease: false,
        }
    }
    fn actor(keys: Vec<ActorKey>) -> ActorTrack {
        ActorTrack {
            target: "Mara".into(),
            keys,
        }
    }
    /// Stands, runs forward (+Z, the way rigs face) at 4 m/s from 1 s to 2 s, stops dead.
    fn runner() -> ActorTrack {
        actor(vec![
            key(0., 0., 0.),
            key(1., 0., 0.),
            key(2., 4., 0.),
            key(8., 4., 0.),
        ])
    }
    /// Stands, turns 90 degrees in place between 1 s and 1.5 s.
    fn turner() -> ActorTrack {
        actor(vec![
            key(0., 0., 0.),
            key(1., 0., 0.),
            key(1.5, 0., 90.),
            key(8., 0., 90.),
        ])
    }
    /// Four 10 cm segments hanging straight down the back.
    fn hanging(x: f32) -> Vec<Vec3> {
        (0..5)
            .map(|i| Vec3::new(x, 1.45 - 0.1 * i as f32, -0.15))
            .collect()
    }
    fn strand(prefix: &str, preset: StrandPreset) -> Strand {
        Strand {
            bones: (1..=4).map(|i| format!("{prefix}{i}")).collect(),
            preset,
            ..Default::default()
        }
    }
    fn track() -> StrandTrack {
        StrandTrack {
            target: "Mara".into(),
            strands: vec![strand("S", StrandPreset::Scarf)],
            links: vec![],
            colliders: vec![],
            wind: None,
            iterations: 4,
        }
    }
    fn body() -> Vec<Capsule> {
        vec![Capsule {
            a: Vec3::new(0., 0.9, 0.),
            b: Vec3::new(0., 1.5, 0.),
            radius: 0.12,
        }]
    }
    fn tip(points: &[Vec<Vec3>], s: usize) -> Vec3 {
        *points[s].last().unwrap()
    }
    fn grid(fps: f32, until: f32) -> Vec<f32> {
        (0..=(until * fps) as usize)
            .map(|i| i as f32 / fps)
            .collect()
    }

    /// The hanging Mara scarf joints Scarf2 to Scarf5 in rig space: a bent chain.
    #[test]
    fn bent_chain_at_rest_keeps_its_animated_shape() {
        let rest = vec![vec![
            Vec3::new(0.03, 0.55, -0.125),
            Vec3::new(0.038, 0.45, -0.142),
            Vec3::new(0.041, 0.34, -0.148),
            Vec3::new(0.043, 0.23, -0.152),
        ]];
        for iterations in [1, 4, 8] {
            let mut s = track();
            s.iterations = iterations;
            let out = s.simulate(&rest, &[], None, 2.);
            let off = out[0]
                .iter()
                .zip(&rest[0])
                .map(|(a, b)| (*a - *b).length())
                .fold(0f32, f32::max);
            assert!(off < 1e-4, "{iterations} passes drift {off}: {:?}", out[0]);
        }
    }

    #[test]
    fn legacy_tracks_omit_strands_and_strands_roundtrip() {
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        let text = ron::to_string(&t).unwrap();
        assert!(!text.contains("strands"));
        let mut s = track();
        s.wind = Some(Wind {
            velocity: [2., 0., 0.],
            gust: 0.3,
            frequency: 0.5,
        });
        s.strands[0].masses = vec![0.05, 0.05, 0.05, 0.2];
        t.strands.push(s);
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<crate::CinematicTrack>(&text).unwrap(), t);
        let json: StrandTrack =
            ron::from_str(r#"(target:"Mara",strands:[(bones:["Scarf2"])])"#).unwrap();
        assert_eq!(
            (json.iterations, json.strands[0].preset),
            (4, StrandPreset::Scarf)
        );
    }

    #[test]
    fn still_vertical_strand_stays_on_its_animated_shape() {
        let s = track();
        let out = s.simulate(&[hanging(0.)], &body(), None, 2.);
        assert!(
            (tip(&out, 0) - hanging(0.)[4]).length() < 1e-3,
            "{:?}",
            out[0]
        );
        assert_eq!(
            out[0][0],
            hanging(0.)[0],
            "the root joint stays on the body"
        );
    }

    #[test]
    fn lengths_stay_exact_and_points_stay_out_of_capsules_at_any_fps() {
        let s = track();
        let a = runner();
        let rest = hanging(0.);
        let (mut moved, mut length, mut inside) = (0f32, 0f32, 0f32);
        for fps in [24., 30., 60.] {
            for t in grid(fps, 4.) {
                let out = s.simulate(&[rest.clone()], &body(), Some(&a), t);
                moved = moved.max((tip(&out, 0) - rest[4]).length());
                length = length.max(length_error(&out[0], &rest));
                inside = inside.max(penetration(&out[0], &body()));
            }
        }
        assert!(
            moved > 0.05,
            "the strand reacts to running and braking: {moved}"
        );
        assert!(length < 1e-4, "segment length error {length}");
        assert!(inside < 1e-3, "capsule penetration {inside}");
    }

    #[test]
    fn strand_trails_the_start_swings_on_braking_and_settles() {
        let s = track();
        let a = runner();
        let rest = hanging(0.);
        let run = tip(&s.simulate(&[rest.clone()], &[], Some(&a), 1.12), 0);
        assert!(run.z < rest[4].z - 0.02, "tip trails the run: {run}");
        let brake = (0..20)
            .map(|i| {
                tip(
                    &s.simulate(&[rest.clone()], &[], Some(&a), 2.02 + 0.02 * i as f32),
                    0,
                )
                .z
            })
            .fold(f32::MIN, f32::max);
        assert!(
            brake > rest[4].z + 0.02,
            "tip swings forward on braking: {brake}"
        );
        let late = tip(&s.simulate(&[rest.clone()], &[], Some(&a), 5.9), 0);
        let later = tip(&s.simulate(&[rest.clone()], &[], Some(&a), 6.4), 0);
        assert!(
            (late - rest[4]).length() < 5e-3 && (later - late).length() < 1e-3,
            "{late} {later}"
        );
        let settling = tip(&s.simulate(&[rest.clone()], &[], Some(&a), 4.4), 0);
        assert!(
            (settling - rest[4]).length() < 1e-2,
            "the braking swing decays inside the window: {settling}"
        );
    }

    #[test]
    fn turning_swings_the_strand_sideways_then_it_settles() {
        let s = track();
        let a = turner();
        let rest = hanging(0.);
        let side = (0..10)
            .map(|i| {
                tip(
                    &s.simulate(&[rest.clone()], &[], Some(&a), 1.2 + 0.05 * i as f32),
                    0,
                )
                .x
                .abs()
            })
            .fold(0f32, f32::max);
        assert!(side > 0.01, "turning swings the tip sideways: {side}");
        let late = tip(&s.simulate(&[rest.clone()], &[], Some(&a), 6.), 0);
        assert!((late - rest[4]).length() < 2e-3, "{late}");
    }

    #[test]
    fn shuffled_seeks_match_playback_and_stay_continuous() {
        let s = track();
        let a = runner();
        let rest = vec![hanging(0.)];
        let mut times: Vec<f32> = [24., 30., 60.].iter().flat_map(|f| grid(*f, 3.)).collect();
        let ordered: Vec<_> = times
            .iter()
            .map(|t| s.simulate(&rest, &body(), Some(&a), *t))
            .collect();
        let mut order: Vec<usize> = (0..times.len()).collect();
        let mut seed = 12345u32;
        for i in (1..order.len()).rev() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            order.swap(i, seed as usize % (i + 1));
        }
        for &i in &order {
            assert_eq!(
                s.simulate(&rest, &body(), Some(&a), times[i]),
                ordered[i],
                "t={}",
                times[i]
            );
        }
        times = grid(60., 3.);
        let tips: Vec<_> = times
            .iter()
            .map(|t| tip(&s.simulate(&rest, &body(), Some(&a), *t), 0))
            .collect();
        let jump = tips
            .windows(2)
            .map(|w| (w[1] - w[0]).length())
            .fold(0f32, f32::max);
        assert!(jump < 0.08, "largest tip step between 60 fps frames {jump}");
    }

    #[test]
    fn wind_pushes_light_strands_more_than_heavy_ones_and_gusts_vary() {
        let mut s = track();
        s.wind = Some(Wind {
            velocity: [6., 0., 0.],
            gust: 0.,
            frequency: 0.4,
        });
        let rest = vec![hanging(0.)];
        let light = tip(&s.simulate(&rest, &[], None, 3.), 0).x;
        s.strands[0].masses = vec![0.5; 4];
        let heavy = tip(&s.simulate(&rest, &[], None, 3.), 0).x;
        assert!(
            light > 0.02 && heavy > 0. && heavy < light * 0.5,
            "{light} {heavy}"
        );
        s.wind.as_mut().unwrap().gust = 0.8;
        let a = tip(&s.simulate(&rest, &[], None, 1.), 0);
        let b = tip(&s.simulate(&rest, &[], None, 2.3), 0);
        assert!(
            (a - b).length() > 1e-3,
            "gusts change the push over time: {a} {b}"
        );
    }

    #[test]
    fn lateral_links_couple_neighbouring_strands() {
        let mut s = track();
        s.strands = vec![
            strand("P", StrandPreset::Panel),
            strand("Q", StrandPreset::Hair),
        ];
        s.strands[0].drag = Some(2.);
        s.strands[1].drag = Some(0.);
        s.wind = Some(Wind {
            velocity: [0., 0., -6.],
            gust: 0.,
            frequency: 0.4,
        });
        let rest = vec![hanging(-0.05), hanging(0.05)];
        let free = s.simulate(&rest, &[], None, 3.);
        assert!(
            tip(&free, 0).z < -0.17,
            "the panel catches the wind: {}",
            tip(&free, 0)
        );
        assert!(
            (tip(&free, 1) - rest[1][4]).length() < 1e-3,
            "no drag, no push"
        );
        s.links.push(StrandLink {
            a: 0,
            b: 1,
            stiffness: 1.,
        });
        let linked = s.simulate(&rest, &[], None, 3.);
        let spacing = |p: &[Vec<Vec3>]| ((tip(p, 1) - tip(p, 0)).length() - 0.1).abs();
        assert!(
            tip(&linked, 1).z < rest[1][4].z - 0.005 && spacing(&linked) < 0.5 * spacing(&free),
            "the link drags its neighbour and keeps the panel spacing: {} {} {}",
            tip(&linked, 1),
            spacing(&linked),
            spacing(&free)
        );
        for (p, r) in linked.iter().zip(&rest) {
            assert!(length_error(p, r) < 1e-4);
        }
    }

    #[test]
    fn validation_rejects_invalid_strands() {
        assert!(track().validate().is_ok());
        let bad: Vec<fn(&mut StrandTrack)> = vec![
            |s| s.target.clear(),
            |s| s.strands.clear(),
            |s| s.iterations = 0,
            |s| s.strands[0].bones.clear(),
            |s| s.strands[0].bones.push("S1".into()),
            |s| s.strands.push(strand("S", StrandPreset::Hair)),
            |s| s.strands[0].masses = vec![0.1],
            |s| s.strands[0].masses = vec![0.1, 0.1, 0.1, 9.],
            |s| s.strands[0].mass = Some(0.),
            |s| s.strands[0].stiffness = Some(f32::NAN),
            |s| s.strands[0].damping = Some(0.),
            |s| s.strands[0].drag = Some(6.),
            |s| s.strands[0].gravity = Some(-1.),
            |s| s.strands[0].max_bend = Some(0.),
            |s| s.strands[0].margin = Some(0.5),
            |s| {
                s.links.push(StrandLink {
                    a: 0,
                    b: 0,
                    stiffness: 1.,
                })
            },
            |s| {
                s.links.push(StrandLink {
                    a: 0,
                    b: 3,
                    stiffness: 1.,
                })
            },
            |s| {
                s.colliders.push(BodyCollider {
                    from: "Hips".into(),
                    to: "Head".into(),
                    radius: 2.,
                })
            },
            |s| {
                s.wind = Some(Wind {
                    velocity: [f32::INFINITY, 0., 0.],
                    gust: 0.,
                    frequency: 0.4,
                })
            },
            |s| {
                s.wind = Some(Wind {
                    velocity: [1., 0., 0.],
                    gust: 2.,
                    frequency: 0.4,
                })
            },
        ];
        for (i, change) in bad.iter().enumerate() {
            let mut s = track();
            change(&mut s);
            assert!(s.validate().is_err(), "case {i}");
        }
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        t.strands.push(track());
        assert!(t.validate_strands().is_err(), "target must be an actor");
        t.actors.push(runner());
        assert!(t.validate_strands().is_ok());
        assert!(t.strands_for("Mara").is_some());
        t.strands.push(track());
        assert!(t.validate_strands().is_err(), "one strand track per actor");
    }
}
