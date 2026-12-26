//! Optional cinematic lighting for a track: a three-point key/fill/rim rig that follows a
//! subject, genre looks (horror, suspense, action, drama), depth-based volumetric fog with
//! light shafts, shadow softness and color grading baked into a 3D lookup table. This
//! module holds data, validation and the pure math; `luro-render` uploads the lights and
//! the LUT and runs the post-process pass. Without `lighting` nothing changes.
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Edge length of the baked 3D LUT.
pub const LUT_SIZE: usize = 16;

fn one() -> f32 {
    1.
}
fn key() -> f32 {
    4.
}
fn fill() -> f32 {
    0.35
}
fn rim() -> f32 {
    3.
}
fn key_angle() -> f32 {
    45.
}
fn distance() -> f32 {
    2.5
}
fn height() -> f32 {
    0.6
}
fn density() -> f32 {
    0.05
}
fn shafts() -> f32 {
    0.6
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    #[default]
    Neutral,
    Horror,
    Suspense,
    Action,
    Drama,
}

/// Display-referred grade, applied after tone mapping. Colors are linear 0 to 1 offsets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grade {
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
    pub saturation: f32,
    /// Negative is cooler (blue), positive warmer (orange), -1 to 1.
    pub temperature: f32,
    pub shadow_tint: [f32; 3],
    pub highlight_tint: [f32; 3],
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            lift: [0.; 3],
            gamma: [1.; 3],
            gain: [1.; 3],
            saturation: 1.,
            temperature: 0.,
            shadow_tint: [0.; 3],
            highlight_tint: [0.; 3],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreePointRig {
    /// Actor or entity name the rig lights; positions follow its actor track.
    pub subject: String,
    /// Key intensity (0 to 20).
    #[serde(default = "key")]
    pub key: f32,
    /// Fill intensity as a ratio of the key (0 to 1).
    #[serde(default = "fill")]
    pub fill: f32,
    /// Rim (back light) intensity (0 to 20).
    #[serde(default = "rim")]
    pub rim: f32,
    /// Key angle from the camera axis in degrees (-90 to 90); the fill takes the other side.
    #[serde(default = "key_angle")]
    pub key_angle: f32,
    /// Light distance from the subject in metres (0.5 to 20).
    #[serde(default = "distance")]
    pub distance: f32,
    /// Aim point above the subject origin in metres (0 to 3).
    #[serde(default = "height")]
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rim_color: Option<[f32; 3]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumetricFog {
    /// Extinction per metre (0 to 1).
    #[serde(default = "density")]
    pub density: f32,
    /// Defaults to the look's fog color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Light shaft strength toward the sun through unoccluded depth (0 to 2).
    #[serde(default = "shafts")]
    pub shafts: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CinematicLighting {
    #[serde(default)]
    pub look: Look,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<ThreePointRig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<VolumetricFog>,
    /// Widens the shadow filter (0 hard as before, 1 very soft).
    #[serde(default)]
    pub shadow_softness: f32,
    /// Blend of the graded LUT over the ungraded image (0 to 1).
    #[serde(default = "one")]
    pub grade_strength: f32,
    /// Replaces the look's grade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
}

/// A spot light placed by the rig, in world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigLight {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    pub inner_degrees: f32,
    pub outer_degrees: f32,
}

fn luma(c: Vec3) -> f32 {
    c.dot(Vec3::new(0.2126, 0.7152, 0.0722))
}

impl Grade {
    /// Grades one display-referred color (components 0 to 1).
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let t = self.temperature;
        let mut c = Vec3::from_array(rgb) * Vec3::new(1. + 0.12 * t, 1. + 0.02 * t, 1. - 0.12 * t);
        let lift = Vec3::from_array(self.lift);
        c = (Vec3::from_array(self.gain) * c + lift * (Vec3::ONE - c)).max(Vec3::ZERO);
        let g = Vec3::from_array(self.gamma);
        c = Vec3::new(c.x.powf(1. / g.x), c.y.powf(1. / g.y), c.z.powf(1. / g.z));
        let l = luma(c).clamp(0., 1.);
        c += Vec3::from_array(self.shadow_tint) * (1. - l) * (1. - l)
            + Vec3::from_array(self.highlight_tint) * l * l;
        c = Vec3::splat(luma(c)).lerp(c, self.saturation);
        c.clamp(Vec3::ZERO, Vec3::ONE).to_array()
    }

    /// RGBA8 texels of a `LUT_SIZE`³ table, red varying fastest, then green, then blue.
    pub fn bake(&self) -> Vec<[u8; 4]> {
        let n = LUT_SIZE;
        let mut out = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let x = |i: usize| i as f32 / (n - 1) as f32;
                    let c = self.apply([x(r), x(g), x(b)]);
                    let q = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
                    out.push([q(c[0]), q(c[1]), q(c[2]), 255]);
                }
            }
        }
        out
    }

    fn valid(&self) -> bool {
        let all = |v: &[f32; 3], lo: f32, hi: f32| v.iter().all(|x| (lo..=hi).contains(x));
        all(&self.lift, -0.5, 0.5)
            && all(&self.gamma, 0.2, 5.)
            && all(&self.gain, 0., 3.)
            && all(&self.shadow_tint, -0.5, 0.5)
            && all(&self.highlight_tint, -0.5, 0.5)
            && (0.0..=2.).contains(&self.saturation)
            && (-1.0..=1.).contains(&self.temperature)
    }
}

impl Look {
    pub fn grade(self) -> Grade {
        let base = Grade::default();
        match self {
            Self::Neutral => base,
            // Cold, desaturated and crushed, with sickly green-cyan shadows.
            Self::Horror => Grade {
                lift: [0.01, 0.02, 0.02],
                gamma: [0.88, 0.9, 0.9],
                gain: [0.9, 0.95, 0.95],
                saturation: 0.55,
                temperature: -0.4,
                shadow_tint: [-0.01, 0.02, 0.015],
                highlight_tint: [0., 0., 0.01],
            },
            // Muted and cool with blue shadows.
            Self::Suspense => Grade {
                gamma: [0.94; 3],
                saturation: 0.8,
                temperature: -0.2,
                shadow_tint: [-0.01, 0.01, 0.03],
                highlight_tint: [0.01, 0.01, 0.],
                ..base
            },
            // Punchy teal shadows and orange highlights.
            Self::Action => Grade {
                gamma: [0.95; 3],
                gain: [1.02; 3],
                saturation: 1.15,
                temperature: 0.08,
                shadow_tint: [-0.04, 0.01, 0.06],
                highlight_tint: [0.06, 0.02, -0.04],
                ..base
            },
            // Warm, slightly soft and less saturated.
            Self::Drama => Grade {
                gamma: [0.96; 3],
                gain: [1.02, 1., 0.96],
                saturation: 0.9,
                temperature: 0.25,
                shadow_tint: [0.01, 0., -0.01],
                highlight_tint: [0.03, 0.015, 0.],
                ..base
            },
        }
    }

    /// Key, fill and rim colors.
    pub fn rig_colors(self) -> [[f32; 3]; 3] {
        match self {
            Self::Neutral => [[1., 0.97, 0.92], [0.85, 0.9, 1.], [1., 1., 1.]],
            Self::Horror => [[0.72, 0.82, 1.], [0.32, 0.42, 0.36], [0.55, 0.95, 0.9]],
            Self::Suspense => [[0.9, 0.92, 1.], [0.4, 0.5, 0.62], [0.7, 0.85, 1.]],
            Self::Action => [[1., 0.82, 0.6], [0.45, 0.65, 0.8], [1., 0.7, 0.4]],
            Self::Drama => [[1., 0.86, 0.7], [0.7, 0.62, 0.55], [1., 0.8, 0.6]],
        }
    }

    pub fn fog_color(self) -> [f32; 3] {
        match self {
            Self::Neutral => [0.6, 0.65, 0.7],
            Self::Horror => [0.22, 0.28, 0.26],
            Self::Suspense => [0.24, 0.27, 0.33],
            Self::Action => [0.62, 0.52, 0.42],
            Self::Drama => [0.52, 0.44, 0.38],
        }
    }
}

impl CinematicLighting {
    pub fn effective_grade(&self) -> Grade {
        self.grade.unwrap_or_else(|| self.look.grade())
    }

    pub fn fog_color(&self) -> [f32; 3] {
        self.fog
            .as_ref()
            .and_then(|f| f.color)
            .unwrap_or_else(|| self.look.fog_color())
    }

    /// Key, fill and rim spot lights for a subject at `subject`, seen from `camera`.
    pub fn rig_lights(&self, subject: Vec3, camera: Vec3) -> Option<[RigLight; 3]> {
        let rig = self.rig.as_ref()?;
        let aim = subject + Vec3::Y * rig.height;
        let mut axis = camera - aim;
        axis.y = 0.;
        let axis = axis.try_normalize().unwrap_or(Vec3::Z);
        let turn = |degrees: f32| Quat::from_rotation_y(degrees.to_radians()) * axis;
        let side = if rig.key_angle >= 0. { 1. } else { -1. };
        let d = rig.distance;
        let colors = self.look.rig_colors();
        let light = |dir: Vec3,
                     reach: f32,
                     lift: f32,
                     color: Option<[f32; 3]>,
                     default: [f32; 3],
                     intensity: f32,
                     cone: (f32, f32)| {
            let position = aim + dir * d * reach + Vec3::Y * d * lift;
            RigLight {
                position,
                direction: (aim - position).normalize(),
                color: color.unwrap_or(default),
                intensity,
                radius: d * 4.,
                inner_degrees: cone.0,
                outer_degrees: cone.1,
            }
        };
        Some([
            light(
                turn(rig.key_angle),
                1.,
                0.45,
                rig.key_color,
                colors[0],
                rig.key,
                (25., 45.),
            ),
            light(
                turn(-side * (rig.key_angle.abs() * 0.8 + 15.)),
                1.2,
                0.15,
                rig.fill_color,
                colors[1],
                rig.key * rig.fill,
                (40., 65.),
            ),
            light(
                turn(180. + side * 30.),
                1.,
                0.8,
                rig.rim_color,
                colors[2],
                rig.rim,
                (20., 38.),
            ),
        ])
    }

    /// `known` must accept every actor or entity name the rig may follow.
    pub fn validate(&self, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        let color =
            |c: &Option<[f32; 3]>| c.is_none_or(|c| c.iter().all(|v| (0.0..=4.).contains(v)));
        if let Some(r) = &self.rig {
            if r.subject.is_empty() || r.subject.len() > 256 || !known(&r.subject) {
                return Err(format!(
                    "Lighting rig subject {} is not in the scene",
                    r.subject
                ));
            }
            if !(0.0..=20.).contains(&r.key)
                || !(0.0..=1.).contains(&r.fill)
                || !(0.0..=20.).contains(&r.rim)
                || !(-90.0..=90.).contains(&r.key_angle)
                || !(0.5..=20.).contains(&r.distance)
                || !(0.0..=3.).contains(&r.height)
                || !color(&r.key_color)
                || !color(&r.fill_color)
                || !color(&r.rim_color)
            {
                return Err("Invalid lighting rig (key and rim 0 to 20, fill 0 to 1, key_angle -90 to 90, distance 0.5 to 20, height 0 to 3, colors 0 to 4)".into());
            }
        }
        if self.fog.as_ref().is_some_and(|f| {
            !(0.0..=1.).contains(&f.density) || !(0.0..=2.).contains(&f.shafts) || !color(&f.color)
        }) {
            return Err("Invalid fog (density 0 to 1, shafts 0 to 2, color 0 to 4)".into());
        }
        if !(0.0..=1.).contains(&self.shadow_softness) || !(0.0..=1.).contains(&self.grade_strength)
        {
            return Err("shadow_softness and grade_strength must be 0 to 1".into());
        }
        if self.grade.as_ref().is_some_and(|g| !g.valid()) {
            return Err("Invalid grade (lift and tints -0.5 to 0.5, gamma 0.2 to 5, gain 0 to 3, saturation 0 to 2, temperature -1 to 1)".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saturation(c: [f32; 3]) -> f32 {
        let (hi, lo) = (
            c.iter().cloned().fold(0., f32::max),
            c.iter().cloned().fold(1., f32::min),
        );
        hi - lo
    }

    #[test]
    fn neutral_bakes_an_identity_table() {
        let lut = Grade::default().bake();
        assert_eq!(lut.len(), LUT_SIZE.pow(3));
        let n = LUT_SIZE;
        let at = |r: usize, g: usize, b: usize| lut[(b * n + g) * n + r];
        assert_eq!(at(0, 0, 0), [0, 0, 0, 255]);
        assert_eq!(at(n - 1, 0, 0), [255, 0, 0, 255]);
        assert_eq!(at(0, n - 1, n - 1), [0, 255, 255, 255]);
        assert_eq!(Look::Neutral.grade(), Grade::default());
    }

    #[test]
    fn genre_looks_change_color_in_their_own_direction() {
        let orange = [0.9, 0.5, 0.2];
        let horror = Look::Horror.grade().apply(orange);
        assert!(saturation(horror) < saturation(orange) * 0.8, "{horror:?}");
        assert!(
            horror[2] / horror[0] > orange[2] / orange[0],
            "cooler: {horror:?}"
        );
        let action = Look::Action.grade();
        let dark = action.apply([0.15; 3]);
        let bright = action.apply([0.8; 3]);
        assert!(dark[2] > dark[0], "teal shadows {dark:?}");
        assert!(bright[0] > bright[2], "warm highlights {bright:?}");
        let drama = Look::Drama.grade().apply([0.5; 3]);
        assert!(drama[0] > drama[2]);
        let suspense = Look::Suspense.grade().apply(orange);
        assert!(saturation(suspense) < saturation(orange));
        for look in [Look::Horror, Look::Suspense, Look::Action, Look::Drama] {
            assert!(look.grade().valid());
            let lut = look.grade().bake();
            assert_ne!(lut, Grade::default().bake());
        }
    }

    #[test]
    fn rig_places_key_fill_and_rim_around_the_subject() {
        let lighting = CinematicLighting {
            look: Look::Drama,
            rig: Some(ron::from_str(r#"(subject:"Mara")"#).unwrap()),
            fog: None,
            shadow_softness: 0.,
            grade_strength: 1.,
            grade: None,
        };
        let subject = Vec3::new(1., 0., 0.);
        let camera = Vec3::new(1., 1.5, 5.);
        let [k, f, r] = lighting.rig_lights(subject, camera).unwrap();
        let aim = subject + Vec3::Y * 0.6;
        let toward_camera = (camera - aim).normalize();
        assert!((k.position - aim).dot(toward_camera) > 0.5);
        assert!((f.position - aim).dot(toward_camera) > 0.);
        assert!((r.position - aim).dot(toward_camera) < -0.5);
        let side = |p: Vec3| (p - aim).cross(toward_camera).y;
        assert!(
            side(k.position) * side(f.position) < 0.,
            "fill opposite the key"
        );
        for l in [k, f, r] {
            assert!(((aim - l.position).normalize() - l.direction).length() < 1e-4);
            assert!(l.position.y > aim.y);
        }
        assert!((f.intensity - k.intensity * 0.35).abs() < 1e-5);
        assert_eq!(k.color, Look::Drama.rig_colors()[0]);
        let none = CinematicLighting {
            rig: None,
            ..lighting
        };
        assert!(none.rig_lights(subject, camera).is_none());
    }

    #[test]
    fn legacy_tracks_omit_lighting_and_validation_bounds_values() {
        let mut t = crate::CinematicTrack::preset_boss_reveal();
        assert!(!ron::to_string(&t).unwrap().contains("lighting"));
        let mut l: CinematicLighting = ron::from_str(
            r#"(look:horror,rig:Some((subject:"Mara")),fog:Some((density:0.1)),shadow_softness:0.5)"#,
        )
        .unwrap();
        let known = |n: &str| n == "Mara";
        assert!(l.validate(&known).is_ok());
        assert_eq!(l.fog_color(), Look::Horror.fog_color());
        t.lighting = Some(l.clone());
        let text = ron::to_string(&t).unwrap();
        assert_eq!(ron::from_str::<crate::CinematicTrack>(&text).unwrap(), t);
        l.rig.as_mut().unwrap().subject = "Ghost".into();
        assert!(l.validate(&known).is_err());
        l.rig.as_mut().unwrap().subject = "Mara".into();
        l.fog.as_mut().unwrap().density = 3.;
        assert!(l.validate(&known).is_err());
        l.fog.as_mut().unwrap().density = 0.1;
        l.grade = Some(Grade {
            saturation: 5.,
            ..Grade::default()
        });
        assert!(l.validate(&known).is_err());
        l.grade = None;
        l.shadow_softness = 1.5;
        assert!(l.validate(&known).is_err());
    }
}
