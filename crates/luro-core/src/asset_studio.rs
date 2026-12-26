//! Reusable asset studio library: project-local manifests for characters, wearables,
//! accessories and environment sets, age/body variants and bone attachments.
//!
//! Manifests live in `<project>/assets/library/<id>.json`. Everything here is plain data
//! and validation. The only file access is [`load_library`] and [`resolve_in_project`],
//! which refuse absolute paths, traversal, symlinks and anything outside the project.

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Manifest schema identifier. Bump when the format changes incompatibly.
pub const SCHEMA: &str = "luro.asset/1";
/// Project-relative folder holding one manifest per asset.
pub const LIBRARY_DIR: &str = "assets/library";
/// Largest manifest accepted, in bytes.
pub const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
/// Largest number of manifests read from one project.
pub const MAX_MANIFESTS: usize = 512;

fn one() -> f32 {
    1.0
}

fn is_one(v: &f32) -> bool {
    *v == 1.0
}

/// What a manifest describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    /// A skinned humanoid or creature that can be directed or played.
    Character,
    /// Something worn on the body (banner, cape, helmet), attached to a bone.
    Wearable,
    /// Something held or carried (lantern, potion), attached to a bone.
    Accessory,
    /// A reusable group of props placed together (camp, shrine).
    EnvironmentSet,
}

/// Age preset of a body variant. It only changes proportions, never the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Age {
    Child,
    Teen,
    #[default]
    Adult,
    Elder,
}

impl Age {
    /// Height factor relative to the authored adult mesh.
    pub fn height(self) -> f32 {
        match self {
            Age::Child => 0.62,
            Age::Teen => 0.88,
            Age::Adult => 1.0,
            Age::Elder => 0.96,
        }
    }
}

/// Named body variant of a character: an age preset plus height and build factors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyVariant {
    pub id: String,
    #[serde(default)]
    pub age: Age,
    /// Extra height factor (0.5 to 1.5) on top of the age preset.
    #[serde(default = "one")]
    pub height: f32,
    /// Horizontal build factor (0.6 to 1.6): shoulders, waist and depth.
    #[serde(default = "one")]
    pub build: f32,
}

/// Where a wearable or accessory sits on a skeleton.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachPoint {
    /// Exact bone name, for example `Hand.R`, `Head` or `Hips`.
    pub bone: String,
    /// Offset in the bone frame, in metres of the authored rig.
    #[serde(default)]
    pub offset: [f32; 3],
    /// Rotation in the bone frame in degrees, as `[yaw (Y), pitch (X), roll (Z)]`.
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
    #[serde(default = "one")]
    pub scale: f32,
}

/// One prop of an environment set, relative to the set origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetPiece {
    /// `builtin://<id>` or a project model under `assets/models/`.
    pub mesh: String,
    /// Suffix of the spawned entity name; defaults to the piece index.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub yaw: f32,
    #[serde(default = "one")]
    pub scale: f32,
    #[serde(default)]
    pub color: Option<[f32; 4]>,
}

/// A project-local, reusable asset description.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetManifest {
    pub schema: String,
    /// Lowercase id; must match the file name without `.json`.
    pub id: String,
    pub kind: AssetKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Mesh for characters, wearables and accessories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 4]>,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub scale: f32,
    /// Required for wearables and accessories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach: Option<AttachPoint>,
    /// Optional age/body variants of a character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<BodyVariant>,
    /// Props of an environment set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<SetPiece>,
}

/// A scene entity that follows a bone of a skinned actor every rendered frame.
///
/// Stored in `SceneDocument::attachments`, omitted when empty. Game play, editor playback,
/// storyboards and exports evaluate it from the actor's current body pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneAttachment {
    /// Name of the attached entity (unique in the scene).
    pub entity: String,
    /// Name of the skinned actor entity that carries it.
    pub actor: String,
    pub bone: String,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default)]
    pub rotation_degrees: [f32; 3],
    #[serde(default = "one")]
    pub scale: f32,
}

impl BodyVariant {
    /// Non-uniform scale applied to the character entity.
    pub fn scale(&self) -> Vec3 {
        let h = self.age.height() * self.height;
        Vec3::new(h * self.build, h, h * self.build)
    }

    fn validate(&self) -> Result<(), String> {
        check_id(&self.id)?;
        if !(0.5..=1.5).contains(&self.height) || !(0.6..=1.6).contains(&self.build) {
            return Err(format!(
                "Variant {}: height 0.5-1.5 and build 0.6-1.6",
                self.id
            ));
        }
        Ok(())
    }
}

fn finite(v: [f32; 3], limit: f32) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() <= limit)
}

fn check_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(format!("Invalid id {id:?}: use 1-64 of a-z, 0-9, _ and -"));
    }
    Ok(())
}

fn rotation(degrees: [f32; 3]) -> Quat {
    let [yaw, pitch, roll] = degrees.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

fn check_attach(offset: [f32; 3], rot: [f32; 3], scale: f32, bone: &str) -> Result<(), String> {
    if bone.is_empty() || bone.len() > 64 || bone.chars().any(char::is_control) {
        return Err("Expected a bone name of 1-64 characters".into());
    }
    if !finite(offset, 5.0) || !finite(rot, 720.0) || !(0.01..=10.0).contains(&scale) {
        return Err("Attachment offset within 5 m, finite rotation and scale 0.01-10".into());
    }
    Ok(())
}

impl BoneAttachment {
    /// Transform of the attached entity in the bone frame.
    pub fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            Vec3::splat(self.scale),
            rotation(self.rotation_degrees),
            Vec3::from_array(self.offset),
        )
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.entity.is_empty() || self.actor.is_empty() || self.entity == self.actor {
            return Err("An attachment needs an entity and a different actor".into());
        }
        check_attach(self.offset, self.rotation_degrees, self.scale, &self.bone)
    }
}

impl AssetManifest {
    /// Check the manifest. `stem` is the file name without extension, when read from disk.
    pub fn validate(&self, stem: Option<&str>) -> Result<(), String> {
        let fail = |m: &str| Err(format!("{}: {m}", self.id));
        if self.schema != SCHEMA {
            return Err(format!("Expected schema {SCHEMA}"));
        }
        check_id(&self.id)?;
        if stem.is_some_and(|s| s != self.id) {
            return fail("id must match the file name");
        }
        if self.name.trim().is_empty() || self.name.chars().count() > 80 {
            return fail("name must have 1-80 characters");
        }
        if self.tags.len() > 16 || self.tags.iter().any(|t| t.is_empty() || t.len() > 32) {
            return fail("up to 16 tags of 1-32 bytes");
        }
        if !(0.01..=100.0).contains(&self.scale) {
            return fail("scale 0.01-100");
        }
        let color_ok =
            |c: &Option<[f32; 4]>| c.is_none_or(|c| c.iter().all(|v| (0.0..=1.0).contains(v)));
        if !color_ok(&self.color) || self.pieces.iter().any(|p| !color_ok(&p.color)) {
            return fail("colors are RGBA 0-1");
        }
        let set = self.kind == AssetKind::EnvironmentSet;
        if set == self.mesh.is_some() {
            return fail("environment sets use pieces; other kinds need one mesh");
        }
        if let Some(mesh) = &self.mesh {
            check_mesh(mesh)?;
        }
        let worn = matches!(self.kind, AssetKind::Wearable | AssetKind::Accessory);
        match (&self.attach, worn) {
            (Some(a), true) => check_attach(a.offset, a.rotation_degrees, a.scale, &a.bone)?,
            (None, false) => {}
            _ => return fail("wearables and accessories, and only they, need attach"),
        }
        if self.kind != AssetKind::Character && !self.variants.is_empty() {
            return fail("only characters have variants");
        }
        if self.variants.len() > 16 {
            return fail("up to 16 variants");
        }
        let mut seen = std::collections::HashSet::new();
        for v in &self.variants {
            v.validate()?;
            if !seen.insert(&v.id) {
                return fail("duplicate variant id");
            }
        }
        if set != !self.pieces.is_empty() || self.pieces.len() > 256 {
            return fail("environment sets need 1-256 pieces; other kinds none");
        }
        let mut names = std::collections::HashSet::new();
        for (i, p) in self.pieces.iter().enumerate() {
            check_mesh(&p.mesh)?;
            let name = p.name.clone().unwrap_or_else(|| i.to_string());
            if p.name.as_deref().is_some_and(|n| check_id(n).is_err()) || !names.insert(name) {
                return fail("piece names must be unique ids");
            }
            if !finite(p.position, 1000.0)
                || !p.yaw.is_finite()
                || !(0.01..=100.0).contains(&p.scale)
            {
                return fail("piece position within 1 km, finite yaw and scale 0.01-100");
            }
        }
        Ok(())
    }

    /// Every mesh reference of the manifest, in declaration order.
    pub fn meshes(&self) -> Vec<&str> {
        self.mesh
            .iter()
            .map(String::as_str)
            .chain(self.pieces.iter().map(|p| p.mesh.as_str()))
            .collect()
    }

    pub fn variant(&self, id: Option<&str>) -> Result<Option<&BodyVariant>, String> {
        match id {
            None => Ok(None),
            Some(id) => self
                .variants
                .iter()
                .find(|v| v.id == id)
                .map(Some)
                .ok_or_else(|| format!("{} has no variant {id}", self.id)),
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let kind = format!("{:?}", self.kind);
        let mut text = format!("{} {} {}", self.id, self.name, kind).to_lowercase();
        for word in self.tags.iter().chain(self.variants.iter().map(|v| &v.id)) {
            text.push(' ');
            text.push_str(&word.to_lowercase());
        }
        query
            .to_lowercase()
            .split_whitespace()
            .all(|w| text.contains(w))
    }
}

/// Check a portable project-relative path without touching the file system.
pub fn check_relative(path: &str, prefix: &str, extensions: &[&str]) -> Result<(), String> {
    let bad = |why: &str| Err(format!("Invalid project path {path:?}: {why}"));
    if path.is_empty() || path.len() > 260 {
        return bad("expected 1-260 bytes");
    }
    if path.contains(['\\', ':', '\0']) || path.chars().any(char::is_control) {
        return bad("use forward slashes without drive letters or control characters");
    }
    if path
        .split('/')
        .any(|c| c.is_empty() || c == "." || c == "..")
    {
        return bad("use a relative path without empty, . or .. components");
    }
    if !path.starts_with(prefix) {
        return bad(&format!("expected a path under {prefix}"));
    }
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    if !ext.is_some_and(|e| extensions.contains(&e.as_str())) {
        return bad(&format!("expected one of {extensions:?}"));
    }
    Ok(())
}

/// Check a mesh reference: `builtin://<id>` or a project model under `assets/models/`.
pub fn check_mesh(uri: &str) -> Result<(), String> {
    match uri.strip_prefix("builtin://") {
        Some(id) => check_id(id),
        None => check_relative(uri, "assets/models/", &["glb"]),
    }
}

/// Resolve an already checked relative path inside `root`, refusing symlinks and escapes.
pub fn resolve_in_project(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if relative
        .split('/')
        .any(|c| c.is_empty() || c == "." || c == "..")
        || relative.contains(['\\', ':'])
    {
        return Err(format!("Invalid project path {relative:?}"));
    }
    let base = root
        .canonicalize()
        .map_err(|e| format!("Project folder: {e}"))?;
    let mut path = base.clone();
    for part in relative.split('/') {
        path.push(part);
        let meta = std::fs::symlink_metadata(&path).map_err(|_| format!("Missing {relative}"))?;
        if meta.file_type().is_symlink() {
            return Err(format!("Symlinks are not allowed: {relative}"));
        }
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("{relative}: {e}"))?;
    if !real.starts_with(&base) {
        return Err(format!("{relative} is outside the project"));
    }
    Ok(real)
}

/// Manifests read from a project, plus `(relative path, reason)` for each rejected file.
pub type Library = (Vec<AssetManifest>, Vec<(String, String)>);

/// Read and validate every `*.json` manifest of a project with `parse` (JSON in the MCP
/// server). Invalid files are reported, not fatal. Symlinked files are refused.
pub fn load_library(
    root: &Path,
    parse: impl Fn(&str) -> Result<AssetManifest, String>,
) -> Result<Library, String> {
    let dir = match resolve_in_project(root, LIBRARY_DIR) {
        Ok(dir) if dir.is_dir() => dir,
        Ok(_) => return Err(format!("{LIBRARY_DIR} is not a folder")),
        Err(_) => return Ok((Vec::new(), Vec::new())),
    };
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_suffix(".json")
                .map(|stem| (name.clone(), stem.to_string()))
        })
        .collect();
    files.sort();
    if files.len() > MAX_MANIFESTS {
        return Err(format!(
            "More than {MAX_MANIFESTS} manifests in {LIBRARY_DIR}"
        ));
    }
    let (mut assets, mut errors) = (Vec::<AssetManifest>::new(), Vec::new());
    for (name, stem) in files {
        let rel = format!("{LIBRARY_DIR}/{name}");
        let read = || -> Result<AssetManifest, String> {
            let path = resolve_in_project(root, &rel)?;
            let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
            if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
                return Err(format!("Expected a file up to {MAX_MANIFEST_BYTES} bytes"));
            }
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let manifest = parse(&text)?;
            manifest.validate(Some(&stem))?;
            Ok(manifest)
        };
        match read() {
            Ok(m) if assets.iter().any(|a| a.id == m.id) => {
                errors.push((rel, "duplicate id".into()))
            }
            Ok(m) => assets.push(m),
            Err(e) => errors.push((rel, e)),
        }
    }
    Ok((assets, errors))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("luro_assets_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(LIBRARY_DIR)).unwrap();
        std::fs::create_dir_all(dir.join("assets/models")).unwrap();
        dir
    }

    fn ron_parse(text: &str) -> Result<AssetManifest, String> {
        ron::from_str(text).map_err(|e| e.to_string())
    }

    fn manifest(id: &str, kind: AssetKind, mesh: Option<&str>) -> AssetManifest {
        AssetManifest {
            schema: SCHEMA.into(),
            id: id.into(),
            kind,
            name: id.to_uppercase(),
            tags: vec![],
            mesh: mesh.map(Into::into),
            color: None,
            scale: 1.0,
            attach: None,
            variants: vec![],
            pieces: vec![],
        }
    }

    fn piece(mesh: &str, position: [f32; 3], yaw: f32) -> SetPiece {
        SetPiece {
            mesh: mesh.into(),
            name: None,
            position,
            yaw,
            scale: 1.0,
            color: None,
        }
    }

    fn character() -> AssetManifest {
        let mut c = manifest("mara_family", AssetKind::Character, Some("builtin://mara"));
        c.name = "Mara".into();
        c.variants = vec![
            BodyVariant {
                id: "child".into(),
                age: Age::Child,
                height: 1.0,
                build: 1.0,
            },
            BodyVariant {
                id: "elder".into(),
                age: Age::Elder,
                height: 1.0,
                build: 1.1,
            },
        ];
        c
    }

    #[test]
    fn relative_paths_reject_traversal_absolute_and_foreign_separators() {
        let exts = ["glb", "gltf"];
        assert!(check_relative("assets/models/props/lamp.glb", "assets/models/", &exts).is_ok());
        for bad in [
            "",
            "../lamp.glb",
            "assets/models/../../lamp.glb",
            "assets/models/./lamp.glb",
            "assets/models//lamp.glb",
            "/assets/models/lamp.glb",
            "C:/assets/models/lamp.glb",
            "assets\\models\\lamp.glb",
            "assets/models/lamp.exe",
            "assets/other/lamp.glb",
            "assets/models/lamp\0.glb",
        ] {
            assert!(
                check_relative(bad, "assets/models/", &exts).is_err(),
                "{bad:?}"
            );
        }
        assert!(check_mesh("builtin://mara").is_ok());
        assert!(check_mesh("builtin://../mara").is_err());
        assert!(check_mesh("file:///etc/passwd").is_err());
    }

    #[test]
    fn manifests_validate_kind_specific_fields() {
        let c = character();
        assert!(c.validate(Some("mara_family")).is_ok());
        assert!(
            c.validate(Some("other")).is_err(),
            "id must match file name"
        );
        let mut bad = c.clone();
        bad.schema = "luro.asset/0".into();
        assert!(bad.validate(None).is_err());
        let mut bad = c.clone();
        bad.variants[1].id = "child".into();
        assert!(bad.validate(None).is_err(), "duplicate variant");
        let mut bad = c.clone();
        bad.variants[0].height = 3.0;
        assert!(bad.validate(None).is_err());
        let mut wear = manifest(
            "lantern_hand",
            AssetKind::Accessory,
            Some("builtin://lantern"),
        );
        wear.attach = Some(AttachPoint {
            bone: "Hand.R".into(),
            offset: [0.0, -0.1, 0.0],
            rotation_degrees: [0.0; 3],
            scale: 0.4,
        });
        assert!(wear.validate(None).is_ok());
        let mut bad = wear.clone();
        bad.attach = None;
        assert!(bad.validate(None).is_err(), "accessories need a bone");
        let mut bad = wear.clone();
        bad.mesh = Some("assets/models/../secret.glb".into());
        assert!(bad.validate(None).is_err());
        let mut set = manifest("camp", AssetKind::EnvironmentSet, None);
        set.pieces = vec![
            piece("builtin://campfire", [0.0; 3], 0.0),
            piece("builtin://tent", [3.0, 0.0, -1.0], 30.0),
        ];
        assert!(set.validate(None).is_ok());
        assert_eq!(set.meshes(), vec!["builtin://campfire", "builtin://tent"]);
        let mut bad = set.clone();
        bad.pieces.clear();
        assert!(bad.validate(None).is_err());
        let mut bad = set;
        bad.mesh = Some("builtin://tent".into());
        assert!(
            bad.validate(None).is_err(),
            "sets place pieces, not one mesh"
        );
        assert!(ron_parse(r#"(schema:"luro.asset/1",id:"x",kind:character,name:"X",mesh:Some("builtin://mara"),extra:1)"#).is_err());
        assert!(ron_parse(
            r#"(schema:"luro.asset/1",id:"x",kind:character,name:"X",mesh:Some("builtin://mara"))"#
        )
        .is_ok());
    }

    #[test]
    fn variants_scale_proportions_and_lookup() {
        let c = character();
        let child = c.variant(Some("child")).unwrap().unwrap().scale();
        let elder = c.variant(Some("elder")).unwrap().unwrap().scale();
        assert!((child.y - 0.62).abs() < 1e-6 && child.x == child.y);
        assert!(elder.x > elder.y, "build widens horizontally");
        assert!(c.variant(None).unwrap().is_none());
        assert!(c.variant(Some("giant")).is_err());
        assert!(c.matches("MARA child") || c.matches("mara"));
        assert!(!c.matches("robot"));
    }

    #[test]
    fn bone_attachment_local_transform() {
        let a = BoneAttachment {
            entity: "Mara.lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset: [0.0, -0.1, 0.0],
            rotation_degrees: [90.0, 0.0, 0.0],
            scale: 0.5,
        };
        assert!(a.validate().is_ok());
        let p = a.local().transform_point3(Vec3::X);
        assert!((p - Vec3::new(0.0, -0.1, -0.5)).length() < 1e-5, "{p}");
        let mut bad = a.clone();
        bad.scale = 0.0;
        assert!(bad.validate().is_err());
        bad = a;
        bad.actor = bad.entity.clone();
        assert!(bad.validate().is_err(), "cannot attach to itself");
    }

    #[test]
    fn attachments_are_optional_in_scenes_and_survive_world_roundtrip() {
        let mut doc = crate::SceneDocument::new("S", crate::SceneMode::D3);
        let plain = ron::to_string(&doc).unwrap();
        assert!(
            !plain.contains("attachments"),
            "default scenes serialize unchanged"
        );
        doc.attachments.push(BoneAttachment {
            entity: "Mara.lantern".into(),
            actor: "Mara".into(),
            bone: "Hand.R".into(),
            offset: [0.0; 3],
            rotation_degrees: [0.0; 3],
            scale: 1.0,
        });
        let text = ron::to_string(&doc).unwrap();
        let back: crate::SceneDocument = ron::from_str(&text).unwrap();
        assert_eq!(back.attachments, doc.attachments);
        let again = crate::LuroWorld::from_scene(&back).to_scene_document();
        assert_eq!(again.attachments, doc.attachments);
        let old: crate::SceneDocument = ron::from_str(&plain).unwrap();
        assert!(old.attachments.is_empty());
    }

    #[test]
    fn library_loads_sorted_reports_invalid_and_refuses_escapes() {
        let root = temp_project();
        let lib = root.join(LIBRARY_DIR);
        std::fs::write(
            lib.join("mara_family.json"),
            ron::to_string(&character()).unwrap(),
        )
        .unwrap();
        let mut camp = manifest("camp", AssetKind::EnvironmentSet, None);
        camp.pieces = vec![piece("builtin://tent", [0.0; 3], 0.0)];
        std::fs::write(lib.join("camp.json"), ron::to_string(&camp).unwrap()).unwrap();
        let mut dup = camp.clone();
        dup.id = "camp_copy".into();
        std::fs::write(lib.join("camp_copy.json"), ron::to_string(&dup).unwrap()).unwrap();
        std::fs::write(lib.join("broken.json"), "{").unwrap();
        std::fs::write(lib.join("notes.txt"), "ignored").unwrap();
        let (assets, errors) = load_library(&root, ron_parse).unwrap();
        assert_eq!(
            assets.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["camp", "camp_copy", "mara_family"]
        );
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, "assets/library/broken.json");

        std::fs::write(root.join("assets/models/lamp.glb"), b"glTF").unwrap();
        assert!(resolve_in_project(&root, "assets/models/lamp.glb").is_ok());
        assert!(resolve_in_project(&root, "assets/models/missing.glb").is_err());
        assert!(resolve_in_project(&root, "assets/models/../../lamp.glb").is_err());
        #[cfg(unix)]
        {
            let outside =
                std::env::temp_dir().join(format!("luro_outside_{}.glb", uuid::Uuid::new_v4()));
            std::fs::write(&outside, b"x").unwrap();
            std::os::unix::fs::symlink(&outside, root.join("assets/models/link.glb")).unwrap();
            assert!(resolve_in_project(&root, "assets/models/link.glb").is_err());
            std::os::unix::fs::symlink(&outside, lib.join("link.json")).unwrap();
            let (_, errors) = load_library(&root, ron_parse).unwrap();
            assert!(errors.iter().any(|(p, _)| p.ends_with("link.json")));
            std::fs::remove_file(outside).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
