//! Optional film lens controls. Distances are axial meters, not Euclidean ranges.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusKey {
    pub time: f32,
    pub distance: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FilmLens {
    pub focus: Vec<FocusKey>,
    pub strength: f32,
    pub range: f32,
    pub handheld: f32,
}
impl Default for FilmLens {
    fn default() -> Self {
        Self {
            focus: vec![],
            strength: 1.,
            range: 1.2,
            handheld: 0.,
        }
    }
}
impl FilmLens {
    pub fn validate(&self, duration: f32) -> Result<(), String> {
        if !(0.0..=1.).contains(&self.handheld)
            || !(0.0..=1.5).contains(&self.strength)
            || !(1.0..=500.).contains(&self.range)
            || self.focus.len() > 1024
        {
            return Err("Invalid handheld, focus strength, range or key count".into());
        }
        let mut last = -1.;
        for k in &self.focus {
            if !(0.0..=duration).contains(&k.time)
                || k.time <= last
                || !(1.0..=500.).contains(&k.distance)
            {
                return Err(
                    "Focus needs increasing times within the shot and depths of 1 to 500 meters"
                        .into(),
                );
            }
            last = k.time;
        }
        Ok(())
    }
    /// Smooth in optical power; hold the last value until a hard cut.
    pub fn focus_at(&self, time: f32, cuts: &[f32]) -> Option<f32> {
        let i = self.focus.partition_point(|k| k.time <= time);
        let a = self.focus.get(i.saturating_sub(1))?;
        let Some(b) = self.focus.get(i) else {
            return Some(a.distance);
        };
        if time <= a.time
            || a.distance == b.distance
            || cuts.iter().any(|c| *c > a.time && *c <= b.time)
        {
            return Some(a.distance);
        }
        let u = (time - a.time) / (b.time - a.time);
        let s = u * u * (3. - 2. * u);
        Some(((1. - s) / a.distance + s / b.distance).recip())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_holds_and_respects_cuts() {
        let mut lens = FilmLens::default();
        assert_eq!(lens.focus_at(1., &[]), None);
        lens.focus = vec![
            FocusKey {
                time: 1.,
                distance: 3.,
            },
            FocusKey {
                time: 3.,
                distance: 6.,
            },
        ];
        assert_eq!(lens.focus_at(0., &[]), Some(3.));
        assert_eq!(lens.focus_at(2., &[]), Some(4.));
        assert_eq!(lens.focus_at(2.99, &[3.]), Some(3.));
        assert_eq!(lens.focus_at(3., &[3.]), Some(6.));
        assert!(lens.validate(2.).is_err());
        assert!(lens.validate(3.).is_ok());
    }
}
