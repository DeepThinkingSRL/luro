//! Core ECS, transforms, scenes, project manifest, deterministic clock, and event bus
//! for Luro Engine.

pub mod score;
mod direction;
pub use direction::{FxKind, EffectCue, ActorKey, ActorTrack, ActorSample};
mod motion;
pub use motion::{Action, PlayerMotion};
mod look;
pub use look::PostProcessSettings;
pub mod events;
pub mod project;
mod camera_rail;
pub mod film_lens;
pub mod scene;
pub mod time;
pub mod transform;
pub mod world;

pub use events::{EventBus, GameEvent};
pub use project::{AiBudgetMode, ExportConfig, ProjectManifest};
pub use scene::{
    CameraComponent, CameraProjection, CinematicKeyframe, CinematicSample, CinematicTrack,
    ColliderShape, EntityBlueprint, EnvironmentSettings, LightComponent, LightKind,
    MaterialDocument, MeshComponent, ParticleEmitterComponent, ParticlePreset, PrefabDocument,
    PrefabOverride, RigidBodyKind, SceneDocument, SceneError, SceneMode, ScriptAttachment,
    SpriteComponent, TerrainHeightData, UiAnchor, UiCanvas, UiWidget, UiWidgetKind, WeatherKind,
};
pub use time::GameClock;
pub use transform::{GlobalTransform, Hierarchy, Transform2D, Transform3D};
pub use world::{EntityId, LuroWorld, Name, PrefabSource, ScriptList, StableId, Tag};
