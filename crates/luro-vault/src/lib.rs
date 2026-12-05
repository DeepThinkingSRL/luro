//! Luro Vault — Local-first Semantic Asset & Capability Store.
//!
//! Phase 0 implements the official `manifest.toml` schema, in-memory/filesystem registry,
//! capability + lexical hybrid scoring, and automatic indexing of `luro-stdlib`.
//! Phase 5 upgrades the backing store to SQLite FTS5 + local ONNX embeddings.

use luro_core::SceneMode;
use luro_stdlib::{builtin_capabilities, CapabilityMode, ParameterSpec};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Vault I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid manifest.toml: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("Failed to serialize manifest.toml: {0}")]
    TomlSer(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Script,
    Prefab,
    Mesh,
    Sprite,
    Material,
    Shader,
    Audio,
    Template,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetOrigin {
    Stdlib,
    Community,
    AiGenerated,
    Manual,
}

/// Official `manifest.toml` format for every reusable asset or script in the Luro Vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetManifest {
    pub id: String,
    pub version: String,
    pub kind: AssetKind,
    pub mode: CapabilityMode,
    pub license: String,
    pub origin: AssetOrigin,
    pub verified: bool,
    pub summary: String,
    pub capabilities: Vec<String>,
    pub tags: Vec<String>,
    pub entry: String,
    pub parameters: BTreeMap<String, ParameterSpec>,
}

impl AssetManifest {
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, VaultError> {
        let raw = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&raw)?)
    }

    pub fn save_to_file(&self, path: impl AsRef<Path>) -> Result<(), VaultError> {
        let raw = toml::to_string_pretty(self)?;
        std::fs::write(path, raw)?;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct VaultQuery {
    pub text: String,
    pub required_capabilities: Vec<String>,
    pub scene_mode: Option<SceneMode>,
    pub kind: Option<AssetKind>,
}

impl VaultQuery {
    pub fn from_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            required_capabilities: Vec::new(),
            scene_mode: None,
            kind: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolutionTier {
    /// Exact deterministic match in `luro-stdlib` (0 AI tokens).
    StdlibReuse,
    /// High-confidence match in Luro Vault (0 AI tokens).
    VaultReuse,
    /// Partial match: adapt/patch existing asset instead of generating from scratch.
    VaultAdapt,
    /// No suitable match found: generate once, validate, and promote to Vault.
    GenerateOnce,
}

#[derive(Debug, Clone)]
pub struct VaultMatch {
    pub manifest: AssetManifest,
    pub score: f32,
    pub tier: ResolutionTier,
}

/// Local-first Vault index seeded with `luro-stdlib`.
#[derive(Debug, Default)]
pub struct VaultIndex {
    entries: BTreeMap<String, AssetManifest>,
}

impl VaultIndex {
    pub fn with_stdlib() -> Self {
        let mut index = Self::default();
        for cap in builtin_capabilities() {
            index.register(AssetManifest {
                id: cap.id.clone(),
                version: cap.version,
                kind: AssetKind::Script,
                mode: cap.mode,
                license: "MIT".into(),
                origin: AssetOrigin::Stdlib,
                verified: true,
                summary: cap.summary,
                capabilities: cap.capabilities,
                tags: cap.tags,
                entry: format!("stdlib://{}.luau", cap.id),
                parameters: cap.parameters,
            });
        }
        index
    }

    pub fn register(&mut self, manifest: AssetManifest) {
        self.entries.insert(manifest.id.clone(), manifest);
    }

    pub fn get(&self, id: &str) -> Option<&AssetManifest> {
        self.entries.get(id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Hybrid capability + lexical search (upgraded with FTS5 + ONNX vectors in Phase 5).
    pub fn search(&self, query: &VaultQuery) -> Vec<VaultMatch> {
        let query_tokens = tokenize(&query.text);
        let req_caps: HashSet<String> = query
            .required_capabilities
            .iter()
            .map(|c| c.to_lowercase())
            .collect();

        let mut matches = Vec::new();

        for manifest in self.entries.values() {
            if let Some(scene_mode) = query.scene_mode {
                if !manifest.mode.matches_scene(scene_mode) {
                    continue;
                }
            }
            if let Some(kind) = query.kind {
                if manifest.kind != kind {
                    continue;
                }
            }

            let score = compute_match_score(manifest, &query_tokens, &req_caps);
            if score <= 0.05 {
                continue;
            }

            let tier = classify_tier(manifest.origin, score);
            matches.push(VaultMatch {
                manifest: manifest.clone(),
                score,
                tier,
            });
        }

        matches.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.manifest.id.cmp(&b.manifest.id))
        });
        matches
    }
}

fn classify_tier(origin: AssetOrigin, score: f32) -> ResolutionTier {
    if score >= 0.70 {
        match origin {
            AssetOrigin::Stdlib => ResolutionTier::StdlibReuse,
            _ => ResolutionTier::VaultReuse,
        }
    } else if score >= 0.40 {
        ResolutionTier::VaultAdapt
    } else {
        ResolutionTier::GenerateOnce
    }
}

fn compute_match_score(
    manifest: &AssetManifest,
    query_tokens: &HashSet<String>,
    req_caps: &HashSet<String>,
) -> f32 {
    let mut doc_tokens = HashSet::new();
    for token in tokenize(&manifest.summary) {
        doc_tokens.insert(token);
    }
    for tag in &manifest.tags {
        for token in tokenize(tag) {
            doc_tokens.insert(token);
        }
    }
    for cap in &manifest.capabilities {
        for token in tokenize(cap) {
            doc_tokens.insert(token);
        }
    }

    let cap_score = if req_caps.is_empty() {
        0.0
    } else {
        let cap_set: HashSet<String> = manifest
            .capabilities
            .iter()
            .map(|c| c.to_lowercase())
            .collect();
        let hits = req_caps.intersection(&cap_set).count() as f32;
        hits / req_caps.len() as f32
    };

    let lexical_score = if query_tokens.is_empty() {
        0.0
    } else {
        let hits = query_tokens.intersection(&doc_tokens).count() as f32;
        (hits / query_tokens.len() as f32).min(1.0)
    };

    if req_caps.is_empty() {
        lexical_score
    } else if query_tokens.is_empty() {
        cap_score
    } else {
        (cap_score * 0.65 + lexical_score * 0.35).min(1.0)
    }
}

fn tokenize(input: &str) -> HashSet<String> {
    const STOPWORDS: &[&str] = &[
        "el", "la", "los", "las", "un", "una", "en", "de", "del", "para", "por", "con", "que",
        "the", "a", "an", "in", "of", "for", "with", "to", "and", "or", "script",
    ];
    input
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 2 && !STOPWORDS.contains(w))
        .map(ToString::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_3d_movement_in_stdlib_with_zero_ai() {
        let vault = VaultIndex::with_stdlib();
        let mut query = VaultQuery::from_text("mover personaje en mundo 3d tercera persona");
        query.scene_mode = Some(SceneMode::D3);

        let results = vault.search(&query);
        assert!(!results.is_empty());
        assert_eq!(results[0].manifest.id, "luro.movement.tps_3d");
        assert_eq!(results[0].tier, ResolutionTier::StdlibReuse);
    }
}
