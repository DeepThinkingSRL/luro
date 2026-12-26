//! Opt-in, non-mutating motion audit for cinematic tracks.
//!
//! It flags arm reach keys anchored to the actor itself that keep the hand on the wrong side
//! of the body (a right hand left of the spine plane, or a left hand right of it) with a
//! substantial IK weight while the actor walks or turns. Such keys usually come from a sign
//! error and drag the arm through the torso. This is a conservative advisory, not a
//! collision test: it reads key data only, never meshes or posed bones.
//!
//! Conventions follow the renderer: an actor faces +Z in its own frame with +Y up, so its left
//! is +X and its right is -X. Actor roots use [`ActorTrack::sample`] and reach targets use
//! [`ActingTrack::reach`] (smoothstep between keys, plant keys resolved at their own time),
//! the same interpolation playback uses. `[0, end)` is split into half-open intervals of about
//! 1/30 s (capped at 18 000 per arm), each sampled at its start, so results are bounded and
//! deterministic. Interval times are computed from their index rather than accumulated, and a
//! finding's `end` and `moving_end` are the exclusive end of their last interval, never past
//! `end`; `crossed_seconds` is always `end - start`.
use crate::acting::{ActingTrack, Anchor, Limb};
use crate::direction::ActorTrack;
use glam::{Quat, Vec2, Vec3};
use serde::Serialize;

const STEP: f32 = 1. / 30.;
const MAX_SAMPLES: usize = 18_000;
/// Metres past the spine plane before a target counts as crossed.
pub const SIDE_MARGIN: f32 = 0.05;
/// IK weight below which the animated arm dominates and nothing is reported.
pub const MIN_WEIGHT: f32 = 0.5;
/// Shorter crossed intervals are treated as intentional gestures.
pub const MIN_CROSSED_SECONDS: f32 = 0.75;
/// Crossed intervals need at least this much root travel or turning to be reported.
pub const MIN_MOVING_SECONDS: f32 = 0.5;
/// Horizontal root speed in m/s that counts as moving.
pub const MOVE_SPEED: f32 = 0.1;
/// Root turn rate in degrees per second that counts as turning.
pub const TURN_SPEED: f32 = 15.;

/// Diagnostic code of a prolonged wrong-side self-relative arm reach.
pub const CODE: &str = "wrong_side_self_reach";

/// One suspicious interval of one arm.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MotionFinding {
    pub code: &'static str,
    pub target: String,
    pub limb: Limb,
    pub start: f32,
    pub end: f32,
    pub evidence: Evidence,
    pub suggestion: String,
}

/// Measurements behind a [`MotionFinding`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evidence {
    /// Seconds the weighted target stayed past the spine plane.
    pub crossed_seconds: f32,
    /// Seconds of that interval in which the actor root moved or turned.
    pub moving_seconds: f32,
    pub moving_start: f32,
    pub moving_end: f32,
    pub max_weight: f32,
    /// Largest distance in metres past the spine plane (actor-local X).
    pub max_cross: f32,
    pub peak_time: f32,
    /// Blended target at `peak_time` in the actor frame (+X left, +Y up, +Z forward).
    pub peak_local: [f32; 3],
    /// Times of the keys of this arm anchored to the actor itself.
    pub self_keys: Vec<f32>,
}

/// Audits both arms of every acting track over `[0, end]` seconds. Pure and deterministic;
/// actors without an actor track never move and are never reported.
pub fn audit(actors: &[ActorTrack], acting: &[ActingTrack], end: f32) -> Vec<MotionFinding> {
    let mut out = Vec::new();
    if !(end.is_finite() && end > 0.) {
        return out;
    }
    let n = ((end / STEP).ceil() as usize).clamp(1, MAX_SAMPLES);
    // Start of interval `i`; the last interval ends exactly at `end`.
    let at = |i: usize| -> f32 {
        if i >= n {
            end
        } else {
            (f64::from(end) * i as f64 / n as f64) as f32
        }
    };
    for track in acting {
        let Some(actor) = actors.iter().find(|a| a.target == track.target) else {
            continue;
        };
        for limb in [Limb::LeftArm, Limb::RightArm] {
            let self_keys: Vec<f32> = track
                .reach
                .iter()
                .filter(|k| {
                    k.limb == limb && k.target.relative_to.as_deref() == Some(track.target.as_str())
                })
                .map(|k| k.time)
                .collect();
            if self_keys.is_empty() {
                continue;
            }
            let mut run: Option<Run> = None;
            for i in 0..n {
                let (t, t1) = (at(i), at(i + 1));
                match crossed(track, actor, limb, t) {
                    Some(hit) => {
                        run.get_or_insert_with(|| Run::new(t))
                            .add(t, t1, hit, moving(actor, t, t1))
                    }
                    None => finish(run.take(), track, limb, &self_keys, &mut out),
                }
            }
            finish(run.take(), track, limb, &self_keys, &mut out);
        }
    }
    out
}

fn frame(actor: &ActorTrack, t: f32) -> Option<(Quat, Vec3)> {
    let (_, rot, pos) = actor
        .sample(t, Vec3::ONE)?
        .model
        .to_scale_rotation_translation();
    Some((rot, pos))
}

/// Weight, distance past the spine plane and actor-local target when the arm is crossed.
fn crossed(
    track: &ActingTrack,
    actor: &ActorTrack,
    limb: Limb,
    t: f32,
) -> Option<(f32, f32, Vec3)> {
    let s = track.reach(limb, t)?;
    if s.weight < MIN_WEIGHT {
        return None;
    }
    let me = track.target.as_str();
    let is_self = |a: &Anchor| a.relative_to.as_deref() == Some(me);
    if !is_self(&s.from.target) && !is_self(&s.to.target) {
        return None;
    }
    // Targets anchored to other entities are skipped: the audit only knows this actor's frame.
    let resolve = |a: &Anchor, at: f32| -> Option<Vec3> {
        let p = Vec3::from_array(a.position);
        match a.relative_to.as_deref() {
            None => Some(p),
            Some(name) if name == me => frame(actor, at).map(|(r, o)| o + r * p),
            Some(_) => None,
        }
    };
    let world = resolve(&s.from.target, s.from_time)?.lerp(resolve(&s.to.target, s.to_time)?, s.u);
    let (rot, origin) = frame(actor, t)?;
    let local = rot.inverse() * (world - origin);
    let cross = if limb.is_left() { -local.x } else { local.x };
    (local.is_finite() && cross > SIDE_MARGIN).then_some((s.weight, cross, local))
}

/// Whether the root moves or turns over the interval `[t, t1)`.
fn moving(actor: &ActorTrack, t: f32, t1: f32) -> bool {
    let dt = t1 - t;
    if !(dt > 0.) {
        return false;
    }
    let (Some((r0, p0)), Some((r1, p1))) = (frame(actor, t), frame(actor, t1)) else {
        return false;
    };
    let travel = Vec2::new(p1.x - p0.x, p1.z - p0.z).length();
    travel / dt > MOVE_SPEED || r0.angle_between(r1).to_degrees() / dt > TURN_SPEED
}

/// One contiguous crossed run of half-open intervals; `end` is exclusive.
struct Run {
    start: f32,
    end: f32,
    /// Moving seconds, summed in f64 to avoid drift over long takes.
    moving: f64,
    moving_start: Option<f32>,
    moving_end: f32,
    max_weight: f32,
    max_cross: f32,
    peak_time: f32,
    peak_local: Vec3,
}

impl Run {
    fn new(t: f32) -> Self {
        Self {
            start: t,
            end: t,
            moving: 0.,
            moving_start: None,
            moving_end: t,
            max_weight: 0.,
            max_cross: 0.,
            peak_time: t,
            peak_local: Vec3::ZERO,
        }
    }

    /// Adds the interval `[t, t1)` sampled at `t`.
    fn add(&mut self, t: f32, t1: f32, (weight, cross, local): (f32, f32, Vec3), moving: bool) {
        self.end = t1;
        if moving {
            self.moving += f64::from(t1) - f64::from(t);
            self.moving_start.get_or_insert(t);
            self.moving_end = t1;
        }
        self.max_weight = self.max_weight.max(weight);
        if cross > self.max_cross {
            self.max_cross = cross;
            self.peak_time = t;
            self.peak_local = local;
        }
    }
}

fn round(x: f32) -> f32 {
    (x * 1000.).round() / 1000.
}

fn finish(
    run: Option<Run>,
    track: &ActingTrack,
    limb: Limb,
    self_keys: &[f32],
    out: &mut Vec<MotionFinding>,
) {
    let Some(r) = run else { return };
    // Runs are contiguous, so the crossed time is exactly the reported interval.
    let crossed = r.end - r.start;
    let moving = r.moving as f32;
    if crossed < MIN_CROSSED_SECONDS || moving < MIN_MOVING_SECONDS {
        return;
    }
    let (name, side, sign) = if limb.is_left() {
        ("left_arm", "left", "positive")
    } else {
        ("right_arm", "right", "negative")
    };
    out.push(MotionFinding {
        code: CODE,
        target: track.target.clone(),
        limb,
        start: round(r.start),
        end: round(r.end),
        evidence: Evidence {
            crossed_seconds: round(r.end) - round(r.start),
            moving_seconds: round(moving),
            moving_start: round(r.moving_start.unwrap_or(r.start)),
            moving_end: round(r.moving_end),
            max_weight: round(r.max_weight),
            max_cross: round(r.max_cross),
            peak_time: round(r.peak_time),
            peak_local: r.peak_local.to_array().map(round),
            self_keys: self_keys.to_vec(),
        },
        suggestion: format!(
            "{name} of {} holds a self-relative target on the wrong side of the body while the actor moves or turns, which can bury the arm in the torso. Keep the {side} hand at {sign} local X (+X is the actor's left), fade the reach weight to 0 before {:.2} s, or anchor it to a prop or world point. Advisory only; check the drawn pose.",
            track.target, r.start
        ),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{Anchor, ReachKey};
    use crate::direction::ActorKey;

    fn key(time: f32, x: f32, z: f32, yaw: f32) -> ActorKey {
        ActorKey {
            time,
            position: [x, 0.85, z],
            yaw,
            clip: String::new(),
            speed: 1.,
            ease: false,
        }
    }

    /// MaraA stands until 10.6, walks 1.5 m forward until 12.1 and turns 90 degrees from 12.3 to 13.2.
    fn walker() -> ActorTrack {
        ActorTrack {
            target: "MaraA".into(),
            keys: vec![
                key(0., 0., 0., 0.),
                key(10.6, 0., 0., 0.),
                key(12.1, 0., 1.5, 0.),
                key(12.3, 0., 1.5, 0.),
                key(13.2, 0., 1.5, 90.),
                key(14., 0., 1.5, 90.),
            ],
        }
    }

    fn still() -> ActorTrack {
        ActorTrack {
            target: "MaraA".into(),
            keys: vec![key(0., 0., 0., 0.)],
        }
    }

    fn reach(time: f32, limb: Limb, p: [f32; 3], rel: bool, weight: f32) -> ReachKey {
        ReachKey {
            time,
            limb,
            target: Anchor {
                position: p,
                relative_to: rel.then(|| "MaraA".to_string()),
            },
            weight,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: None,
        }
    }

    fn track(reach: Vec<ReachKey>) -> ActingTrack {
        ActingTrack {
            target: "MaraA".into(),
            reach,
            ..Default::default()
        }
    }

    /// The real regression: a world stop at 7.5, then self-relative (+0.2,-0.13,0) keys at
    /// full default weight, which put the right hand on the actor's left (+X).
    fn regression(limb: Limb, x: f32) -> ActingTrack {
        track(vec![
            reach(7.5, limb, [-x.signum() * 0.25, 1.0, 0.35], false, 1.),
            reach(7.85, limb, [x, -0.13, 0.], true, 1.),
            reach(12.3, limb, [x, -0.13, 0.], true, 1.),
        ])
    }

    #[test]
    fn motion_audit_flags_buried_right_arm_while_walking_and_turning() {
        let found = audit(&[walker()], &[regression(Limb::RightArm, 0.2)], 14.);
        assert_eq!(found.len(), 1, "{found:?}");
        let f = &found[0];
        assert_eq!(
            (f.code, f.target.as_str(), f.limb),
            (CODE, "MaraA", Limb::RightArm)
        );
        assert!(f.start > 7.5 && f.start <= 7.85, "start {}", f.start);
        assert!(f.end >= 13.2, "end {}", f.end);
        assert!(f.evidence.moving_start >= 10.5 && f.evidence.moving_start <= 10.7);
        assert!(f.evidence.moving_end >= 13.1);
        assert!(f.evidence.moving_seconds > 2.);
        assert!(
            (f.evidence.max_cross - 0.2).abs() < 1e-3,
            "{:?}",
            f.evidence
        );
        assert!((f.evidence.max_weight - 1.).abs() < 1e-6);
        assert_eq!(f.evidence.self_keys, vec![7.85, 12.3]);
        assert!(!f.suggestion.is_empty());
        // Deterministic.
        assert_eq!(
            found,
            audit(&[walker()], &[regression(Limb::RightArm, 0.2)], 14.)
        );
    }

    #[test]
    fn motion_audit_flags_mirrored_left_arm() {
        let found = audit(&[walker()], &[regression(Limb::LeftArm, -0.2)], 14.);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].limb, Limb::LeftArm);
    }

    #[test]
    fn motion_audit_ignores_released_clip() {
        // The corrected clip fades the weight to zero by 7.85 on the proper side.
        let fixed = track(vec![
            reach(7.5, Limb::RightArm, [-0.25, 1.0, 0.35], false, 1.),
            reach(7.85, Limb::RightArm, [-0.23, 0., 0.04], true, 0.),
            reach(12.3, Limb::RightArm, [-0.23, 0., 0.04], true, 0.),
        ]);
        assert!(audit(&[walker()], &[fixed], 14.).is_empty());
        // Released on the wrong side still means no IK pulls the arm there.
        let released = track(vec![
            reach(7.5, Limb::RightArm, [-0.25, 1.0, 0.35], false, 1.),
            reach(7.85, Limb::RightArm, [0.2, -0.13, 0.], true, 0.),
            reach(12.3, Limb::RightArm, [0.2, -0.13, 0.], true, 0.),
        ]);
        assert!(audit(&[walker()], &[released], 14.).is_empty());
    }

    #[test]
    fn motion_audit_ignores_proper_side_stationary_and_brief_crosses() {
        assert!(audit(&[walker()], &[regression(Limb::RightArm, -0.2)], 14.).is_empty());
        assert!(audit(&[walker()], &[regression(Limb::LeftArm, 0.2)], 14.).is_empty());
        assert!(audit(&[still()], &[regression(Limb::RightArm, 0.2)], 14.).is_empty());
        let brief = track(vec![
            reach(10.9, Limb::RightArm, [-0.2, 0.1, 0.2], true, 1.),
            reach(11.0, Limb::RightArm, [0.2, 0.1, 0.2], true, 1.),
            reach(11.4, Limb::RightArm, [0.2, 0.1, 0.2], true, 1.),
            reach(11.5, Limb::RightArm, [-0.2, 0.1, 0.2], true, 1.),
        ]);
        assert!(audit(&[walker()], &[brief], 14.).is_empty());
    }

    /// Intervals are half-open `[t, t + dt)`: `crossed_seconds` equals `end - start`, the
    /// finding never ends past the audited duration and the moving interval stays inside the
    /// finding, both for a cross that lasts to the end of the take and for one that stops
    /// mid-track while the actor walks.
    #[test]
    fn motion_audit_reports_consistent_half_open_intervals() {
        let duration = 14.;
        let through_end = audit(&[walker()], &[regression(Limb::RightArm, 0.2)], duration);
        let mid_track = track(vec![
            reach(7.5, Limb::RightArm, [-0.25, 1.0, 0.35], false, 1.),
            reach(7.85, Limb::RightArm, [0.2, -0.13, 0.], true, 1.),
            reach(11.5, Limb::RightArm, [0.2, -0.13, 0.], true, 1.),
            reach(11.6, Limb::RightArm, [-0.25, -0.13, 0.], true, 1.),
        ]);
        let mid = audit(&[walker()], &[mid_track], duration);
        for found in [&through_end, &mid] {
            assert_eq!(found.len(), 1, "{found:?}");
            let f = &found[0];
            let e = &f.evidence;
            assert!(f.start < f.end && f.end <= duration, "{f:?}");
            // Each value is rounded to 1 ms, so allow a little more than that.
            assert!(
                (e.crossed_seconds - (f.end - f.start)).abs() <= 2e-3,
                "crossed {} vs end - start {}",
                e.crossed_seconds,
                f.end - f.start
            );
            assert!(e.moving_start >= f.start - 1e-3, "{f:?}");
            assert!(e.moving_end <= f.end + 1e-3, "moving_end {} > end {}", e.moving_end, f.end);
            assert!(e.moving_start < e.moving_end, "{e:?}");
            assert!(e.moving_seconds <= e.moving_end - e.moving_start + 2e-3, "{e:?}");
        }
        assert!((through_end[0].end - duration).abs() < 1e-3, "{:?}", through_end[0]);
        let m = &mid[0];
        assert!(m.end > 11.4 && m.end < 11.7, "mid end {}", m.end);
        assert!(m.evidence.moving_start >= 10.5 && m.evidence.moving_start <= 10.7);
        assert!(m.evidence.moving_seconds > 0.5, "{:?}", m.evidence);
    }
}
