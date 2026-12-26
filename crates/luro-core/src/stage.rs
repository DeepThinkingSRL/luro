//! Optional photographic stage of a scene (Cinema 41 and 42).
//!
//! * `light_rig`: a photographic light rig with a world-fixed directional key that drives
//!   the renderer's real cascaded shadow map (softness, bias and strength), a directional
//!   fill and rim/back light without shadows, and an ambient level and color. Presets
//!   (`neutral`, `warm_practical`, `cool_night`) give every value; any field can be
//!   overridden and is validated.
//! * `mirror`: one finite, static, vertical rectangular planar mirror. The renderer draws
//!   the scene again from the camera reflected in the mirror plane, clips geometry behind
//!   the plane and shows that image only on the mirror rectangle, depth tested against
//!   the direct view. Entities can be excluded by name from the reflection only.
//!
//! This module holds data, validation and the pure math shared by the renderer, the MCP
//! server and the editor. Without `SceneDocument.cinema_stage` nothing changes.
use glam::{Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Maximum number of entity names excluded from a reflection.
pub const MAX_EXCLUDE: usize = 32;
/// Geometry closer than this to the mirror plane (metres) is not reflected, so a wall the
/// mirror hangs on never covers its own reflection.
pub const MIRROR_CLIP: f32 = 0.002;
/// The drawn mirror surface sits this far in front of its plane to avoid depth fighting
/// with a wall placed exactly on the plane.
pub const SURFACE_OFFSET: f32 = 0.002;

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}

/// When the stage is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StageScope {
    /// Only while the cinematic cursor is set (cutscenes, editor preview, storyboards,
    /// video export).
    #[default]
    Cinematic,
    /// Also during ordinary game play and the editor viewport.
    Always,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CinemaStage {
    #[serde(skip_serializing_if = "is_default")]
    pub scope: StageScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub light_rig: Option<PhotoLightRig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mirror: Option<PlanarMirror>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigPreset {
    #[default]
    Neutral,
    /// Warm tungsten practicals: low warm key, soft shadows, warm bounce.
    WarmPractical,
    /// Cool moonlight: high blue key, crisp shadows, dark blue ambient, strong rim.
    CoolNight,
}

/// Directional key; it replaces the scene sun and casts the shadow map.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KeyLight {
    /// Degrees around +Y of the direction the light comes from, 0 = from +Z, 90 = from +X.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub azimuth: Option<f32>,
    /// Degrees above the horizon (5 to 89).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// 0 to 20.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f32>,
    /// Draw shadows from the key (default true).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadows: Option<bool>,
    /// Shadow filter width, 0 hard to 1 very soft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub softness: Option<f32>,
    /// Multiplier of the renderer's shadow bias (0.25 to 4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bias: Option<f32>,
    /// How dark shadows are, 0 none to 1 full.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shadow_strength: Option<f32>,
}

/// Directional fill or rim light without shadows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SoftLight {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub azimuth: Option<f32>,
    /// Degrees above the horizon (-30 to 89).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AmbientLight {
    /// Linear color 0 to 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    /// Multiplier 0 to 4.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhotoLightRig {
    #[serde(skip_serializing_if = "is_default")]
    pub preset: RigPreset,
    #[serde(skip_serializing_if = "is_default")]
    pub key: KeyLight,
    #[serde(skip_serializing_if = "is_default")]
    pub fill: SoftLight,
    #[serde(skip_serializing_if = "is_default")]
    pub rim: SoftLight,
    #[serde(skip_serializing_if = "is_default")]
    pub ambient: AmbientLight,
}

/// A resolved directional light. `direction` is the unit direction the light travels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DirLight {
    pub direction: Vec3,
    pub color: [f32; 3],
    pub intensity: f32,
}

/// Every rig value after the preset and the overrides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedRig {
    pub key: DirLight,
    pub shadows: bool,
    pub softness: f32,
    pub bias: f32,
    pub shadow_strength: f32,
    pub fill: DirLight,
    pub rim: DirLight,
    pub ambient: [f32; 3],
    pub ambient_level: f32,
}

/// Direction a light travels for a source at `azimuth` and `elevation` degrees.
pub fn travel_direction(azimuth: f32, elevation: f32) -> Vec3 {
    let (a, e) = (azimuth.to_radians(), elevation.to_radians());
    -Vec3::new(a.sin() * e.cos(), e.sin(), a.cos() * e.cos())
}

struct Base {
    key: (f32, f32, [f32; 3], f32),
    shadow: (f32, f32, f32),
    fill: (f32, f32, [f32; 3], f32),
    rim: (f32, f32, [f32; 3], f32),
    ambient: ([f32; 3], f32),
}

impl RigPreset {
    fn base(self) -> Base {
        match self {
            Self::Neutral => Base {
                key: (35., 40., [1., 0.96, 0.9], 2.2),
                shadow: (0.3, 1., 1.),
                fill: (-50., 15., [0.8, 0.86, 1.], 0.35),
                rim: (180., 35., [1., 1., 1.], 0.8),
                ambient: ([0.12, 0.13, 0.16], 1.),
            },
            Self::WarmPractical => Base {
                key: (40., 28., [1., 0.74, 0.46], 2.6),
                shadow: (0.55, 1., 0.9),
                fill: (-55., 10., [0.9, 0.66, 0.48], 0.3),
                rim: (170., 30., [1., 0.84, 0.62], 0.9),
                ambient: ([0.16, 0.11, 0.08], 0.9),
            },
            Self::CoolNight => Base {
                key: (30., 55., [0.55, 0.68, 1.], 1.2),
                shadow: (0.25, 1., 1.),
                fill: (-50., 12., [0.28, 0.34, 0.52], 0.18),
                rim: (190., 25., [0.62, 0.8, 1.], 1.4),
                ambient: ([0.04, 0.06, 0.11], 0.8),
            },
        }
    }
}

fn color_ok(c: &Option<[f32; 3]>, hi: f32) -> bool {
    c.is_none_or(|c| c.iter().all(|v| (0.0..=hi).contains(v)))
}

fn in_range(v: Option<f32>, lo: f32, hi: f32) -> bool {
    v.is_none_or(|v| (lo..=hi).contains(&v))
}

impl SoftLight {
    fn resolve(&self, base: (f32, f32, [f32; 3], f32)) -> DirLight {
        DirLight {
            direction: travel_direction(
                self.azimuth.unwrap_or(base.0),
                self.elevation.unwrap_or(base.1),
            ),
            color: self.color.unwrap_or(base.2),
            intensity: self.intensity.unwrap_or(base.3),
        }
    }

    fn valid(&self) -> bool {
        in_range(self.azimuth, -360., 360.)
            && in_range(self.elevation, -30., 89.)
            && in_range(self.intensity, 0., 20.)
            && color_ok(&self.color, 4.)
    }
}

impl PhotoLightRig {
    pub fn resolve(&self) -> ResolvedRig {
        let b = self.preset.base();
        let k = &self.key;
        ResolvedRig {
            key: DirLight {
                direction: travel_direction(
                    k.azimuth.unwrap_or(b.key.0),
                    k.elevation.unwrap_or(b.key.1),
                ),
                color: k.color.unwrap_or(b.key.2),
                intensity: k.intensity.unwrap_or(b.key.3),
            },
            shadows: k.shadows.unwrap_or(true),
            softness: k.softness.unwrap_or(b.shadow.0),
            bias: k.bias.unwrap_or(b.shadow.1),
            shadow_strength: k.shadow_strength.unwrap_or(b.shadow.2),
            fill: self.fill.resolve(b.fill),
            rim: self.rim.resolve(b.rim),
            ambient: self.ambient.color.unwrap_or(b.ambient.0),
            ambient_level: self.ambient.level.unwrap_or(b.ambient.1),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let k = &self.key;
        if !(in_range(k.azimuth, -360., 360.)
            && in_range(k.elevation, 5., 89.)
            && in_range(k.intensity, 0., 20.)
            && color_ok(&k.color, 4.)
            && in_range(k.softness, 0., 1.)
            && in_range(k.bias, 0.25, 4.)
            && in_range(k.shadow_strength, 0., 1.))
        {
            return Err("Invalid light_rig.key (azimuth -360 to 360, elevation 5 to 89, intensity 0 to 20, color 0 to 4, softness 0 to 1, bias 0.25 to 4, shadow_strength 0 to 1)".into());
        }
        for (name, l) in [("fill", &self.fill), ("rim", &self.rim)] {
            if !l.valid() {
                return Err(format!("Invalid light_rig.{name} (azimuth -360 to 360, elevation -30 to 89, intensity 0 to 20, color 0 to 4)"));
            }
        }
        if !(color_ok(&self.ambient.color, 1.) && in_range(self.ambient.level, 0., 4.)) {
            return Err("Invalid light_rig.ambient (color 0 to 1, level 0 to 4)".into());
        }
        Ok(())
    }
}

fn tint() -> [f32; 3] {
    [0.92, 0.94, 0.96]
}

/// A static, vertical, rectangular planar mirror. Its reflecting side faces `normal()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlanarMirror {
    /// Center of the rectangle in world metres.
    pub center: [f32; 3],
    /// Degrees around +Y of the facing direction: 0 faces +Z, 90 faces +X.
    #[serde(default)]
    pub yaw_degrees: f32,
    /// Metres (0.05 to 20).
    pub width: f32,
    /// Metres (0.05 to 20).
    pub height: f32,
    /// Reflectance per channel (0 to 1).
    #[serde(default = "tint")]
    pub tint: [f32; 3],
    /// Entity names drawn in the direct view but absent from the reflection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
}

impl PlanarMirror {
    pub fn new(center: [f32; 3], yaw_degrees: f32, width: f32, height: f32) -> Self {
        Self {
            center,
            yaw_degrees,
            width,
            height,
            tint: tint(),
            exclude: Vec::new(),
        }
    }

    pub fn center(&self) -> Vec3 {
        Vec3::from_array(self.center)
    }

    pub fn normal(&self) -> Vec3 {
        let y = self.yaw_degrees.to_radians();
        Vec3::new(y.sin(), 0., y.cos())
    }

    /// Horizontal axis of the rectangle (local +X of the surface).
    pub fn right(&self) -> Vec3 {
        let y = self.yaw_degrees.to_radians();
        Vec3::new(y.cos(), 0., -y.sin())
    }

    pub fn signed_distance(&self, p: Vec3) -> f32 {
        self.normal().dot(p - self.center())
    }

    pub fn reflect_point(&self, p: Vec3) -> Vec3 {
        p - 2. * self.signed_distance(p) * self.normal()
    }

    /// Affine reflection about the mirror plane (determinant -1).
    pub fn reflection(&self) -> Mat4 {
        let n = self.normal();
        let linear = Mat4::from_cols(
            Vec4::new(1. - 2. * n.x * n.x, -2. * n.x * n.y, -2. * n.x * n.z, 0.),
            Vec4::new(-2. * n.y * n.x, 1. - 2. * n.y * n.y, -2. * n.y * n.z, 0.),
            Vec4::new(-2. * n.z * n.x, -2. * n.z * n.y, 1. - 2. * n.z * n.z, 0.),
            Vec4::W,
        );
        let c = self.center();
        Mat4::from_translation(c) * linear * Mat4::from_translation(-c)
    }

    /// Plane as `[nx, ny, nz, d]` with `n·p + d` the signed distance.
    pub fn plane(&self) -> [f32; 4] {
        let n = self.normal();
        [n.x, n.y, n.z, -n.dot(self.center())]
    }

    /// Model matrix of the unit quad (-0.5 to 0.5 in local XY, facing local +Z) drawn as
    /// the mirror surface.
    pub fn surface_model(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::new(self.width, self.height, 1.),
            Quat::from_rotation_y(self.yaw_degrees.to_radians()),
            self.center() + self.normal() * SURFACE_OFFSET,
        )
    }

    /// Whether an eye is on the reflecting side, so the mirror shows a reflection.
    pub fn sees(&self, eye: Vec3) -> bool {
        self.signed_distance(eye) > MIRROR_CLIP
    }

    /// Whether a point on the plane lies inside the rectangle.
    pub fn contains(&self, on_plane: Vec3) -> bool {
        let d = on_plane - self.center();
        d.dot(self.right()).abs() <= self.width * 0.5 && d.y.abs() <= self.height * 0.5
    }

    /// Where an eye sees the reflection of world point `p` on the mirror, or `None` when
    /// the eye is behind the mirror, `p` is behind (or on) the plane, or the reflected ray
    /// misses the rectangle.
    pub fn image_on_surface(&self, eye: Vec3, p: Vec3) -> Option<Vec3> {
        if !self.sees(eye) || self.signed_distance(p) <= MIRROR_CLIP {
            return None;
        }
        let virtual_point = self.reflect_point(p);
        let (de, dv) = (
            self.signed_distance(eye),
            self.signed_distance(virtual_point),
        );
        let hit = eye + (virtual_point - eye) * (de / (de - dv));
        self.contains(hit).then_some(hit)
    }

    /// `known` must accept every entity name of the scene.
    pub fn validate(&self, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if !self
            .center
            .iter()
            .all(|v| (-10_000.0..=10_000.).contains(v))
            || !(-360.0..=360.).contains(&self.yaw_degrees)
            || !(0.05..=20.).contains(&self.width)
            || !(0.05..=20.).contains(&self.height)
            || !self.tint.iter().all(|v| (0.0..=1.).contains(v))
        {
            return Err("Invalid mirror (finite center within 10 km, yaw_degrees -360 to 360, width and height 0.05 to 20 m, tint 0 to 1)".into());
        }
        if self.exclude.len() > MAX_EXCLUDE {
            return Err(format!("A mirror excludes at most {MAX_EXCLUDE} entities"));
        }
        for (i, name) in self.exclude.iter().enumerate() {
            if name.trim().is_empty() || name.len() > 256 {
                return Err("Mirror exclude names must be 1 to 256 characters".into());
            }
            if self.exclude[..i].contains(name) {
                return Err(format!("Mirror exclude lists {name} twice"));
            }
            if !known(name) {
                return Err(format!("Mirror exclude entity {name} is not in the scene"));
            }
        }
        Ok(())
    }
}

impl CinemaStage {
    pub fn is_empty(&self) -> bool {
        self.light_rig.is_none() && self.mirror.is_none()
    }

    /// Whether the stage applies with this cinematic cursor.
    pub fn active(&self, cursor: Option<f32>) -> bool {
        self.scope == StageScope::Always || cursor.is_some()
    }

    pub fn validate(&self, known: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if self.is_empty() {
            return Err("cinema_stage needs a light_rig or a mirror".into());
        }
        if let Some(r) = &self.light_rig {
            r.validate()?;
        }
        if let Some(m) = &self.mirror {
            m.validate(known)?;
        }
        Ok(())
    }

    /// Whether the stage refers to the entity `name`.
    pub fn references(&self, name: &str) -> bool {
        self.mirror
            .as_ref()
            .is_some_and(|m| m.exclude.iter().any(|n| n == name))
    }

    /// Renames references of `old` to `new`; returns how many changed.
    pub fn rename(&mut self, old: &str, new: &str) -> usize {
        let mut n = 0;
        for e in self.mirror.iter_mut().flat_map(|m| m.exclude.iter_mut()) {
            if e == old {
                *e = new.to_string();
                n += 1;
            }
        }
        n
    }

    /// Drops references to deleted entities (an exclusion of a missing entity has no
    /// meaning); returns how many were removed.
    pub fn forget(&mut self, deleted: &[String]) -> usize {
        let Some(m) = &mut self.mirror else {
            return 0;
        };
        let before = m.exclude.len();
        m.exclude.retain(|n| !deleted.contains(n));
        before - m.exclude.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntityBlueprint, SceneDocument, SceneMode};

    fn hotel_mirror(exclude: &[&str]) -> PlanarMirror {
        PlanarMirror {
            exclude: exclude.iter().map(|s| s.to_string()).collect(),
            ..PlanarMirror::new([0., 1.5, -2.], 0., 1., 1.6)
        }
    }

    fn mirror(text: &str) -> PlanarMirror {
        ron::from_str(text).unwrap()
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-4
    }

    #[test]
    fn presets_resolve_and_overrides_replace_only_their_value() {
        let warm = PhotoLightRig {
            preset: RigPreset::WarmPractical,
            ..Default::default()
        }
        .resolve();
        let cool = PhotoLightRig {
            preset: RigPreset::CoolNight,
            ..Default::default()
        }
        .resolve();
        assert!(warm.key.color[0] / warm.key.color[2] > 1.5, "warm key");
        assert!(cool.key.color[2] / cool.key.color[0] > 1.5, "cool key");
        assert!(cool.ambient_level * cool.ambient[2] > cool.ambient_level * cool.ambient[0]);
        assert!(warm.softness > cool.softness);
        for r in [warm, cool] {
            for l in [r.key, r.fill, r.rim] {
                assert!((l.direction.length() - 1.).abs() < 1e-5);
            }
            assert!(r.key.direction.y < -0.05, "the key shines downward");
            assert!(r.shadows);
        }
        let rig: PhotoLightRig = ron::from_str(
            "(preset:warm_practical,key:(intensity:Some(5),azimuth:Some(90),elevation:Some(30),shadow_strength:Some(0.4)),ambient:(level:Some(0.5)))",
        )
        .unwrap();
        rig.validate().unwrap();
        let r = rig.resolve();
        assert_eq!(r.key.intensity, 5.);
        assert_eq!(r.key.color, warm.key.color);
        assert_eq!(r.shadow_strength, 0.4);
        assert_eq!(r.ambient_level, 0.5);
        assert_eq!(r.ambient, warm.ambient);
        // From +X at 30 degrees: travels toward -X and down.
        assert!(close(
            r.key.direction,
            Vec3::new(-(30f32.to_radians().cos()), -0.5, 0.)
        ));
        assert_eq!(r.fill, warm.fill);
    }

    #[test]
    fn rig_validation_refuses_out_of_range_non_finite_and_unknown_fields() {
        let bad = [
            "(key:(elevation:Some(2)))",
            "(key:(intensity:Some(25)))",
            "(key:(softness:Some(1.5)))",
            "(key:(bias:Some(0.1)))",
            "(key:(shadow_strength:Some(-0.1)))",
            "(key:(color:Some((1,1,9))))",
            "(fill:(elevation:Some(-60)))",
            "(rim:(intensity:Some(-1)))",
            "(ambient:(color:Some((2,0,0))))",
            "(ambient:(level:Some(5)))",
        ];
        for text in bad {
            let rig: PhotoLightRig = ron::from_str(text).unwrap();
            assert!(rig.validate().is_err(), "{text}");
        }
        let nan = PhotoLightRig {
            key: KeyLight {
                azimuth: Some(f32::NAN),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(nan.validate().is_err());
        let inf = PhotoLightRig {
            fill: SoftLight {
                intensity: Some(f32::INFINITY),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(inf.validate().is_err());
        assert!(PhotoLightRig::default().validate().is_ok());
        assert!(ron::from_str::<PhotoLightRig>("(key:(power:1))").is_err());
        assert!(ron::from_str::<PhotoLightRig>("(preset:noon)").is_err());
        assert!(ron::from_str::<CinemaStage>("(lights:())").is_err());
        assert!(CinemaStage::default().validate(&|_| true).is_err());
    }

    #[test]
    fn reflection_is_an_exact_involution_with_flipped_handedness() {
        let m = hotel_mirror(&[]);
        assert!(close(m.normal(), Vec3::Z));
        assert!(close(
            m.reflect_point(Vec3::new(1., 1., 0.)),
            Vec3::new(1., 1., -4.)
        ));
        let r = m.reflection();
        assert!(
            (r.determinant() + 1.).abs() < 1e-5,
            "reflections flip handedness"
        );
        assert!(r.mul_mat4(&r).abs_diff_eq(Mat4::IDENTITY, 1e-5));
        for p in [Vec3::new(0.3, 2., 5.), Vec3::new(-4., 0., -2.), Vec3::ZERO] {
            assert!(close(r.transform_point3(p), m.reflect_point(p)));
        }
        // A mirror on a wall facing +X at x = -3.
        let wall = PlanarMirror::new([-3., 1.5, 0.], 90., 1., 1.);
        assert!(close(wall.normal(), Vec3::X));
        assert!(close(
            wall.reflect_point(Vec3::new(0., 1.2, 0.7)),
            Vec3::new(-6., 1.2, 0.7)
        ));
        let [nx, ny, nz, d] = wall.plane();
        assert!(close(Vec3::new(nx, ny, nz), Vec3::X) && (d - 3.).abs() < 1e-5);
        // The surface quad spans the rectangle and faces the normal.
        let s = m.surface_model();
        assert!(close(
            s.transform_point3(Vec3::new(0.5, 0.5, 0.)),
            Vec3::new(0.5, 2.3, -2. + SURFACE_OFFSET)
        ));
        assert!(close(s.transform_vector3(Vec3::Z).normalize(), m.normal()));
        // Left stays left in the image: the right edge of the actor is still +X.
        assert!(close(
            m.reflect_point(Vec3::new(0.4, 1., 0.)) - m.reflect_point(Vec3::new(-0.4, 1., 0.)),
            Vec3::new(0.8, 0., 0.)
        ));
    }

    #[test]
    fn reflected_images_follow_the_camera_and_respect_bounds_and_plane() {
        let m = hotel_mirror(&[]);
        let eye = Vec3::new(0., 1.6, 2.);
        let p = Vec3::new(0.2, 1.5, 0.);
        let hit = m.image_on_surface(eye, p).unwrap();
        assert!(close(
            hit,
            Vec3::new(0.2 * 2. / 3., 1.6 - 0.1 * 2. / 3., -2.)
        ));
        // Moving the camera moves the image on the mirror (no fixed screen flip).
        let moved = m.image_on_surface(Vec3::new(0.6, 1.6, 2.), p).unwrap();
        assert!((moved.x - hit.x - 0.2).abs() < 1e-4, "{moved} {hit}");
        // Behind the plane, outside the rectangle, or seen from behind: no image.
        assert!(m.image_on_surface(eye, Vec3::new(0., 1.5, -3.)).is_none());
        assert!(m.image_on_surface(eye, Vec3::new(0., 1.5, -2.)).is_none());
        assert!(m.image_on_surface(eye, Vec3::new(3., 1.5, 0.)).is_none());
        assert!(m.image_on_surface(Vec3::new(0., 1.6, -5.), p).is_none());
        assert!(m.sees(eye) && !m.sees(Vec3::new(0., 1., -2.5)));
    }

    #[test]
    fn mirror_validation_checks_bounds_and_references() {
        let known = |n: &str| n == "Mara" || n == "Elias";
        let ok = hotel_mirror(&["Elias"]);
        ok.validate(&known).unwrap();
        assert_eq!(
            mirror("(center:(0,1.5,-2),width:1,height:1.6)"),
            hotel_mirror(&[])
        );
        for text in [
            "(center:(0,1.5,-2),width:0,height:1.6)",
            "(center:(0,1.5,-2),width:1,height:40)",
            "(center:(0,1e9,-2),width:1,height:1)",
            "(center:(0,1.5,-2),width:1,height:1,yaw_degrees:720)",
            "(center:(0,1.5,-2),width:1,height:1,tint:(1.5,1,1))",
            "(center:(0,1.5,-2),width:1,height:1,exclude:[\"Ghost\"])",
            "(center:(0,1.5,-2),width:1,height:1,exclude:[\"Mara\",\"Mara\"])",
            "(center:(0,1.5,-2),width:1,height:1,exclude:[\" \"])",
        ] {
            assert!(mirror(text).validate(&known).is_err(), "{text}");
        }
        let mut nan = ok.clone();
        nan.center[0] = f32::NAN;
        assert!(nan.validate(&known).is_err());
        assert!(
            ron::from_str::<PlanarMirror>("(center:(0,0,0),width:1,height:1,recursive:true)")
                .is_err()
        );
        assert!(ron::from_str::<PlanarMirror>("(center:(0,0,0),width:1)").is_err());
    }

    #[test]
    fn exclusions_follow_renames_and_deletions() {
        let mut s = CinemaStage {
            mirror: Some(hotel_mirror(&["Elias", "Lamp"])),
            ..Default::default()
        };
        assert!(s.references("Elias") && !s.references("Mara"));
        assert_eq!(s.rename("Elias", "Count"), 1);
        assert_eq!(s.mirror.as_ref().unwrap().exclude, ["Count", "Lamp"]);
        assert_eq!(s.rename("Nobody", "X"), 0);
        assert_eq!(s.forget(&["Lamp".into()]), 1);
        assert_eq!(s.mirror.as_ref().unwrap().exclude, ["Count"]);
    }

    #[test]
    fn stage_round_trips_through_scene_files_and_legacy_scenes_omit_it() {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        doc.entities.push(EntityBlueprint::new("Elias"));
        let legacy = ron::to_string(&doc).unwrap();
        assert!(!legacy.contains("cinema_stage"));
        assert_eq!(
            ron::from_str::<SceneDocument>(&legacy)
                .unwrap()
                .cinema_stage,
            None
        );
        let stage = CinemaStage {
            scope: StageScope::Cinematic,
            light_rig: Some(PhotoLightRig {
                preset: RigPreset::CoolNight,
                key: KeyLight {
                    softness: Some(0.6),
                    ..Default::default()
                },
                ..Default::default()
            }),
            mirror: Some(hotel_mirror(&["Elias"])),
        };
        stage
            .validate(&|n| doc.entities.iter().any(|e| e.name == n))
            .unwrap();
        doc.cinema_stage = Some(stage.clone());
        let text = ron::to_string(&doc).unwrap();
        let back: SceneDocument = ron::from_str(&text).unwrap();
        assert_eq!(back.cinema_stage.as_ref(), Some(&stage));
        let world = crate::LuroWorld::from_scene(&back);
        assert_eq!(world.cinema_stage.as_ref(), Some(&stage));
        assert_eq!(world.to_scene_document().cinema_stage, Some(stage));
    }
}
