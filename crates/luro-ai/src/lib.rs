//! Luro AI Orchestrator — Agnostic Local-First AI with "Generate Once, Reuse & Adapt".
//!
//! Includes:
//! - Real local Ollama provider (`http://localhost:11434`) & BYOK OpenAI-compatible / Gemini providers
//! - Resolve-Before-Generate (RBG) engine minimizing token usage
//! - Zero-to-100 AI Director assembling complete, playable, manually-editable `.lscene` worlds
//! - Interactive `AiSceneAgent` that modifies live scenes/projects directly from chat prompts

pub mod agent;
pub mod multimodal;
pub mod qa;

pub use agent::{
    dress_biome_deterministic, parse_tool_calls_json, summarize_scene_for_llm, tool_schema_prompt,
    AgentReply, AiSceneAgent, AiToolCall, BiomeKind, BiomeSpec, TerrainAiOp, ToolCallPlan,
    WorldDressingResult,
};
pub use multimodal::{
    generate_or_reuse_pbr_texture, pick_mesh_for_3d_prompt, GeneratedMaterialAsset,
    MultimodalBackend, MultimodalConfig,
};
pub use qa::{run_qa_audit, QaIssue, QaReport};

use luro_core::{AiBudgetMode, SceneDocument, SceneMode};
use luro_stdlib::{procedural, CapabilityMode};
use luro_vault::{AssetKind, AssetManifest, AssetOrigin, ResolutionTier, VaultIndex, VaultQuery};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;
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

/// Agnostic provider trait implemented by Ollama (local), OpenAI-compatible, or Gemini BYOK.
pub trait AiProvider {
    fn provider_name(&self) -> &str;
    fn is_local(&self) -> bool;
    fn adapt_existing(
        &self,
        base: &AssetManifest,
        request: &GenerationRequest,
    ) -> Result<GeneratedArtifact, AiError>;
    fn generate_new(&self, request: &GenerationRequest) -> Result<GeneratedArtifact, AiError>;

    /// Plans a typed JSON list of atomic engine tool calls (`ToolCallPlan`) from a user prompt
    /// and compact scene summary. Providers that do not support tool-calling return `Err`,
    /// letting `AiSceneAgent` fall back cleanly to 0-token deterministic execution.
    fn plan_tool_calls(
        &self,
        _prompt: &str,
        _scene_summary: &str,
    ) -> Result<(String, u32), AiError> {
        Err(AiError::Provider(
            "Tool-calling is not supported by this provider".into(),
        ))
    }
}

/// Local Ollama provider (`http://localhost:11434`, $0 API cost).
#[derive(Debug, Clone)]
pub struct OllamaProvider {
    pub endpoint: String,
    pub model: String,
}

impl Default for OllamaProvider {
    fn default() -> Self {
        Self {
            endpoint: "http://localhost:11434/api/generate".into(),
            model: "qwen2.5-coder:7b".into(),
        }
    }
}

impl OllamaProvider {
    fn complete(&self, prompt: &str) -> Result<(String, u32), AiError> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build();
        let body = serde_json::json!({
            "model": self.model,
            "prompt": prompt,
            "stream": false
        });
        let resp = agent
            .post(&self.endpoint)
            .send_json(body)
            .map_err(|e| AiError::Provider(format!("Ollama request failed: {e}")))?;
        let val: serde_json::Value = resp
            .into_json()
            .map_err(|e| AiError::Provider(format!("Invalid Ollama JSON: {e}")))?;
        let text = val["response"].as_str().unwrap_or("").to_string();
        let tokens = val["eval_count"].as_u64().unwrap_or(250) as u32;
        Ok((text, tokens))
    }
    fn complete_json(&self, system: &str, prompt: &str) -> Result<(String, u32), AiError> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(20))
            .build();
        let body = serde_json::json!({
            "model": self.model,
            "system": system,
            "prompt": prompt,
            "format": "json",
            "stream": false,
            "options": { "temperature": 0.2 }
        });
        let resp = agent
            .post(&self.endpoint)
            .send_json(body)
            .map_err(|e| AiError::Provider(format!("Ollama tool-calling request failed: {e}")))?;
        let val: serde_json::Value = resp
            .into_json()
            .map_err(|e| AiError::Provider(format!("Invalid Ollama JSON: {e}")))?;
        let text = val["response"].as_str().unwrap_or("").to_string();
        let tokens = val["eval_count"].as_u64().unwrap_or(200) as u32;
        Ok((text, tokens))
    }
}

impl AiProvider for OllamaProvider {
    fn provider_name(&self) -> &str {
        "ollama-local"
    }

    fn is_local(&self) -> bool {
        true
    }

    fn adapt_existing(
        &self,
        base: &AssetManifest,
        request: &GenerationRequest,
    ) -> Result<GeneratedArtifact, AiError> {
        let prompt = format!(
            "You are Luro Engine's strict Luau adapter. Output ONLY valid Luau starting with `--!strict`.\n\
             Base capability: {} ({})\nAdaptation requested: {}\nKeep code under 35 lines using `on_update(dt)` and `move(dx, dy, dz)`.",
            base.id, base.summary, request.prompt
        );
        let (code, tokens) = self.complete(&prompt)?;
        let clean = ensure_strict_header(&code);
        let id = format!("{}.adapted", base.id);
        Ok(GeneratedArtifact {
            manifest: build_generated_manifest(
                id,
                request,
                format!("Adapted from {}: {}", base.id, request.prompt),
                extract_tags(&request.prompt),
            ),
            source_payload: clean,
            tokens_used: tokens,
        })
    }

    fn generate_new(&self, request: &GenerationRequest) -> Result<GeneratedArtifact, AiError> {
        let prompt = format!(
            "You are Luro Engine's strict Luau script generator. Output ONLY valid Luau starting with `--!strict`.\n\
             Mode: {:?}\nTask: {}\nExpose `function on_update(dt: number)` using `move(dx, dy, dz)` and `log(msg)`.",
            request.scene_mode, request.prompt
        );
        let (code, tokens) = self.complete(&prompt)?;
        let clean = ensure_strict_header(&code);
        let slug = slugify(&request.prompt);
        Ok(GeneratedArtifact {
            manifest: build_generated_manifest(
                format!("vault.ai.{slug}"),
                request,
                request.prompt.clone(),
                extract_tags(&request.prompt),
            ),
            source_payload: clean,
            tokens_used: tokens,
        })
    }

    fn plan_tool_calls(
        &self,
        prompt: &str,
        scene_summary: &str,
    ) -> Result<(String, u32), AiError> {
        let user_prompt = format!(
            "Current scene:\n{scene_summary}\n\nUser request:\n{prompt}\n\nReturn ONLY the JSON object."
        );
        self.complete_json(tool_schema_prompt(), &user_prompt)
    }
}

/// BYOK Cloud provider supporting any OpenAI-compatible Chat Completions endpoint (OpenAI, OpenRouter, Groq, etc.).
#[derive(Debug, Clone)]
pub struct OpenAiCompatibleProvider {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl OpenAiCompatibleProvider {
    fn complete(&self, prompt: &str) -> Result<(String, u32), AiError> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(25))
            .build();
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": "Output ONLY valid Luau code starting with --!strict."},
                {"role": "user", "content": prompt}
            ],
            "temperature": 0.2
        });
        let resp = agent
            .post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .send_json(body)
            .map_err(|e| AiError::Provider(format!("Cloud API request failed: {e}")))?;
        let val: serde_json::Value = resp
            .into_json()
            .map_err(|e| AiError::Provider(format!("Invalid Cloud JSON: {e}")))?;
        let text = val["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let tokens = val["usage"]["total_tokens"].as_u64().unwrap_or(300) as u32;
        Ok((text, tokens))
    }
    fn complete_with_system(&self, system: &str, prompt: &str) -> Result<(String, u32), AiError> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(25))
            .build();
        let url = format!("{}/chat/completions", self.base_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": prompt}
            ],
            "temperature": 0.2
        });
        let resp = agent
            .post(&url)
            .set("Authorization", &format!("Bearer {}", self.api_key))
            .send_json(body)
            .map_err(|e| AiError::Provider(format!("Cloud API request failed: {e}")))?;
        let val: serde_json::Value = resp
            .into_json()
            .map_err(|e| AiError::Provider(format!("Invalid Cloud JSON: {e}")))?;
        let text = val["choices"][0]["message"]["content"]
            .as_str()
            .unwrap_or("")
            .to_string();
        let tokens = val["usage"]["total_tokens"].as_u64().unwrap_or(300) as u32;
        Ok((text, tokens))
    }
}

impl AiProvider for OpenAiCompatibleProvider {
    fn provider_name(&self) -> &str {
        "byok-openai-compatible"
    }

    fn is_local(&self) -> bool {
        false
    }

    fn adapt_existing(
        &self,
        base: &AssetManifest,
        request: &GenerationRequest,
    ) -> Result<GeneratedArtifact, AiError> {
        let (code, tokens) = self.complete(&format!(
            "Adapt Luro base `{}` ({}) for: {}",
            base.id, base.summary, request.prompt
        ))?;
        Ok(GeneratedArtifact {
            manifest: build_generated_manifest(
                format!("{}.adapted", base.id),
                request,
                format!("Adapted from {}: {}", base.id, request.prompt),
                extract_tags(&request.prompt),
            ),
            source_payload: ensure_strict_header(&code),
            tokens_used: tokens,
        })
    }

    fn generate_new(&self, request: &GenerationRequest) -> Result<GeneratedArtifact, AiError> {
        let (code, tokens) = self.complete(&format!(
            "Generate a concise Luro {:?} Luau script for: {}",
            request.scene_mode, request.prompt
        ))?;
        let slug = slugify(&request.prompt);
        Ok(GeneratedArtifact {
            manifest: build_generated_manifest(
                format!("vault.ai.{slug}"),
                request,
                request.prompt.clone(),
                extract_tags(&request.prompt),
            ),
            source_payload: ensure_strict_header(&code),
            tokens_used: tokens,
        })
    }

    fn plan_tool_calls(
        &self,
        prompt: &str,
        scene_summary: &str,
    ) -> Result<(String, u32), AiError> {
        let user_prompt = format!(
            "Current scene:\n{scene_summary}\n\nUser request:\n{prompt}\n\nRespond ONLY with valid JSON matching the schema."
        );
        self.complete_with_system(tool_schema_prompt(), &user_prompt)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolutionOutcome {
    ReusedStdlib {
        asset_id: String,
        tokens_used: u32,
        tokens_saved: u32,
    },
    ReusedVault {
        asset_id: String,
        tokens_used: u32,
        tokens_saved: u32,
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

#[derive(Debug, Clone)]
pub struct ZeroToHundredResult {
    pub spec: GameDesignSpec,
    pub scene: SceneDocument,
    pub outcomes: Vec<ResolutionOutcome>,
    pub reuse_percentage: f32,
    pub total_tokens_used: u32,
    pub total_tokens_saved: u32,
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
                    vault.record_reuse(750);
                    return Ok(ResolutionOutcome::ReusedStdlib {
                        asset_id: best.manifest.id,
                        tokens_used: 0,
                        tokens_saved: 750,
                    });
                }
                ResolutionTier::VaultReuse => {
                    vault.record_reuse(650);
                    return Ok(ResolutionOutcome::ReusedVault {
                        asset_id: best.manifest.id,
                        tokens_used: 0,
                        tokens_saved: 650,
                    });
                }
                ResolutionTier::VaultAdapt => {
                    if let Ok(ai) = self.select_provider(provider) {
                        let artifact = ai.adapt_existing(&best.manifest, request)?;
                        let new_id = artifact.manifest.id.clone();
                        vault.register_with_payload(artifact.manifest, artifact.source_payload);
                        return Ok(ResolutionOutcome::AdaptedAndPromoted {
                            base_asset_id: best.manifest.id,
                            new_asset_id: new_id,
                            tokens_used: artifact.tokens_used,
                        });
                    } else if self.budget_mode == AiBudgetMode::ZeroCostLocal {
                        // In zero-cost mode, reuse the closest existing asset directly instead of failing
                        vault.record_reuse(500);
                        return Ok(ResolutionOutcome::ReusedVault {
                            asset_id: best.manifest.id,
                            tokens_used: 0,
                            tokens_saved: 500,
                        });
                    }
                }
                ResolutionTier::GenerateOnce => {}
            }
        }

        let ai = self.select_provider(provider)?;
        let artifact = ai.generate_new(request)?;
        let new_id = artifact.manifest.id.clone();
        vault.register_with_payload(artifact.manifest, artifact.source_payload);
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

/// Zero-to-100 AI Director: Turns a single natural-language game prompt into a complete,
/// playable, manually-editable `.lscene` while maximizing stdlib & Vault reuse.
pub struct AiDirector {
    pub rbg: ResolveBeforeGenerate,
}

impl AiDirector {
    pub fn new(budget_mode: AiBudgetMode) -> Self {
        Self {
            rbg: ResolveBeforeGenerate::new(budget_mode),
        }
    }

    pub fn build_game_from_prompt(
        &self,
        prompt: &str,
        vault: &mut VaultIndex,
        provider: Option<&dyn AiProvider>,
    ) -> ZeroToHundredResult {
        let lower = prompt.to_lowercase();
        let is_2d = lower.contains("2d")
            || lower.contains("platformer")
            || lower.contains("plataformas")
            || lower.contains("topdown")
            || lower.contains("pixel");
        let is_platformer = lower.contains("platformer") || lower.contains("plataformas");
        let is_fps = lower.contains("fps") || lower.contains("primera persona") || lower.contains("shooter");

        let mode = if is_2d { SceneMode::D2 } else { SceneMode::D3 };
        let genre = if is_2d {
            if is_platformer {
                "2D Platformer".into()
            } else {
                "2D Top-Down Adventure".into()
            }
        } else if is_fps {
            "3D First-Person Action".into()
        } else {
            "3D Third-Person Adventure".into()
        };

        let mut required_caps = Vec::new();
        match mode {
            SceneMode::D3 => {
                required_caps.push(if is_fps {
                    "first_person".into()
                } else {
                    "third_person".into()
                });
                required_caps.push("movement_3d".into());
            }
            SceneMode::D2 => {
                required_caps.push(if is_platformer {
                    "platformer".into()
                } else {
                    "top_down".into()
                });
                required_caps.push("movement_2d".into());
            }
        }
        required_caps.push("collectible".into());
        required_caps.push("enemy_ai".into());
        required_caps.push("mobile_touch".into());

        let title = derive_title(prompt);
        let spec = GameDesignSpec {
            title: title.clone(),
            mode,
            genre,
            required_capabilities: required_caps.clone(),
            art_direction: if lower.contains("cyber") || lower.contains("neon") {
                "Stylized Neon Sci-Fi".into()
            } else if lower.contains("desierto") || lower.contains("desert") {
                "Warm Stylized Desert Ruins".into()
            } else {
                "Stylized PBR Adventure".into()
            },
            target_mobile: true,
            target_steam: true,
        };

        // Resolve every required mechanic through Resolve-Before-Generate
        let mut outcomes = Vec::new();
        let mut reused_count = 0usize;
        let mut total_tokens_used = 0u32;
        let mut total_tokens_saved = 0u32;

        for cap in &required_caps {
            let req = GenerationRequest {
                prompt: format!("{prompt} {cap}"),
                scene_mode: mode,
                kind: AssetKind::Script,
                required_capabilities: vec![cap.clone()],
            };
            if let Ok(outcome) = self.rbg.resolve(vault, provider, &req) {
                match &outcome {
                    ResolutionOutcome::ReusedStdlib { tokens_saved, .. }
                    | ResolutionOutcome::ReusedVault { tokens_saved, .. } => {
                        reused_count += 1;
                        total_tokens_saved += tokens_saved;
                    }
                    ResolutionOutcome::AdaptedAndPromoted { tokens_used, .. }
                    | ResolutionOutcome::GeneratedAndPromoted { tokens_used, .. } => {
                        total_tokens_used += tokens_used;
                    }
                }
                outcomes.push(outcome);
            }
        }

        // Assemble a rich, playable, 100% manually-editable scene deterministically
        let seed: u32 = prompt
            .bytes()
            .fold(1337u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
        let mut scene = match mode {
            SceneMode::D3 => procedural::generate_3d_adventure_scene(&title, seed),
            SceneMode::D2 => procedural::generate_2d_scene(&title, is_platformer),
        };

        // Apply prompt-aware atmospheric tinting
        if lower.contains("cyber") || lower.contains("neon") || lower.contains("espacio") {
            scene.ambient_color = [0.10, 0.08, 0.22, 1.0];
        } else if lower.contains("desierto") || lower.contains("desert") || lower.contains("volcan") {
            scene.ambient_color = [0.24, 0.16, 0.10, 1.0];
        }

        let reuse_percentage = if required_caps.is_empty() {
            100.0
        } else {
            (reused_count as f32 / required_caps.len() as f32) * 100.0
        };

        ZeroToHundredResult {
            spec,
            scene,
            outcomes,
            reuse_percentage,
            total_tokens_used,
            total_tokens_saved,
        }
    }
}

fn derive_title(prompt: &str) -> String {
    let words: Vec<&str> = prompt
        .split_whitespace()
        .filter(|w| w.len() > 2)
        .take(3)
        .collect();
    if words.is_empty() {
        "LuroGeneratedWorld".into()
    } else {
        words
            .into_iter()
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), c.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join("")
    }
}

fn ensure_strict_header(code: &str) -> String {
    let trimmed = code.trim();
    if trimmed.starts_with("--!strict") {
        trimmed.to_string()
    } else {
        format!("--!strict\n{trimmed}")
    }
}

fn slugify(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .take(32)
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

fn extract_tags(prompt: &str) -> Vec<String> {
    prompt
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .take(8)
        .map(ToString::to_string)
        .collect()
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
                None,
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
                tokens_saved: 750,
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

        let second = rbg
            .resolve(&mut vault, None, &req)
            .expect("second request should hit vault");
        assert_eq!(
            second,
            ResolutionOutcome::ReusedVault {
                asset_id: "vault.custom.grappling_hook_3d".into(),
                tokens_used: 0,
                tokens_saved: 650,
            }
        );
    }

    #[test]
    fn zero_to_hundred_director_builds_playable_3d_scene_with_zero_tokens() {
        let mut vault = VaultIndex::with_stdlib();
        let director = AiDirector::new(AiBudgetMode::ZeroCostLocal);
        let result = director.build_game_from_prompt(
            "Un juego de aventura 3D en ruinas neon con monedas y enemigos",
            &mut vault,
            None,
        );
        assert_eq!(result.spec.mode, SceneMode::D3);
        assert!(result.scene.entities.len() >= 10);
        assert_eq!(result.total_tokens_used, 0);
        assert!(result.reuse_percentage >= 80.0);
    }
}
