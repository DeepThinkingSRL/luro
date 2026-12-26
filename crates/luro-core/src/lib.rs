//! Core ECS, transforms, scenes, project manifest, deterministic clock, and event bus
//! for Luro Engine.

pub mod score;
pub mod acting;
pub use acting::ActingTrack;
pub mod facial;
pub use facial::FacialTrack;
pub mod pen;
pub mod ink;
pub mod contact;
pub mod grade;
pub mod stage;
pub mod atmosphere;
pub mod material_look;
pub mod finish;
pub mod secondary;
pub use secondary::SecondaryTrack;
pub mod footing;
pub use footing::{AutoFooting, FootingTrack};
pub mod terrain;
pub mod stride;
pub use terrain::{SupportBox, Terrain, TerrainActor};
pub mod strands;
pub use strands::StrandTrack;
pub mod garment;
pub use garment::GarmentFitTrack;
pub mod presence;
pub use presence::PresenceTrack;
pub mod asset_studio;
pub use asset_studio::BoneAttachment;
pub mod production;
pub mod cinema_refs;
pub mod motion_audit;
pub mod reach_fix;
pub mod choreo;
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
pub mod film_direction;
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
