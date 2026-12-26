//! Optional secondary motion for cinematic actors: damped follow-through on named bone
//! chains (hair, coats, straps, accessories) with body capsules, plus breathing and a
//! subtle idle sway. Every sample is a pure function of timeline time: the spring is
//! integrated over a fixed window that ends at the sampled time, so seeking, scrubbing,
//! storyboards and exports give the same pose as continuous playback.
//! `luro-render` applies the samples to bones found by name. Tracks without secondary
//! motion serialize exactly as before.
use crate::ActorTrack;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

pub const MAX_CHAINS: usize = 16;
pub const MAX_CHAIN_BONES: usize = 8;
pub const MAX_COLLIDERS: usize = 16;
/// Fixed integration step in seconds.
const STEP: f32 = 1. / 120.;
const GRAVITY: f32 = 9.81;

fn frequency() -> f32 {
    2.2
}
fn damping() -> f32 {
    0.35
}
fn one() -> f32 {
    1.
}
fn max_angle() -> f32 {
    35.
}
fn rate() -> f32 {
    14.
}

fn name_ok(n: &str) -> bool {
    !n.is_empty() && n.len() <= 128
}

/// A chain of bones that lags behind the actor's root motion like a damped pendulum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecondaryChain {
    /// Bone names from root to tip, each the parent of the next.
    pub bones: Vec<String>,
    /// Natural frequency in Hz (0.3 to 8). Low values swing slowly, like a long coat.
    #[serde(default = "frequency")]
    pub frequency: f32,
    /// Damping ratio (0.05 to 2). 1 settles without overshoot.
    #[serde(default = "damping")]
    pub damping: f32,
    /// Scales the swing angle (0 to 4). 1 tilts like a pendulum under the same acceleration.
    #[serde(default = "one")]
    pub inertia: f32,
    /// Largest total tilt of the chain in degrees (1 to 90).
    #[serde(default = "max_angle")]
    pub max_angle: f32,
}

/// A body capsule between two named bones that chains may not enter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyCollider {
    pub from: String,
    pub to: String,
    /// Radius in metres (0.01 to 1).
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breathing {
    /// Breaths per minute (4 to 40).
    #[serde(default = "rate")]
    pub rate: f32,
    /// Chest motion scale (0 to 2).
    #[serde(default = "one")]
    pub depth: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdleMotion {
    /// Sway scale (0 to 2).
    #[serde(default = "one")]
    pub amount: f32,
    /// Varies the phase so actors in the same shot do not sway in unison.
    #[serde(default)]
    pub seed: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecondaryTrack {
    /// An actor target of the same cinematic track.
    pub target: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chains: Vec<SecondaryChain>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colliders: Vec<BodyCollider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breathing: Option<Breathing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle: Option<IdleMotion>,
}

/// Small rotations in radians about the actor's local X (pitch), Y (yaw) and Z (roll).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct IdleSample {
    pub hips: Vec3,
    pub spine: Vec3,
    pub head: Vec3,
}

impl SecondaryChain {
    /// Seconds of history integrated before the sampled time; the start state is at rest.
    fn window(&self) -> f32 {
        let omega = std::f32::consts::TAU * self.frequency;
        (6. / (self.damping * omega)).clamp(0.5, 6.)
    }
}

/// Root position and rotation of an actor at `time`, or a fixed pose without keys.
fn root(actor: Option<&ActorTrack>, time: f32) -> (Vec3, Quat) {
    actor
        .and_then(|a| a.sample(time, Vec3::ONE))
        .map(|s| {
            let (_, r, p) = s.model.to_scale_rotation_translation();
            (p, r)
        })
        .unwrap_or((Vec3::ZERO, Quat::IDENTITY))
}

impl SecondaryTrack {
    /// Tilt of chain `index` in the actor's local frame: direction toward which the tip
    /// swings, length the angle in radians (clamped to `max_angle`).
    pub fn deflection(&self, index: usize, actor: Option<&ActorTrack>, time: f32) -> Vec3 {
        let (Some(c), Some(actor)) = (self.chains.get(index), actor.filter(|a| !a.keys.is_empty()))
        else {
            return Vec3::ZERO;
        };
        let omega = std::f32::consts::TAU * c.frequency;
        let steps = (c.window() / STEP).ceil() as usize;
        let start = time - steps as f32 * STEP;
        // Velocity in the actor's own frame, so turning also swings the chain.
        let local_velocity = |t: f32| {
            let (p0, r) = root(Some(actor), t);
            let (p1, _) = root(Some(actor), t + STEP);
            r.inverse() * (p1 - p0) / STEP
        };
        let (mut x, mut v) = (Vec3::ZERO, Vec3::ZERO);
        let mut previous = local_velocity(start - STEP);
        for k in 0..steps {
            let velocity = local_velocity(start + k as f32 * STEP);
            let accel = (velocity - previous) / STEP;
            previous = velocity;
            // Semi-implicit Euler; stable for omega * STEP < 2 (frequency up to 8 Hz).
            v += (-omega * omega * x - 2. * c.damping * omega * v - accel) * STEP;
            x += v * STEP;
        }
        // A pendulum tilts by about a / g; omega² x is the acceleration the spring absorbs.
        (x * omega * omega / GRAVITY * c.inertia).clamp_length_max(c.max_angle.to_radians())
    }

    /// Inhale amount from 0 to `depth`; 0 without breathing.
    pub fn breath(&self, time: f32) -> f32 {
        let Some(b) = &self.breathing else {
            return 0.;
        };
        let phase = std::f32::consts::TAU * b.rate / 60. * time;
        (0.5 - 0.5 * phase.cos()) * b.depth
    }

    /// Deterministic sway from a sum of slow, unrelated sines.
    pub fn idle(&self, time: f32) -> IdleSample {
        let Some(i) = &self.idle else {
            return IdleSample::default();
        };
        let phase = |k: u32| {
            let h = i
                .seed
                .wrapping_add(1)
                .wrapping_mul(2_654_435_761)
                .wrapping_add(k.wrapping_mul(40_503));
            (h % 6283) as f32 / 1000.
        };
        let wave = |k: u32, hz: f32| (time * hz * std::f32::consts::TAU + phase(k)).sin();
        let a = i.amount;
        IdleSample {
            hips: Vec3::new(
                0.004 * wave(1, 0.11),
                0.006 * wave(2, 0.07),
                0.008 * wave(3, 0.13),
            ) * a,
            spine: Vec3::new(
                0.006 * wave(4, 0.17),
                0.005 * wave(5, 0.09),
                0.004 * wave(6, 0.21),
            ) * a,
            head: Vec3::new(
                0.012 * wave(7, 0.19) + 0.004 * wave(8, 0.43),
                0.02 * wave(9, 0.08),
                0.006 * wave(10, 0.27),
            ) * a,
        }
    }

    pub fn validate(&self, duration: f32) -> Result<(), String> {
        let _ = duration;
        let fail = |what: &str| Err(format!("Invalid secondary {what} for {}", self.target));
        if !name_ok(&self.target) {
            return fail("target");
        }
        if self.chains.len() > MAX_CHAINS || self.colliders.len() > MAX_COLLIDERS {
            return fail("chain or collider count (up to 16 each)");
        }
        for c in &self.chains {
            let mut seen = std::collections::HashSet::new();
            if !(1..=MAX_CHAIN_BONES).contains(&c.bones.len())
                || c.bones
                    .iter()
                    .any(|b| !name_ok(b) || !seen.insert(b.as_str()))
            {
                return fail("chain bones (1 to 8 unique names)");
            }
            if !(0.3..=8.).contains(&c.frequency)
                || !(0.05..=2.).contains(&c.damping)
                || !(0.0..=4.).contains(&c.inertia)
                || !(1.0..=90.).contains(&c.max_angle)
            {
                return fail("chain (frequency 0.3 to 8, damping 0.05 to 2, inertia 0 to 4, max_angle 1 to 90)");
            }
        }
        if self
            .colliders
            .iter()
            .any(|c| !name_ok(&c.from) || !name_ok(&c.to) || !(0.01..=1.).contains(&c.radius))
        {
            return fail("collider (bone names, radius 0.01 to 1)");
        }
        if self
            .breathing
            .as_ref()
            .is_some_and(|b| !(4.0..=40.).contains(&b.rate) || !(0.0..=2.).contains(&b.depth))
        {
            return fail("breathing (rate 4 to 40, depth 0 to 2)");
        }
        if self
            .idle
            .as_ref()
            .is_some_and(|i| !(0.0..=2.).contains(&i.amount))
        {
            return fail("idle amount (0 to 2)");
        }
        Ok(())
    }
}

impl crate::CinematicTrack {
    pub fn secondary_for(&self, actor: &str) -> Option<&SecondaryTrack> {
        self.secondary.iter().find(|s| s.target == actor)
    }

    /// Every secondary target must be a unique actor of this track.
    pub fn validate_secondary(&self) -> Result<(), String> {
        if self.secondary.len() > 64 {
            return Err("Use up to 64 secondary motion tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for s in &self.secondary {
            if !self.actors.iter().any(|a| a.target == s.target) || !seen.insert(&s.target) {
                return Err(format!(
                    "Secondary target {} must be a unique actor of the track",
                    s.target
                ));
            }
            s.validate(self.duration())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActorKey;

    fn chain() -> SecondaryChain {
        SecondaryChain {
            bones: vec!["Hair1".into(), "Hair2".into()],
            frequency: 2.,
            damping: 0.3,
            inertia: 1.,
            max_angle: 60.,
        }
    }
    fn track() -> SecondaryTrack {
        SecondaryTrack {
            target: "Mara".into(),
            chains: vec![chain()],
            colliders: vec![],
            breathing: Some(Breathing {
                rate: 12.,
                depth: 1.,
            }),
            idle: Some(IdleMotion {
                amount: 1.,
                seed: 3,
            }),
        }
    }
    /// Stands until 1 s, runs along +X to 2 s, then stops.
    fn runner() -> ActorTrack {
        let key = |time: f32, x: f32| ActorKey {
            time,
            position: [x, 0., 0.],
            yaw: 0.,
            clip: String::new(),
            speed: 1.,
            ease: false,
        };
        ActorTrack {
            target: "Mara".into(),
            keys: vec![key(0., 0.), key(1., 0.), key(2., 4.), key(6., 4.)],
        }
    }

    #[test]
    fn legacy_tracks_omit_secondary_and_secondary_roundtrips() {
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        let text = ron::to_string(&t).unwrap();
        assert!(!text.contains("secondary"));
        t.secondary.push(track());
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<crate::CinematicTrack>(&text).unwrap(), t);
    }

    #[test]
    fn chains_lag_behind_acceleration_then_settle() {
        let s = track();
        let a = runner();
        assert_eq!(s.deflection(0, Some(&a), 0.9), Vec3::ZERO);
        assert_eq!(s.deflection(0, None, 1.5), Vec3::ZERO);
        let start = s.deflection(0, Some(&a), 1.08);
        assert!(start.x < -0.05, "tip trails the start of the run: {start}");
        let stop = s.deflection(0, Some(&a), 2.08);
        assert!(
            stop.x > 0.05,
            "tip swings forward when the actor stops: {stop}"
        );
        assert!(s.deflection(0, Some(&a), 5.5).length() < 0.01);
        assert!(start.length() <= 60f32.to_radians() + 1e-5);
    }

    #[test]
    fn samples_are_seek_stable_and_continuous() {
        let s = track();
        let a = runner();
        let late = s.deflection(0, Some(&a), 2.3);
        let _ = s.deflection(0, Some(&a), 0.2);
        assert_eq!(s.deflection(0, Some(&a), 2.3), late);
        let near = s.deflection(0, Some(&a), 2.301);
        assert!((near - late).length() < 0.05, "{late} {near}");
        assert_eq!(s.idle(3.7), s.idle(3.7));
    }

    #[test]
    fn breathing_and_idle_are_bounded_and_varied() {
        let mut s = track();
        let peak = (0..500)
            .map(|i| s.breath(i as f32 * 0.01))
            .fold(0f32, f32::max);
        assert!(peak > 0.95 && peak <= 1.0 + 1e-6, "{peak}");
        assert!(s.breath(0.) < 1e-4);
        assert!(
            (s.breath(2.5) - 1.).abs() < 1e-3,
            "one breath every 5 s at 12 bpm"
        );
        let sway = (0..400)
            .map(|i| s.idle(i as f32 * 0.05))
            .collect::<Vec<_>>();
        assert!(sway.iter().any(|x| x.hips.length() > 1e-3));
        assert!(sway
            .iter()
            .all(|x| x.hips.abs().max_element() < 0.05 && x.head.abs().max_element() < 0.08));
        let other = s.idle(1.3);
        s.idle.as_mut().unwrap().seed = 4;
        assert_ne!(s.idle(1.3), other);
        s.breathing = None;
        s.idle = None;
        assert_eq!((s.breath(1.), s.idle(1.)), (0., IdleSample::default()));
    }

    #[test]
    fn validation_rejects_bad_chains_and_targets() {
        let mut s = track();
        assert!(s.validate(5.).is_ok());
        s.chains[0].bones.push("Hair1".into());
        assert!(s.validate(5.).is_err());
        s.chains[0].bones.pop();
        s.chains[0].damping = 0.;
        assert!(s.validate(5.).is_err());
        s.chains[0].damping = 0.3;
        s.colliders.push(BodyCollider {
            from: "Spine".into(),
            to: "Head".into(),
            radius: 2.,
        });
        assert!(s.validate(5.).is_err());
        s.colliders[0].radius = 0.15;
        assert!(s.validate(5.).is_ok());
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        t.secondary.push(track());
        assert!(t.validate_secondary().is_err());
        t.actors.push(runner());
        assert!(t.validate_secondary().is_ok());
        assert!(t.secondary_for("Mara").is_some());
        t.secondary.push(track());
        assert!(t.validate_secondary().is_err());
    }
}
