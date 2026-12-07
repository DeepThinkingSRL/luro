//! Remote CDN Content Streaming & Modular `.lpak` v3 Pack Cache (Sprint v5.6).
//!
//! Enables live updates to card catalogs, balance patches, locales, cosmetics, and expansions
//! without reinstalling the game binary:
//! - Versioned `content_manifest.json` with SHA-256 verification per modular `.lpak` v3 archive
//! - Differential sync (downloads only missing, outdated, or corrupted packs)
//! - Active-match version pinning (`pin_active_match`) so live balance patches NEVER desync
//!   or overwrite assets used by matches currently in progress (Non-Negotiable Principle #12).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

/// Semantic category of a modular `.lpak` v3 content archive.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContentPackKind {
    CoreCatalog,
    Expansion(String),
    Locale(String),
    BoardCosmetic(String),
    AudioVoices(String),
}

/// Metadata entry inside `content_manifest.json` describing one downloadable `.lpak` v3 pack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentPackRecord {
    pub pack_id: String,
    pub kind: ContentPackKind,
    pub version: u32,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    pub required: bool,
}

/// Versioned remote content manifest served from S3/CDN (`GET /api/v1/content/manifest`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentManifestV3 {
    pub manifest_version: u32,
    pub ruleset_version: u32,
    pub catalog_version: u32,
    pub packs: Vec<ContentPackRecord>,
}

impl ContentManifestV3 {
    pub fn to_json_pretty(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        serde_json::from_str(raw).map_err(|e| e.to_string())
    }
}

/// Summary returned after syncing a local `CdnPackCache` against a remote `ContentManifestV3`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CdnSyncReport {
    pub manifest_version: u32,
    pub already_cached: usize,
    pub downloaded: usize,
    pub bytes_downloaded: u64,
    pub pruned_old_packs: usize,
    pub preserved_pinned_packs: usize,
}

/// Computes lowercase hex SHA-256 of any byte slice.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Builds a modular `.lpak` v3 compressed archive from in-memory `(entry_path -> bytes)` files,
/// writing it to `out_path` and returning its verified `ContentPackRecord`.
pub fn pack_modular_lpak_v3(
    pack_id: impl Into<String>,
    kind: ContentPackKind,
    version: u32,
    cdn_url: impl Into<String>,
    required: bool,
    entries: &BTreeMap<String, Vec<u8>>,
    out_path: &Path,
) -> Result<ContentPackRecord, String> {
    let pack_id_s = pack_id.into();
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }

    let file = File::create(out_path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let meta = serde_json::json!({
        "format": "lpak-v3",
        "pack_id": pack_id_s,
        "kind": kind,
        "version": version,
        "entry_count": entries.len(),
    });
    zip.start_file("pack_meta.json", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(serde_json::to_string_pretty(&meta).unwrap_or_default().as_bytes())
        .map_err(|e| e.to_string())?;

    for (rel_path, data) in entries {
        zip.start_file(rel_path, opts).map_err(|e| e.to_string())?;
        zip.write_all(data).map_err(|e| e.to_string())?;
    }
    zip.finish().map_err(|e| e.to_string())?;

    let raw = fs::read(out_path).map_err(|e| e.to_string())?;
    Ok(ContentPackRecord {
        pack_id: pack_id_s,
        kind,
        version,
        url: cdn_url.into(),
        sha256: sha256_hex(&raw),
        bytes: raw.len() as u64,
        required,
    })
}

/// Persistent local CDN pack cache with SHA-256 verification and active-match version pinning.
#[derive(Debug, Clone)]
pub struct CdnPackCache {
    pub cache_dir: PathBuf,
    /// `match_id -> pinned manifest_version` protecting live games from mid-match hot-patch eviction.
    active_match_pins: BTreeMap<String, u32>,
    /// `(pack_id, version) -> local file path`
    installed: BTreeMap<(String, u32), PathBuf>,
    /// `manifest_version -> set of (pack_id, version)` belonging to that manifest snapshot.
    manifest_snapshots: BTreeMap<u32, BTreeSet<(String, u32)>>,
}

impl CdnPackCache {
    pub fn open(cache_dir: impl AsRef<Path>) -> Result<Self, String> {
        let dir = cache_dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Self {
            cache_dir: dir,
            active_match_pins: BTreeMap::new(),
            installed: BTreeMap::new(),
            manifest_snapshots: BTreeMap::new(),
        })
    }

    pub fn pack_file_path(&self, pack_id: &str, version: u32) -> PathBuf {
        let safe: String = pack_id
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        self.cache_dir.join(format!("{safe}_v{version}.lpak"))
    }

    /// Pins a live match to `manifest_version` so its packs are never pruned until the match concludes.
    pub fn pin_active_match(&mut self, match_id: impl Into<String>, manifest_version: u32) {
        self.active_match_pins.insert(match_id.into(), manifest_version);
    }

    /// Releases a match's version pin once the match finishes.
    pub fn unpin_active_match(&mut self, match_id: &str) {
        self.active_match_pins.remove(match_id);
    }

    pub fn is_pack_verified_locally(&self, rec: &ContentPackRecord) -> bool {
        let p = self.pack_file_path(&rec.pack_id, rec.version);
        let Ok(raw) = fs::read(&p) else {
            return false;
        };
        raw.len() as u64 == rec.bytes && sha256_hex(&raw) == rec.sha256
    }

    /// Returns the minimal differential list of packs that need downloading for `manifest`.
    pub fn diff_needed<'a>(
        &self,
        manifest: &'a ContentManifestV3,
        include_optional: bool,
    ) -> Vec<&'a ContentPackRecord> {
        manifest
            .packs
            .iter()
            .filter(|rec| (rec.required || include_optional) && !self.is_pack_verified_locally(rec))
            .collect()
    }

    /// Verifies cryptographic SHA-256 and installs `bytes` atomically into the local cache.
    pub fn install_pack_bytes(
        &mut self,
        rec: &ContentPackRecord,
        bytes: &[u8],
    ) -> Result<PathBuf, String> {
        let actual = sha256_hex(bytes);
        if actual != rec.sha256 {
            return Err(format!(
                "SHA-256 mismatch for pack '{}' v{}: expected {}, got {}",
                rec.pack_id, rec.version, rec.sha256, actual
            ));
        }
        let dest = self.pack_file_path(&rec.pack_id, rec.version);
        let tmp = dest.with_extension("lpak.tmp");
        fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
        self.installed
            .insert((rec.pack_id.clone(), rec.version), dest.clone());
        Ok(dest)
    }

    /// Synchronizes local cache with `manifest` using `fetcher`, then safely prunes obsolete
    /// unpinned versions while preserving any pack needed by active pinned matches!
    pub fn sync_with_fetcher<F>(
        &mut self,
        manifest: &ContentManifestV3,
        include_optional: bool,
        mut fetcher: F,
    ) -> Result<CdnSyncReport, String>
    where
        F: FnMut(&ContentPackRecord) -> Result<Vec<u8>, String>,
    {
        let mut report = CdnSyncReport {
            manifest_version: manifest.manifest_version,
            ..Default::default()
        };

        let mut snap_set = BTreeSet::new();
        for rec in &manifest.packs {
            if !rec.required && !include_optional {
                continue;
            }
            snap_set.insert((rec.pack_id.clone(), rec.version));
            if self.is_pack_verified_locally(rec) {
                let p = self.pack_file_path(&rec.pack_id, rec.version);
                self.installed.insert((rec.pack_id.clone(), rec.version), p);
                report.already_cached += 1;
            } else {
                let bytes = fetcher(rec)?;
                report.bytes_downloaded += bytes.len() as u64;
                self.install_pack_bytes(rec, &bytes)?;
                report.downloaded += 1;
            }
        }
        self.manifest_snapshots
            .insert(manifest.manifest_version, snap_set);

        // Compute protected pack keys: latest manifest + every pinned active match's manifest!
        let mut protected: BTreeSet<(String, u32)> = BTreeSet::new();
        if let Some(latest) = self.manifest_snapshots.get(&manifest.manifest_version) {
            protected.extend(latest.iter().cloned());
        }
        for pinned_ver in self.active_match_pins.values() {
            if let Some(pin_set) = self.manifest_snapshots.get(pinned_ver) {
                for key in pin_set {
                    if protected.insert(key.clone()) {
                        report.preserved_pinned_packs += 1;
                    }
                }
            }
        }

        // Safely prune only truly obsolete unpinned packs
        let obsolete: Vec<(String, u32)> = self
            .installed
            .keys()
            .filter(|k| !protected.contains(*k))
            .cloned()
            .collect();
        for key in obsolete {
            if let Some(path) = self.installed.remove(&key) {
                let _ = fs::remove_file(path);
                report.pruned_old_packs += 1;
            }
        }

        Ok(report)
    }

    /// Production HTTPS fetcher backed by `ureq` (TLS) for downloading `.lpak` v3 packs from S3/CDN.
    pub fn download_https_pack(rec: &ContentPackRecord) -> Result<Vec<u8>, String> {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        let resp = agent
            .get(&rec.url)
            .call()
            .map_err(|e| format!("CDN download failed for '{}': {e}", rec.url))?;
        let mut buf = Vec::with_capacity(rec.bytes.min(32 * 1024 * 1024) as usize);
        resp.into_reader()
            .read_to_end(&mut buf)
            .map_err(|e| format!("CDN read error for '{}': {e}", rec.url))?;
        Ok(buf)
    }

    /// Reads an asset/catalog entry directly from a cached modular `.lpak` v3 archive.
    pub fn read_entry(&self, pack_id: &str, version: u32, entry_path: &str) -> Result<Vec<u8>, String> {
        let path = self.pack_file_path(pack_id, version);
        let file = File::open(&path).map_err(|e| format!("missing pack {}: {e}", path.display()))?;
        let mut archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
        let mut entry = archive.by_name(entry_path).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        entry.read_to_end(&mut out).map_err(|e| e.to_string())?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cdn_lpak_v3_sync_verifies_sha256_and_protects_pinned_active_matches() {
        let root = std::env::temp_dir().join(format!("luro_cdn_v3_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let origin_dir = root.join("cdn_origin");
        let cache_dir = root.join("client_cache");

        // Build v1 CoreCatalog pack on mock CDN origin
        let v1_path = origin_dir.join("core_v1.lpak");
        let v1_rec = pack_modular_lpak_v3(
            "core_catalog",
            ContentPackKind::CoreCatalog,
            1,
            "https://cdn.eternum.gg/core_v1.lpak",
            true,
            &BTreeMap::from([("cards.json".into(), br#"{"v":1,"cards":60}"#.to_vec())]),
            &v1_path,
        )
        .expect("pack v1");

        let manifest_v1 = ContentManifestV3 {
            manifest_version: 1,
            ruleset_version: 1,
            catalog_version: 1,
            packs: vec![v1_rec.clone()],
        };

        let mut cache = CdnPackCache::open(&cache_dir).expect("open cache");

        // 1. Tampered bytes must be rejected by SHA-256 check!
        assert!(cache.install_pack_bytes(&v1_rec, b"corrupted_payload").is_err());

        // 2. First sync downloads v1; second sync is 100% cache hit (0 downloads)
        let rep1 = cache
            .sync_with_fetcher(&manifest_v1, false, |_| fs::read(&v1_path).map_err(|e| e.to_string()))
            .expect("sync v1");
        assert_eq!(rep1.downloaded, 1);
        assert_eq!(rep1.already_cached, 0);

        let rep1_again = cache
            .sync_with_fetcher(&manifest_v1, false, |_| panic!("should not re-download cached pack"))
            .expect("sync v1 cached");
        assert_eq!(rep1_again.downloaded, 0);
        assert_eq!(rep1_again.already_cached, 1);

        // 3. Pin an active match on manifest v1, then publish balance patch v2!
        cache.pin_active_match("live_match_99", 1);
        let v2_path = origin_dir.join("core_v2.lpak");
        let v2_rec = pack_modular_lpak_v3(
            "core_catalog",
            ContentPackKind::CoreCatalog,
            2,
            "https://cdn.eternum.gg/core_v2.lpak",
            true,
            &BTreeMap::from([("cards.json".into(), br#"{"v":2,"cards":60}"#.to_vec())]),
            &v2_path,
        )
        .expect("pack v2");
        let manifest_v2 = ContentManifestV3 {
            manifest_version: 2,
            ruleset_version: 1,
            catalog_version: 2,
            packs: vec![v2_rec],
        };

        let rep2 = cache
            .sync_with_fetcher(&manifest_v2, false, |_| fs::read(&v2_path).map_err(|e| e.to_string()))
            .expect("sync v2");
        assert_eq!(rep2.downloaded, 1);
        assert_eq!(rep2.pruned_old_packs, 0, "v1 must be preserved while live_match_99 is pinned!");
        assert_eq!(rep2.preserved_pinned_packs, 1);
        // Active match can still read v1 while new matches read v2!
        assert_eq!(cache.read_entry("core_catalog", 1, "cards.json").unwrap(), br#"{"v":1,"cards":60}"#);
        assert_eq!(cache.read_entry("core_catalog", 2, "cards.json").unwrap(), br#"{"v":2,"cards":60}"#);

        // 4. Unpin finished match -> next sync cleanly prunes obsolete v1!
        cache.unpin_active_match("live_match_99");
        let rep3 = cache
            .sync_with_fetcher(&manifest_v2, false, |_| panic!("v2 already cached"))
            .expect("prune v1");
        assert_eq!(rep3.pruned_old_packs, 1);
        assert!(cache.read_entry("core_catalog", 1, "cards.json").is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
