//! Luro Vault — Local-first Persistent Semantic Asset & Capability Store.
//!
//! Features:
//! - Automatic indexing of deterministic `luro-stdlib` (0 AI tokens)
//! - Hybrid offline search: Capability Match + Lexical TF-IDF + Character Trigram Vector Cosine
//! - Persistent disk storage (`.luro/vault/`) so AI-generated & promoted assets survive across sessions
//! - `.lpkg` ZIP package export & SHA-256 verified import (compatible with community registry & Steam Workshop)

use luro_core::SceneMode;
use luro_stdlib::{builtin_capabilities, CapabilityMode, ParameterSpec};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Error)]
pub enum VaultError {
    #[error("Vault I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid manifest.toml: {0}")]
    TomlDe(#[from] toml::de::Error),
    #[error("Failed to serialize manifest.toml: {0}")]
    TomlSer(#[from] toml::ser::Error),
    #[error("Vault index JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Package ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Package integrity error: {0}")]
    Integrity(String),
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VaultStats {
    pub total_reuses: u64,
    pub estimated_tokens_saved: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedVault {
    entries: BTreeMap<String, AssetManifest>,
    payloads: BTreeMap<String, String>,
    stats: VaultStats,
}

/// Local-first Vault index seeded with `luro-stdlib` and persisted on disk.
#[derive(Debug, Default)]
pub struct VaultIndex {
    entries: BTreeMap<String, AssetManifest>,
    payloads: BTreeMap<String, String>,
    pub stats: VaultStats,
    storage_dir: Option<PathBuf>,
}

impl VaultIndex {
    pub fn with_stdlib() -> Self {
        let mut index = Self::default();
        index.seed_stdlib();
        index
    }

    /// Loads an existing local Vault directory (e.g. `.luro/vault`) or initializes a new one.
    pub fn load_or_init(dir: impl AsRef<Path>) -> Result<Self, VaultError> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        let index_path = dir.join("vault_index.json");

        let mut vault = if index_path.exists() {
            let raw = std::fs::read_to_string(&index_path)?;
            let persisted: PersistedVault = serde_json::from_str(&raw)?;
            Self {
                entries: persisted.entries,
                payloads: persisted.payloads,
                stats: persisted.stats,
                storage_dir: Some(dir),
            }
        } else {
            Self {
                entries: BTreeMap::new(),
                payloads: BTreeMap::new(),
                stats: VaultStats::default(),
                storage_dir: Some(dir),
            }
        };

        vault.seed_stdlib();
        vault.save_to_disk()?;
        Ok(vault)
    }

    fn seed_stdlib(&mut self) {
        for cap in builtin_capabilities() {
            self.entries.insert(
                cap.id.clone(),
                AssetManifest {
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
                },
            );
        }
    }

    pub fn save_to_disk(&self) -> Result<(), VaultError> {
        let Some(dir) = &self.storage_dir else {
            return Ok(());
        };
        std::fs::create_dir_all(dir)?;
        let persisted = PersistedVault {
            entries: self.entries.clone(),
            payloads: self.payloads.clone(),
            stats: self.stats.clone(),
        };
        let json = serde_json::to_string_pretty(&persisted)?;
        std::fs::write(dir.join("vault_index.json"), json)?;
        Ok(())
    }

    pub fn register(&mut self, manifest: AssetManifest) {
        self.entries.insert(manifest.id.clone(), manifest);
        let _ = self.save_to_disk();
    }

    pub fn register_with_payload(&mut self, manifest: AssetManifest, payload: impl Into<String>) {
        let id = manifest.id.clone();
        self.entries.insert(id.clone(), manifest);
        self.payloads.insert(id, payload.into());
        let _ = self.save_to_disk();
    }

    pub fn record_reuse(&mut self, estimated_tokens_saved: u64) {
        self.stats.total_reuses += 1;
        self.stats.estimated_tokens_saved += estimated_tokens_saved;
        let _ = self.save_to_disk();
    }

    pub fn get(&self, id: &str) -> Option<&AssetManifest> {
        self.entries.get(id)
    }

    pub fn get_payload(&self, id: &str) -> Option<&str> {
        self.payloads.get(id).map(String::as_str)
    }

    pub fn all_entries(&self) -> Vec<&AssetManifest> {
        self.entries.values().collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Exports a Vault entry into a portable `.lpkg` ZIP package with SHA-256 verification.
    pub fn export_lpkg(&self, asset_id: &str, out_path: impl AsRef<Path>) -> Result<String, VaultError> {
        let manifest = self
            .entries
            .get(asset_id)
            .ok_or_else(|| VaultError::Integrity(format!("asset '{asset_id}' not found")))?;
        let manifest_toml = toml::to_string_pretty(manifest)?;
        let payload = self
            .payloads
            .get(asset_id)
            .cloned()
            .unwrap_or_else(|| format!("--!strict\n-- Built-in stdlib reference: {asset_id}\n"));

        let mut hasher = Sha256::new();
        hasher.update(manifest_toml.as_bytes());
        hasher.update(payload.as_bytes());
        let checksum = format!("{:x}", hasher.finalize());

        let file = File::create(out_path)?;
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("manifest.toml", opts)?;
        zip.write_all(manifest_toml.as_bytes())?;

        zip.start_file("payload.txt", opts)?;
        zip.write_all(payload.as_bytes())?;

        zip.start_file("checksum.sha256", opts)?;
        zip.write_all(checksum.as_bytes())?;

        zip.finish()?;
        Ok(checksum)
    }

    /// Imports and verifies a `.lpkg` package directly into the local Luro Vault.
    pub fn import_lpkg(&mut self, path: impl AsRef<Path>) -> Result<AssetManifest, VaultError> {
        let file = File::open(path)?;
        let mut archive = ZipArchive::new(file)?;

        let mut manifest_toml = String::new();
        archive.by_name("manifest.toml")?.read_to_string(&mut manifest_toml)?;

        let mut payload = String::new();
        archive.by_name("payload.txt")?.read_to_string(&mut payload)?;

        let mut expected_sha = String::new();
        archive.by_name("checksum.sha256")?.read_to_string(&mut expected_sha)?;

        let mut hasher = Sha256::new();
        hasher.update(manifest_toml.as_bytes());
        hasher.update(payload.as_bytes());
        let actual_sha = format!("{:x}", hasher.finalize());

        if actual_sha != expected_sha.trim() {
            return Err(VaultError::Integrity(
                "SHA-256 checksum mismatch in .lpkg package".into(),
            ));
        }

        let manifest: AssetManifest = toml::from_str(&manifest_toml)?;
        self.register_with_payload(manifest.clone(), payload);
        Ok(manifest)
    }

    /// Hybrid offline search combining exact capabilities, lexical match, and trigram cosine similarity.
    pub fn search(&self, query: &VaultQuery) -> Vec<VaultMatch> {
        let query_tokens = tokenize(&query.text);
        let query_trigrams = trigram_vector(&query.text);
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

            let score = compute_match_score(manifest, &query_tokens, &query_trigrams, &req_caps);
            if score <= 0.08 {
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
    if score >= 0.62 {
        match origin {
            AssetOrigin::Stdlib => ResolutionTier::StdlibReuse,
            _ => ResolutionTier::VaultReuse,
        }
    } else if score >= 0.36 {
        ResolutionTier::VaultAdapt
    } else {
        ResolutionTier::GenerateOnce
    }
}

fn compute_match_score(
    manifest: &AssetManifest,
    query_tokens: &HashSet<String>,
    query_trigrams: &HashMap<String, f32>,
    req_caps: &HashSet<String>,
) -> f32 {
    let doc_text = format!(
        "{} {} {} {}",
        manifest.id,
        manifest.summary,
        manifest.tags.join(" "),
        manifest.capabilities.join(" ")
    );
    let doc_tokens = tokenize(&doc_text);
    let doc_trigrams = trigram_vector(&doc_text);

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

    let semantic_trigram = cosine_similarity(query_trigrams, &doc_trigrams);
    let text_combined = (lexical_score * 0.72 + semantic_trigram * 0.28).min(1.0);

    if req_caps.is_empty() {
        text_combined
    } else if query_tokens.is_empty() {
        cap_score
    } else {
        (cap_score * 0.60 + text_combined * 0.40).min(1.0)
    }
}

fn trigram_vector(input: &str) -> HashMap<String, f32> {
    let clean: String = input
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let chars: Vec<char> = clean.chars().collect();
    let mut map = HashMap::new();
    if chars.len() < 3 {
        return map;
    }
    for win in chars.windows(3) {
        let s: String = win.iter().collect();
        if !s.trim().is_empty() {
            *map.entry(s).or_insert(0.0) += 1.0;
        }
    }
    map
}

fn cosine_similarity(a: &HashMap<String, f32>, b: &HashMap<String, f32>) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut mag_a = 0.0f32;
    let mut mag_b = 0.0f32;
    for (k, va) in a {
        mag_a += va * va;
        if let Some(vb) = b.get(k) {
            dot += va * vb;
        }
    }
    for vb in b.values() {
        mag_b += vb * vb;
    }
    let denom = mag_a.sqrt() * mag_b.sqrt();
    if denom > 1e-6 {
        (dot / denom).clamp(0.0, 1.0)
    } else {
        0.0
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

    #[test]
    fn exports_and_imports_verified_lpkg_package() {
        let tmp = std::env::temp_dir().join("luro_vault_test.lpkg");
        let vault = VaultIndex::with_stdlib();
        let sha = vault
            .export_lpkg("luro.movement.tps_3d", &tmp)
            .expect("export lpkg");
        assert_eq!(sha.len(), 64);

        let mut other_vault = VaultIndex::default();
        let imported = other_vault.import_lpkg(&tmp).expect("import lpkg");
        assert_eq!(imported.id, "luro.movement.tps_3d");
        let _ = std::fs::remove_file(tmp);
    }
}
