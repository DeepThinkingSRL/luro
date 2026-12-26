//! Pure, deterministic film direction math shared by the MCP director and any game code:
//! camera move styles (Cinema 37) and focus pulls (Cinema 38). Every function is a pure
//! function of timeline time, so playback, seeking and export agree.
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// How a camera travels inside one shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraStyle {
    /// Static camera; the subject may move inside the frame.
    Locked,
    /// Eye and aim travel rigidly with the subject.
    #[default]
    Follow,
    /// Shoulder-held: follow plus subtle band-limited drift of position and aim.
    Handheld,
    /// Stabilised rig: smoothed tracking that leads the subject's motion.
    Steadicam,
    /// Slow eased dolly toward the subject over the whole shot (suspense).
    PushIn,
}

fn half() -> f32 {
    0.5
}
fn lead() -> f32 {
    0.35
}
fn push() -> f32 {
    0.2
}

/// A camera move of one shot.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraMove {
    pub style: CameraStyle,
    /// Handheld drift or steadicam float amount, 0 to 1.
    #[serde(default = "half")]
    pub strength: f32,
    /// Steadicam look-ahead along the subject's motion in seconds, 0 to 1.5.
    #[serde(default = "lead")]
    pub lead: f32,
    /// Push-in: fraction of the camera-to-subject distance covered by the shot end, 0 to 0.6.
    #[serde(default = "push")]
    pub push: f32,
    /// Handheld phase seed.
    #[serde(default)]
    pub seed: u32,
}

impl CameraMove {
    pub fn new(style: CameraStyle) -> Self {
        Self {
            style,
            strength: half(),
            lead: lead(),
            push: push(),
            seed: 0,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let ok = (0.0..=1.).contains(&self.strength)
            && (0.0..=1.5).contains(&self.lead)
            && (0.0..=0.6).contains(&self.push);
        if ok {
            Ok(())
        } else {
            Err("Camera move needs strength 0 to 1, lead 0 to 1.5 s and push 0 to 0.6".into())
        }
    }
}

/// Highest drift frequency in Hz; keys at 12 Hz or more represent it without aliasing.
pub const HANDHELD_MAX_HZ: f32 = 1.53;

/// Handheld drift at `time`: a camera-local shift (x right, y up, z forward) in metres and
/// a (yaw, pitch) aim offset in radians. Zero at strength 0, bounded by 2 cm and 0.35 degrees
/// at strength 1, band-limited to [`HANDHELD_MAX_HZ`], continuous and seed-deterministic.
pub fn handheld_drift(strength: f32, seed: u32, time: f32) -> (Vec3, Vec2) {
    if strength <= 0. {
        return (Vec3::ZERO, Vec2::ZERO);
    }
    const HZ: [f32; 5] = [0.23, 0.41, 0.67, 1.13, HANDHELD_MAX_HZ];
    const WEIGHT: [f32; 5] = [1., 0.6, 0.35, 0.2, 0.12];
    let total: f32 = WEIGHT.iter().sum();
    // Each channel is a normalised sum of sines with seeded phases, so |channel| <= 1.
    let channel = |c: u64| {
        let mut v = 0.;
        for i in 0..HZ.len() {
            let phase = unit(mix(seed as u64, c * 8 + i as u64)) * std::f32::consts::TAU;
            v += WEIGHT[i] * (std::f32::consts::TAU * HZ[i] * time + phase).sin();
        }
        v / total
    };
    let shift = Vec3::new(0.016 * channel(0), 0.011 * channel(1), 0.006 * channel(2));
    let aim = Vec2::new(0.28 * channel(3), 0.21 * channel(4)) * 0.35f32.to_radians() / 0.28;
    (shift * strength, aim * strength)
}

/// SplitMix64 of a seed and a channel.
fn mix(seed: u64, channel: u64) -> u64 {
    let mut z = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(channel.wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(0x94D0_49BB_1331_11EB);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn unit(v: u64) -> f32 {
    (v >> 40) as f32 / (1u64 << 24) as f32
}

/// Stabilised follow point: a fixed symmetric weighted average of `path` over a window
/// centred `lead` seconds ahead of `time`. Exact on straight constant-speed paths.
pub fn steadicam_point(path: impl Fn(f32) -> Vec3, time: f32, lead: f32, window: f32) -> Vec3 {
    const TAPS: i32 = 12;
    let centre = time + lead;
    let (mut sum, mut weight) = (Vec3::ZERO, 0.);
    for k in -TAPS..=TAPS {
        let x = k as f32 / TAPS as f32;
        // Symmetric raised-cosine kernel: exact on straight paths, no ringing.
        let w = 0.5 + 0.5 * (std::f32::consts::PI * x).cos() + 1e-3;
        sum += path(centre + x * window) * w;
        weight += w;
    }
    sum / weight
}

/// Push-in distance fraction at shot progress `u` (0 to 1), eased in and out.
pub fn push_fraction(push: f32, u: f32) -> f32 {
    let u = u.clamp(0., 1.);
    push * u * u * u * (u * (u * 6. - 15.) + 10.)
}

/// Rack focus blend from the old to the new target: 0 before `start`, eased in and out to
/// 0.95 at `start + rack`, then an ease-out settle to exactly 1 at `start + rack + settle`.
/// Monotonic and continuous; never overshoots.
pub fn rack_blend(time: f32, start: f32, rack: f32, settle: f32) -> f32 {
    if time < start {
        return 0.;
    }
    let (rack, settle) = (rack.max(0.), settle.max(0.));
    let e = time - start;
    if e >= rack + settle {
        return 1.;
    }
    let top = if settle > 0. { 0.95 } else { 1. };
    if e < rack {
        let u = e / rack;
        return top * u * u * (3. - 2. * u);
    }
    let v = (e - rack) / settle;
    0.95 + 0.05 * (1. - (1. - v) * (1. - v))
}

/// Closest axial depth the lens accepts; anything nearer or behind is not a focus target.
pub const MIN_AXIAL: f32 = 0.05;

/// Camera-relative axial depth of `point`, or `None` when it is behind or at the camera.
pub fn axial_depth(eye: Vec3, forward: Vec3, point: Vec3) -> Option<f32> {
    let d = (point - eye).dot(forward.normalize_or_zero());
    (d.is_finite() && d > MIN_AXIAL).then_some(d)
}

/// Focus distance between two depths at blend `b`, interpolated in optical power (diopters).
pub fn optical_mix(from: f32, to: f32, b: f32) -> f32 {
    if b <= 0. {
        return from;
    }
    if b >= 1. {
        return to;
    }
    ((1. - b) / from + b / to).recip()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handheld_is_bounded_bandlimited_and_deterministic() {
        assert_eq!(handheld_drift(0., 3, 1.7), (Vec3::ZERO, Vec2::ZERO));
        let mut peak = (0f32, 0f32);
        let mut moved = 0f32;
        let dt = 1. / 240.;
        let mut prev = handheld_drift(1., 7, 0.);
        for i in 1..(240 * 20) {
            let t = i as f32 * dt;
            let (s, a) = handheld_drift(1., 7, t);
            assert_eq!((s, a), handheld_drift(1., 7, t), "seek-stable");
            peak.0 = peak.0.max(s.length());
            peak.1 = peak.1.max(a.abs().max_element());
            // Speed bound of a sum of sines up to HANDHELD_MAX_HZ: no frame noise.
            let v = (s - prev.0).length() / dt;
            assert!(
                v <= 0.025 * std::f32::consts::TAU * HANDHELD_MAX_HZ,
                "{v} at {t}"
            );
            moved = moved.max(v);
            prev = (s, a);
        }
        assert!(peak.0 > 0.005 && peak.0 <= 0.025, "{peak:?}");
        assert!(
            peak.1 > 0.001 && peak.1 <= 0.35f32.to_radians() * 1.01,
            "{peak:?}"
        );
        assert!(moved > 0.001);
        let half = handheld_drift(0.5, 7, 2.3).0.length();
        assert!(
            (half * 2. - handheld_drift(1., 7, 2.3).0.length()).abs() < 1e-5,
            "linear in strength"
        );
        assert_ne!(handheld_drift(1., 7, 2.3), handheld_drift(1., 8, 2.3));
    }

    #[test]
    fn steadicam_leads_straight_paths_and_smooths_steps() {
        let line = |t: f32| Vec3::new(2. * t, 0., 0.);
        let p = steadicam_point(line, 1., 0.4, 0.5);
        assert!((p.x - 2.8).abs() < 1e-4, "{p}");
        // A sudden start (velocity 0 to 2 m/s) becomes a gradual acceleration.
        let corner = |t: f32| Vec3::new(2. * (t - 1.).max(0.), 0., 0.);
        let dt = 1. / 240.;
        let speed = |t: f32| {
            (steadicam_point(corner, t + dt, 0., 0.5).x - steadicam_point(corner, t, 0., 0.5).x)
                / dt
        };
        let mut max_dv = 0f32;
        for i in 0..480 {
            let t = i as f32 * dt;
            max_dv = max_dv.max((speed(t + dt) - speed(t)).abs());
        }
        assert!(
            max_dv < 0.5,
            "raw velocity jumps by 2 m/s, smoothed {max_dv}"
        );
        assert!((speed(2.) - 2.).abs() < 1e-2 && speed(0.) == 0.);
    }

    #[test]
    fn push_and_rack_are_eased_monotonic_and_bounded() {
        assert_eq!(push_fraction(0.3, 0.), 0.);
        assert!((push_fraction(0.3, 1.) - 0.3).abs() < 1e-6);
        assert_eq!(push_fraction(0.3, 2.), push_fraction(0.3, 1.));
        assert_eq!(rack_blend(0.9, 1., 0.8, 0.2), 0.);
        assert!((rack_blend(1.8, 1., 0.8, 0.2) - 0.95).abs() < 1e-5);
        assert_eq!(rack_blend(2.0, 1., 0.8, 0.2), 1.);
        assert_eq!(rack_blend(5., 1., 0.8, 0.2), 1.);
        assert_eq!(rack_blend(1., 1., 0., 0.), 1., "instant pull");
        let mut last = 0.;
        for i in 0..=400 {
            let t = 0.9 + i as f32 * 0.003;
            let b = rack_blend(t, 1., 0.8, 0.2);
            assert!(
                b >= last && b - last < 0.02 && (0. ..=1.).contains(&b),
                "{t} {b}"
            );
            last = b;
        }
    }

    #[test]
    fn depths_are_axial_positive_and_optical() {
        let eye = Vec3::new(0., 1., 5.);
        let fwd = Vec3::NEG_Z;
        assert!((axial_depth(eye, fwd, Vec3::new(3., 0., 1.)).unwrap() - 4.).abs() < 1e-6);
        assert_eq!(axial_depth(eye, fwd, Vec3::new(0., 1., 6.)), None);
        assert_eq!(axial_depth(eye, fwd, Vec3::new(5., 1., 5.)), None);
        assert_eq!(optical_mix(2., 6., 0.), 2.);
        assert!((optical_mix(2., 6., 1.) - 6.).abs() < 1e-5);
        assert!((optical_mix(2., 6., 0.5) - 3.).abs() < 1e-5);
    }

    #[test]
    fn camera_move_validation() {
        assert!(CameraMove::new(CameraStyle::Handheld).validate().is_ok());
        for bad in [
            CameraMove {
                strength: 1.5,
                ..CameraMove::new(CameraStyle::Handheld)
            },
            CameraMove {
                lead: -0.1,
                ..CameraMove::new(CameraStyle::Steadicam)
            },
            CameraMove {
                push: 0.9,
                ..CameraMove::new(CameraStyle::PushIn)
            },
            CameraMove {
                strength: f32::NAN,
                ..CameraMove::new(CameraStyle::Locked)
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
