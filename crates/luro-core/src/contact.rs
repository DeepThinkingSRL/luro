//! Optional palm-frame contact for grasp reach keys.
//!
//! A [`HandContact`] turns the target of an arm reach key into a contact point and fixes
//! the world orientation of the hand around it, so coordinated contacts (two hands on one
//! rigid handle, two actors touching palms) can be authored as ordinary reach keys:
//! - [`ContactKind::Handle`]: the point is on the axis of a cylindrical handle held in the
//!   canonical grasp socket (see [`crate::acting::Grasp`]); the fingers wrap it.
//! - [`ContactKind::Palm`]: the point is on the skin of the palm centre; the fingers open
//!   flat along the palm.
//!
//! `palm` is the world direction the palm faces (from the palm toward the handle axis or the
//! touched surface) and `fingers` the world direction from the wrist toward the knuckles.
//! This module holds data, validation and deterministic sampling only; `luro-render`
//! (`contact`) solves the arm and hand. Grasps without a contact serialize and play as
//! before.
use crate::acting::{ActingTrack, Limb, ReachKey};
use serde::{Deserialize, Serialize};

/// Smallest angle between `palm` and `fingers`, in degrees.
pub const MIN_PALM_FINGER_DEGREES: f32 = 60.;
const MAX_LENGTH: f32 = 1_000.;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactKind {
    /// Power grasp around a horizontal handle; the point is on the handle axis.
    #[default]
    Handle,
    /// Open flat hand; the point is on the palm skin.
    Palm,
}

/// World-oriented hand contact of one grasp reach key.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandContact {
    #[serde(default)]
    pub kind: ContactKind,
    /// World direction the palm faces, any non-zero length.
    pub palm: [f32; 3],
    /// World direction from the wrist toward the knuckles, any non-zero length, at least
    /// [`MIN_PALM_FINGER_DEGREES`] away from `palm` (it is made perpendicular to it).
    pub fingers: [f32; 3],
}

fn unit(v: [f32; 3]) -> Option<[f32; 3]> {
    if !v.iter().all(|c| c.is_finite() && c.abs() <= MAX_LENGTH) {
        return None;
    }
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| v.map(|c| c / l))
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl HandContact {
    pub fn valid(&self) -> bool {
        match (unit(self.palm), unit(self.fingers)) {
            (Some(p), Some(f)) => dot(p, f).abs() <= MIN_PALM_FINGER_DEGREES.to_radians().cos(),
            _ => false,
        }
    }
}

/// Interpolated contact orientation (unit vectors).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactSample {
    pub kind: ContactKind,
    pub palm: [f32; 3],
    pub fingers: [f32; 3],
}

/// Contact between two keys at eased factor `u`; a side without a contact borrows the other.
pub fn sample(a: Option<&HandContact>, b: Option<&HandContact>, u: f32) -> Option<ContactSample> {
    let (x, y) = (a.or(b)?, b.or(a)?);
    let mix = |p: [f32; 3], q: [f32; 3]| {
        let (p, q) = (
            unit(p).unwrap_or([0., 1., 0.]),
            unit(q).unwrap_or([0., 1., 0.]),
        );
        unit([0, 1, 2].map(|i| p[i] + (q[i] - p[i]) * u)).unwrap_or(q)
    };
    Some(ContactSample {
        kind: x.kind,
        palm: mix(x.palm, y.palm),
        fingers: mix(x.fingers, y.fingers),
    })
}

fn contact_of(k: &ReachKey) -> Option<&HandContact> {
    k.grasp.as_ref().and_then(|g| g.contact.as_ref())
}

/// Checks the contact keys of one acting track.
pub fn check(track: &ActingTrack) -> Result<(), String> {
    let fail = |what: &str| {
        Err(format!(
            "Invalid acting reach contact for {}: {what}",
            track.target
        ))
    };
    for k in &track.reach {
        let (Some(g), Some(c)) = (k.grasp.as_ref(), contact_of(k)) else {
            continue;
        };
        if !k.limb.is_arm() {
            return fail("arms only");
        }
        if !c.valid() {
            return fail(
                "palm and fingers must be finite non-zero directions at least 60 degrees apart",
            );
        }
        if g.pen.is_some() || g.upright || g.wrist != [0.; 3] {
            return fail("a contact sets the hand orientation; leave pen, upright and wrist unset");
        }
    }
    for limb in Limb::ALL {
        let keys: Vec<&ReachKey> = track.reach.iter().filter(|k| k.limb == limb).collect();
        if keys.windows(2).any(|w| {
            w[0].grasp.is_some()
                && w[1].grasp.is_some()
                && contact_of(w[0]).map(|c| c.kind) != contact_of(w[1]).map(|c| c.kind)
        }) {
            return fail("separate keys with and without a contact, or of different kinds, with a key without grasp");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{Anchor, Grasp};

    fn key(time: f32, limb: Limb, grasp: Option<Grasp>) -> ReachKey {
        ReachKey {
            time,
            limb,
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
    fn held(kind: ContactKind) -> Option<Grasp> {
        Some(Grasp {
            contact: Some(HandContact {
                kind,
                palm: [0., -1., 0.],
                fingers: [0., 0., 2.],
            }),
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
    const KNOWN: fn(&str) -> bool = |_| false;

    #[test]
    fn contacts_roundtrip_and_stay_optional() {
        let plain = key(1., Limb::RightArm, Some(Grasp::default()));
        assert!(!ron::to_string(&plain).unwrap().contains("contact"));
        let k = key(1., Limb::RightArm, held(ContactKind::Palm));
        let text = ron::to_string(&k).unwrap();
        assert_eq!(ron::from_str::<ReachKey>(&text).unwrap(), k);
        let c: HandContact = ron::from_str("(palm:(0,0,1),fingers:(0,1,0))").unwrap();
        assert_eq!(c.kind, ContactKind::Handle);
        assert!(ron::from_str::<HandContact>("(palm:(0,0,1),fingers:(0,1,0),gap:1)").is_err());
    }

    #[test]
    fn contact_validation_rejects_impossible_and_conflicting_keys() {
        assert!(
            track(vec![key(1., Limb::LeftArm, held(ContactKind::Handle))])
                .validate(5., &KNOWN)
                .is_ok()
        );
        let bad: [fn(&mut HandContact); 5] = [
            |c| c.palm = [0.; 3],
            |c| c.palm = [f32::NAN, 0., 1.],
            |c| c.fingers = [0., 2e3, 0.],
            |c| c.fingers = [0., -1., 0.1],
            |c| c.fingers = c.palm,
        ];
        for (i, f) in bad.iter().enumerate() {
            let mut g = held(ContactKind::Handle).unwrap();
            f(g.contact.as_mut().unwrap());
            let t = track(vec![key(1., Limb::RightArm, Some(g))]);
            assert!(t.validate(5., &KNOWN).is_err(), "case {i}");
        }
        let leg = track(vec![key(1., Limb::LeftLeg, held(ContactKind::Palm))]);
        assert!(leg.validate(5., &KNOWN).is_err());
        let mut upright = held(ContactKind::Handle).unwrap();
        upright.upright = true;
        assert!(track(vec![key(1., Limb::RightArm, Some(upright))])
            .validate(5., &KNOWN)
            .is_err());
        // Contact and plain grasps, or two kinds, need a key without grasp between them.
        for other in [Some(Grasp::default()), held(ContactKind::Palm)] {
            let t = track(vec![
                key(1., Limb::RightArm, held(ContactKind::Handle)),
                key(2., Limb::RightArm, other.clone()),
            ]);
            assert!(t.validate(5., &KNOWN).is_err());
            let t = track(vec![
                key(1., Limb::RightArm, held(ContactKind::Handle)),
                key(1.5, Limb::RightArm, None),
                key(2., Limb::RightArm, other),
            ]);
            assert!(t.validate(5., &KNOWN).is_ok());
        }
    }

    #[test]
    fn contact_sampling_interpolates_unit_directions() {
        let a = HandContact {
            kind: ContactKind::Palm,
            palm: [0., 0., 2.],
            fingers: [0., 1., 0.],
        };
        let b = HandContact {
            palm: [2., 0., 0.],
            ..a
        };
        let s = sample(Some(&a), Some(&b), 0.5).unwrap();
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert!((s.palm[0] - h).abs() < 1e-5 && (s.palm[2] - h).abs() < 1e-5);
        assert_eq!(s.kind, ContactKind::Palm);
        assert_eq!(sample(None, Some(&a), 0.3).unwrap().palm, [0., 0., 1.]);
        assert!(sample(None, None, 0.5).is_none());
    }
}
