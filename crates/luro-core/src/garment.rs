//! Opt-in dynamic lower garment fit (Cinema 47c).
//!
//! `CinematicTrack.garments` lists actors whose lower coat or skirt is rebuilt every frame
//! by `luro-render` `garment_fit` from its rest shape carried by the posed pelvis, then
//! widened into a smooth envelope around both evaluated thighs and trousers. This module
//! only holds the settings and their validation; it is pure data. Absent: unchanged.
use serde::{Deserialize, Serialize};

/// A glTF material selected by index or by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GarmentMaterial {
    Index(u32),
    Name(String),
}

/// Lower garment fit of one actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GarmentFitTrack {
    /// An actor target of the same cinematic track.
    pub target: String,
    /// Garment materials (indices or names) whose lower band is fitted; at least one.
    pub garment: Vec<GarmentMaterial>,
    /// Leg surface materials (trousers, skin); empty uses vertices weighted mostly to the
    /// thigh and shin bones. Only leg-weighted vertices of these materials are used.
    #[serde(default)]
    pub legs: Vec<GarmentMaterial>,
    /// Metres above the hip joints where the band starts (the anchored waist), 0 to 0.5.
    #[serde(default = "above")]
    pub above_hip: f32,
    /// Metres below the hip joints where the band ends, 0.05 to 1.5; default the lowest
    /// selected garment vertex (the hem).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below_hip: Option<f32>,
    /// Metres below the band top over which the fit eases in from the original skinning,
    /// 0.02 to 0.6, so the waist stays attached to the upper garment.
    #[serde(default = "anchor")]
    pub anchor: f32,
    /// Gap kept between the innermost shell and the legs, metres, 0 to 0.1.
    #[serde(default = "clearance")]
    pub clearance: f32,
    /// Share of the fitted shape over the original skinning, 0 to 1.
    #[serde(default = "one")]
    pub strength: f32,
    /// Largest outward widening, metres, 0.02 to 0.4 (bounds ballooning).
    #[serde(default = "max_flare")]
    pub max_flare: f32,
}

fn above() -> f32 {
    0.06
}
fn anchor() -> f32 {
    0.14
}
fn clearance() -> f32 {
    0.025
}
fn one() -> f32 {
    1.
}
fn max_flare() -> f32 {
    0.2
}

impl GarmentFitTrack {
    /// Defaults for `target` fitting `garment`.
    pub fn new(target: &str, garment: Vec<GarmentMaterial>) -> Self {
        Self {
            target: target.into(),
            garment,
            legs: Vec::new(),
            above_hip: above(),
            below_hip: None,
            anchor: anchor(),
            clearance: clearance(),
            strength: one(),
            max_flare: max_flare(),
        }
    }

    /// Rejects out-of-range settings; nothing is clamped silently.
    pub fn validate(&self) -> Result<(), String> {
        let who = &self.target;
        if who.is_empty() {
            return Err("Garment fit target must not be empty".into());
        }
        if self.garment.is_empty() || self.garment.len() > 32 || self.legs.len() > 32 {
            return Err(format!(
                "Garment fit of {who}: garment needs 1 to 32 materials and legs up to 32"
            ));
        }
        let empty = |l: &[GarmentMaterial]| {
            l.iter()
                .any(|m| matches!(m, GarmentMaterial::Name(n) if n.is_empty() || n.len() > 128))
        };
        if empty(&self.garment) || empty(&self.legs) {
            return Err(format!(
                "Garment fit of {who}: material names must be 1 to 128 characters"
            ));
        }
        if self.garment.iter().any(|g| self.legs.contains(g)) {
            return Err(format!(
                "Garment fit of {who}: garment and legs must select different materials"
            ));
        }
        let range = |name: &str, v: f32, lo: f32, hi: f32| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(format!("Garment fit of {who}: {name} must be {lo} to {hi}"))
            }
        };
        range("above_hip", self.above_hip, 0., 0.5)?;
        if let Some(b) = self.below_hip {
            range("below_hip", b, 0.05, 1.5)?;
        }
        range("anchor", self.anchor, 0.02, 0.6)?;
        range("clearance", self.clearance, 0., 0.1)?;
        range("strength", self.strength, 0., 1.)?;
        range("max_flare", self.max_flare, 0.02, 0.4)?;
        Ok(())
    }
}

impl crate::CinematicTrack {
    pub fn garment_for(&self, actor: &str) -> Option<&GarmentFitTrack> {
        self.garments.iter().find(|g| g.target == actor)
    }

    /// Every garment target must be a unique actor of this track.
    pub fn validate_garments(&self) -> Result<(), String> {
        if self.garments.len() > 64 {
            return Err("Use up to 64 garment fit tracks".into());
        }
        let mut seen = std::collections::HashSet::new();
        for g in &self.garments {
            if !self.actors.iter().any(|a| a.target == g.target) || !seen.insert(&g.target) {
                return Err(format!(
                    "Garment fit target {} must be a unique actor of the track",
                    g.target
                ));
            }
            g.validate()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CinematicTrack;

    fn coat() -> GarmentFitTrack {
        GarmentFitTrack::new("Mara", vec![GarmentMaterial::Index(4)])
    }

    #[test]
    fn garment_fit_settings_are_validated() {
        assert!(coat().validate().is_ok());
        let bad = |f: &dyn Fn(&mut GarmentFitTrack)| {
            let mut g = coat();
            f(&mut g);
            g.validate().is_err()
        };
        assert!(bad(&|g| g.garment.clear()), "needs a garment");
        assert!(bad(&|g| g
            .garment
            .push(GarmentMaterial::Name(String::new()))));
        assert!(
            bad(&|g| g.legs.push(GarmentMaterial::Index(4))),
            "distinct materials"
        );
        assert!(bad(&|g| g.above_hip = 0.6));
        assert!(bad(&|g| g.below_hip = Some(0.01)));
        assert!(bad(&|g| g.anchor = 0.));
        assert!(bad(&|g| g.clearance = -0.01));
        assert!(bad(&|g| g.strength = 1.5));
        assert!(bad(&|g| g.max_flare = f32::NAN));
        assert!(bad(&|g| g.target.clear()));
    }

    #[test]
    fn garment_fit_is_omitted_when_absent_and_roundtrips() {
        let mut t = CinematicTrack::preset_boss_reveal();
        assert!(!ron::to_string(&t).unwrap().contains("garments"));
        t.actors = vec![crate::ActorTrack {
            target: "Mara".into(),
            keys: vec![],
        }];
        t.garments = vec![coat()];
        t.garments[0]
            .garment
            .push(GarmentMaterial::Name("Coat".into()));
        let text = ron::to_string(&t).unwrap();
        let back: CinematicTrack = ron::from_str(&text).unwrap();
        assert_eq!(back, t);
        assert!(t.validate_garments().is_ok());
        let mut dup = t.clone();
        dup.garments.push(coat());
        assert!(dup.validate_garments().is_err(), "one fit per actor");
        let mut orphan = t.clone();
        orphan.garments[0].target = "Ghost".into();
        assert!(
            orphan.validate_garments().is_err(),
            "target must be an actor"
        );
        let json: GarmentFitTrack =
            ron::from_str(r#"(target:"Mara",garment:[4,"Coat"],legs:["Trousers"])"#).unwrap();
        assert_eq!(json.garment[1], GarmentMaterial::Name("Coat".into()));
        assert!(ron::from_str::<GarmentFitTrack>(r#"(target:"Mara",garment:[4],wind:1)"#).is_err());
    }
}
