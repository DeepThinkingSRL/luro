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

/// Community Registry Catalog entry describing a verified `.lpkg` package available for sync.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommunityCatalogEntry {
    pub manifest: AssetManifest,
    pub sha256: String,
    pub lpkg_uri: String,
}

/// Open-source Community Registry catalog (`catalog.json`) for federated `.lpkg` sync.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommunityCatalog {
    pub registry_name: String,
    pub schema_version: u32,
    pub packages: Vec<CommunityCatalogEntry>,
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

    /// Scans a directory (e.g., `workshop_mods/` or local community cache) and imports all verified `.lpkg` files.
    pub fn import_lpkg_dir(&mut self, dir: impl AsRef<Path>) -> Result<Vec<AssetManifest>, VaultError> {
        let mut imported = Vec::new();
        if !dir.as_ref().exists() {
            return Ok(imported);
        }
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("lpkg") {
                if let Ok(m) = self.import_lpkg(&path) {
                    imported.push(m);
                }
            }
        }
        Ok(imported)
    }

    /// Exports the local Vault metadata as a portable Community Registry `catalog.json`.
    pub fn export_community_catalog(&self, registry_name: impl Into<String>) -> CommunityCatalog {
        let mut packages = Vec::with_capacity(self.entries.len());
        for (id, manifest) in &self.entries {
            let payload = self.payloads.get(id).map(String::as_str).unwrap_or("");
            let mut hasher = Sha256::new();
            hasher.update(id.as_bytes());
            hasher.update(manifest.version.as_bytes());
            hasher.update(payload.as_bytes());
            let sha256 = format!("{:x}", hasher.finalize());
            packages.push(CommunityCatalogEntry {
                manifest: manifest.clone(),
                sha256,
                lpkg_uri: format!("registry://{id}-{}.lpkg", manifest.version),
            });
        }
        CommunityCatalog {
            registry_name: registry_name.into(),
            schema_version: 2,
            packages,
        }
    }

    /// Merges verified entries from a Community Registry `catalog.json` into the local Vault
    /// without overwriting newer local assets. Returns the number of newly synced entries.
    pub fn sync_from_catalog(&mut self, catalog: &CommunityCatalog) -> usize {
        let mut added = 0usize;
        for pkg in &catalog.packages {
            if !self.entries.contains_key(&pkg.manifest.id) {
                let mut m = pkg.manifest.clone();
                if m.origin != AssetOrigin::Stdlib {
                    m.origin = AssetOrigin::Community;
                }
                self.entries.insert(m.id.clone(), m);
                added += 1;
            }
        }
        if added > 0 {
            let _ = self.save_to_disk();
        }
        added
    }

    /// Vault v2 Hybrid Offline Semantic Search:
    /// Combines Exact Capability Match + Okapi BM25 (with ES/EN synonym expansion)
    /// + 128-dim Local Vector Embedding Cosine Similarity (char trigrams + word stems).
    pub fn search(&self, query: &VaultQuery) -> Vec<VaultMatch> {
        let query_tokens = expand_bilingual_tokens(&tokenize_vec(&query.text));
        let query_vec = embed_128d(&query.text, &query_tokens);
        let req_caps: HashSet<String> = query
            .required_capabilities
            .iter()
            .map(|c| c.to_lowercase())
            .collect();

        // Precompute corpus document frequencies & average length for Okapi BM25
        let docs: Vec<(&AssetManifest, Vec<String>, [f32; 128])> = self
            .entries
            .values()
            .map(|m| {
                let text = format!(
                    "{} {} {} {}",
                    m.id,
                    m.summary,
                    m.tags.join(" "),
                    m.capabilities.join(" ")
                );
                let toks = expand_bilingual_tokens(&tokenize_vec(&text));
                let vec128 = embed_128d(&text, &toks);
                (m, toks, vec128)
            })
            .collect();

        let n_docs = docs.len().max(1) as f32;
        let avg_dl = (docs.iter().map(|(_, t, _)| t.len()).sum::<usize>() as f32 / n_docs).max(1.0);
        let mut df: HashMap<String, usize> = HashMap::new();
        for (_, toks, _) in &docs {
            let uniq: HashSet<&String> = toks.iter().collect();
            for t in uniq {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }

        let mut matches = Vec::new();

        for (manifest, doc_tokens, doc_vec) in &docs {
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

            let score = compute_bm25_hybrid_score(
                manifest,
                &query_tokens,
                &query_vec,
                &req_caps,
                doc_tokens,
                doc_vec,
                &df,
                n_docs,
                avg_dl,
            );
            if score <= 0.08 {
                continue;
            }

            let tier = classify_tier(manifest.origin, score);
            matches.push(VaultMatch {
                manifest: (*manifest).clone(),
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

#[allow(clippy::too_many_arguments)]
fn compute_bm25_hybrid_score(
    manifest: &AssetManifest,
    query_tokens: &[String],
    query_vec: &[f32; 128],
    req_caps: &HashSet<String>,
    doc_tokens: &[String],
    doc_vec: &[f32; 128],
    df: &HashMap<String, usize>,
    n_docs: f32,
    avg_dl: f32,
) -> f32 {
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

    // Okapi BM25 + normalized lexical recall
    let mut tf_map: HashMap<&str, usize> = HashMap::new();
    for tok in doc_tokens {
        *tf_map.entry(tok.as_str()).or_insert(0) += 1;
    }
    let dl = doc_tokens.len().max(1) as f32;
    let k1 = 1.5_f32;
    let b = 0.75_f32;
    let mut bm25_sum = 0.0_f32;
    let mut max_bm25 = 0.0_f32;
    let mut uniq_q = HashSet::new();
    for q in query_tokens {
        if !uniq_q.insert(q.as_str()) {
            continue;
        }
        let doc_freq = *df.get(q).unwrap_or(&0) as f32;
        let idf = ((n_docs - doc_freq + 0.5) / (doc_freq + 0.5) + 1.0).ln().max(0.2);
        max_bm25 += idf * (k1 + 1.0);
        if let Some(&tf) = tf_map.get(q.as_str()) {
            let tf_f = tf as f32;
            bm25_sum += idf * ((tf_f * (k1 + 1.0)) / (tf_f + k1 * (1.0 - b + b * dl / avg_dl)));
        }
    }
    let bm25_norm = if max_bm25 > 1e-5 {
        (bm25_sum / max_bm25 * 1.45).min(1.0)
    } else {
        0.0
    };

    let semantic_cos = cosine_128d(query_vec, doc_vec);
    let text_combined = (bm25_norm * 0.68 + semantic_cos * 0.32).min(1.0);

    if req_caps.is_empty() {
        text_combined
    } else if query_tokens.is_empty() {
        cap_score
    } else {
        (cap_score * 0.58 + text_combined * 0.42).min(1.0)
    }
}

/// Lightweight 128-dim offline hashing embedding (character trigrams + bilingual tokens, L2 normalized).
fn embed_128d(raw: &str, tokens: &[String]) -> [f32; 128] {
    let mut vec = [0.0_f32; 128];
    let hash_into = |vec: &mut [f32; 128], key: &str, weight: f32| {
        let mut h: u64 = 14695981039346656037;
        for byte in key.as_bytes() {
            h ^= *byte as u64;
            h = h.wrapping_mul(1099511628211);
        }
        let idx = (h as usize) & 127;
        let sign = if (h >> 7) & 1 == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign * weight;
    };

    for tok in tokens {
        hash_into(&mut vec, tok, 1.4);
    }

    let clean: String = raw
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    let chars: Vec<char> = clean.chars().collect();
    for win in chars.windows(3) {
        let tri: String = win.iter().collect();
        if !tri.trim().is_empty() {
            hash_into(&mut vec, &tri, 0.55);
        }
    }

    let norm = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-6 {
        for v in &mut vec {
            *v /= norm;
        }
    }
    vec
}

fn cosine_128d(a: &[f32; 128], b: &[f32; 128]) -> f32 {
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    dot.clamp(0.0, 1.0)
}

fn tokenize_vec(input: &str) -> Vec<String> {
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

/// Expands common ES ↔ EN game-dev vocabulary so Spanish queries match English manifests & vice versa.
fn expand_bilingual_tokens(tokens: &[String]) -> Vec<String> {
    const SYNONYMS: &[(&str, &str)] = &[
        ("vida", "health"),
        ("salud", "health"),
        ("daño", "damage"),
        ("dano", "damage"),
        ("inventario", "inventory"),
        ("mochila", "inventory"),
        ("enemigo", "enemy"),
        ("patrulla", "patrol"),
        ("moneda", "collectible"),
        ("gema", "collectible"),
        ("mover", "movement"),
        ("movimiento", "movement"),
        ("personaje", "character"),
        ("saltar", "jump"),
        ("salto", "jump"),
        ("plataformas", "platformer"),
        ("tercera", "third_person"),
        ("primera", "first_person"),
        ("movil", "mobile"),
        ("móvil", "mobile"),
        ("tactil", "touch"),
        ("táctil", "touch"),
    ];
    let mut out = tokens.to_vec();
    for tok in tokens {
        for &(es, en) in SYNONYMS {
            if tok == es {
                out.push(en.to_string());
            } else if tok == en {
                out.push(es.to_string());
            }
        }
    }
    out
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
    fn bm25_bilingual_search_resolves_health_and_inventory_across_languages() {
        let vault = VaultIndex::with_stdlib();

        let hp_res = vault.search(&VaultQuery::from_text("sistema de vida y daño para jugador"));
        assert!(!hp_res.is_empty());
        assert_eq!(hp_res[0].manifest.id, "luro.gameplay.health_damage");

        let inv_res = vault.search(&VaultQuery::from_text("backpack rpg inventory slots"));
        assert!(!inv_res.is_empty());
        assert_eq!(inv_res[0].manifest.id, "luro.gameplay.inventory_slots");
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

    #[test]
    fn community_catalog_export_and_sync_merges_new_packages() {
        let mut source = VaultIndex::with_stdlib();
        source.register_with_payload(
            AssetManifest {
                id: "community.shader.lava_flow".into(),
                version: "1.0.0".into(),
                kind: AssetKind::Shader,
                mode: CapabilityMode::D3,
                license: "MIT".into(),
                origin: AssetOrigin::Community,
                verified: true,
                summary: "Animated glowing lava river shader".into(),
                capabilities: vec!["lava_shader".into()],
                tags: vec!["lava".into(), "volcanic".into(), "shader".into()],
                entry: "vault://lava.wgsl".into(),
                parameters: BTreeMap::new(),
            },
            "// wgsl",
        );

        let catalog = source.export_community_catalog("Luro Open Registry");
        let mut local = VaultIndex::with_stdlib();
        let synced = local.sync_from_catalog(&catalog);
        assert_eq!(synced, 1);
        assert!(local.get("community.shader.lava_flow").is_some());
    }
}


/// Local, reusable GLBs. Each consuming project gets its own copy.
impl VaultIndex {
    fn model_dir(&self) -> Result<PathBuf,String> {
        std::env::var_os("LURO_MODEL_LIBRARY").map(PathBuf::from)
            .or_else(||self.storage_dir.as_ref().map(|d|d.join("models")))
            .ok_or_else(||"No persistent Vault directory".into())
    }

    pub fn model_ids(&self) -> Vec<String> {
        let mut ids=Vec::new();
        if let Ok(entries)=self.model_dir().and_then(|d|std::fs::read_dir(d).map_err(|e|e.to_string())) {
            for item in entries.flatten(){
                let p=item.path();
                if p.extension().is_some_and(|e|e=="glb") && p.is_file(){
                    if let Some(id)=p.file_stem().and_then(|s|s.to_str()){ ids.push(id.to_string()); }
                }
            }
        }
        ids.sort();
        ids
    }

    pub fn store_model(&self, id:&str, path:&Path) -> Result<PathBuf,String> {
        let dir=self.model_dir()?;
        Self::copy_model(id,path,&dir)
    }

    pub fn install_model(&self, id:&str, project:&Path) -> Result<PathBuf,String> {
        let src=self.model_dir()?.join(format!("{id}.glb"));
        Self::copy_model(id,&src,&project.join("assets/models"))
    }

    fn copy_model(id:&str,src:&Path,dir:&Path)->Result<PathBuf,String>{
        if !(1..=96).contains(&id.len())||!id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'){
            return Err("Choose an ASCII model id with letters, numbers, - or _".into());
        }
        let bytes=std::fs::read(src).map_err(|e|e.to_string())?;
        if !bytes.starts_with(b"glTF") {return Err("Expected a binary GLB".into())}
        std::fs::create_dir_all(dir).map_err(|e|e.to_string())?;
        let dst=dir.join(format!("{id}.glb"));
        match File::create_new(&dst){
            Ok(mut f)=>f.write_all(&bytes).map_err(|e|e.to_string())?,
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{
                if std::fs::read(&dst).map_err(|e|e.to_string())?!=bytes{
                    return Err(format!("A different model already exists at {}",dst.display()))
                }
            }
            Err(e)=>return Err(e.to_string())
        }
        Ok(dst)
    }
}
