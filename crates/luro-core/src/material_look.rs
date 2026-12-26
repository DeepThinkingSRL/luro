//! Optional cinematic material profiles of a scene (Cinema 44).
//!
//! `SceneDocument.cinema_materials` assigns a shading profile (skin, hair, cloth, metal,
//! glass) to a whole entity or to one glTF material of an imported skinned GLB, selected by
//! material name or index. The renderer draws only the selected primitives with the profile
//! and keeps the original draw (vertex colors, base colors, textures) everywhere else. Source
//! assets and shared GPU meshes are never modified: a profile is per-entity instance data.
//!
//! Profiles are static (they do not depend on timeline time), so seeking and cuts are exact.
//! This module holds data, validation, resolution and entity-name edits shared by the
//! renderer, the MCP server and the editor. Without `cinema_materials` nothing changes.
use crate::stage::StageScope;
use serde::{Deserialize, Serialize};

/// Maximum number of assignments of a scene.
pub const MAX_ASSIGNMENTS: usize = 64;
/// Longest entity or material name accepted by a selector.
pub const MAX_NAME: usize = 128;

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}

/// A cinematic shading profile. Each one is an approximation drawn by `shaders.wgsl`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialProfile {
    /// Soft wrapped diffuse with a warm scatter band and restrained, broad highlights.
    Skin,
    /// Directional strand sheen (two shifted lobes along the strand direction).
    Hair,
    /// Lambert diffuse plus a soft grazing fiber sheen, no sharp highlight.
    Cloth,
    /// Metallic GGX with specular colored by the base color.
    Metal,
    /// Tinted see-through surface with Fresnel reflection, blended over what is behind it.
    Glass,
}

impl MaterialProfile {
    pub const ALL: [Self; 5] = [
        Self::Skin,
        Self::Hair,
        Self::Cloth,
        Self::Metal,
        Self::Glass,
    ];

    /// `material_flags.w` surface mode in `shaders.wgsl` (6 is the Cinema 42 mirror).
    pub fn surface_mode(self) -> f32 {
        match self {
            Self::Skin => 7.,
            Self::Hair => 8.,
            Self::Cloth => 9.,
            Self::Metal => 10.,
            Self::Glass => 11.,
        }
    }

    /// Default `(strength or opacity, roughness)`.
    pub fn defaults(self) -> (f32, f32) {
        match self {
            Self::Skin => (0.6, 0.55),
            Self::Hair => (0.7, 0.4),
            Self::Cloth => (0.8, 0.85),
            Self::Metal => (1., 0.3),
            Self::Glass => (0.15, 0.05),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Hair => "hair",
            Self::Cloth => "cloth",
            Self::Metal => "metal",
            Self::Glass => "glass",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CinemaMaterials {
    #[serde(skip_serializing_if = "is_default")]
    pub scope: StageScope,
    pub assignments: Vec<MaterialAssignment>,
}

/// One profile on an entity. Without `material` and `material_index` it covers the whole
/// entity (intended for static props); with one of them it covers only the primitives of
/// that glTF material of a skinned GLB actor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialAssignment {
    pub entity: String,
    /// glTF material name (exact match).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// glTF material index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material_index: Option<u32>,
    pub profile: MaterialProfile,
    /// Linear multiplier 0 to 2 of the selected surface color (metal specular color, glass
    /// tint). Without it the original colors are kept exactly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<[f32; 3]>,
    /// 0.05 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    /// Profile intensity 0 to 1 (skin wrap, hair and cloth sheen, metalness); not for glass.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// Glass only: 0.02 to 0.98, how much light the glass scatters instead of transmitting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f32>,
}

/// What an assignment covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selector<'a> {
    Entity,
    Name(&'a str),
    Index(u32),
}

/// An assignment after defaults and overrides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedProfile {
    pub profile: MaterialProfile,
    pub tint: [f32; 3],
    pub roughness: f32,
    /// Strength, or the opacity of glass.
    pub strength: f32,
}

impl ResolvedProfile {
    /// Per-channel fraction of the background seen through glass (`tint * (1 - opacity)`).
    pub fn transmission(&self) -> [f32; 3] {
        self.tint.map(|c| (c * (1. - self.strength)).clamp(0., 1.))
    }
}

impl MaterialAssignment {
    pub fn selector(&self) -> Selector<'_> {
        match (&self.material, self.material_index) {
            (Some(n), _) => Selector::Name(n),
            (None, Some(i)) => Selector::Index(i),
            (None, None) => Selector::Entity,
        }
    }

    pub fn resolve(&self) -> ResolvedProfile {
        let (s, r) = self.profile.defaults();
        let strength = if self.profile == MaterialProfile::Glass {
            self.opacity.unwrap_or(s)
        } else {
            self.strength.unwrap_or(s)
        };
        ResolvedProfile {
            profile: self.profile,
            tint: self.tint.unwrap_or([1.; 3]),
            roughness: self.roughness.unwrap_or(r),
            strength,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let name_ok = |n: &str| !n.trim().is_empty() && n.chars().count() <= MAX_NAME;
        if !name_ok(&self.entity) {
            return Err(format!(
                "Material assignment entity names must be 1 to {MAX_NAME} characters"
            ));
        }
        let who = &self.entity;
        if self.material.is_some() && self.material_index.is_some() {
            return Err(format!(
                "Material assignment of {who}: use material or material_index, not both"
            ));
        }
        if self.material.as_deref().is_some_and(|m| !name_ok(m)) {
            return Err(format!(
                "Material assignment of {who}: material names must be 1 to {MAX_NAME} characters"
            ));
        }
        let in_range = |v: Option<f32>, lo: f32, hi: f32| v.is_none_or(|v| (lo..=hi).contains(&v));
        let tint_ok = self
            .tint
            .is_none_or(|t| t.iter().all(|c| (0.0..=2.).contains(c)));
        if !(tint_ok && in_range(self.roughness, 0.05, 1.) && in_range(self.strength, 0., 1.)) {
            return Err(format!("Invalid material assignment of {who} (tint 0 to 2 per channel, roughness 0.05 to 1, strength 0 to 1)"));
        }
        let glass = self.profile == MaterialProfile::Glass;
        if glass && self.strength.is_some() {
            return Err(format!(
                "Material assignment of {who}: glass uses opacity, not strength"
            ));
        }
        if !glass && self.opacity.is_some() {
            return Err(format!(
                "Material assignment of {who}: opacity is only for the glass profile"
            ));
        }
        if !in_range(self.opacity, 0.02, 0.98) {
            return Err(format!(
                "Material assignment of {who}: glass opacity must be 0.02 to 0.98"
            ));
        }
        Ok(())
    }
}

impl CinemaMaterials {
    /// Whether the profiles apply with this cinematic cursor.
    pub fn active(&self, cursor: Option<f32>) -> bool {
        self.scope == StageScope::Always || cursor.is_some()
    }

    /// Assignments of one entity, in order.
    pub fn for_entity<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a MaterialAssignment> + 'a {
        self.assignments.iter().filter(move |a| a.entity == name)
    }

    pub fn references(&self, name: &str) -> bool {
        self.for_entity(name).next().is_some()
    }

    /// Validates values, selectors and entity names (`exists` tells whether a scene entity
    /// bears a name).
    pub fn validate(&self, exists: &dyn Fn(&str) -> bool) -> Result<(), String> {
        if self.assignments.is_empty() {
            return Err("cinema_materials needs at least one assignment".into());
        }
        if self.assignments.len() > MAX_ASSIGNMENTS {
            return Err(format!(
                "cinema_materials has at most {MAX_ASSIGNMENTS} assignments"
            ));
        }
        for (i, a) in self.assignments.iter().enumerate() {
            a.validate()?;
            if !exists(&a.entity) {
                return Err(format!(
                    "Material assignment entity {} is not in the scene",
                    a.entity
                ));
            }
            for o in self.assignments[..i]
                .iter()
                .filter(|o| o.entity == a.entity)
            {
                let (s, t) = (a.selector(), o.selector());
                if s == t {
                    return Err(format!(
                        "Entity {} has two profiles for the same selector",
                        a.entity
                    ));
                }
                if s == Selector::Entity || t == Selector::Entity {
                    return Err(format!("Entity {} mixes a whole-entity profile with per-material profiles; use one or the other", a.entity));
                }
            }
        }
        Ok(())
    }

    /// Renames every assignment of `old` to `new`. Returns how many were renamed.
    pub fn rename(&mut self, old: &str, new: &str) -> usize {
        let mut n = 0;
        for a in self.assignments.iter_mut().filter(|a| a.entity == old) {
            a.entity = new.to_string();
            n += 1;
        }
        n
    }

    /// Drops the assignments of a deleted entity. Returns how many were removed.
    pub fn remove_entity(&mut self, name: &str) -> usize {
        let before = self.assignments.len();
        self.assignments.retain(|a| a.entity != name);
        before - self.assignments.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneDocument, SceneMode};

    const LOOK: &str = r#"(assignments:[(entity:"Mara",material:"Skin",profile:skin),(entity:"Mara",material_index:2,profile:hair,strength:0.9),(entity:"Lamp",profile:metal,tint:(1,0.8,0.5)),(entity:"Pane",profile:glass,tint:(0.7,0.9,1),opacity:0.1)])"#;

    fn look() -> CinemaMaterials {
        mats(LOOK)
    }

    fn mats(text: &str) -> CinemaMaterials {
        ron::from_str(&format!("#![enable(implicit_some)]\n{text}"))
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn known(n: &str) -> bool {
        ["Mara", "Lamp", "Pane"].contains(&n)
    }

    #[test]
    fn validation_refuses_invalid_ambiguous_and_unknown_assignments() {
        look().validate(&known).unwrap();
        for text in [
            "(assignments:[])",
            r#"(assignments:[(entity:"Ghost",profile:skin)])"#,
            r#"(assignments:[(entity:"",profile:skin)])"#,
            r#"(assignments:[(entity:"Mara",material:"",profile:skin)])"#,
            r#"(assignments:[(entity:"Mara",material:"Skin",material_index:0,profile:skin)])"#,
            r#"(assignments:[(entity:"Mara",material:"Skin",profile:skin),(entity:"Mara",material:"Skin",profile:cloth)])"#,
            r#"(assignments:[(entity:"Mara",material_index:1,profile:skin),(entity:"Mara",material_index:1,profile:hair)])"#,
            r#"(assignments:[(entity:"Mara",profile:skin),(entity:"Mara",material:"Hair",profile:hair)])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,tint:(3,1,1))])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,tint:(-1,1,1))])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,roughness:0)])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,roughness:1.5)])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,strength:2)])"#,
            r#"(assignments:[(entity:"Lamp",profile:metal,opacity:0.5)])"#,
            r#"(assignments:[(entity:"Pane",profile:glass,opacity:1)])"#,
            r#"(assignments:[(entity:"Pane",profile:glass,opacity:0)])"#,
            r#"(assignments:[(entity:"Pane",profile:glass,strength:0.5)])"#,
        ] {
            assert!(mats(text).validate(&known).is_err(), "{text}");
        }
        let many = (0..65)
            .map(|i| format!("(entity:\"Mara\",material_index:{i},profile:cloth)"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(mats(&format!("(assignments:[{many}])"))
            .validate(&known)
            .is_err());
        let mut nan = look();
        nan.assignments[2].tint = Some([f32::NAN, 1., 1.]);
        assert!(nan.validate(&known).is_err());
        for text in [
            r#"(assignments:[(entity:"Mara",profile:velvet)])"#,
            r#"(assignments:[(entity:"Mara",profile:skin,subsurface:1)])"#,
            r#"(assignments:[],shader:"x")"#,
        ] {
            let text = format!("#![enable(implicit_some)]\n{text}");
            assert!(ron::from_str::<CinemaMaterials>(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn resolution_keeps_original_colors_by_default() {
        let l = look();
        let skin = l.assignments[0].resolve();
        assert_eq!(skin.tint, [1.; 3], "no tint keeps vertex colors");
        assert_eq!(
            (skin.strength, skin.roughness),
            MaterialProfile::Skin.defaults()
        );
        assert_eq!(l.assignments[1].resolve().strength, 0.9);
        let glass = l.assignments[3].resolve();
        assert_eq!(glass.strength, 0.1);
        let t = glass.transmission();
        assert!(
            (t[0] - 0.63).abs() < 1e-6 && (t[2] - 0.9).abs() < 1e-6,
            "{t:?}"
        );
        assert_eq!(l.assignments[1].selector(), Selector::Index(2));
        assert_eq!(l.assignments[2].selector(), Selector::Entity);
        let modes: Vec<f32> = MaterialProfile::ALL
            .iter()
            .map(|p| p.surface_mode())
            .collect();
        assert_eq!(modes, [7., 8., 9., 10., 11.], "mode 6 stays the mirror");
    }

    #[test]
    fn rename_and_delete_keep_assignments_consistent() {
        let mut l = look();
        l.rename("Mara", "Lead");
        assert_eq!(l.for_entity("Lead").count(), 2);
        assert!(!l.references("Mara"));
        assert_eq!(l.remove_entity("Lamp"), 1);
        assert!(!l.references("Lamp"));
        assert_eq!(l.assignments.len(), 3);
        let exists = |n: &str| ["Lead", "Pane"].contains(&n);
        l.validate(&exists).unwrap();
    }

    #[test]
    fn materials_round_trip_and_legacy_scenes_omit_them() {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let legacy = ron::to_string(&doc).unwrap();
        assert!(!legacy.contains("cinema_materials"));
        assert_eq!(
            ron::from_str::<SceneDocument>(&legacy)
                .unwrap()
                .cinema_materials,
            None
        );
        let l = look();
        doc.cinema_materials = Some(l.clone());
        let back: SceneDocument = ron::from_str(&ron::to_string(&doc).unwrap()).unwrap();
        assert_eq!(back.cinema_materials.as_ref(), Some(&l));
        let world = crate::LuroWorld::from_scene(&back);
        assert_eq!(world.cinema_materials.as_ref(), Some(&l));
        assert_eq!(world.to_scene_document().cinema_materials, Some(l.clone()));
        assert!(!l.active(None) && l.active(Some(0.)));
        let always = CinemaMaterials {
            scope: StageScope::Always,
            ..l
        };
        assert!(always.active(None));
    }
}
