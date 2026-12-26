//! Optional reusable film finish for 3D scenes (Cinema 45).
//!
//! `SceneDocument.cinema_finish` is a named look applied once in the shared post-process
//! pass while the cinematic cursor is set (or always with `scope: always`). It is built only
//! from controls the renderer already has, so nothing is processed twice:
//!
//! * exposure: an explicit, bounded `exposure_ev` (-3 to +3 EV) multiplies the scene
//!   post-process exposure by `2^ev` before tone mapping;
//! * grade: the profile's display-referred [`Grade`] (with optional color overrides) is
//!   baked into the same 3D LUT that track lighting uses, blended by `grade_strength`;
//! * vignette: the profile's vignette (or an explicit one) replaces the scene vignette;
//! * depth of field: either follows the track lens focus keys (`follow_lens`, including
//!   moving focus baked by the director) or sets a fixed focus when the track has no lens
//!   focus. A fixed focus never overrides lens focus keys: that combination is refused.
//!
//! A finish that grades is refused together with track lighting that also grades (a genre
//! look or an explicit grade), so the LUT is never applied twice. Without `cinema_finish`
//! nothing changes.
use crate::film_lens::FilmLens;
use crate::grade::Grade;
use crate::stage::StageScope;
use crate::{CinematicTrack, PostProcessSettings};
use serde::{Deserialize, Serialize};

/// Largest exposure change in either direction, in EV (stops).
pub const MAX_EV: f32 = 3.;
/// Default depth of field strength and in-focus range of a fixed focus (as `FilmLens`).
pub const DOF_STRENGTH: f32 = 1.;
pub const DOF_RANGE: f32 = 1.2;

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}
fn is_one(v: &f32) -> bool {
    *v == 1.
}

/// Named reusable looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinishProfile {
    /// No grade and no vignette: exposure and depth of field only.
    #[default]
    Neutral,
    /// Restrained hotel noir: warm skin and highlights, cool shadows, gentle contrast.
    HotelNoir,
    /// Faded archival photograph: lifted blacks, softened whites, low warm saturation.
    ArchivalPhoto,
}

/// Depth of field of a finish. Exactly one of `focus_m` or `follow_lens`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FinishDepthOfField {
    /// Fixed axial focus distance in metres (1 to 500). Refused when the track lens has
    /// focus keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_m: Option<f32>,
    /// Keep the track lens focus keys (authored or director focus, moving focus included)
    /// and their strength and range. Requires lens focus keys.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub follow_lens: bool,
    /// Fixed focus only: blur strength 0 to 1.5 (default 1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// Fixed focus only: in-focus range in metres 1 to 500 (default 1.2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CinemaFinish {
    #[serde(skip_serializing_if = "is_default")]
    pub scope: StageScope,
    pub profile: FinishProfile,
    /// Exposure change in EV, -3 to +3; the scene exposure is multiplied by `2^ev`.
    #[serde(skip_serializing_if = "is_default")]
    pub exposure_ev: f32,
    /// Blend of the graded LUT over the ungraded image, 0 to 1.
    #[serde(skip_serializing_if = "is_one")]
    pub grade_strength: f32,
    /// Replaces the profile temperature (-1 cool to 1 warm).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// Replaces the profile saturation (0 to 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saturation: Option<f32>,
    /// Replaces the profile shadow tint (each -0.5 to 0.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_tint: Option<[f32; 3]>,
    /// Replaces the profile highlight tint (each -0.5 to 0.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub highlight_tint: Option<[f32; 3]>,
    /// Extra warm lift of the blacks, 0 to 0.25 (a faded print).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade: Option<f32>,
    /// Replaces the profile vignette (0 to 1.2); the profile's replaces the scene's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vignette: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth_of_field: Option<FinishDepthOfField>,
}

impl Default for CinemaFinish {
    fn default() -> Self {
        Self {
            scope: StageScope::Cinematic,
            profile: FinishProfile::Neutral,
            exposure_ev: 0.,
            grade_strength: 1.,
            temperature: None,
            saturation: None,
            shadow_tint: None,
            highlight_tint: None,
            fade: None,
            vignette: None,
            depth_of_field: None,
        }
    }
}

impl FinishProfile {
    /// The profile grade before color overrides.
    pub fn grade(self) -> Grade {
        match self {
            Self::Neutral => Grade::default(),
            // Warm skin and highlights over cool, slightly lifted blue shadows; a gentle
            // desaturation keeps it restrained rather than stylised.
            Self::HotelNoir => Grade {
                lift: [0., 0., 0.015],
                gamma: [1.; 3],
                gain: [1.02, 1., 0.97],
                saturation: 0.88,
                temperature: 0.15,
                shadow_tint: [-0.02, 0., 0.04],
                highlight_tint: [0.045, 0.015, -0.025],
            },
            // A faded print: warm raised blacks, softened whites and little color.
            Self::ArchivalPhoto => Grade {
                lift: [0.07, 0.055, 0.035],
                gamma: [1.; 3],
                gain: [0.9, 0.87, 0.8],
                saturation: 0.4,
                temperature: 0.25,
                shadow_tint: [0.01, 0.005, -0.005],
                highlight_tint: [0.01, 0.005, -0.01],
            },
        }
    }

    /// The profile vignette, if it sets one.
    pub fn vignette(self) -> Option<f32> {
        match self {
            Self::Neutral => None,
            Self::HotelNoir => Some(0.25),
            Self::ArchivalPhoto => Some(0.45),
        }
    }
}

impl CinemaFinish {
    /// Whether the finish applies to a frame with this cinematic cursor.
    pub fn active(&self, cursor: Option<f32>) -> bool {
        match self.scope {
            StageScope::Cinematic => cursor.is_some(),
            StageScope::Always => true,
        }
    }

    /// The resolved grade: profile plus color overrides.
    pub fn grade(&self) -> Grade {
        let mut g = self.profile.grade();
        if let Some(t) = self.temperature {
            g.temperature = t;
        }
        if let Some(s) = self.saturation {
            g.saturation = s;
        }
        if let Some(c) = self.shadow_tint {
            g.shadow_tint = c;
        }
        if let Some(c) = self.highlight_tint {
            g.highlight_tint = c;
        }
        if let Some(f) = self.fade {
            // Warm paper base: red rises most, blue least.
            for (l, w) in g.lift.iter_mut().zip([1., 0.92, 0.78]) {
                *l += f * w;
            }
        }
        g
    }

    /// Whether the finish changes color (a non-identity grade with a positive strength).
    pub fn grades(&self) -> bool {
        self.grade_strength > 0. && self.grade() != Grade::default()
    }

    /// Multiplier of the scene exposure.
    pub fn exposure_scale(&self) -> f32 {
        2f32.powf(self.exposure_ev)
    }

    /// The resolved vignette, or `None` to keep the scene's.
    pub fn vignette(&self) -> Option<f32> {
        self.vignette.or(self.profile.vignette())
    }

    /// `[strength, focus distance, range]` when the finish owns depth of field: a fixed
    /// focus on a track whose lens has no focus keys.
    pub fn fixed_focus(&self, lens: Option<&FilmLens>) -> Option<[f32; 3]> {
        let d = self.depth_of_field.as_ref()?;
        let focus = d.focus_m?;
        if lens.is_some_and(|l| !l.focus.is_empty()) {
            return None;
        }
        Some([
            d.strength.unwrap_or(DOF_STRENGTH),
            focus,
            d.range.unwrap_or(DOF_RANGE),
        ])
    }

    /// Post-process settings of one frame with the finish applied. Lens focus applied
    /// earlier (live optics or offline frames) is kept: a fixed focus only applies without
    /// lens focus keys.
    pub fn apply_post(
        &self,
        post: PostProcessSettings,
        track: Option<&CinematicTrack>,
    ) -> PostProcessSettings {
        let mut post = post;
        post.exposure *= self.exposure_scale();
        if let Some(v) = self.vignette() {
            post.vignette = v;
        }
        if let Some([strength, focus, range]) =
            self.fixed_focus(track.and_then(|t| t.lens.as_ref()))
        {
            post.dof_strength = strength;
            post.dof_focus_distance = focus;
            post.dof_focus_range = range;
            // As lens focus does: no chromatic aberration while focusing.
            post.chromatic_aberration = 0.;
        }
        post
    }

    /// Bounds and shape of the finish alone.
    pub fn validate(&self) -> Result<(), String> {
        let tint = |c: &Option<[f32; 3]>| c.is_none_or(|c| c.iter().all(|v| (-0.5..=0.5).contains(v)));
        if !(-MAX_EV..=MAX_EV).contains(&self.exposure_ev) {
            return Err(format!(
                "cinema_finish exposure_ev must be finite and within -{MAX_EV} to +{MAX_EV} EV"
            ));
        }
        if !(0.0..=1.).contains(&self.grade_strength)
            || self.temperature.is_some_and(|t| !(-1.0..=1.).contains(&t))
            || self.saturation.is_some_and(|s| !(0.0..=2.).contains(&s))
            || self.fade.is_some_and(|f| !(0.0..=0.25).contains(&f))
            || self.vignette.is_some_and(|v| !(0.0..=1.2).contains(&v))
            || !tint(&self.shadow_tint)
            || !tint(&self.highlight_tint)
        {
            return Err("Invalid cinema_finish color (grade_strength 0 to 1, temperature -1 to 1, saturation 0 to 2, fade 0 to 0.25, vignette 0 to 1.2, tints -0.5 to 0.5)".into());
        }
        if let Some(d) = &self.depth_of_field {
            if d.focus_m.is_some() == d.follow_lens {
                return Err("cinema_finish depth_of_field needs exactly one of focus_m or follow_lens: true".into());
            }
            if d.follow_lens && (d.strength.is_some() || d.range.is_some()) {
                return Err("cinema_finish depth_of_field.follow_lens keeps the lens strength and range; set them on the lens (or director focus) instead".into());
            }
            if d.focus_m.is_some_and(|f| !(1.0..=500.).contains(&f))
                || d.strength.is_some_and(|s| !(0.0..=1.5).contains(&s))
                || d.range.is_some_and(|r| !(1.0..=500.).contains(&r))
            {
                return Err("Invalid cinema_finish depth_of_field (focus_m 1 to 500 m, strength 0 to 1.5, range 1 to 500 m)".into());
            }
        }
        Ok(())
    }

    /// Conflicts with the scene's track: double grading with track lighting, a fixed focus
    /// over lens focus keys, or `follow_lens` without lens focus.
    pub fn check_track(&self, track: Option<&CinematicTrack>) -> Result<(), String> {
        if self.grades() {
            if let Some(l) = track.and_then(|t| t.lighting.as_ref()) {
                if l.grade_strength > 0. && l.effective_grade() != Grade::default() {
                    return Err("cinema_finish grades the image but the track lighting also grades it (a look or a grade); keep one: a neutral lighting look without grade, or a finish with grade_strength 0 or the neutral profile".into());
                }
            }
        }
        if let Some(d) = &self.depth_of_field {
            let lens_focus = track
                .and_then(|t| t.lens.as_ref())
                .is_some_and(|l| !l.focus.is_empty());
            if d.focus_m.is_some() && lens_focus {
                return Err("cinema_finish depth_of_field.focus_m conflicts with the track lens focus keys; use follow_lens: true to keep the lens (or director) focus".into());
            }
            if d.follow_lens && !lens_focus {
                return Err("cinema_finish depth_of_field.follow_lens needs lens focus keys (director focus or an authored lens); use focus_m for a fixed focus".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::film_lens::FocusKey;
    use crate::grade::CinematicLighting;

    fn finish(text: &str) -> CinemaFinish {
        ron::from_str(text).unwrap()
    }

    fn sat(c: [f32; 3]) -> f32 {
        c.iter().cloned().fold(0., f32::max) - c.iter().cloned().fold(1., f32::min)
    }

    fn lens_track() -> CinematicTrack {
        let mut t = CinematicTrack::preset_boss_reveal();
        t.lens = Some(FilmLens {
            focus: vec![
                FocusKey {
                    time: 0.,
                    distance: 2.,
                },
                FocusKey {
                    time: 2.,
                    distance: 6.,
                },
            ],
            ..Default::default()
        });
        t
    }

    #[test]
    fn finish_defaults_are_the_identity() {
        let f = CinemaFinish::default();
        assert_eq!(f, finish("()"));
        assert_eq!(f.grade(), Grade::default());
        assert!(!f.grades());
        assert_eq!(f.exposure_scale(), 1.);
        assert_eq!(f.vignette(), None);
        let post = PostProcessSettings::default();
        assert_eq!(f.apply_post(post, None), post);
        assert!(f.validate().is_ok());
        assert!(!f.active(None) && f.active(Some(0.)));
        assert!(finish("(scope:always)").active(None));
    }

    #[test]
    fn finish_named_looks_grade_in_their_own_direction() {
        let noir = finish("(profile:hotel_noir)");
        assert!(noir.grades());
        let g = noir.grade();
        let shadow = g.apply([0.12; 3]);
        assert!(shadow[2] > shadow[0] + 0.01, "cool shadows {shadow:?}");
        let skin = [0.78, 0.56, 0.45];
        let s = g.apply(skin);
        assert!(
            s[0] / s[2] >= skin[0] / skin[2] * 0.98,
            "warm skin kept {s:?}"
        );
        assert!(
            sat(s) < sat(skin) * 1.1 && sat(s) > sat(skin) * 0.6,
            "restrained {s:?}"
        );
        assert!(noir.vignette().is_some());

        let archive = finish("(profile:archival_photo)").grade();
        let black = archive.apply([0.; 3]);
        assert!(black.iter().all(|c| *c > 0.03), "lifted blacks {black:?}");
        assert!(black[0] > black[2], "warm paper base {black:?}");
        let white = archive.apply([1.; 3]);
        assert!(white.iter().all(|c| *c < 0.96), "softened whites {white:?}");
        let red = archive.apply([0.8, 0.2, 0.2]);
        assert!(sat(red) < 0.6 * sat([0.8, 0.2, 0.2]), "faded color {red:?}");
        assert_ne!(archive, g);
        for look in [FinishProfile::HotelNoir, FinishProfile::ArchivalPhoto] {
            let f = CinemaFinish {
                profile: look,
                ..Default::default()
            };
            assert!(f.validate().is_ok());
        }
    }

    #[test]
    fn finish_color_controls_override_the_profile() {
        let base = finish("(profile:hotel_noir)");
        let warm = finish(
            "(profile:hotel_noir,temperature:Some(0.6),saturation:Some(0.3),fade:Some(0.1))",
        );
        let (b, w) = (base.grade(), warm.grade());
        assert_eq!(w.temperature, 0.6);
        assert_eq!(w.saturation, 0.3);
        assert!(w.lift[0] > b.lift[0] + 0.09);
        assert_eq!(base.grade_strength, 1.);
        let off = finish("(profile:hotel_noir,grade_strength:0.0)");
        assert!(!off.grades());
    }

    #[test]
    fn finish_exposure_is_explicit_ev_and_bounded() {
        let post = PostProcessSettings::default();
        let up = finish("(exposure_ev:1.0)");
        assert!((up.exposure_scale() - 2.).abs() < 1e-6);
        assert!((up.apply_post(post, None).exposure - post.exposure * 2.).abs() < 1e-5);
        let down = finish("(exposure_ev:-2.0)");
        assert!((down.exposure_scale() - 0.25).abs() < 1e-6);
        for bad in [
            "(exposure_ev:3.5)",
            "(exposure_ev:-3.01)",
            "(grade_strength:1.2)",
            "(saturation:Some(2.5))",
            "(temperature:Some(-1.5))",
            "(fade:Some(0.3))",
            "(vignette:Some(2.0))",
            "(shadow_tint:Some((0.6,0.0,0.0)))",
            "(depth_of_field:Some(()))",
            "(depth_of_field:Some((focus_m:Some(3.0),follow_lens:true)))",
            "(depth_of_field:Some((focus_m:Some(0.5))))",
            "(depth_of_field:Some((focus_m:Some(3.0),strength:Some(2.0))))",
            "(depth_of_field:Some((focus_m:Some(3.0),range:Some(0.5))))",
            "(depth_of_field:Some((follow_lens:true,strength:Some(0.5))))",
        ] {
            assert!(finish(bad).validate().is_err(), "{bad}");
        }
        let nan = CinemaFinish {
            exposure_ev: f32::NAN,
            ..Default::default()
        };
        assert!(nan.validate().is_err());
    }

    #[test]
    fn finish_depth_of_field_composes_with_the_lens_without_overriding_it() {
        let post = PostProcessSettings::default();
        let fixed =
            finish("(depth_of_field:Some((focus_m:Some(4.0),strength:Some(0.8),range:Some(2.0))))");
        assert!(fixed.validate().is_ok());
        assert_eq!(fixed.fixed_focus(None), Some([0.8, 4., 2.]));
        let plain = CinematicTrack::preset_boss_reveal();
        assert!(fixed.check_track(Some(&plain)).is_ok());
        let p = fixed.apply_post(post, Some(&plain));
        assert_eq!(
            (p.dof_strength, p.dof_focus_distance, p.dof_focus_range),
            (0.8, 4., 2.)
        );
        // Lens focus keys own the focus: a fixed focus is refused and never applied.
        let lens = lens_track();
        assert!(fixed.check_track(Some(&lens)).is_err());
        assert_eq!(fixed.fixed_focus(lens.lens.as_ref()), None);
        let mut applied = post;
        applied.dof_focus_distance = 3.3;
        assert_eq!(
            fixed.apply_post(applied, Some(&lens)).dof_focus_distance,
            3.3
        );
        // follow_lens keeps moving lens focus and requires it.
        let follow = finish("(depth_of_field:Some((follow_lens:true)))");
        assert!(follow.validate().is_ok());
        assert!(follow.check_track(Some(&lens)).is_ok());
        assert!(follow.check_track(Some(&plain)).is_err());
        assert!(follow.check_track(None).is_err());
        assert_eq!(follow.apply_post(applied, Some(&lens)), applied);
    }

    #[test]
    fn finish_refuses_double_grading_with_track_lighting() {
        let mut t = CinematicTrack::preset_boss_reveal();
        let horror: CinematicLighting = ron::from_str("(look:horror)").unwrap();
        t.lighting = Some(horror);
        let noir = finish("(profile:hotel_noir)");
        assert!(noir.check_track(Some(&t)).is_err());
        // A finish that does not grade, or neutral lighting, is compatible.
        assert!(finish("(exposure_ev:0.5)")
            .check_track(Some(&t))
            .is_ok());
        assert!(finish("(profile:hotel_noir,grade_strength:0.0)")
            .check_track(Some(&t))
            .is_ok());
        t.lighting = Some(ron::from_str("(fog:Some((density:0.1)))").unwrap());
        assert!(noir.check_track(Some(&t)).is_ok());
    }

    #[test]
    fn finish_is_omitted_from_legacy_files_and_round_trips() {
        let mut doc = crate::SceneDocument::default_starter(crate::SceneMode::D3);
        let legacy = ron::to_string(&doc).unwrap();
        assert!(!legacy.contains("cinema_finish"));
        let f = finish(
            "(profile:archival_photo,exposure_ev:-0.5,depth_of_field:Some((focus_m:Some(3.0))))",
        );
        doc.cinema_finish = Some(f.clone());
        let text = ron::to_string(&doc).unwrap();
        let back: crate::SceneDocument = ron::from_str(&text).unwrap();
        assert_eq!(back.cinema_finish.as_ref(), Some(&f));
        let world = crate::LuroWorld::from_scene(&back);
        assert_eq!(world.cinema_finish.as_ref(), Some(&f));
        assert_eq!(world.to_scene_document().cinema_finish, Some(f));
    }
}
