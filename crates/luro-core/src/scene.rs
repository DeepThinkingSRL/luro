use crate::transform::Transform3D;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum SceneError {
    #[error("I/O error accessing scene file: {0}")]
    Io(#[from] std::io::Error),
    #[error("Failed to parse .lscene file: {0}")]
    RonDe(#[from] ron::error::SpannedError),
    #[error("Failed to serialize .lscene file: {0}")]
    RonSer(#[from] ron::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SceneMode {
    D2,
    #[default]
    D3,
}

fn default_sheet_dim() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpriteComponent {
    pub texture_path: String,
    pub color: [f32; 4],
    pub sorting_layer: i32,
    pub flip_x: bool,
    pub flip_y: bool,
    #[serde(default = "default_sheet_dim")]
    pub sheet_cols: u32,
    #[serde(default = "default_sheet_dim")]
    pub sheet_rows: u32,
    #[serde(default)]
    pub frame_index: u32,
    #[serde(default)]
    pub anim_fps: f32,
}

impl Default for SpriteComponent {
    fn default() -> Self {
        Self {
            texture_path: String::new(),
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: 0,
            flip_x: false,
            flip_y: false,
            sheet_cols: 1,
            sheet_rows: 1,
            frame_index: 0,
            anim_fps: 0.0,
        }
    }
}

impl SpriteComponent {
    /// Returns `[u0, v0, u1, v1]` UV sub-rectangle for the active animated sprite-sheet frame.
    pub fn uv_rect(&self, elapsed: f32) -> [f32; 4] {
        let cols = self.sheet_cols.max(1);
        let rows = self.sheet_rows.max(1);
        let total = cols * rows;
        let frame = if self.anim_fps > 0.01 && total > 1 {
            ((elapsed * self.anim_fps).floor() as u32 + self.frame_index) % total
        } else {
            self.frame_index % total
        };
        let c = frame % cols;
        let r = frame / cols;
        let du = 1.0 / cols as f32;
        let dv = 1.0 / rows as f32;
        [c as f32 * du, r as f32 * dv, (c + 1) as f32 * du, (r + 1) as f32 * dv]
    }
}

fn default_white_color() -> [f32; 4] {
    [0.82, 0.84, 0.88, 1.0]
}

fn default_roughness() -> f32 {
    0.45
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshComponent {
    /// Either a primitive (`"builtin://cube"`, `"builtin://plane"`, `"builtin://sphere"`,
    /// `"builtin://capsule"`, `"builtin://pyramid"`, `"procedural://terrain"`)
    /// or a glTF/GLB asset path (`"assets/models/hero.glb"`).
    pub mesh_uri: String,
    pub material_uri: Option<String>,
    #[serde(default = "default_white_color")]
    pub base_color: [f32; 4],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    pub cast_shadows: bool,
}

impl MeshComponent {
    pub fn primitive(uri: impl Into<String>, base_color: [f32; 4]) -> Self {
        Self {
            mesh_uri: uri.into(),
            material_uri: None,
            base_color,
            metallic: 0.1,
            roughness: 0.45,
            cast_shadows: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum CameraProjection {
    Orthographic { vertical_size: f32 },
    Perspective { fov_degrees: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraComponent {
    pub active: bool,
    pub projection: CameraProjection,
    pub near: f32,
    pub far: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightComponent {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub shadows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RigidBodyKind {
    Static,
    Dynamic,
    Kinematic,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ColliderShape {
    Box { half_extents: [f32; 3] },
    Sphere { radius: f32 },
    Capsule { half_height: f32, radius: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScriptAttachment {
    /// Vault or stdlib asset ID (e.g. `luro.movement.tps_3d`) or local `.luau` path.
    pub script_uri: String,
    /// Inspector-editable parameter overrides serialized as key-value pairs.
    pub params: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ParticlePreset {
    #[default]
    Fire,
    Magic,
    Sparks,
    Smoke,
    Rain,
}

impl ParticlePreset {
    pub fn label(&self) -> &'static str {
        match self {
            ParticlePreset::Fire => "Fuego",
            ParticlePreset::Magic => "Magia",
            ParticlePreset::Sparks => "Chispas",
            ParticlePreset::Smoke => "Humo",
            ParticlePreset::Rain => "Lluvia",
        }
    }
}

/// Per-entity configurable 3D GPU particle emitter serialized inside `.lscene` and `.lprefab`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParticleEmitterComponent {
    pub enabled: bool,
    pub preset: ParticlePreset,
    pub count: u32,
    pub color: [f32; 4],
    pub size: f32,
    pub spread: f32,
    pub speed: f32,
    pub rise_height: f32,
}

impl Default for ParticleEmitterComponent {
    fn default() -> Self {
        Self::fire()
    }
}

impl ParticleEmitterComponent {
    pub fn fire() -> Self {
        Self {
            enabled: true,
            preset: ParticlePreset::Fire,
            count: 20,
            color: [1.0, 0.52, 0.14, 0.95],
            size: 0.18,
            spread: 0.48,
            speed: 1.8,
            rise_height: 2.2,
        }
    }

    pub fn magic() -> Self {
        Self {
            enabled: true,
            preset: ParticlePreset::Magic,
            count: 18,
            color: [0.35, 0.85, 1.0, 0.95],
            size: 0.15,
            spread: 1.15,
            speed: 1.35,
            rise_height: 2.6,
        }
    }

    pub fn sparks() -> Self {
        Self {
            enabled: true,
            preset: ParticlePreset::Sparks,
            count: 22,
            color: [1.0, 0.88, 0.30, 1.0],
            size: 0.10,
            spread: 1.4,
            speed: 2.4,
            rise_height: 1.8,
        }
    }

    pub fn smoke() -> Self {
        Self {
            enabled: true,
            preset: ParticlePreset::Smoke,
            count: 14,
            color: [0.62, 0.65, 0.72, 0.55],
            size: 0.34,
            spread: 0.75,
            speed: 0.75,
            rise_height: 3.4,
        }
    }

    pub fn rain() -> Self {
        Self {
            enabled: true,
            preset: ParticlePreset::Rain,
            count: 36,
            color: [0.65, 0.82, 1.0, 0.72],
            size: 0.08,
            spread: 8.0,
            speed: 4.5,
            rise_height: 7.0,
        }
    }
}

/// Declarative, human-readable entity representation stored inside `.lscene` and `.lprefab`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EntityBlueprint {
    pub uuid: Uuid,
    pub name: String,
    pub tag: Option<String>,
    pub parent: Option<Uuid>,
    pub transform: Transform3D,
    pub sprite: Option<SpriteComponent>,
    pub mesh: Option<MeshComponent>,
    pub camera: Option<CameraComponent>,
    pub light: Option<LightComponent>,
    pub rigid_body: Option<RigidBodyKind>,
    pub collider: Option<ColliderShape>,
    pub scripts: Vec<ScriptAttachment>,
    #[serde(default)]
    pub prefab_source: Option<String>,
    #[serde(default)]
    pub particle_emitter: Option<ParticleEmitterComponent>,
}

impl EntityBlueprint {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            uuid: Uuid::new_v4(),
            name: name.into(),
            tag: None,
            parent: None,
            transform: Transform3D::default(),
            sprite: None,
            mesh: None,
            camera: None,
            light: None,
            rigid_body: None,
            collider: None,
            scripts: Vec::new(),
            prefab_source: None,
            particle_emitter: None,
        }
    }
}

// ============================================================================
// Prefabs (`.lprefab`, RON) with Instantiation & Per-Entity Overrides
// ============================================================================

/// Per-instance overrides applied when spawning a `.lprefab` into a scene/world.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrefabOverride {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub position: Option<glam::Vec3>,
    #[serde(default)]
    pub rotation: Option<glam::Quat>,
    #[serde(default)]
    pub scale: Option<glam::Vec3>,
    #[serde(default)]
    pub base_color: Option<[f32; 4]>,
    #[serde(default)]
    pub script_params: BTreeMap<String, String>,
}

/// Reusable entity template serialized as `.lprefab` (Git-friendly RON), supporting nested children.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrefabDocument {
    pub name: String,
    #[serde(default = "default_prefab_version")]
    pub version: String,
    pub root: EntityBlueprint,
    #[serde(default)]
    pub children: Vec<EntityBlueprint>,
}

fn default_prefab_version() -> String {
    "1.0".into()
}

impl PrefabDocument {
    pub fn from_entity(name: impl Into<String>, mut root: EntityBlueprint) -> Self {
        root.parent = None;
        Self {
            name: name.into(),
            version: default_prefab_version(),
            root,
            children: Vec::new(),
        }
    }

    /// Instantiates this prefab into fresh `EntityBlueprint`s with newly minted UUIDs,
    /// remapped parent-child hierarchy, `prefab_source` tag, and applied overrides on the root.
    pub fn instantiate(
        &self,
        source_uri: Option<&str>,
        overrides: &PrefabOverride,
    ) -> Vec<EntityBlueprint> {
        let mut id_map = std::collections::HashMap::new();
        let new_root_id = Uuid::new_v4();
        id_map.insert(self.root.uuid, new_root_id);
        for child in &self.children {
            id_map.insert(child.uuid, Uuid::new_v4());
        }

        let mut root = self.root.clone();
        root.uuid = new_root_id;
        root.parent = None;
        root.prefab_source = source_uri
            .map(ToString::to_string)
            .or_else(|| Some(format!("prefabs/{}.lprefab", self.name)));

        if let Some(n) = &overrides.name {
            root.name = n.clone();
        }
        if let Some(t) = &overrides.tag {
            root.tag = Some(t.clone());
        }
        if let Some(p) = overrides.position {
            root.transform.position = p;
        }
        if let Some(r) = overrides.rotation {
            root.transform.rotation = r;
        }
        if let Some(s) = overrides.scale {
            root.transform.scale = s;
        }
        if let Some(col) = overrides.base_color {
            if let Some(mesh) = &mut root.mesh {
                mesh.base_color = col;
            }
            if let Some(sprite) = &mut root.sprite {
                sprite.color = col;
            }
        }
        if !overrides.script_params.is_empty() {
            for s in &mut root.scripts {
                for (k, v) in &overrides.script_params {
                    s.params.insert(k.clone(), v.clone());
                }
            }
        }

        let mut out = Vec::with_capacity(1 + self.children.len());
        out.push(root);

        for child in &self.children {
            let mut c = child.clone();
            c.uuid = *id_map.get(&child.uuid).unwrap_or(&Uuid::new_v4());
            c.parent = child
                .parent
                .and_then(|old_p| id_map.get(&old_p).copied())
                .or(Some(new_root_id));
            c.prefab_source = source_uri
                .map(ToString::to_string)
                .or_else(|| Some(format!("prefabs/{}.lprefab", self.name)));
            out.push(c);
        }

        out
    }

    pub fn to_ron_pretty(&self) -> Result<String, SceneError> {
        Ok(ron::ser::to_string_pretty(
            self,
            ron::ser::PrettyConfig::default(),
        )?)
    }

    pub fn from_ron_str(input: &str) -> Result<Self, SceneError> {
        Ok(ron::from_str(input)?)
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let data = self.to_ron_pretty()?;
        std::fs::write(path, data)?;
        Ok(())
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let data = std::fs::read_to_string(path)?;
        Self::from_ron_str(&data)
    }
}

// ============================================================================
// Reusable PBR Materials (`.lmat`, Git-friendly RON)
// ============================================================================

/// Standalone reusable GGX PBR material asset saved as `.lmat` (RON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialDocument {
    pub name: String,
    #[serde(default = "default_material_version")]
    pub version: String,
    #[serde(default)]
    pub albedo_texture: Option<String>,
    #[serde(default = "default_base_color")]
    pub base_color: [f32; 4],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive_color: [f32; 3],
    #[serde(default)]
    pub emissive_strength: f32,
    #[serde(default = "default_true")]
    pub cast_shadows: bool,
}

fn default_material_version() -> String {
    "1.0".into()
}

fn default_base_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_true() -> bool {
    true
}

impl MaterialDocument {
    pub fn from_mesh_component(name: impl Into<String>, mesh: &MeshComponent) -> Self {
        Self {
            name: name.into(),
            version: default_material_version(),
            albedo_texture: None,
            base_color: mesh.base_color,
            metallic: mesh.metallic,
            roughness: mesh.roughness,
            emissive_color: [0.0, 0.0, 0.0],
            emissive_strength: 0.0,
            cast_shadows: mesh.cast_shadows,
        }
    }

    pub fn apply_to_mesh(&self, mesh: &mut MeshComponent, material_uri: Option<String>) {
        mesh.material_uri = material_uri;
        mesh.base_color = self.base_color;
        mesh.metallic = self.metallic.clamp(0.0, 1.0);
        mesh.roughness = self.roughness.clamp(0.04, 1.0);
        mesh.cast_shadows = self.cast_shadows;
    }

    pub fn to_ron_pretty(&self) -> Result<String, SceneError> {
        Ok(ron::ser::to_string_pretty(
            self,
            ron::ser::PrettyConfig::default(),
        )?)
    }

    pub fn from_ron_str(input: &str) -> Result<Self, SceneError> {
        Ok(ron::from_str(input)?)
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let data = self.to_ron_pretty()?;
        std::fs::write(path, data)?;
        Ok(())
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let data = std::fs::read_to_string(path)?;
        Self::from_ron_str(&data)
    }
}

// ============================================================================
// UI Canvas Schema (WYSIWYG HUD, Menus & Mobile Touch Controls)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UiAnchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    Stretch,
}

impl UiAnchor {
    pub fn all() -> &'static [UiAnchor] {
        &[
            UiAnchor::TopLeft,
            UiAnchor::TopCenter,
            UiAnchor::TopRight,
            UiAnchor::CenterLeft,
            UiAnchor::Center,
            UiAnchor::CenterRight,
            UiAnchor::BottomLeft,
            UiAnchor::BottomCenter,
            UiAnchor::BottomRight,
            UiAnchor::Stretch,
        ]
    }

    pub fn normalized_pivot(&self) -> (f32, f32) {
        match self {
            UiAnchor::TopLeft => (0.0, 0.0),
            UiAnchor::TopCenter => (0.5, 0.0),
            UiAnchor::TopRight => (1.0, 0.0),
            UiAnchor::CenterLeft => (0.0, 0.5),
            UiAnchor::Center => (0.5, 0.5),
            UiAnchor::CenterRight => (1.0, 0.5),
            UiAnchor::BottomLeft => (0.0, 1.0),
            UiAnchor::BottomCenter => (0.5, 1.0),
            UiAnchor::BottomRight => (1.0, 1.0),
            UiAnchor::Stretch => (0.0, 0.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiWidgetKind {
    Panel,
    Label {
        text: String,
        font_size: f32,
    },
    Button {
        label: String,
        action: String,
    },
    ProgressBar {
        label: String,
        value: f32,
        max_value: f32,
        fill_color: [f32; 4],
    },
    TouchJoystick {
        radius: f32,
        action_axis: String,
    },
    TouchButton {
        label: String,
        action: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiWidget {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_visible")]
    pub visible: bool,
    #[serde(default)]
    pub anchor: UiAnchor,
    /// Offset in reference canvas pixels relative to the chosen `UiAnchor`.
    pub offset: [f32; 2],
    /// Width and height in reference canvas pixels.
    pub size: [f32; 2],
    pub bg_color: [f32; 4],
    pub text_color: [f32; 4],
    pub kind: UiWidgetKind,
}

fn default_visible() -> bool {
    true
}

impl UiWidget {
    pub fn new(name: impl Into<String>, anchor: UiAnchor, offset: [f32; 2], size: [f32; 2], kind: UiWidgetKind) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            visible: true,
            anchor,
            offset,
            size,
            bg_color: [0.09, 0.11, 0.16, 0.82],
            text_color: [0.95, 0.97, 1.0, 1.0],
            kind,
        }
    }

    /// Computes `[x, y, width, height]` in target viewport pixel coordinates using uniform scaling
    /// from `reference_resolution` so layouts stay crisp on PC 16:9, Steam Deck 16:10, Android, and iOS.
    pub fn resolve_rect(&self, viewport_w: f32, viewport_h: f32, ref_res: [f32; 2]) -> [f32; 4] {
        let sx = (viewport_w / ref_res[0].max(1.0)).max(0.1);
        let sy = (viewport_h / ref_res[1].max(1.0)).max(0.1);
        let scale = sx.min(sy);

        if self.anchor == UiAnchor::Stretch {
            let pad_x = self.offset[0] * scale;
            let pad_y = self.offset[1] * scale;
            return [
                pad_x,
                pad_y,
                (viewport_w - pad_x * 2.0).max(20.0),
                (viewport_h - pad_y * 2.0).max(20.0),
            ];
        }

        let w = (self.size[0] * scale).max(16.0);
        let h = (self.size[1] * scale).max(16.0);
        let (ax, ay) = self.anchor.normalized_pivot();
        let x = ax * viewport_w - ax * w + self.offset[0] * scale;
        let y = ay * viewport_h - ay * h + self.offset[1] * scale;
        [x, y, w, h]
    }
}

fn default_reference_resolution() -> [f32; 2] {
    [1280.0, 720.0]
}

/// Root UI Canvas embedded inside every `.lscene` (`#[serde(default)]` for full backward compatibility).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiCanvas {
    #[serde(default = "default_visible")]
    pub enabled: bool,
    #[serde(default = "default_reference_resolution")]
    pub reference_resolution: [f32; 2],
    #[serde(default)]
    pub widgets: Vec<UiWidget>,
}

impl Default for UiCanvas {
    fn default() -> Self {
        Self {
            enabled: true,
            reference_resolution: default_reference_resolution(),
            widgets: Vec::new(),
        }
    }
}

impl UiCanvas {
    /// Creates a clean starter Game HUD (HP bar, score badge, action button, and mobile touch controls).
    pub fn default_hud() -> Self {
        let mut hp = UiWidget::new(
            "HealthBar",
            UiAnchor::TopLeft,
            [20.0, 20.0],
            [240.0, 30.0],
            UiWidgetKind::ProgressBar {
                label: "HP".into(),
                value: 100.0,
                max_value: 100.0,
                fill_color: [0.22, 0.85, 0.42, 1.0],
            },
        );
        hp.bg_color = [0.08, 0.10, 0.14, 0.85];

        let score = UiWidget::new(
            "ScoreLabel",
            UiAnchor::TopRight,
            [-20.0, 20.0],
            [180.0, 34.0],
            UiWidgetKind::Label {
                text: "SCORE: {score}".into(),
                font_size: 18.0,
            },
        );

        let mut joystick = UiWidget::new(
            "MobileJoystick",
            UiAnchor::BottomLeft,
            [28.0, -28.0],
            [120.0, 120.0],
            UiWidgetKind::TouchJoystick {
                radius: 54.0,
                action_axis: "move".into(),
            },
        );
        joystick.bg_color = [0.12, 0.16, 0.24, 0.55];

        let mut jump_btn = UiWidget::new(
            "JumpTouchBtn",
            UiAnchor::BottomRight,
            [-32.0, -34.0],
            [92.0, 92.0],
            UiWidgetKind::TouchButton {
                label: "JUMP".into(),
                action: "jump".into(),
            },
        );
        jump_btn.bg_color = [0.18, 0.58, 0.92, 0.78];

        Self {
            enabled: true,
            reference_resolution: default_reference_resolution(),
            widgets: vec![hp, score, joystick, jump_btn],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeatherKind {
    #[default]
    Clear,
    Rain,
    Snow,
    Embers,
}

impl WeatherKind {
    pub fn all() -> &'static [WeatherKind] {
        &[
            WeatherKind::Clear,
            WeatherKind::Rain,
            WeatherKind::Snow,
            WeatherKind::Embers,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            WeatherKind::Clear => "Despejado",
            WeatherKind::Rain => "Lluvia",
            WeatherKind::Snow => "Nieve",
            WeatherKind::Embers => "Brasas / Volcán",
        }
    }
}

/// Persistent world atmosphere, day-night cycle, and GPU weather configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnvironmentSettings {
    pub time_of_day: f32,
    pub cycle_speed: f32,
    pub weather: WeatherKind,
    pub fog_density: f32,
}

impl Default for EnvironmentSettings {
    fn default() -> Self {
        Self {
            time_of_day: 11.5,
            cycle_speed: 0.0,
            weather: WeatherKind::Clear,
            fog_density: 0.25,
        }
    }
}

/// A single timed camera / atmosphere / subtitle keyframe inside a [`CinematicTrack`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CinematicKeyframe {
    pub time: f32,
    pub camera_pos: [f32; 3],
    pub camera_target: [f32; 3],
    pub fov_degrees: f32,
    #[serde(default)]
    pub weather: Option<WeatherKind>,
    #[serde(default)]
    pub subtitle: String,
}

/// Interpolated output produced by [`CinematicTrack::sample`].
#[derive(Debug, Clone, PartialEq)]
pub struct CinematicSample {
    pub camera_pos: [f32; 3],
    pub camera_target: [f32; 3],
    pub fov_degrees: f32,
    pub weather: Option<WeatherKind>,
    pub subtitle: String,
    pub progress: f32,
    pub finished: bool,
}

/// Directed cutscene / intro track stored inside `.lscene` (autoplay on enter or playable in Editor).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CinematicTrack {
    pub name: String,
    #[serde(default)]
    pub autoplay_on_enter: bool,
    /// Preserve velocity through intermediate camera keys within each shot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub camera_rail: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<crate::film_lens::FilmLens>,
    pub keyframes: Vec<CinematicKeyframe>,
    #[serde(default)]
    pub actors: Vec<crate::ActorTrack>,
    #[serde(default)]
    pub cuts: Vec<f32>,
    #[serde(default)]
    pub effects: Vec<crate::EffectCue>,
    #[serde(default)]
    pub score: crate::score::Score,
    #[serde(default)]
    pub takes: Vec<crate::score::Take>,
    /// Optional per-actor acting: IK reach, gaze, face, visemes and motion layers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acting: Vec<crate::ActingTrack>,
    /// Optional per-actor secondary motion: damped bone chains, breathing and idle sway.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secondary: Vec<crate::SecondaryTrack>,
    /// Optional per-actor ground foot lock with user-timed plants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footing: Vec<crate::FootingTrack>,
    /// Optional cinematic lighting: three-point rig, look, volumetric fog and grading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lighting: Option<crate::grade::CinematicLighting>,
    /// Optional static support surfaces (ramps, stair treads) that adapting actors' footing
    /// fits, with pelvis lowering and weight transfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<crate::terrain::Terrain>,
    /// Optional per-actor constrained strand dynamics for garments, hair and pendants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strands: Vec<crate::StrandTrack>,
    /// Optional per-actor additive facial layer: mixed emotions, microexpressions, eye
    /// darts, blinks and speech dynamics for imported visemes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facial: Vec<crate::FacialTrack>,
    /// Optional per-actor presence: breathing, weight transfer, micro-movement, emotional
    /// beats with face and body language, and eye-led looks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presence: Vec<crate::PresenceTrack>,
    /// Optional per-actor dynamic lower garment fit around the evaluated legs (Cinema 47c).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub garments: Vec<crate::GarmentFitTrack>,
}

impl CinematicTrack {
    pub fn duration(&self) -> f32 {
        self.keyframes
            .iter()
            .map(|k| k.time)
            .fold(0.0_f32, f32::max)
    }

    /// Evaluates smoothly eased camera position, target, FOV, weather, and subtitle at `time` seconds.
    pub fn sample(&self, time: f32) -> Option<CinematicSample> {
        if self.keyframes.is_empty() {
            return None;
        }
        let mut sorted: Vec<&CinematicKeyframe> = self.keyframes.iter().collect();
        sorted.sort_by(|a, b| a.time.total_cmp(&b.time));
        let dur = sorted.last().map(|k| k.time).unwrap_or(0.0).max(0.001);
        let clamped_t = time.clamp(0.0, dur);
        let finished = time >= dur;

        if sorted.len() == 1 || clamped_t <= sorted[0].time {
            let k = sorted[0];
            return Some(CinematicSample {
                camera_pos: k.camera_pos,
                camera_target: k.camera_target,
                fov_degrees: k.fov_degrees,
                weather: k.weather,
                subtitle: k.subtitle.clone(),
                progress: (clamped_t / dur).clamp(0.0, 1.0),
                finished,
            });
        }

        let mut seg = sorted.len() - 2;
        for i in 0..(sorted.len() - 1) {
            if clamped_t >= sorted[i].time && clamped_t <= sorted[i + 1].time {
                seg = i;
                break;
            }
        }
        let a = sorted[seg];
        let b = sorted[seg + 1];
        let b = if clamped_t < b.time && self.cuts.contains(&b.time) { a } else { b };
        let span = (b.time - a.time).max(1e-4);
        let u = ((clamped_t - a.time) / span).clamp(0.0, 1.0);
        let s = u * u * (3.0 - 2.0 * u); // cubic smoothstep ease-in-out

        let lerp3 = |p: [f32; 3], q: [f32; 3], t: f32| {
            [
                p[0] + (q[0] - p[0]) * t,
                p[1] + (q[1] - p[1]) * t,
                p[2] + (q[2] - p[2]) * t,
            ]
        };

        let (camera_pos, camera_target, fov_degrees) = if self.camera_rail && !self.cuts.contains(&sorted[seg + 1].time) {
            crate::camera_rail::sample(&sorted, &self.cuts, seg, u)
        } else {
            (
                lerp3(a.camera_pos, b.camera_pos, s),
                lerp3(a.camera_target, b.camera_target, s),
                a.fov_degrees + (b.fov_degrees - a.fov_degrees) * s,
            )
        };

        Some(CinematicSample {
            camera_pos,
            camera_target,
            fov_degrees,
            weather: b.weather.or(a.weather),
            subtitle: if u >= 0.85 && !b.subtitle.is_empty() {
                b.subtitle.clone()
            } else {
                a.subtitle.clone()
            },
            progress: (clamped_t / dur).clamp(0.0, 1.0),
            finished,
        })
    }

    /// Dramatic 5.5s Boss Reveal cutscene sweeping toward the Obsidian Titan in Citadel Arena.
    pub fn preset_boss_reveal() -> Self {
        Self {
            name: "BossTitanReveal".into(),
            effects: vec![], actors: Vec::new(), cuts: vec![], score: Default::default(), takes: vec![],
            acting: vec![],
            secondary: vec![],
            footing: vec![],
            lighting: None,
            terrain: None,
            strands: Vec::new(),
            facial: Vec::new(),
            presence: Vec::new(),
            garments: Vec::new(),
            autoplay_on_enter: true,
            camera_rail: false,
            lens: None,
            keyframes: vec![
                CinematicKeyframe {
                    time: 0.0,
                    camera_pos: [0.0, 8.5, 16.0],
                    camera_target: [0.0, 2.2, -6.0],
                    fov_degrees: 58.0,
                    weather: Some(WeatherKind::Embers),
                    subtitle: "CIUDADELA DE OBSIDIANA — EL GUARDIAN DESPIERTA".into(),
                },
                CinematicKeyframe {
                    time: 2.6,
                    camera_pos: [6.8, 3.8, -1.5],
                    camera_target: [0.0, 2.4, -8.5],
                    fov_degrees: 44.0,
                    weather: Some(WeatherKind::Embers),
                    subtitle: "TITAN DE OBSIDIANA: NADIE CRUZARA ESTE PORTAL".into(),
                },
                CinematicKeyframe {
                    time: 4.8,
                    camera_pos: [-4.2, 4.4, 2.2],
                    camera_target: [0.0, 1.8, -7.5],
                    fov_degrees: 48.0,
                    weather: Some(WeatherKind::Embers),
                    subtitle: "PREPARA TU ESPADA [F] Y ESQUIVA [C]!".into(),
                },
                CinematicKeyframe {
                    time: 5.5,
                    camera_pos: [0.0, 5.4, 9.6],
                    camera_target: [0.0, 1.2, 0.0],
                    fov_degrees: 52.0,
                    weather: Some(WeatherKind::Embers),
                    subtitle: String::new(),
                },
            ],
        }
    }

    /// Scenic 5.0s aerial establishing sweep for open 3D valley scenes.
    pub fn preset_valley_pan() -> Self {
        Self {
            name: "EmeraldValleyIntro".into(),
            effects: vec![], actors: Vec::new(), cuts: vec![], score: Default::default(), takes: vec![],
            acting: vec![],
            secondary: vec![],
            footing: vec![],
            lighting: None,
            terrain: None,
            strands: Vec::new(),
            facial: Vec::new(),
            presence: Vec::new(),
            garments: Vec::new(),
            autoplay_on_enter: false,
            camera_rail: false,
            lens: None,
            keyframes: vec![
                CinematicKeyframe {
                    time: 0.0,
                    camera_pos: [-14.0, 10.0, 14.0],
                    camera_target: [0.0, 1.2, 0.0],
                    fov_degrees: 56.0,
                    weather: Some(WeatherKind::Clear),
                    subtitle: "VALLE ESMERALDA — LURO CHRONICLES".into(),
                },
                CinematicKeyframe {
                    time: 2.8,
                    camera_pos: [12.0, 7.5, 10.0],
                    camera_target: [0.0, 1.0, -2.0],
                    fov_degrees: 50.0,
                    weather: Some(WeatherKind::Clear),
                    subtitle: "RECOGE CRISTALES Y ENCUENTRA EL PORTAL DE LA CIUDADELA".into(),
                },
                CinematicKeyframe {
                    time: 5.0,
                    camera_pos: [0.0, 5.4, 9.6],
                    camera_target: [0.0, 1.0, 0.0],
                    fov_degrees: 52.0,
                    weather: Some(WeatherKind::Clear),
                    subtitle: String::new(),
                },
            ],
        }
    }
}

/// Optional persisted sculpted terrain heightmap & 4-layer splatmap weights saved inside `.lscene` and `.lpak`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerrainHeightData {
    pub grid_size: u32,
    pub world_size: f32,
    pub heights: Vec<f32>,
    /// Optional per-vertex 4-layer paint weights `[grass, dirt_path, stone, snow]`.
    #[serde(default)]
    pub splat_weights: Vec<[f32; 4]>,
}

/// Root `.lscene` file format (Git-friendly RON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDocument {
    /// Location of project-relative models at runtime. Never persist machine paths.
    #[serde(skip)]
    pub asset_root: Option<std::path::PathBuf>,
    #[serde(default)]
    pub post_process: crate::PostProcessSettings,
    pub name: String,
    pub mode: SceneMode,
    pub ambient_color: [f32; 4],
    pub entities: Vec<EntityBlueprint>,
    #[serde(default)]
    pub ui_canvas: UiCanvas,
    #[serde(default)]
    pub terrain_data: Option<TerrainHeightData>,
    #[serde(default)]
    pub environment: EnvironmentSettings,
    #[serde(default)]
    pub cinematic_track: Option<CinematicTrack>,
    /// Optional entities that follow a bone of a skinned actor (asset studio wearables).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<crate::asset_studio::BoneAttachment>,
    /// Optional photographic light rig and planar mirror (Cinema 41 and 42).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinema_stage: Option<crate::stage::CinemaStage>,
    /// Optional depth fog and bounded world-space particle volumes (Cinema 43).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinema_atmosphere: Option<crate::atmosphere::StageAtmosphere>,
    /// Optional cinematic material profiles per entity or glTF material (Cinema 44).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinema_materials: Option<crate::material_look::CinemaMaterials>,
    /// Optional reusable film finish: exposure, grade, vignette, depth of field (Cinema 45).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cinema_finish: Option<crate::finish::CinemaFinish>,
}

impl SceneDocument {
    /// Change only the visual model and optional pace, preserving the controller and collider.
    pub fn set_character(&mut self, uri: &str, speed: Option<f32>) -> Result<(), String> {
        if self.mode != SceneMode::D3 || speed.is_some_and(|s| !(0.1..=30.0).contains(&s)) {
            return Err("Expected a 3D project and walk_speed in 0.1..30".into());
        }
        let player = self.entities.iter_mut().find(|e| e.tag.as_deref() == Some("Player"))
            .ok_or("No Player in scene")?;
        let controller = player.scripts.iter_mut().find(|s| s.script_uri == "luro.movement.tps_3d")
            .ok_or("Expected a third-person Player".to_string())?;
        if let Some(speed) = speed {
            controller.params.insert("walk_speed".into(), speed.to_string());
        }
        let mut mesh = MeshComponent::primitive(uri, [1.0; 4]);
        mesh.metallic = 0.08;
        mesh.roughness = 0.55;
        player.mesh = Some(mesh);
        Ok(())
    }

    pub fn project_dir(scene_path: &Path) -> std::path::PathBuf {
        let parent = scene_path.parent().unwrap_or(Path::new("."));
        let root = if parent.file_name().is_some_and(|n| n == "scenes") {
            parent.parent().unwrap_or(parent)
        } else { parent };
        if root.as_os_str().is_empty() { ".".into() } else { root.to_owned() }
    }

    pub fn new(name: impl Into<String>, mode: SceneMode) -> Self {
        Self {
            asset_root: None,
            post_process: Default::default(),
            name: name.into(),
            mode,
            ambient_color: [0.12, 0.13, 0.16, 1.0],
            entities: Vec::new(),
            ui_canvas: UiCanvas::default_hud(),
            terrain_data: None,
            environment: EnvironmentSettings::default(),
            cinematic_track: None,
            attachments: Vec::new(),
            cinema_stage: None,
            cinema_atmosphere: None,
            cinema_materials: None,
            cinema_finish: None,
        }
    }

    pub fn default_starter(mode: SceneMode) -> Self {
        let mut scene = Self::new("MainScene", mode);

        let mut camera = EntityBlueprint::new("MainCamera");
        camera.tag = Some("MainCamera".to_string());
        match mode {
            SceneMode::D2 => {
                camera.transform = Transform3D::from_xyz(0.0, 0.0, 10.0);
                camera.camera = Some(CameraComponent {
                    active: true,
                    projection: CameraProjection::Orthographic {
                        vertical_size: 10.0,
                    },
                    near: 0.1,
                    far: 100.0,
                });
            }
            SceneMode::D3 => {
                camera.transform = Transform3D::from_xyz(0.0, 4.0, 8.0);
                camera.camera = Some(CameraComponent {
                    active: true,
                    projection: CameraProjection::Perspective { fov_degrees: 60.0 },
                    near: 0.1,
                    far: 500.0,
                });
            }
        }
        scene.entities.push(camera);

        match mode {
            SceneMode::D2 => {
                let mut player = EntityBlueprint::new("Player");
                player.tag = Some("Player".to_string());
                player.sprite = Some(SpriteComponent {
                    texture_path: "assets/sprites/player.png".to_string(),
                    color: [1.0, 1.0, 1.0, 1.0],
                    sorting_layer: 1,
                    ..SpriteComponent::default()
                });
                player.scripts.push(ScriptAttachment {
                    script_uri: "luro.movement.topdown_2d".to_string(),
                    params: BTreeMap::from([("speed".to_string(), "5.0".to_string())]),
                });
                scene.entities.push(player);
            }
            SceneMode::D3 => {
                let mut sun = EntityBlueprint::new("SunLight");
                sun.transform = Transform3D::from_xyz(10.0, 20.0, 10.0);
                sun.light = Some(LightComponent {
                    kind: LightKind::Directional,
                    color: [1.0, 0.97, 0.92],
                    intensity: 2.5,
                    shadows: true,
                });
                scene.entities.push(sun);

                let mut ground = EntityBlueprint::new("Ground");
                ground.transform.scale = glam::Vec3::new(24.0, 1.0, 24.0);
                ground.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://plane".to_string(),
                    material_uri: None,
                    base_color: [0.24, 0.29, 0.34, 1.0],
                    metallic: 0.05,
                    roughness: 0.85,
                    cast_shadows: false,
                });
                ground.rigid_body = Some(RigidBodyKind::Static);
                ground.collider = Some(ColliderShape::Box {
                    half_extents: [12.0, 0.1, 12.0],
                });
                scene.entities.push(ground);

                let mut player = EntityBlueprint::new("Player");
                player.tag = Some("Player".to_string());
                player.transform = Transform3D::from_xyz(0.0, 1.1, 0.0);
                player.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://capsule".to_string(),
                    material_uri: None,
                    base_color: [0.22, 0.68, 0.96, 1.0],
                    metallic: 0.15,
                    roughness: 0.35,
                    cast_shadows: true,
                });
                player.rigid_body = Some(RigidBodyKind::Kinematic);
                player.collider = Some(ColliderShape::Capsule {
                    half_height: 0.5,
                    radius: 0.35,
                });
                player.scripts.push(ScriptAttachment {
                    script_uri: "luro.movement.tps_3d".to_string(),
                    params: BTreeMap::from([
                        ("walk_speed".to_string(), "5.5".to_string()),
                        ("jump_force".to_string(), "7.5".to_string()),
                    ]),
                });
                scene.entities.push(player);

                let mut crate_obj = EntityBlueprint::new("Crate");
                crate_obj.transform = Transform3D::from_xyz(3.0, 0.5, -2.0);
                crate_obj.mesh = Some(MeshComponent::primitive(
                    "builtin://cube",
                    [0.88, 0.56, 0.24, 1.0],
                ));
                crate_obj.rigid_body = Some(RigidBodyKind::Dynamic);
                crate_obj.collider = Some(ColliderShape::Box {
                    half_extents: [0.5, 0.5, 0.5],
                });
                scene.entities.push(crate_obj);

                let mut orb = EntityBlueprint::new("EnergyCore");
                orb.tag = Some("Collectible".to_string());
                orb.transform = Transform3D::from_xyz(-3.0, 1.0, -2.5);
                orb.transform.scale = glam::Vec3::splat(0.6);
                orb.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://sphere".to_string(),
                    material_uri: None,
                    base_color: [0.98, 0.82, 0.22, 1.0],
                    metallic: 0.8,
                    roughness: 0.2,
                    cast_shadows: true,
                });
                orb.scripts.push(ScriptAttachment {
                    script_uri: "luro.gameplay.collectible".to_string(),
                    params: BTreeMap::from([("points".to_string(), "10".to_string())]),
                });
                scene.entities.push(orb);
            }
        }

        scene
    }

    pub fn to_ron_pretty(&self) -> Result<String, SceneError> {
        Ok(ron::ser::to_string_pretty(
            self,
            ron::ser::PrettyConfig::default(),
        )?)
    }

    pub fn from_ron_str(input: &str) -> Result<Self, SceneError> {
        Ok(ron::from_str(input)?)
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), SceneError> {
        let data = self.to_ron_pretty()?;
        std::fs::write(path, data)?;
        Ok(())
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, SceneError> {
        let path = path.as_ref();
        let data = std::fs::read_to_string(path)?;
        let mut doc = Self::from_ron_str(&data)?;
        doc.asset_root = Some(Self::project_dir(path));
        Ok(doc)
    }
}

#[cfg(test)]
mod material_tests {
    use super::*;

    #[test]
    fn material_document_ron_roundtrip_and_apply() {
        let src_mesh = MeshComponent {
            mesh_uri: "builtin://sphere".into(),
            material_uri: None,
            base_color: [0.95, 0.72, 0.25, 1.0],
            metallic: 0.92,
            roughness: 0.18,
            cast_shadows: true,
        };
        let mut mat = MaterialDocument::from_mesh_component("OroPulido", &src_mesh);
        mat.emissive_color = [1.0, 0.6, 0.1];
        mat.emissive_strength = 0.25;

        let ron_text = mat.to_ron_pretty().expect("serialize .lmat");
        let parsed = MaterialDocument::from_ron_str(&ron_text).expect("parse .lmat");
        assert_eq!(mat, parsed);

        let mut dst = MeshComponent::primitive("builtin://cube", [1.0, 1.0, 1.0, 1.0]);
        parsed.apply_to_mesh(&mut dst, Some("assets/materials/OroPulido.lmat".into()));
        assert_eq!(dst.base_color, [0.95, 0.72, 0.25, 1.0]);
        assert!((dst.metallic - 0.92).abs() < 1e-5);
        assert!((dst.roughness - 0.18).abs() < 1e-5);
        assert_eq!(
            dst.material_uri.as_deref(),
            Some("assets/materials/OroPulido.lmat")
        );
    }
}
