//! Optional precision pen grip for acting reach keys ([`crate::acting::Grasp::pen`]).
//!
//! With a pen grip the reach target of an arm key is the world position of the pen tip, not
//! the wrist. The renderer holds a straight pen in a tripod grasp (thumb and index pads
//! opposing on the shaft, the middle finger supporting it, ring and little fingers curled)
//! and orients the shaft relative to the paper plane. This module holds data, validation and
//! interpolation only. Keys without `pen` behave exactly as before.
use serde::{Deserialize, Serialize};

/// Default shaft radius in metres (a common ballpoint or pencil).
pub const PEN_RADIUS: f32 = 0.005;
/// Default distance along the shaft from the index pad contact to the tip, in metres.
pub const PEN_TIP: f32 = 0.022;
/// Default shaft angle above the paper plane, in degrees.
pub const PEN_INCLINE: f32 = 55.;
/// Default shaft heading toward the writing hand's side, in degrees.
pub const PEN_HEADING: f32 = 20.;

fn pen_radius() -> f32 {
    PEN_RADIUS
}
fn pen_tip() -> f32 {
    PEN_TIP
}
fn incline() -> f32 {
    PEN_INCLINE
}
fn heading() -> f32 {
    PEN_HEADING
}
fn up() -> [f32; 3] {
    [0., 1., 0.]
}
fn lerp(a: f32, b: f32, u: f32) -> f32 {
    a + (b - a) * u
}

/// A straight pen held in a precision tripod grasp.
///
/// The pen frame has its origin at the tip and `+Y` along the shaft away from the tip. The
/// shaft rises `incline` degrees above the paper plane; seen along the paper normal its upper
/// end points back toward the writer (the actor's `-Z`), turned `heading` degrees toward the
/// side of the writing hand. The hand then follows the pen: palm toward the paper, rolled
/// `roll` degrees about the shaft.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PenGrip {
    /// Shaft radius in metres, 0.003 to 0.01 (default 0.005).
    #[serde(default = "pen_radius")]
    pub radius: f32,
    /// Distance along the shaft from the index pad contact to the tip, 0.01 to 0.04 m
    /// (default 0.022).
    #[serde(default = "pen_tip")]
    pub tip: f32,
    /// World normal of the paper plane (default up). Any finite non-zero length.
    #[serde(default = "up")]
    pub paper: [f32; 3],
    /// Shaft angle above the paper plane in degrees, 30 to 80 (default 55).
    #[serde(default = "incline")]
    pub incline: f32,
    /// Shaft heading about the paper normal in degrees, -90 to 90 (default 20); positive turns
    /// the upper end toward the writing hand's side.
    #[serde(default = "heading")]
    pub heading: f32,
    /// Extra hand roll about the shaft in degrees, -60 to 60 (default 0); positive turns the
    /// palm toward the body's midline.
    #[serde(default)]
    pub roll: f32,
    /// Optional ink written where the drawn tip touches the paper (see [`crate::ink`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<crate::ink::PenInk>,
}

impl Default for PenGrip {
    fn default() -> Self {
        Self {
            radius: PEN_RADIUS,
            tip: PEN_TIP,
            paper: up(),
            incline: PEN_INCLINE,
            heading: PEN_HEADING,
            roll: 0.,
            ink: None,
        }
    }
}

impl PenGrip {
    /// Bounded, finite values with a usable paper normal.
    pub fn valid(&self) -> bool {
        let n = self.paper;
        n.iter().all(|v| v.is_finite() && v.abs() <= 1e3)
            && n.iter().map(|v| v * v).sum::<f32>() > 1e-6
            && (0.003..=0.01).contains(&self.radius)
            && (0.01..=0.04).contains(&self.tip)
            && (30.0..=80.).contains(&self.incline)
            && (-90.0..=90.).contains(&self.heading)
            && (-60.0..=60.).contains(&self.roll)
            && self.ink.is_none_or(|i| i.valid())
    }

    /// Unit paper normal (up when degenerate; validation rejects that case).
    pub fn normal(&self) -> [f32; 3] {
        let len = self.paper.iter().map(|v| v * v).sum::<f32>().sqrt();
        if len.is_finite() && len > 1e-3 {
            self.paper.map(|v| v / len)
        } else {
            up()
        }
    }
}

/// Interpolated pen grip; angles in degrees, `paper` is a unit normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenSample {
    pub radius: f32,
    pub tip: f32,
    pub paper: [f32; 3],
    pub incline: f32,
    pub heading: f32,
    pub roll: f32,
}

/// Blend of two keys' pen grips at eased factor `u`. A missing side borrows the other one.
pub fn sample(a: Option<&PenGrip>, b: Option<&PenGrip>, u: f32) -> Option<PenSample> {
    let (x, y) = (a.or(b)?, b.or(a)?);
    let (na, nb) = (x.normal(), y.normal());
    let n = [0, 1, 2].map(|i| lerp(na[i], nb[i], u));
    let len = n.iter().map(|v| v * v).sum::<f32>().sqrt();
    Some(PenSample {
        radius: lerp(x.radius, y.radius, u),
        tip: lerp(x.tip, y.tip, u),
        paper: if len > 1e-4 { n.map(|v| v / len) } else { nb },
        incline: lerp(x.incline, y.incline, u),
        heading: lerp(x.heading, y.heading, u),
        roll: lerp(x.roll, y.roll, u),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{ActingTrack, Anchor, Grasp, Limb, ReachKey};

    fn key(time: f32, grasp: Option<Grasp>) -> ReachKey {
        ReachKey {
            time,
            limb: Limb::RightArm,
            target: Anchor {
                position: [0., 1., 0.3],
                relative_to: None,
            },
            weight: 1.,
            pole: None,
            grip: 0.,
            plant: false,
            grasp,
        }
    }
    fn pen(p: PenGrip) -> Option<Grasp> {
        Some(Grasp {
            pen: Some(p),
            ..Grasp::default()
        })
    }
    fn track(reach: Vec<ReachKey>) -> ActingTrack {
        ActingTrack {
            target: "Mara".into(),
            reach,
            ..Default::default()
        }
    }

    #[test]
    fn pen_grip_defaults_roundtrip_and_stay_optional() {
        let plain = key(1., Some(Grasp::default()));
        let text = ron::to_string(&plain).unwrap();
        assert!(
            !text.contains("pen"),
            "grasps without a pen serialize unchanged"
        );
        let p: PenGrip = ron::from_str("()").unwrap();
        assert_eq!(p, PenGrip::default());
        assert_eq!(
            (p.radius, p.tip, p.paper, p.incline, p.heading, p.roll),
            (0.005, 0.022, [0., 1., 0.], 55., 20., 0.)
        );
        assert!(
            ron::from_str::<PenGrip>("(length:0.14)").is_err(),
            "unknown field"
        );
        let held = key(1., pen(PenGrip { roll: 15., ..p }));
        let text = ron::to_string(&held).unwrap();
        assert_eq!(ron::from_str::<ReachKey>(&text).unwrap(), held);
        let g: Grasp = ron::from_str("(pen:Some((incline:60.0)))").unwrap();
        assert_eq!(g.pen.unwrap().incline, 60.);
        assert_eq!(
            g.radius,
            crate::acting::HANDLE_RADIUS,
            "other grasp defaults unchanged"
        );
    }

    #[test]
    fn pen_validation_rejects_unbounded_values_and_conflicts() {
        let known = |_: &str| false;
        let ok = track(vec![key(1., pen(PenGrip::default()))]);
        assert!(ok.validate(5., &known).is_ok());
        let bad: [fn(&mut PenGrip); 12] = [
            |p| p.radius = 0.002,
            |p| p.radius = 0.02,
            |p| p.tip = 0.005,
            |p| p.tip = f32::NAN,
            |p| p.paper = [0.; 3],
            |p| p.paper = [0., f32::INFINITY, 0.],
            |p| p.paper = [0., 2e3, 0.],
            |p| p.incline = 10.,
            |p| p.incline = 85.,
            |p| p.heading = 120.,
            |p| p.roll = -61.,
            |p| p.roll = f32::NAN,
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut p = PenGrip::default();
            f(&mut p);
            let t = track(vec![key(1., pen(p))]);
            assert!(t.validate(5., &known).is_err(), "case {i}");
        }
        let conflict = |g: Grasp| track(vec![key(1., Some(g))]).validate(5., &known);
        let base = Grasp {
            pen: Some(PenGrip::default()),
            ..Grasp::default()
        };
        assert!(
            conflict(Grasp {
                upright: true,
                ..base
            })
            .is_err(),
            "upright conflicts with a pen"
        );
        assert!(
            conflict(Grasp {
                wrist: [5., 0., 0.],
                ..base
            })
            .is_err(),
            "wrist conflicts with a pen"
        );
        // A cylinder grasp may not blend straight into a pen grasp.
        let mixed = track(vec![
            key(1., Some(Grasp::default())),
            key(2., pen(PenGrip::default())),
        ]);
        assert!(mixed.validate(5., &known).is_err());
        let separated = track(vec![
            key(1., Some(Grasp::default())),
            key(2., None),
            key(3., pen(PenGrip::default())),
        ]);
        assert!(separated.validate(5., &known).is_ok());
        let mut leg = track(vec![key(1., pen(PenGrip::default()))]);
        leg.reach[0].limb = Limb::LeftLeg;
        assert!(leg.validate(5., &known).is_err(), "legs cannot hold a pen");
    }

    #[test]
    fn pen_samples_interpolate_and_fade_with_the_grasp() {
        let a = PenGrip::default();
        let b = PenGrip {
            paper: [0., 0., 3.],
            incline: 75.,
            ..a
        };
        let s = sample(Some(&a), Some(&b), 0.5).unwrap();
        assert!((s.incline - 65.).abs() < 1e-5);
        let n = s.paper;
        assert!(
            (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.).abs() < 1e-5
                && (n[1] - n[2]).abs() < 1e-5
        );
        assert!(sample(None, None, 0.5).is_none());
        assert_eq!(sample(None, Some(&b), 0.2).unwrap().paper, [0., 0., 1.]);
        let t = track(vec![key(0., None), key(2., pen(a))]);
        let g = t.reach(Limb::RightArm, 1.).unwrap().grasp.unwrap();
        assert!((g.blend - 0.5).abs() < 1e-6 && g.pen.is_some());
        let plain = track(vec![key(0., Some(Grasp::default()))]);
        assert!(plain
            .reach(Limb::RightArm, 0.)
            .unwrap()
            .grasp
            .unwrap()
            .pen
            .is_none());
    }
}
