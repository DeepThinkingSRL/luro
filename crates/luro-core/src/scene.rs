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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpriteComponent {
    pub texture_path: String,
    pub color: [f32; 4],
    pub sorting_layer: i32,
    pub flip_x: bool,
    pub flip_y: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshComponent {
    /// Either a primitive (`"builtin://cube"`, `"builtin://plane"`, `"builtin://sphere"`)
    /// or a glTF/GLB asset path (`"assets/models/hero.glb"`).
    pub mesh_uri: String,
    pub material_uri: Option<String>,
    pub cast_shadows: bool,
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
        }
    }
}

/// Root `.lscene` file format (Git-friendly RON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneDocument {
    pub name: String,
    pub mode: SceneMode,
    pub ambient_color: [f32; 4],
    pub entities: Vec<EntityBlueprint>,
}

impl SceneDocument {
    pub fn new(name: impl Into<String>, mode: SceneMode) -> Self {
        Self {
            name: name.into(),
            mode,
            ambient_color: [0.12, 0.13, 0.16, 1.0],
            entities: Vec::new(),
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
                    flip_x: false,
                    flip_y: false,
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
                ground.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://plane".to_string(),
                    material_uri: None,
                    cast_shadows: false,
                });
                ground.rigid_body = Some(RigidBodyKind::Static);
                ground.collider = Some(ColliderShape::Box {
                    half_extents: [25.0, 0.1, 25.0],
                });
                scene.entities.push(ground);

                let mut player = EntityBlueprint::new("Player");
                player.tag = Some("Player".to_string());
                player.transform = Transform3D::from_xyz(0.0, 1.0, 0.0);
                player.mesh = Some(MeshComponent {
                    mesh_uri: "builtin://capsule".to_string(),
                    material_uri: None,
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
                        ("walk_speed".to_string(), "5.0".to_string()),
                        ("jump_force".to_string(), "8.5".to_string()),
                    ]),
                });
                scene.entities.push(player);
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
        let data = std::fs::read_to_string(path)?;
        Self::from_ron_str(&data)
    }
}
