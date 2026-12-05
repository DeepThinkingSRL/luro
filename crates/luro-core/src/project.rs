use crate::scene::SceneMode;
use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("I/O error reading/writing luro.toml: {0}")]
    Io(#[from] std::io::Error),
    #[error("Failed to parse luro.toml: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("Failed to serialize luro.toml: {0}")]
    TomlSer(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AiBudgetMode {
    /// Only stdlib + local Luro Vault + procedural + local Ollama/ComfyUI. $0 API usage.
    ZeroCostLocal,
    /// Local-first reuse & patches; cloud BYOK only for novel creative design/assets.
    #[default]
    Balanced,
    /// Frontier models enabled for novel art/narrative while still enforcing Resolve-Before-Generate.
    MaxCreative,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SteamExportConfig {
    pub enabled: bool,
    pub app_id: Option<u32>,
    pub workshop_enabled: bool,
    pub cloud_saves: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MobileExportConfig {
    pub android_package: Option<String>,
    pub ios_bundle_id: Option<String>,
    pub auto_touch_controls: bool,
    pub target_fps: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ExportConfig {
    pub steam: SteamExportConfig,
    pub mobile: MobileExportConfig,
}

/// Root manifest stored in `luro.toml` for every Luro game project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub name: String,
    pub version: String,
    pub engine_version: String,
    pub default_mode: SceneMode,
    pub entry_scene: String,
    pub fixed_timestep_hz: u32,
    pub ai_budget_mode: AiBudgetMode,
    pub export: ExportConfig,
}

impl ProjectManifest {
    pub fn new(name: impl Into<String>, mode: SceneMode) -> Self {
        let name = name.into();
        let slug = name
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect::<String>();

        Self {
            name,
            version: "0.1.0".to_string(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            default_mode: mode,
            entry_scene: "scenes/main.lscene".to_string(),
            fixed_timestep_hz: 60,
            ai_budget_mode: AiBudgetMode::Balanced,
            export: ExportConfig {
                steam: SteamExportConfig {
                    enabled: true,
                    app_id: None,
                    workshop_enabled: true,
                    cloud_saves: true,
                },
                mobile: MobileExportConfig {
                    android_package: Some(format!("com.lurogames.{slug}")),
                    ios_bundle_id: Some(format!("com.lurogames.{slug}")),
                    auto_touch_controls: true,
                    target_fps: 60,
                },
            },
        }
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let content = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&content)?)
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let serialized = toml::to_string_pretty(self)?;
        std::fs::write(path, serialized)?;
        Ok(())
    }
}
