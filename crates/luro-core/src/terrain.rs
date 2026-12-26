//! Optional bounded support surfaces for directed locomotion.
//!
//! A [`Terrain`] lists static boxes whose top faces support directed actors (a tilted box is
//! a ramp, level boxes are stair treads or platforms) and the actors that adapt to them.
//! Every query is a pure function of world X and Z, so playback, seeking, storyboards and
//! exports agree. Points outside every top face fall back to the flat ground height of the
//! actor's footing track. Without a terrain nothing changes: tracks serialize and pose
//! exactly as before.
//!
//! Adaptation itself (sole fitting, pelvis lowering, weight transfer, swing clearance) runs
//! in `luro-render` inside the footing lock; this module only holds the shared math.
use crate::acting::Limb;
use crate::footing::FootingTrack;
use glam::{EulerRot, Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Upper bound for support surfaces and for adapting actors.
pub const MAX_SURFACES: usize = 64;
/// Largest tilt of a support top from level, degrees.
pub const MAX_TILT: f32 = 40.;
const MAX_COORD: f32 = 10_000.;
const MAX_SIZE: f32 = 1_000.;

fn one() -> f32 {
    1.
}
fn transfer() -> f32 {
    0.35
}
fn transfer_blend() -> f32 {
    0.25
}
fn clearance() -> f32 {
    0.025
}
fn ramp() -> f32 {
    0.3
}
fn smoothing() -> f32 {
    0.03
}
fn max_offset() -> f32 {
    0.25
}

/// Opt-in grounded locomotion for one terrain actor (Cinema 47a).
///
/// While the actor's active clip is one of `clips` (and, when listed, inside `windows`), the
/// renderer moves the pelvis vertically every frame so that the lower of the two soles,
/// measured from the foot's skinned sole vertices in the final animated and blended pose,
/// rests on the support under it (the footing ground or a support surface). The correction
/// is a pure function of timeline time: no state, no cache, the same pose on seek and replay.
/// Foot plants of the actor's footing track (usually `footing_auto`) then hold stance feet
/// against horizontal skating, and the terrain clearance keeps swinging feet out of the
/// support. Outside the selection nothing changes, so jumps or other clips keep their
/// authored height; the correction eases in and out over `ramp` seconds at selection edges
/// inside the take. The actor root (route and yaw) is never edited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grounded {
    /// Clip names whose key segments are grounded, for example `Walk` and `Idle`.
    pub clips: Vec<String>,
    /// Optional timeline windows `[start, end]` (increasing, not overlapping) that limit
    /// the selection; empty means the whole take.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<[f32; 2]>,
    /// Seconds over which the correction eases in and out at selection edges, 0.02 to 2
    /// (default 0.3).
    #[serde(default = "ramp")]
    pub ramp: f32,
    /// Width of the smooth minimum between the two soles, metres, 0 to 0.1 (default 0.03).
    /// It removes the pelvis kink when support passes from one foot to the other; the
    /// foot that would dip below the support is lifted by the terrain clearance and plants.
    #[serde(default = "smoothing")]
    pub smoothing: f32,
    /// Largest vertical pelvis correction, metres, 0.01 to 0.5 (default 0.25). Larger
    /// gaps are corrected only up to it and reported by the diagnostics.
    #[serde(default = "max_offset")]
    pub max_offset: f32,
}

impl Grounded {
    pub fn validate(&self, target: &str) -> Result<(), String> {
        let names = !self.clips.is_empty()
            && self.clips.len() <= 16
            && self
                .clips
                .iter()
                .enumerate()
                .all(|(i, c)| !c.is_empty() && c.len() <= 64 && !self.clips[..i].contains(c));
        let mut last = f32::NEG_INFINITY;
        let mut windows = self.windows.len() <= 32;
        for w in &self.windows {
            windows &= w[0].is_finite() && w[1].is_finite() && w[0] >= 0. && w[0] < w[1] && w[0] >= last;
            last = w[1];
        }
        let ok = names
            && windows
            && (0.02..=2.).contains(&self.ramp)
            && (0.0..=0.1).contains(&self.smoothing)
            && (0.01..=0.5).contains(&self.max_offset);
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Invalid grounded settings for {target} (1 to 16 unique clip names, up to 32 increasing non-overlapping windows with 0 <= start < end, ramp 0.02 to 2, smoothing 0 to 0.1, max_offset 0.01 to 0.5)"
            ))
        }
    }

    /// Selection weight at `time`, 0 to 1, from the actor's keys: a key segment is selected
    /// when its clip is listed (the first key also covers earlier times, the last one later
    /// times, exactly as actor sampling does), intersected with `windows`. Selection edges
    /// inside the take ease over `ramp`; the take's first and last key times do not.
    pub fn weight(&self, keys: &[crate::ActorKey], time: f32) -> f32 {
        let (Some(first), Some(last)) = (keys.first(), keys.last()) else {
            return 0.;
        };
        if !time.is_finite() {
            return 0.;
        }
        let mut spans: Vec<[f32; 2]> = Vec::new();
        for (i, k) in keys.iter().enumerate() {
            if !self.clips.contains(&k.clip) {
                continue;
            }
            let a = if i == 0 { f32::NEG_INFINITY } else { k.time };
            let b = keys.get(i + 1).map_or(f32::INFINITY, |n| n.time);
            match spans.last_mut() {
                Some(s) if s[1] >= a => s[1] = s[1].max(b),
                _ => spans.push([a, b]),
            }
        }
        if !self.windows.is_empty() {
            spans = spans
                .iter()
                .flat_map(|s| {
                    self.windows
                        .iter()
                        .map(move |w| [s[0].max(w[0]), s[1].min(w[1])])
                })
                .filter(|s| s[0] < s[1])
                .collect();
        }
        let Some(s) = spans.iter().find(|s| time >= s[0] && time <= s[1]) else {
            return 0.;
        };
        let from_start = if s[0] <= first.time.min(0.) { f32::INFINITY } else { time - s[0] };
        let to_end = if s[1] >= last.time { f32::INFINITY } else { s[1] - time };
        let d = from_start.min(to_end);
        if d == f32::INFINITY {
            return 1.;
        }
        let u = (d / self.ramp).clamp(0., 1.);
        u * u * (3. - 2. * u)
    }

    /// Vertical pelvis correction, metres, for sole heights above their supports
    /// `[left, right]` (negative is penetration): minus their smooth minimum, clamped to
    /// `max_offset`. Far apart it puts the lower sole exactly on its support; near the
    /// hand-over it lowers at most `smoothing / 4` further, continuously.
    pub fn offset(&self, soles: [f32; 2]) -> f32 {
        let [a, b] = soles;
        if !(a.is_finite() && b.is_finite()) {
            return 0.;
        }
        let k = self.smoothing;
        let h = if k > 0. { ((k - (a - b).abs()) / k).max(0.) } else { 0. };
        let smin = a.min(b) - h * h * k * 0.25;
        (-smin).clamp(-self.max_offset, self.max_offset)
    }
}

/// A static solid box; only its top face supports feet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupportBox {
    /// Unique name, used in reports.
    pub name: String,
    /// World centre of the box, metres.
    pub center: [f32; 3],
    /// Full extents along the box's local X, Y and Z, metres.
    pub size: [f32; 3],
    /// Degrees about world Y.
    #[serde(default)]
    pub yaw: f32,
    /// Degrees about the local X axis after yaw (positive lowers the local +Z end).
    #[serde(default)]
    pub pitch: f32,
    /// Degrees about the local Z axis after pitch (positive raises the local +X end).
    #[serde(default)]
    pub roll: f32,
}

impl SupportBox {
    pub fn rotation(&self) -> Quat {
        Quat::from_euler(
            EulerRot::YXZ,
            self.yaw.to_radians(),
            self.pitch.to_radians(),
            self.roll.to_radians(),
        )
    }

    /// Height and unit normal of the top face at world (x, z), if the point is over it.
    pub fn top(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let q = self.rotation();
        let n = q * Vec3::Y;
        if n.y < 1e-3 {
            return None;
        }
        let c = Vec3::from_array(self.center) + n * (0.5 * self.size[1]);
        let y = c.y - (n.x * (x - c.x) + n.z * (z - c.z)) / n.y;
        let local = q.inverse() * (Vec3::new(x, y, z) - c);
        let inside = local.x.abs() <= 0.5 * self.size[0] + 1e-5
            && local.z.abs() <= 0.5 * self.size[2] + 1e-5;
        inside.then_some((y, n))
    }
}

/// How one directed actor adapts to the support surfaces. Needs a footing track (manual
/// `footing` or `footing_auto`) for the same actor; plants then fit the surface under them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainActor {
    /// An actor target of the same cinematic track.
    pub target: String,
    /// Share of the surface slope given to planted soles, 0 to 1 (default 1).
    #[serde(default = "one")]
    pub tilt: f32,
    /// Share of the pelvis lowering needed to reach low supports, 0 to 1 (default 1).
    #[serde(default = "one")]
    pub lower: f32,
    /// Lateral pelvis shift toward the single stance foot, as a fraction of half the hip
    /// width, 0 to 1 (default 0.35).
    #[serde(default = "transfer")]
    pub transfer: f32,
    /// Seconds over which the load moves onto and off a stance foot, 0.02 to 1 (default 0.25).
    #[serde(default = "transfer_blend")]
    pub transfer_blend: f32,
    /// Soft sole clearance kept by swinging feet above supports, metres, 0 to 0.2
    /// (default 0.025).
    #[serde(default = "clearance")]
    pub clearance: f32,
    /// Opt-in grounded locomotion: dynamic pelvis height so the lower sole rests on the
    /// support during the selected clips (see [`Grounded`]). Absent: unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grounded: Option<Grounded>,
    /// Opt-in phase-aware walking for a grounded actor (see [`crate::stride::Stride`]):
    /// alternating steps timed from the route replace height-based plants while grounded.
    /// Needs `grounded`. Absent: unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stride: Option<crate::stride::Stride>,
}

impl TerrainActor {
    /// Defaults for `target`.
    pub fn new(target: &str) -> Self {
        Self {
            target: target.into(),
            tilt: one(),
            lower: one(),
            transfer: transfer(),
            transfer_blend: transfer_blend(),
            clearance: clearance(),
            grounded: None,
            stride: None,
        }
    }
}

/// Static support surfaces and the actors that adapt to them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terrain {
    #[serde(default)]
    pub surfaces: Vec<SupportBox>,
    #[serde(default)]
    pub actors: Vec<TerrainActor>,
}

/// Support under a world point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Support {
    pub height: f32,
    /// Unit normal of the supporting face (world up on the flat ground).
    pub normal: Vec3,
    /// Index of the supporting surface, `None` on the flat ground.
    pub surface: Option<usize>,
}

impl Terrain {
    pub fn actor(&self, target: &str) -> Option<&TerrainActor> {
        self.actors.iter().find(|a| a.target == target)
    }

    /// Highest support at world (x, z): a surface top face, or the flat `ground` when it is
    /// higher or nothing covers the point. Costs one test per surface.
    pub fn support(&self, x: f32, z: f32, ground: f32) -> Support {
        let mut best = Support {
            height: ground,
            normal: Vec3::Y,
            surface: None,
        };
        for (i, s) in self.surfaces.iter().enumerate() {
            if let Some((h, n)) = s.top(x, z) {
                if h > best.height {
                    best = Support {
                        height: h,
                        normal: n,
                        surface: Some(i),
                    };
                }
            }
        }
        best
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.surfaces.len() > MAX_SURFACES || self.actors.len() > MAX_SURFACES {
            return Err(format!(
                "Use up to {MAX_SURFACES} support surfaces and {MAX_SURFACES} terrain actors"
            ));
        }
        let min_up = MAX_TILT.to_radians().cos() - 1e-5;
        for (i, s) in self.surfaces.iter().enumerate() {
            let angle = |v: f32| v.is_finite() && v.abs() <= MAX_TILT;
            let ok = !s.name.is_empty()
                && s.name.len() <= 256
                && !self.surfaces[..i].iter().any(|o| o.name == s.name)
                && s.center
                    .iter()
                    .all(|v| v.is_finite() && v.abs() <= MAX_COORD)
                && s.size
                    .iter()
                    .all(|v| v.is_finite() && (1e-3..=MAX_SIZE).contains(v))
                && s.yaw.is_finite()
                && s.yaw.abs() <= 360.
                && angle(s.pitch)
                && angle(s.roll)
                && (s.rotation() * Vec3::Y).y >= min_up;
            if !ok {
                return Err(format!(
                    "Invalid support surface {} (unique name, finite centre, size 0.001 to 1000 m, yaw within 360, pitch and roll within {MAX_TILT} degrees, top tilt at most {MAX_TILT} degrees)",
                    s.name
                ));
            }
        }
        for (i, a) in self.actors.iter().enumerate() {
            let unit = |v: f32| (0.0..=1.).contains(&v);
            let ok = !a.target.is_empty()
                && a.target.len() <= 256
                && !self.actors[..i].iter().any(|o| o.target == a.target)
                && unit(a.tilt)
                && unit(a.lower)
                && unit(a.transfer)
                && (0.02..=1.).contains(&a.transfer_blend)
                && (0.0..=0.2).contains(&a.clearance);
            if !ok {
                return Err(format!(
                    "Invalid terrain actor {} (unique target, tilt, lower and transfer 0 to 1, transfer_blend 0.02 to 1, clearance 0 to 0.2)",
                    a.target
                ));
            }
            if let Some(g) = &a.grounded {
                g.validate(&a.target)?;
            }
            if let Some(s) = &a.stride {
                if a.grounded.is_none() {
                    return Err(format!("Terrain actor {}: stride needs grounded", a.target));
                }
                s.validate(&a.target)?;
            }
        }
        Ok(())
    }
}

/// Rotation that lays a level sole onto a face with `normal` while keeping the horizontal
/// direction of `heading` exactly (the foot pitches and rolls but never turns).
pub fn slope_rotation(normal: Vec3, heading: Vec3) -> Quat {
    let Some(n) = normal.try_normalize().filter(|n| n.y > 1e-3) else {
        return Quat::IDENTITY;
    };
    let Some(f) = Vec3::new(heading.x, 0., heading.z).try_normalize() else {
        return Quat::from_rotation_arc(Vec3::Y, n);
    };
    // Lift the heading vertically into the face plane, so its horizontal part is unchanged.
    let fp = (f + Vec3::Y * (-n.dot(f) / n.y)).normalize();
    let a = Mat3::from_cols(Vec3::Y.cross(f), Vec3::Y, f);
    let b = Mat3::from_cols(n.cross(fp), n, fp);
    Quat::from_mat3(&(b * a.transpose())).normalize()
}

/// `d` eased in over `knee` metres (C1 at zero), so a drop starts without a jolt.
fn soft_ramp(d: f32, knee: f32) -> f32 {
    if d <= 0. {
        0.
    } else if knee <= 0. {
        d
    } else if d < knee {
        d * d / (2. * knee)
    } else {
        d - 0.5 * knee
    }
}

/// Vertical pelvis drop that brings `target` within `reach` of `hip` (target below the
/// hip), eased over `knee` metres. Zero while the target is already within reach.
pub fn pelvis_drop(hip: Vec3, target: Vec3, reach: f32, knee: f32) -> f32 {
    let v = target - hip;
    let excess = v.length_squared() - reach * reach;
    if !(reach > 0. && excess > 0. && v.y < 0.) || !v.is_finite() {
        return 0.;
    }
    // Smallest d >= 0 with |v + Y d| = reach; beyond horizontal reach, drop to hip level.
    let disc = v.y * v.y - excess;
    let d = if disc >= 0. { -v.y - disc.sqrt() } else { -v.y };
    soft_ramp(d.max(0.), knee)
}

/// Upward correction that keeps a sole `clearance` metres above its support (negative is
/// penetration) softly at least near `margin`: zero at or above `margin`, smooth below it,
/// and approaching a full lift out of the surface for deep penetration.
pub fn soft_lift(clearance: f32, margin: f32) -> f32 {
    if !clearance.is_finite() {
        return 0.;
    }
    if margin <= 0. {
        return (-clearance).max(0.);
    }
    if clearance >= margin {
        0.
    } else {
        margin * ((clearance - margin) / margin).exp() - clearance
    }
}

/// Signed load share at `time`, -1 (right foot) to 1 (left foot): eased plant weights of
/// each leg with a ramp of `blend` seconds, left minus right. Zero in double support.
pub fn stance_share(track: &FootingTrack, time: f32, blend: f32) -> f32 {
    let side = |limb: Limb| {
        track
            .plants
            .iter()
            .filter(|p| p.limb == limb)
            .map(|p| p.weight * crate::footing::plant_weight(time, p.start, p.end, blend))
            .fold(0f32, f32::max)
    };
    side(Limb::LeftLeg) - side(Limb::RightLeg)
}

#[cfg(test)]
mod grounded_tests {
    use super::*;
    use crate::ActorKey;

    fn key(time: f32, clip: &str) -> ActorKey {
        ActorKey { time, position: [0., 0.94, 0.], yaw: 0., clip: clip.into(), speed: 1., ease: false }
    }
    fn grounded(clips: &[&str]) -> Grounded {
        let list: Vec<String> = clips.iter().map(|c| format!("{c:?}")).collect();
        ron::from_str(&format!("(clips: [{}])", list.join(","))).unwrap()
    }

    #[test]
    fn grounded_is_omitted_when_absent_and_roundtrips() {
        let plain = TerrainActor::new("Mara");
        let text = ron::to_string(&plain).unwrap();
        assert!(!text.contains("grounded"), "{text}");
        let mut on = plain.clone();
        on.grounded = Some(grounded(&["Walk", "Idle"]));
        let text = ron::to_string(&on).unwrap();
        let back: TerrainActor = ron::from_str(&text).unwrap();
        assert_eq!(back, on);
        let g = on.grounded.unwrap();
        assert_eq!((g.ramp, g.smoothing, g.max_offset), (0.3, 0.03, 0.25));
        assert!(g.windows.is_empty());
    }

    #[test]
    fn selection_follows_clip_segments_windows_and_eases_inside_the_take() {
        let keys = [key(0., "Idle"), key(2., "Jump"), key(3., "Walk"), key(6., "Walk")];
        let g = grounded(&["Walk", "Idle"]);
        // Take edges are not selection edges.
        assert_eq!(g.weight(&keys, 0.), 1.);
        assert_eq!(g.weight(&keys, 6.), 1.);
        assert_eq!(g.weight(&keys, 7.), 1., "after the last key the last clip continues");
        // The jump keeps its authored height; edges ease over the ramp.
        assert_eq!(g.weight(&keys, 2.5), 0.);
        assert_eq!(g.weight(&keys, 1.5), 1.);
        assert!((g.weight(&keys, 1.85) - 0.5).abs() < 1e-4);
        assert!(g.weight(&keys, 1.95) < g.weight(&keys, 1.9));
        assert!((g.weight(&keys, 3.15) - 0.5).abs() < 1e-4);
        assert_eq!(g.weight(&keys, 3.3), 1.);
        let mut w = g.clone();
        w.windows = vec![[4., 5.]];
        assert_eq!(w.weight(&keys, 3.5), 0.);
        assert_eq!(w.weight(&keys, 4.5), 1.);
        assert!(w.weight(&keys, 4.05) > 0. && w.weight(&keys, 4.05) < 0.5);
        assert_eq!(g.weight(&[], 1.), 0.);
        assert_eq!(g.weight(&keys, f32::NAN), 0.);
        assert_eq!(grounded(&["Run"]).weight(&keys, 4.), 0.);
    }

    #[test]
    fn offset_puts_the_lower_sole_on_the_support_continuously() {
        let g = grounded(&["Walk"]);
        assert!((g.offset([0.09, 0.2]) + 0.09).abs() < 1e-6);
        assert!((g.offset([0.2, -0.02]) - 0.02).abs() < 1e-6);
        // At the hand-over the smooth minimum lowers by at most smoothing / 4.
        let at = g.offset([0.1, 0.1]);
        assert!(at <= -0.1 + 0.03 * 0.25 + 1e-6 && at >= -0.1, "{at}");
        let mut prev = g.offset([0.1, 0.05]);
        for i in 1..=100 {
            let b = 0.05 + 0.001 * i as f32;
            let o = g.offset([0.1, b]);
            assert!((o - prev).abs() < 0.002, "continuous {b}");
            prev = o;
        }
        assert_eq!(g.offset([2., 3.]), -0.25, "clamped to max_offset");
        assert_eq!(g.offset([f32::NAN, 0.]), 0.);
    }

    #[test]
    fn grounded_validation_rejects_bad_settings() {
        let good = grounded(&["Walk"]);
        assert!(good.validate("Mara").is_ok());
        let bad = |edit: &dyn Fn(&mut Grounded)| {
            let mut g = good.clone();
            edit(&mut g);
            g.validate("Mara").is_err()
        };
        assert!(bad(&|g| g.clips.clear()));
        assert!(bad(&|g| g.clips.push("Walk".into())));
        assert!(bad(&|g| g.clips.push(String::new())));
        assert!(bad(&|g| g.windows = vec![[2., 1.]]));
        assert!(bad(&|g| g.windows = vec![[0., 2.], [1., 3.]]));
        assert!(bad(&|g| g.windows = vec![[-1., 2.]]));
        assert!(bad(&|g| g.ramp = 0.));
        assert!(bad(&|g| g.smoothing = 0.2));
        assert!(bad(&|g| g.max_offset = f32::NAN));
        let mut t = Terrain { surfaces: vec![], actors: vec![TerrainActor::new("Mara")] };
        t.actors[0].grounded = Some(good.clone());
        assert!(t.validate().is_ok());
        t.actors[0].grounded.as_mut().unwrap().clips.clear();
        assert!(t.validate().is_err());
        assert!(ron::from_str::<Grounded>("(clips: [\"Walk\"], phase: 1)").is_err());
    }
}

impl crate::CinematicTrack {
    /// Terrain surfaces must be valid and every adapting actor must be an actor of this track.
    pub fn validate_terrain(&self) -> Result<(), String> {
        let Some(t) = &self.terrain else {
            return Ok(());
        };
        t.validate()?;
        for a in &t.actors {
            if !self.actors.iter().any(|o| o.target == a.target) {
                return Err(format!(
                    "Terrain actor {} must be an actor of the track",
                    a.target
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footing::FootPlant;
    use crate::{ActorKey, ActorTrack, CinematicTrack};

    /// Ramp rising 0.2 m along +X from x = -8.4 to -7.0, as in the studio guide recipe.
    pub(crate) fn ramp() -> SupportBox {
        let angle = (0.2f32 / 1.4).atan();
        let n = Vec3::new(-angle.sin(), angle.cos(), 0.);
        let c = Vec3::new(-7.7, 0.1, 0.) - n * 0.1;
        SupportBox {
            name: "ramp".into(),
            center: c.to_array(),
            size: [(1.4f32 * 1.4 + 0.04).sqrt(), 0.2, 1.2],
            yaw: 0.,
            pitch: 0.,
            roll: angle.to_degrees(),
        }
    }
    fn tread(name: &str, x: [f32; 2], top: f32) -> SupportBox {
        SupportBox {
            name: name.into(),
            center: [0.5 * (x[0] + x[1]), 0.5 * top, 0.],
            size: [x[1] - x[0], top, 1.2],
            yaw: 0.,
            pitch: 0.,
            roll: 0.,
        }
    }
    fn terrain() -> Terrain {
        Terrain {
            surfaces: vec![
                ramp(),
                tread("upper", [-7.0, -6.53], 0.2),
                tread("lower", [-6.53, -6.07], 0.1),
            ],
            actors: vec![TerrainActor::new("Mara")],
        }
    }

    #[test]
    fn support_follows_ramp_treads_and_ground() {
        let t = terrain();
        let h = |x: f32| t.support(x, 0., 0.).height;
        assert!(h(-8.4).abs() < 1e-4 && (h(-7.7) - 0.1).abs() < 1e-4, "ramp");
        assert!((h(-7.01) - 0.2).abs() < 2e-3 && (h(-6.8) - 0.2).abs() < 1e-6);
        assert!((h(-6.3) - 0.1).abs() < 1e-6 && h(-5.9) == 0. && h(-9.) == 0.);
        let n = t.support(-7.7, 0.3, 0.).normal;
        assert!((n.length() - 1.).abs() < 1e-5 && n.x < -0.1 && n.y > 0.98);
        assert_eq!(t.support(-6.3, 0., 0.).surface, Some(2));
        assert_eq!(
            t.support(-6.3, 0.7, 0.).surface,
            None,
            "outside the tread width"
        );
        // The flat ground wins where it is higher than a surface.
        assert_eq!(t.support(-6.3, 0., 0.5).height, 0.5);
        assert_eq!(t.support(-6.3, 0., 0.), t.support(-6.3, 0., 0.), "pure");
        // A yawed tread is queried in its own frame.
        let mut turned = tread("turned", [-0.5, 0.5], 0.3);
        turned.size[2] = 0.2;
        turned.yaw = 90.;
        let only = Terrain {
            surfaces: vec![turned],
            actors: vec![],
        };
        assert_eq!(only.support(0., 0.45, 0.).height, 0.3);
        assert_eq!(only.support(0.45, 0., 0.).height, 0.);
    }

    #[test]
    fn slope_rotation_keeps_heading_and_lays_the_sole() {
        let n = Vec3::new(-0.3, 0.9, 0.2).normalize();
        for heading in [Vec3::X, Vec3::Z, Vec3::new(0.6, 0.4, -0.8)] {
            let q = slope_rotation(n, heading);
            assert!((q * Vec3::Y - n).length() < 1e-5);
            let f = Vec3::new(heading.x, 0., heading.z).normalize();
            let g = q * f;
            let gh = Vec3::new(g.x, 0., g.z).normalize();
            assert!((gh - f).length() < 1e-5, "heading kept");
            assert!(g.dot(n).abs() < 1e-5, "heading lies in the face");
        }
        assert!(slope_rotation(Vec3::Y, Vec3::X).angle_between(Quat::IDENTITY) < 1e-5);
        assert_eq!(slope_rotation(Vec3::ZERO, Vec3::X), Quat::IDENTITY);
    }

    #[test]
    fn pelvis_drop_and_soft_lift_are_smooth() {
        let hip = Vec3::new(0., 0.9, 0.);
        assert_eq!(pelvis_drop(hip, Vec3::new(0.1, 0.2, 0.), 0.8, 0.02), 0.);
        let d = |y: f32| pelvis_drop(hip, Vec3::new(0.2, y, 0.), 0.8, 0.02);
        assert!(d(0.) > 0.05 && d(0.) > d(0.02) && d(0.02) >= 0.);
        // Without easing the dropped hip reaches the target exactly.
        let raw = pelvis_drop(hip, Vec3::new(0.2, 0., 0.), 0.8, 0.);
        assert!(((Vec3::new(0.2, 0., 0.) - (hip - Vec3::Y * raw)).length() - 0.8).abs() < 1e-4);
        // Continuous where the drop starts.
        let start = 0.9 - (0.64f32 - 0.04).sqrt();
        assert!(d(start - 1e-4) < 1e-6 && d(start + 1e-4) < 1e-6);
        assert!(
            pelvis_drop(hip, Vec3::new(0., 1.9, 0.), 0.8, 0.02) == 0.,
            "above hip"
        );
        assert_eq!(soft_lift(0.05, 0.025), 0.);
        assert!(soft_lift(0.025, 0.025).abs() < 1e-7);
        let deep = soft_lift(-0.1, 0.025);
        assert!(deep > 0.1 && deep < 0.1005);
        assert!(soft_lift(0.01, 0.025) > 0. && soft_lift(0.01, 0.025) < soft_lift(0., 0.025));
        assert_eq!(soft_lift(-0.1, 0.), 0.1);
    }

    #[test]
    fn stance_share_moves_load_toward_single_support() {
        let plant = |limb, start, end| FootPlant {
            limb,
            start,
            end,
            blend: 0.06,
            anchor: None,
            weight: 1.,
        };
        let f = FootingTrack {
            target: "Mara".into(),
            ground: 0.,
            plants: vec![plant(Limb::LeftLeg, 1., 2.), plant(Limb::RightLeg, 1.8, 3.)],
        };
        assert_eq!(stance_share(&f, 1.5, 0.25), 1.);
        assert_eq!(stance_share(&f, 2.5, 0.25), -1.);
        assert_eq!(stance_share(&f, 1.9, 0.25), 0., "double support");
        assert!(stance_share(&f, 0.9, 0.25) > 0. && stance_share(&f, 0.9, 0.25) < 1.);
        assert_eq!(stance_share(&f, 0.5, 0.25), 0.);
    }

    #[test]
    fn detection_on_a_slope_finds_raised_stances_but_not_flight() {
        use crate::footing::{
            detect_plants, detect_plants_on, AutoFooting, FootFrame, LegSamples,
        };
        let h = |x: f32| 0.1 * x.max(0.);
        let stance: [&[(usize, usize)]; 2] = [&[(4, 12), (30, 38)], &[(17, 25)]];
        let legs: Vec<LegSamples> = [Limb::LeftLeg, Limb::RightLeg]
            .into_iter()
            .zip(stance)
            .map(|(limb, list)| {
                let mut x = 0.;
                let frames = (0..49)
                    .map(|i| {
                        let rx = i as f32 / 24.;
                        let down = list.iter().any(|&(a, b)| (a..=b).contains(&i));
                        if !down {
                            x += 2. / 24.;
                        }
                        let lift = if down { 0.002 } else { 0.09 };
                        Some(FootFrame {
                            ankle: [x, h(x) + lift + 0.07, 0.],
                            sole: h(x) + lift,
                            root: [rx, 0.85 + h(rx), 0.],
                        })
                    })
                    .collect();
                LegSamples {
                    limb,
                    length: 0.8,
                    frames,
                }
            })
            .collect();
        let auto = AutoFooting::new("Mara");
        let flat = detect_plants(&auto, &legs, 2.).unwrap();
        let support = |x: f32, _: f32| h(x);
        let on = detect_plants_on(&auto, &legs, 2., Some(&support)).unwrap();
        let frames = |d: &crate::footing::Detection| {
            d.contacts
                .iter()
                .map(|c| (c.limb, c.first_frame, c.last_frame))
                .collect::<Vec<_>>()
        };
        let want = vec![
            (Limb::LeftLeg, 4, 12),
            (Limb::LeftLeg, 30, 38),
            (Limb::RightLeg, 17, 25),
        ];
        assert_ne!(frames(&flat), want, "flat ground misses raised stances");
        assert_eq!(frames(&on), want, "{:#?}", on.contacts);
        assert!(on.contacts.iter().all(|c| c.sole_min > 0. && c.sole_max < 0.01));
        assert!(on.track.validate(2.).is_ok());
        // Without a support query the result is the flat detection, bit for bit.
        assert_eq!(detect_plants_on(&auto, &legs, 2., None).unwrap(), flat);
    }

    #[test]
    fn terrain_is_optional_validated_and_strict() {
        let mut t = CinematicTrack::preset_boss_reveal();
        assert!(!ron::to_string(&t).unwrap().contains("terrain"));
        assert!(t.validate_terrain().is_ok());
        t.terrain = Some(terrain());
        assert!(t.validate_terrain().is_err(), "actor must be in the track");
        t.actors.push(ActorTrack {
            target: "Mara".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0.; 3],
                yaw: 0.,
                clip: "Walk".into(),
                speed: 1.,
                ease: false,
            }],
        });
        assert!(t.validate_terrain().is_ok());
        let back: CinematicTrack = ron::from_str(&ron::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        let bad = |edit: &dyn Fn(&mut Terrain)| {
            let mut x = terrain();
            edit(&mut x);
            x.validate().is_err()
        };
        assert!(bad(&|x| x.surfaces[0].roll = 60.));
        assert!(bad(&|x| {
            x.surfaces[0].pitch = 35.;
            x.surfaces[0].roll = 35.;
        }));
        assert!(bad(&|x| x.surfaces[1].size[0] = 0.));
        assert!(bad(&|x| x.surfaces[1].center[1] = f32::NAN));
        assert!(bad(&|x| x.surfaces[2].name = "upper".into()));
        assert!(bad(&|x| x.surfaces[2].name.clear()));
        assert!(bad(&|x| x.actors[0].transfer = 1.5));
        assert!(bad(&|x| x.actors[0].transfer_blend = 0.));
        assert!(bad(&|x| x.actors[0].clearance = -0.1));
        assert!(bad(&|x| x.actors.push(TerrainActor::new("Mara"))));
        assert!(bad(&|x| x.surfaces = vec![ramp(); 65]));
        assert!(ron::from_str::<TerrainActor>(r#"(target:"Mara",phase:1)"#).is_err());
        let parsed: TerrainActor = ron::from_str(r#"(target:"Mara")"#).unwrap();
        assert_eq!(parsed, TerrainActor::new("Mara"));
    }
}
