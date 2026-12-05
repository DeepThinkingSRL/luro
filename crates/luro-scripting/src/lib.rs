//! Sandboxed Luau scripting runtime interface and Inspector parameter schema
//! (Phase 3 embeds `mlua` with Luau mode + hot-reload).

use luro_core::LuroWorld;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ScriptError {
    #[error("Script validation failed: {0}")]
    Validation(String),
    #[error("Script runtime error: {0}")]
    Runtime(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SandboxPolicy {
    pub max_instructions_per_frame: u64,
    pub allow_filesystem: bool,
    pub allow_network: bool,
    pub require_strict_types: bool,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self {
            max_instructions_per_frame: 250_000,
            allow_filesystem: false,
            allow_network: false,
            require_strict_types: true,
        }
    }
}

#[derive(Debug, Default)]
pub struct ScriptHost {
    pub policy: SandboxPolicy,
    pub loaded_scripts: Vec<String>,
}

impl ScriptHost {
    pub fn new(policy: SandboxPolicy) -> Self {
        Self {
            policy,
            loaded_scripts: Vec::new(),
        }
    }

    /// Lightweight static check executed before running or promoting a Luau script to the Vault.
    pub fn validate_luau_source(&self, source: &str) -> Result<(), ScriptError> {
        if source.trim().is_empty() {
            return Err(ScriptError::Validation("script source is empty".into()));
        }
        if self.policy.require_strict_types && !source.contains("--!strict") {
            return Err(ScriptError::Validation(
                "script must declare `--!strict` for Luro Vault quality gate".into(),
            ));
        }
        if !self.policy.allow_filesystem && (source.contains("io.open") || source.contains("os.execute")) {
            return Err(ScriptError::Validation(
                "forbidden sandbox API detected (`io.open` / `os.execute`)".into(),
            ));
        }
        Ok(())
    }

    pub fn tick_scripts(&mut self, _world: &mut LuroWorld, _dt: f32) -> Result<(), ScriptError> {
        Ok(())
    }
}
