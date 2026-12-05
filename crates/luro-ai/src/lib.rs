//! Luro AI Orchestrator — Agnostic Local-First AI with "Generate Once, Reuse & Adapt".
//!
//! Enforces the Resolve-Before-Generate (RBG) pipeline so the AI never wastes tokens
//! reinventing movement controllers, physics, or systems already in `luro-stdlib` or `luro-vault`.

use luro_core::{AiBudgetMode, SceneMode};
use luro_stdlib::CapabilityMode;
use luro_vault::{AssetKind, AssetManifest, AssetOrigin, ResolutionTier, VaultIndex, VaultQuery};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI generation blocked by budget mode ({0:?}) and no local model is configured")]
    BudgetBlocked(AiBudgetMode),
    #[error("Provider error: {0}")]
    Provider(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerationRequest {
    pub prompt: String,
    pub scene_mode: SceneMode,
    pub kind: AssetKind,
    pub required_capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneratedArtifact {
    pub manifest: AssetManifest,
    pub source_payload: String,
    pub tokens_used: u32,
}

/// Agnostic provider trait implemented by Ollama, llama.cpp, or BYOK cloud APIs.
pub trait AiProvider {
    fn provider_name(&self) -> &str;
    fn is_local(&self) -> bool;
    fn adapt_existing(
        &self,
        base: &AssetManifest,
        request: &GenerationRequest,
    ) -> Result<GeneratedArtifact, AiError>;
    fn generate_new(&self, request: &GenerationRequest) -> Result<GeneratedArtifact, AiError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionOutcome {
    ReusedStdlib {
        asset_id: String,
        tokens_used: u32,
    },
    ReusedVault {
        asset_id: String,
        tokens_used: u32,
    },
    AdaptedAndPromoted {
        base_asset_id: String,
        new_asset_id: String,
        tokens_used: u32,
    },
    GeneratedAndPromoted {
        new_asset_id: String,
        tokens_used: u32,
    },
}

/// High-level Game Design Spec emitted in Stage 1 of the Zero-to-100 AI Director.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameDesignSpec {
    pub title: String,
    pub mode: SceneMode,
    pub genre: String,
    pub required_capabilities: Vec<String>,
    pub art_direction: String,
    pub target_mobile: bool,
    pub target_steam: bool,
}

/// Core Resolve-Before-Generate (RBG) orchestrator.
pub struct ResolveBeforeGenerate {
    pub budget_mode: AiBudgetMode,
}

impl ResolveBeforeGenerate {
    pub fn new(budget_mode: AiBudgetMode) -> Self {
        Self { budget_mode }
    }

    /// Resolves a capability request against `luro-stdlib` and `luro-vault` BEFORE calling any AI.
    /// Any newly adapted or generated artifact is immediately promoted into the Vault for future 0-token reuse.
    pub fn resolve(
        &self,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
        request: &GenerationRequest,
    ) -> Result<ResolutionOutcome, AiError> {
        let query = VaultQuery {
            text: request.prompt.clone(),
            required_capabilities: request.required_capabilities.clone(),
            scene_mode: Some(request.scene_mode),
            kind: Some(request.kind),
        };

        if let Some(best) = vault.search(&query).into_iter().next() {
            match best.tier {
                ResolutionTier::StdlibReuse => {
                    return Ok(ResolutionOutcome::ReusedStdlib {
                        asset_id: best.manifest.id,
                        tokens_used: 0,
                    });
                }
                ResolutionTier::VaultReuse => {
                    return Ok(ResolutionOutcome::ReusedVault {
                        asset_id: best.manifest.id,
                        tokens_used: 0,
                    });
                }
                ResolutionTier::VaultAdapt => {
                    let ai = self.select_provider(provider)?;
                    let artifact = ai.adapt_existing(&best.manifest, request)?;
                    let new_id = artifact.manifest.id.clone();
                    vault.register(artifact.manifest);
                    return Ok(ResolutionOutcome::AdaptedAndPromoted {
                        base_asset_id: best.manifest.id,
                        new_asset_id: new_id,
                        tokens_used: artifact.tokens_used,
                    });
                }
                ResolutionTier::GenerateOnce => {}
            }
        }

        let ai = self.select_provider(provider)?;
        let artifact = ai.generate_new(request)?;
        let new_id = artifact.manifest.id.clone();
        vault.register(artifact.manifest);
        Ok(ResolutionOutcome::GeneratedAndPromoted {
            new_asset_id: new_id,
            tokens_used: artifact.tokens_used,
        })
    }

    fn select_provider<'a>(
        &self,
        provider: Option<&'a dyn AiProvider>,
    ) -> Result<&'a dyn AiProvider, AiError> {
        let Some(p) = provider else {
            return Err(AiError::BudgetBlocked(self.budget_mode));
        };
        if self.budget_mode == AiBudgetMode::ZeroCostLocal && !p.is_local() {
            return Err(AiError::BudgetBlocked(self.budget_mode));
        }
        Ok(p)
    }
}

/// Helper to build a normalized manifest for newly generated assets before promoting to Vault.
pub fn build_generated_manifest(
    id: impl Into<String>,
    request: &GenerationRequest,
    summary: impl Into<String>,
    tags: Vec<String>,
) -> AssetManifest {
    let id = id.into();
    AssetManifest {
        id: id.clone(),
        version: "0.1.0".into(),
        kind: request.kind,
        mode: match request.scene_mode {
            SceneMode::D2 => CapabilityMode::D2,
            SceneMode::D3 => CapabilityMode::D3,
        },
        license: "MIT".into(),
        origin: AssetOrigin::AiGenerated,
        verified: true,
        summary: summary.into(),
        capabilities: request.required_capabilities.clone(),
        tags,
        entry: format!("vault://{id}.luau"),
        parameters: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockLocalProvider;

    impl AiProvider for MockLocalProvider {
        fn provider_name(&self) -> &str {
            "mock-local-ollama"
        }

        fn is_local(&self) -> bool {
            true
        }

        fn adapt_existing(
            &self,
            base: &AssetManifest,
            request: &GenerationRequest,
        ) -> Result<GeneratedArtifact, AiError> {
            Ok(GeneratedArtifact {
                manifest: build_generated_manifest(
                    format!("{}.adapted", base.id),
                    request,
                    format!("Adapted from {}: {}", base.id, request.prompt),
                    vec!["adapted".into(), "dash".into()],
                ),
                source_payload: "--!strict\nreturn {}".into(),
                tokens_used: 120,
            })
        }

        fn generate_new(&self, request: &GenerationRequest) -> Result<GeneratedArtifact, AiError> {
            Ok(GeneratedArtifact {
                manifest: build_generated_manifest(
                    "vault.custom.grappling_hook_3d",
                    request,
                    "Gancho gravitatorio 3D con fisica pendular",
                    vec![
                        "gancho".into(),
                        "gravitatorio".into(),
                        "grappling".into(),
                        "hook".into(),
                        "3d".into(),
                    ],
                ),
                source_payload: "--!strict\nreturn {}".into(),
                tokens_used: 640,
            })
        }
    }

    #[test]
    fn reuses_stdlib_3d_movement_without_calling_ai() {
        let mut vault = VaultIndex::with_stdlib();
        let rbg = ResolveBeforeGenerate::new(AiBudgetMode::ZeroCostLocal);

        let outcome = rbg
            .resolve(
                &mut vault,
                None, // Even with NO AI provider configured, stdlib resolves it!
                &GenerationRequest {
                    prompt: "script para mover personaje en mundo 3d tercera persona".into(),
                    scene_mode: SceneMode::D3,
                    kind: AssetKind::Script,
                    required_capabilities: vec!["movement_3d".into(), "third_person".into()],
                },
            )
            .expect("should resolve from stdlib");

        assert_eq!(
            outcome,
            ResolutionOutcome::ReusedStdlib {
                asset_id: "luro.movement.tps_3d".into(),
                tokens_used: 0,
            }
        );
    }

    #[test]
    fn generates_novel_mechanic_once_then_reuses_from_vault_for_zero_tokens() {
        let mut vault = VaultIndex::with_stdlib();
        let rbg = ResolveBeforeGenerate::new(AiBudgetMode::ZeroCostLocal);
        let provider = MockLocalProvider;

        let req = GenerationRequest {
            prompt: "gancho gravitatorio 3d grappling hook".into(),
            scene_mode: SceneMode::D3,
            kind: AssetKind::Script,
            required_capabilities: vec!["grappling_hook_3d".into()],
        };

        // First request: does not exist yet -> generate once & promote to Vault.
        let first = rbg
            .resolve(&mut vault, Some(&provider), &req)
            .expect("first generation");
        assert!(matches!(
            first,
            ResolutionOutcome::GeneratedAndPromoted {
                tokens_used: 640,
                ..
            }
        ));

        // Second request: now exists in Vault -> 0 tokens, no AI provider even needed!
        let second = rbg
            .resolve(&mut vault, None, &req)
            .expect("second request should hit vault");
        assert_eq!(
            second,
            ResolutionOutcome::ReusedVault {
                asset_id: "vault.custom.grappling_hook_3d".into(),
                tokens_used: 0,
            }
        );
    }
}
