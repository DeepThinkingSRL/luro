//! Phase-aware step planning for grounded walking (Cinema 47a follow-up).
//!
//! Opt-in through `TerrainActor::stride`. Height-based contact detection cannot tell a
//! stance foot from a swing foot once the grounded pelvis rests the lower sole on the
//! support: both soles stay near the ground, so both feet were held for most of each cycle.
//! This planner instead times alternating steps from the actor's route motion only: a foot
//! is released when the root starts moving, steps are short and bounded, each foot stands
//! for about `stance` of its cycle, the hold positions keep the lateral foot spacing in the
//! rotating hip frame, and after the root stops a closing step brings the feet together.
//! Everything is a pure function of the route and timeline time (no state, no cache).
use crate::footing::FootPlant;
use serde::{Deserialize, Serialize};

fn step() -> f32 {
    0.45
}
fn stance() -> f32 {
    0.56
}
fn lift() -> f32 {
    0.06
}
fn min_speed() -> f32 {
    0.06
}
fn max_drop() -> f32 {
    0.06
}
fn reach() -> f32 {
    0.6
}

/// Settings of the opt-in phase-aware walk planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stride {
    /// Longest distance the body travels per step, metres, 0.15 to 1.2 (default 0.45).
    #[serde(default = "step")]
    pub step: f32,
    /// Share of each foot's cycle spent standing, 0.5 to 0.7 (default 0.56).
    #[serde(default = "stance")]
    pub stance: f32,
    /// Highest sole lift during a swing, metres, 0.01 to 0.2 (default 0.06).
    #[serde(default = "lift")]
    pub lift: f32,
    /// Lateral distance between the feet, metres, 0.05 to 0.5; absent uses the rig's hip
    /// joint spacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f32>,
    /// Root speed (metres/second, turning counted at the feet) below which the body is
    /// standing, 0.01 to 0.5 (default 0.06).
    #[serde(default = "min_speed")]
    pub min_speed: f32,
    /// Largest pelvis lowering for reach while striding, metres, 0 to 0.15 (default 0.06);
    /// it grows linearly up to half of this and then saturates smoothly.
    #[serde(default = "max_drop")]
    pub max_drop: f32,
    /// Largest horizontal distance of a foot from the hip, leg lengths, 0.3 to 0.9
    /// (default 0.6); a farther planned foot slides toward the body instead of bending the
    /// knee down.
    #[serde(default = "reach")]
    pub reach: f32,
}

impl Default for Stride {
    fn default() -> Self {
        Self {
            step: step(),
            stance: stance(),
            lift: lift(),
            width: None,
            min_speed: min_speed(),
            max_drop: max_drop(),
            reach: reach(),
        }
    }
}

impl Stride {
    pub fn validate(&self, target: &str) -> Result<(), String> {
        let ok = (0.15..=1.2).contains(&self.step)
            && (0.5..=0.7).contains(&self.stance)
            && (0.01..=0.2).contains(&self.lift)
            && self.width.map_or(true, |w| (0.05..=0.5).contains(&w))
            && (0.01..=0.5).contains(&self.min_speed)
            && (0.0..=0.15).contains(&self.max_drop)
            && (0.3..=0.9).contains(&self.reach);
        if ok {
            Ok(())
        } else {
            Err(format!(
                "Invalid stride for {target} (step 0.15 to 1.2, stance 0.5 to 0.7, lift 0.01 to 0.2, width 0.05 to 0.5, min_speed 0.01 to 0.5, max_drop 0 to 0.15, reach 0.3 to 0.9)"
            ))
        }
    }
}

/// Horizontal actor root: world X and Z and yaw in radians (actors face +Z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootPose {
    pub x: f32,
    pub z: f32,
    pub yaw: f32,
}

/// One foot hold: world X/Z kept from `start` to `end`, placed in the hip frame of `yaw`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    pub start: f32,
    pub end: f32,
    pub pos: [f32; 2],
    pub yaw: f32,
}

/// Holds of the left (0) and right (1) foot in time order; a swing joins consecutive holds.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub holds: [Vec<Hold>; 2],
    /// Lateral foot spacing used, metres.
    pub width: f32,
    /// Highest swing lift, metres.
    pub lift: f32,
    /// Root yaw sampled every [`DT`] from `span[0]`, for the hip frame during swings.
    pub yaws: Vec<f32>,
    pub span: [f32; 2],
}

/// Planned foot at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FootState {
    /// World X and Z.
    pub pos: [f32; 2],
    /// Sole lift above the support, metres (0 while held).
    pub lift: f32,
    /// 1 while held, 0 in swing.
    pub held: f32,
    /// Weight of the planned level sole orientation: 1 while held, easing to 0 in the
    /// first 30 % of a swing and back to 1 in its last 30 %.
    pub flat: f32,
    /// Planned foot heading (yaw, radians).
    pub yaw: f32,
}

/// Planner sampling step, seconds.
pub const DT: f32 = 1. / 60.;
/// Most route samples per plan (600 s).
pub const MAX_SAMPLES: usize = 36_001;

/// Plans alternating steps over `span` from `root` (see the module docs). `active` tells
/// whether stepping is allowed at a time (the grounded selection); `width` is the lateral
/// foot spacing.
pub fn plan(
    stride: &Stride,
    width: f32,
    span: [f32; 2],
    root: &dyn Fn(f32) -> RootPose,
    active: &dyn Fn(f32) -> bool,
) -> Plan {
    let width = stride.width.unwrap_or(width);
    let half = 0.5 * width;
    let mut out = Plan {
        holds: [vec![], vec![]],
        width,
        lift: stride.lift,
        yaws: vec![],
        span,
    };
    let valid =
        span.iter().all(|v| v.is_finite()) && span[1] >= span[0] && width.is_finite() && width > 0.;
    if !valid {
        return out;
    }
    let n = (((span[1] - span[0]) / DT).ceil().max(0.) as usize + 1).min(MAX_SAMPLES);
    let dt = if n > 1 {
        (span[1] - span[0]) / (n - 1) as f32
    } else {
        0.
    };
    let t_at = |i: usize| span[0] + i as f32 * dt;
    let poses: Vec<RootPose> = (0..n).map(|i| root(t_at(i))).collect();
    out.yaws = poses.iter().map(|p| p.yaw).collect();
    // Travelled distance, turning counted at the feet; segment i-1..i moving or not.
    let mut dist = vec![0f32; n];
    let mut moving = vec![false; n];
    for i in 1..n {
        let (a, b) = (poses[i - 1], poses[i]);
        let d =
            ((b.x - a.x).powi(2) + (b.z - a.z).powi(2)).sqrt() + wrap(b.yaw - a.yaw).abs() * half;
        let d = if d.is_finite() { d } else { 0. };
        dist[i] = dist[i - 1] + d;
        moving[i] = dt > 0. && d / dt > stride.min_speed && active(t_at(i - 1)) && active(t_at(i));
    }
    // Motion intervals (sample indices), short pauses merged, tiny shuffles ignored.
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 1;
    while i < n {
        if !moving[i] {
            i += 1;
            continue;
        }
        let a = i - 1;
        while i < n && moving[i] {
            i += 1;
        }
        let b = i - 1;
        match runs.last_mut() {
            Some(r) if t_at(a) - t_at(r.1) < MERGE => r.1 = b,
            _ => runs.push((a, b)),
        }
    }
    runs.retain(|&(a, b)| dist[b] - dist[a] >= MIN_TRAVEL);
    let time_at = |s: f32, a: usize, b: usize| -> f32 {
        let j = a + dist[a..=b].partition_point(|&d| d < s);
        if j <= a {
            return t_at(a);
        }
        if j > b {
            return t_at(b);
        }
        let (d0, d1) = (dist[j - 1], dist[j]);
        let u = if d1 > d0 { (s - d0) / (d1 - d0) } else { 1. };
        t_at(j - 1) + u * dt
    };
    let d = stride.stance;
    let start_pose = poses[0];
    let mut cur: [Hold; 2] = [0, 1].map(|s| Hold {
        start: span[0],
        end: span[1],
        pos: stand(start_pose, s, half),
        yaw: start_pose.yaw,
    });
    let mut prev_end = f32::NEG_INFINITY;
    let mut prev_ds = 0f32;
    for (a, b) in runs {
        let (t0, t1) = (t_at(a), t_at(b));
        let total = dist[b] - dist[a];
        // A half first step (gait initiation), then whole steps; the last one ends at t1.
        let steps = ((total / stride.step + 0.5).ceil().max(1.) as usize)
            .min(((t1 - t0) / MIN_PERIOD).floor().max(1.) as usize);
        let l = total / (steps as f32 - 0.5);
        let mut mids: Vec<f32> = (0..=steps)
            .map(|k| {
                let s = if k == 0 { 0. } else { (k as f32 - 0.5) * l };
                time_at(dist[a] + s.min(total), a, b)
            })
            .collect();
        mids[0] = t0;
        mids[steps] = t1;
        // First the foot on the side the body moves toward, so the legs open, not cross.
        let r0 = poses[a];
        let r1 = root(mids[1]);
        let left = side_dir(r0.yaw);
        let lateral = (r1.x - r0.x) * left[0] + (r1.z - r0.z) * left[1];
        let mut foot = if lateral > 1e-3 { 0 } else { 1 };
        for k in 1..=steps + 1 {
            let period = if k <= steps {
                mids[k] - mids[k - 1]
            } else {
                mids[steps] - mids[steps - 1]
            };
            let ds = ((2. * d - 1.) * period).max(MIN_DOUBLE);
            let sw = (2. * (1. - d) * period).clamp(MIN_SWING, MAX_SWING);
            let land = if k <= steps { mids[k] - ds } else { t1 + ds };
            let start = if k == 1 {
                t0.max(prev_end + prev_ds)
            } else {
                (prev_end + prev_ds).max(land - sw)
            };
            if start >= span[1] {
                break;
            }
            let end = start + sw;
            // Centred on the body: under the hip at the middle of the coming stance.
            let centre = if k < steps {
                0.5 * (end + mids[k + 1])
            } else {
                t1
            };
            let r = root(centre.min(t1));
            let mut pos = stand(r, foot, half);
            let other = cur[1 - foot].pos;
            pos = keep_apart(pos, other, r.yaw, foot, width);
            let from = cur[foot].pos;
            let travel = ((pos[0] - from[0]).powi(2) + (pos[1] - from[1]).powi(2)).sqrt();
            let end = end.max(start + (travel * PEAK / MAX_FOOT_SPEED).min(SLOW_SWING));
            pos = keep_apart(pos, other, root(end).yaw, foot, width);
            pos = keep_apart(pos, other, r.yaw, foot, width);
            cur[foot].end = start;
            out.holds[foot].push(cur[foot]);
            cur[foot] = Hold {
                start: end,
                end: span[1].max(end),
                pos,
                yaw: r.yaw,
            };
            prev_end = end;
            prev_ds = ds;
            foot = 1 - foot;
        }
    }
    for (s, h) in cur.into_iter().enumerate() {
        out.holds[s].push(h);
    }
    out
}

/// Pauses shorter than this (seconds) join two motion intervals.
const MERGE: f32 = 0.2;
/// Motion intervals travelling less than this (metres) take no step.
const MIN_TRAVEL: f32 = 0.03;
/// Shortest step period, seconds.
const MIN_PERIOD: f32 = 0.25;
/// Shortest double support between two swings, seconds.
const MIN_DOUBLE: f32 = 0.04;
/// Swing duration bounds, seconds.
const MIN_SWING: f32 = 0.2;
const MAX_SWING: f32 = 0.6;
/// Peak swing speed over average hold-to-hold speed (travel over 88 % of the swing with a
/// 4/3 trapezoidal peak).
const PEAK: f32 = 4. / 3. / 0.88;
/// Highest planned swing speed, metres/second; longer swings are lengthened up to
/// [`SLOW_SWING`] seconds.
const MAX_FOOT_SPEED: f32 = 4.;
const SLOW_SWING: f32 = 0.8;
/// Smallest lateral spacing kept between the feet, share of the width.
const APART: f32 = 0.75;

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// The hip's left axis (local +X turned by `yaw`).
fn side_dir(yaw: f32) -> [f32; 2] {
    [yaw.cos(), -yaw.sin()]
}

/// Standing position of foot `side` beside `r`.
fn stand(r: RootPose, side: usize, half: f32) -> [f32; 2] {
    let s = if side == 0 { half } else { -half };
    let l = side_dir(r.yaw);
    [r.x + l[0] * s, r.z + l[1] * s]
}

/// `pos` of foot `side` pushed outward along the hip's left axis of `yaw` so it stays at
/// least [`APART`] of `width` on its own side of `other`.
fn keep_apart(pos: [f32; 2], other: [f32; 2], yaw: f32, side: usize, width: f32) -> [f32; 2] {
    let l = side_dir(yaw);
    let sign = if side == 0 { 1. } else { -1. };
    let sep = sign * ((pos[0] - other[0]) * l[0] + (pos[1] - other[1]) * l[1]);
    let need = APART * width - sep;
    if need > 0. {
        [pos[0] + l[0] * sign * need, pos[1] + l[1] * sign * need]
    } else {
        pos
    }
}

/// Sideways offset at mid-swing that keeps the swing from `a` to `b` at least `need` from
/// the standing foot `q`: zero when the straight path already clears it, else away from
/// `q` (or toward the foot's own side of the hip frame `yaw` when `q` is on the path).
fn bulge(a: [f32; 2], b: [f32; 2], q: [f32; 2], side: usize, need: f32, yaw: f32) -> [f32; 2] {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 < 1e-8 {
        return [0., 0.];
    }
    let u = (((q[0] - a[0]) * d[0] + (q[1] - a[1]) * d[1]) / len2).clamp(0., 1.);
    let c = [a[0] + u * d[0] - q[0], a[1] + u * d[1] - q[1]];
    let dist = (c[0] * c[0] + c[1] * c[1]).sqrt();
    if u <= 0. || u >= 1. || !dist.is_finite() {
        return [0., 0.];
    }
    let len = len2.sqrt();
    let mut n = [-d[1] / len, d[0] / len];
    let l = side_dir(yaw);
    let own = if side == 0 { 1. } else { -1. };
    if (n[0] * l[0] + n[1] * l[1]) * own < 0. {
        n = [-n[0], -n[1]];
    }
    // Clearance toward the foot's own side; the bump 4u(1-u) scales the needed push.
    let away = n[0] * c[0] + n[1] * c[1];
    if away >= need {
        return [0., 0.];
    }
    let w = (4. * u * (1. - u)).max(0.25);
    let push = (need - away) / w;
    [n[0] * push, n[1] * push]
}

fn held(h: &Hold) -> FootState {
    FootState {
        pos: h.pos,
        lift: 0.,
        held: 1.,
        flat: 1.,
        yaw: h.yaw,
    }
}

/// Position along a swing with trapezoidal velocity: eased over the first and last quarter
/// (C1), constant between, peak 4/3 of the average.
fn travel_ease(u: f32) -> f32 {
    const R: f32 = 0.25;
    let u = u.clamp(0., 1.);
    let v = 1. / (1. - R);
    if u < R {
        v * u * u / (2. * R)
    } else if u <= 1. - R {
        v * (u - 0.5 * R)
    } else {
        1. - v * (1. - u) * (1. - u) / (2. * R)
    }
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

impl Plan {
    /// The hold of `side` that is or was last active at `t`.
    fn hold_at(&self, side: usize, t: f32) -> Option<(usize, &Hold)> {
        let h = &self.holds[side];
        let i = h.partition_point(|x| x.start <= t).max(1) - 1;
        h.get(i).map(|x| (i, x))
    }

    /// Root yaw at `t`, interpolated from the samples (shortest angle).
    fn root_yaw(&self, t: f32) -> Option<f32> {
        let n = self.yaws.len();
        if n == 0 {
            return None;
        }
        let dt = if n > 1 {
            (self.span[1] - self.span[0]) / (n - 1) as f32
        } else {
            1.
        };
        let x = ((t - self.span[0]) / dt.max(1e-6)).clamp(0., (n - 1) as f32);
        let i = (x.floor() as usize).min(n - 1);
        let j = (i + 1).min(n - 1);
        let u = x - i as f32;
        Some(self.yaws[i] + wrap(self.yaws[j] - self.yaws[i]) * u)
    }

    /// Planned state of foot `side` (0 left, 1 right) at `t`.
    pub fn foot(&self, side: usize, t: f32) -> Option<FootState> {
        let h = self.holds.get(side)?;
        let (i, a) = self.hold_at(side, t)?;
        let Some(b) = h.get(i + 1).filter(|_| t > a.end && t >= a.start) else {
            return Some(held(a));
        };
        let u = ((t - a.end) / (b.start - a.end).max(1e-4)).clamp(0., 1.);
        // The foot rises first, travels, then sets down: lift is full from 20 % to 80 % of
        // the swing and travel runs from 6 % to 94 %.
        let e = travel_ease((u - 0.06) / 0.88);
        #[allow(unused_mut)]
        let mut pos = [
            a.pos[0] + e * (b.pos[0] - a.pos[0]),
            a.pos[1] + e * (b.pos[1] - a.pos[1]),
        ];
        let travel = ((b.pos[0] - a.pos[0]).powi(2) + (b.pos[1] - a.pos[1]).powi(2)).sqrt();
        if let Some((_, other)) = self.hold_at(1 - side, t) {
            let mean = a.yaw + 0.5 * wrap(b.yaw - a.yaw);
            let off = bulge(a.pos, b.pos, other.pos, side, APART * self.width, mean);
            let k = 4. * e * (1. - e);
            pos = [pos[0] + off[0] * k, pos[1] + off[1] * k];
        }
        let lift =
            self.lift * (travel / 0.25).clamp(0.25, 1.) * smooth(u / 0.2) * smooth((1. - u) / 0.2);
        let yaw = a.yaw + wrap(b.yaw - a.yaw) * e;
        if let Some((_, other)) = self.hold_at(1 - side, t) {
            pos = keep_apart(
                pos,
                other.pos,
                self.root_yaw(t).unwrap_or(yaw),
                side,
                self.width,
            );
        }
        Some(FootState {
            pos,
            lift,
            held: 0.,
            flat: 1. - smooth(u / 0.3) + smooth((u - 0.7) / 0.3),
            yaw,
        })
    }

    /// The holds as ordinary foot plants inside `0..=duration`.
    pub fn plants(&self, duration: f32) -> Vec<FootPlant> {
        let mut out = Vec::new();
        for (side, holds) in self.holds.iter().enumerate() {
            let limb = if side == 0 {
                crate::acting::Limb::LeftLeg
            } else {
                crate::acting::Limb::RightLeg
            };
            for h in holds {
                let (s, e) = (h.start.max(0.), h.end.min(duration));
                if e - s > 1e-3 {
                    out.push(FootPlant {
                        limb,
                        start: s,
                        end: e,
                        blend: 0.,
                        anchor: None,
                        weight: 1.,
                    });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::footing::FootingTrack;

    /// Piecewise linear route through `(time, x, z, yaw degrees)` keys.
    fn route(keys: &[(f32, f32, f32, f32)]) -> impl Fn(f32) -> RootPose + '_ {
        move |t: f32| {
            let i = keys.partition_point(|k| k.0 <= t).saturating_sub(1);
            let a = keys[i];
            let b = keys.get(i + 1).copied().unwrap_or(a);
            let u = ((t - a.0) / (b.0 - a.0).max(1e-4)).clamp(0., 1.);
            RootPose {
                x: a.1 + u * (b.1 - a.1),
                z: a.2 + u * (b.2 - a.2),
                yaw: (a.3 + u * (b.3 - a.3)).to_radians(),
            }
        }
    }

    const STRAIGHT: [(f32, f32, f32, f32); 4] = [
        (0., 0., 0., 0.),
        (1., 0., 0., 0.),
        (4., 0., 3.3, 0.),
        (5., 0., 3.3, 0.),
    ];
    const TURN: [(f32, f32, f32, f32); 5] = [
        (0., 0., 0., 0.),
        (0.5, 0., 0., 0.),
        (2., 0., 1.6, 0.),
        (2.45, 0.35, 1.75, 90.),
        (4., 1.9, 1.75, 90.),
    ];

    fn sample(p: &Plan, side: usize, t: f32) -> FootState {
        p.foot(side, t)
            .unwrap_or_else(|| panic!("foot {side} at {t}"))
    }

    /// Left minus right foot along the hip's left axis (+X turned by yaw).
    fn spacing(p: &Plan, r: &RootPose, t: f32) -> f32 {
        let (l, rt) = (sample(p, 0, t).pos, sample(p, 1, t).pos);
        (l[0] - rt[0]) * r.yaw.cos() - (l[1] - rt[1]) * r.yaw.sin()
    }

    #[test]
    fn straight_walk_alternates_with_short_holds_and_a_closing_step() {
        let root = route(&STRAIGHT);
        let p = plan(&Stride::default(), 0.2, [0., 5.], &root, &|_| true);
        assert!(p.holds.iter().all(|h| h.len() >= 3), "{p:?}");
        let mut longest_moving = [0f32; 2];
        for side in 0..2 {
            for h in &p.holds[side] {
                assert!(h.end >= h.start);
                let (a, b) = (h.start.max(1.), h.end.min(4.));
                if b > a && h.start > 1.05 && h.end < 3.95 {
                    longest_moving[side] = longest_moving[side].max(b - a);
                }
            }
        }
        // About 0.55 m steps at 1.1 m/s: holds of roughly 0.5 to 0.6 s, never most of 1 s.
        assert!(
            longest_moving.iter().all(|&d| d > 0.3 && d < 0.75),
            "{longest_moving:?}"
        );
        let mut both_held = 0;
        let mut n = 0;
        for i in 0..=300 {
            let t = i as f32 / 60.;
            let (l, r) = (sample(&p, 0, t), sample(&p, 1, t));
            assert!(l.held + r.held >= 1., "a foot supports the body at {t}");
            if (1.3..3.7).contains(&t) {
                n += 1;
                both_held += usize::from(l.held + r.held >= 2.);
            }
            assert!(l.lift >= 0. && l.lift <= 0.061 && r.lift <= 0.061);
        }
        let double = both_held as f32 / n as f32;
        assert!(
            (0.05..=0.35).contains(&double),
            "double support share {double}"
        );
        // Released on motion onset: a foot is in swing within 50 ms of 1 s.
        let first = p.holds.iter().map(|h| h[0].end).fold(f32::MAX, f32::min);
        assert!((1.0..=1.05).contains(&first), "first release {first}");
        // Graceful stop: both feet beside the final root, spaced by the width.
        for side in 0..2 {
            let last = p.holds[side].last().unwrap();
            assert!(last.start < 4.7, "closing step by {}", last.start);
            let x = if side == 0 { 0.1 } else { -0.1 };
            assert!((last.pos[0] - x).abs() < 0.02 && (last.pos[1] - 3.3).abs() < 0.02);
        }
        for i in 0..=300 {
            let t = i as f32 / 60.;
            let s = spacing(&p, &root(t), t);
            assert!(s > 0.12, "feet spacing {s} at {t}");
        }
    }

    #[test]
    fn sharp_turn_keeps_feet_apart_and_steps_stay_bounded() {
        let root = route(&TURN);
        let p = plan(&Stride::default(), 0.2, [0., 4.], &root, &|_| true);
        let mut prev = [sample(&p, 0, 0.).pos, sample(&p, 1, 0.).pos];
        for i in 1..=240 {
            let t = i as f32 / 60.;
            let s = spacing(&p, &root(t), t);
            assert!(s > 0.1, "legs cross at {t}: {s}");
            for side in 0..2 {
                let f = sample(&p, side, t);
                let v = ((f.pos[0] - prev[side][0]).powi(2) + (f.pos[1] - prev[side][1]).powi(2))
                    .sqrt()
                    * 60.;
                assert!(
                    v < 4.5,
                    "foot {side} speed {v} at {t}: {f:?}\n{:?}\nother {:?}",
                    p.holds[side],
                    p.holds[1 - side]
                );
                prev[side] = f.pos;
                let r = root(t);
                let d = ((f.pos[0] - r.x).powi(2) + (f.pos[1] - r.z).powi(2)).sqrt();
                assert!(d < 0.5, "foot {side} {d} m from the root at {t}");
            }
        }
    }

    #[test]
    fn plan_is_deterministic_and_gives_valid_plants() {
        let root = route(&TURN);
        let a = plan(&Stride::default(), 0.2, [0., 4.], &root, &|_| true);
        let b = plan(&Stride::default(), 0.2, [0., 4.], &root, &|_| true);
        assert_eq!(a, b);
        let track = FootingTrack {
            target: "A".into(),
            ground: 0.,
            plants: a.plants(4.),
        };
        assert!(track.plants.len() >= 6);
        track.validate(4.).unwrap();
        // Standing still: no steps, both feet held throughout.
        let still = route(&STRAIGHT[..2]);
        let s = plan(&Stride::default(), 0.2, [0., 1.], &still, &|_| true);
        assert!(s.holds.iter().all(|h| h.len() == 1), "{s:?}");
    }

    #[test]
    fn stride_settings_are_validated() {
        Stride::default().validate("A").unwrap();
        let bad = |f: &dyn Fn(&mut Stride)| {
            let mut s = Stride::default();
            f(&mut s);
            s.validate("A").is_err()
        };
        assert!(bad(&|s| s.step = 0.));
        assert!(bad(&|s| s.stance = 0.9));
        assert!(bad(&|s| s.lift = f32::NAN));
        assert!(bad(&|s| s.width = Some(2.)));
        assert!(bad(&|s| s.reach = 1.));
        let back: Stride = ron::from_str("()").unwrap();
        assert_eq!(back, Stride::default());
        assert!(ron::from_str::<Stride>("(phase: 1)").is_err());
    }
}
