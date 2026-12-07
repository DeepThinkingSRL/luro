//! SHA-256 verified `.lpkg` Runtime Mod Loader (Steam Workshop & Community Mod Packages).
//!
//! Scans a directory (default `workshop_mods/`) for `.lpkg` archives exported by Luro Vault,
//! validates their cryptographic integrity (`checksum.sha256`), parses `manifest.toml`, and
//! safely registers sandboxed `--!strict` Luau scripts and mod assets into the live runtime.

use luro_scripting::ScriptHost;
use luro_vault::{AssetKind, AssetManifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

/// Summary of Workshop / community `.lpkg` mods loaded during standalone runtime startup.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModLoadReport {
    /// Successfully verified and activated mod IDs (`manifest.id`).
    pub loaded_mods: Vec<String>,
    /// Rejected `.lpkg` filenames with their integrity or sandbox failure reason.
    pub rejected_mods: Vec<(String, String)>,
    /// Number of verified `--!strict` Luau scripts registered into `ScriptHost`.
    pub scripts_registered: usize,
    /// Number of verified material/prefab payloads loaded.
    pub materials_loaded: usize,
    /// Verified non-script asset payloads keyed by `manifest.id`.
    pub loaded_assets: BTreeMap<String, String>,
}

/// Scans `mods_dir` for `*.lpkg` packages, verifies SHA-256 checksums, and registers
/// sandboxed Luau scripts into `scripts`. Returns an empty report if `mods_dir` does not exist.
pub fn load_workshop_mods(mods_dir: impl AsRef<Path>, scripts: &mut ScriptHost) -> ModLoadReport {
    let mut report = ModLoadReport::default();
    let dir = mods_dir.as_ref();
    if !dir.exists() || !dir.is_dir() {
        return report;
    }

    let mut entries: Vec<_> = match std::fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("lpkg"))
            })
            .collect(),
        Err(_) => return report,
    };
    entries.sort();

    for path in entries {
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.lpkg")
            .to_string();
        match verify_and_load_single_lpkg(&path, scripts, &mut report) {
            Ok(mod_id) => report.loaded_mods.push(mod_id),
            Err(reason) => report.rejected_mods.push((fname, reason)),
        }
    }

    report
}

fn verify_and_load_single_lpkg(
    path: &Path,
    scripts: &mut ScriptHost,
    report: &mut ModLoadReport,
) -> Result<String, String> {
    let file = File::open(path).map_err(|e| format!("I/O error: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    let mut manifest_toml = String::new();
    archive
        .by_name("manifest.toml")
        .map_err(|_| "Missing manifest.toml".to_string())?
        .read_to_string(&mut manifest_toml)
        .map_err(|e| format!("Failed reading manifest.toml: {e}"))?;

    let mut payload = String::new();
    archive
        .by_name("payload.txt")
        .map_err(|_| "Missing payload.txt".to_string())?
        .read_to_string(&mut payload)
        .map_err(|e| format!("Failed reading payload.txt: {e}"))?;

    let mut expected_sha = String::new();
    archive
        .by_name("checksum.sha256")
        .map_err(|_| "Missing checksum.sha256".to_string())?
        .read_to_string(&mut expected_sha)
        .map_err(|e| format!("Failed reading checksum.sha256: {e}"))?;

    let mut hasher = Sha256::new();
    hasher.update(manifest_toml.as_bytes());
    hasher.update(payload.as_bytes());
    let actual_sha = format!("{:x}", hasher.finalize());

    if actual_sha != expected_sha.trim() {
        return Err(format!(
            "SHA-256 mismatch (expected {}, got {actual_sha})",
            expected_sha.trim()
        ));
    }

    let manifest: AssetManifest =
        toml::from_str(&manifest_toml).map_err(|e| format!("Invalid manifest.toml: {e}"))?;

    match manifest.kind {
        AssetKind::Script => {
            scripts
                .register_script(&manifest.id, &payload)
                .map_err(|e| format!("Script sandbox validation failed: {e}"))?;
            report.scripts_registered += 1;
        }
        AssetKind::Material => {
            report.loaded_assets.insert(manifest.id.clone(), payload);
            report.materials_loaded += 1;
        }
        _ => {
            report.loaded_assets.insert(manifest.id.clone(), payload);
        }
    }

    Ok(manifest.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_scripting::SandboxPolicy;
    use luro_stdlib::CapabilityMode;
    use luro_vault::{AssetOrigin, VaultIndex};
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    #[test]
    fn workshop_mod_loader_verifies_sha256_and_rejects_tampered_or_unsafe_lpkg() {
        let tmp = std::env::temp_dir().join(format!("luro_mods_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("create mods dir");

        // 1. Export a valid --!strict Luau mod via VaultIndex::export_lpkg
        let mut vault = VaultIndex::with_stdlib();
        let valid_manifest = AssetManifest {
            id: "mod.workshop.glow_spin".into(),
            version: "1.0.0".into(),
            kind: AssetKind::Script,
            mode: CapabilityMode::Both,
            license: "MIT".into(),
            origin: AssetOrigin::Community,
            verified: true,
            summary: "Safe mod script".into(),
            capabilities: vec!["mod".into()],
            tags: vec!["workshop".into()],
            entry: "glow_spin.luau".into(),
            parameters: BTreeMap::new(),
        };
        vault.register_with_payload(
            valid_manifest.clone(),
            "--!strict\nlocal M = {}\nfunction M.on_update(ctx, dt)\n    ctx.rotate_y(dt * 1.5)\nend\nreturn M\n",
        );
        vault
            .export_lpkg("mod.workshop.glow_spin", tmp.join("01_valid_mod.lpkg"))
            .expect("export valid lpkg");

        // 2. Write a tampered .lpkg with mismatched checksum
        {
            let f = File::create(tmp.join("02_tampered_mod.lpkg")).expect("create tampered");
            let mut zw = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            let mt = toml::to_string_pretty(&valid_manifest).unwrap();
            zw.start_file("manifest.toml", opts).unwrap();
            zw.write_all(mt.as_bytes()).unwrap();
            zw.start_file("payload.txt", opts).unwrap();
            zw.write_all(b"--!strict\nreturn {}\n").unwrap();
            zw.start_file("checksum.sha256", opts).unwrap();
            zw.write_all(b"0000000000000000000000000000000000000000000000000000000000000000")
                .unwrap();
            zw.finish().unwrap();
        }

        // 3. Export an unsafe script (violates SandboxPolicy: calls os.execute)
        let unsafe_manifest = AssetManifest {
            id: "mod.workshop.evil".into(),
            ..valid_manifest
        };
        vault.register_with_payload(
            unsafe_manifest,
            "--!strict\nos.execute('whoami')\nreturn {}\n",
        );
        vault
            .export_lpkg("mod.workshop.evil", tmp.join("03_unsafe_mod.lpkg"))
            .expect("export unsafe lpkg");

        let mut scripts = ScriptHost::new(SandboxPolicy::default());
        let report = load_workshop_mods(&tmp, &mut scripts);

        assert_eq!(report.loaded_mods, vec!["mod.workshop.glow_spin".to_string()]);
        assert_eq!(report.scripts_registered, 1);
        assert_eq!(report.rejected_mods.len(), 2);
        assert!(report.rejected_mods[0].1.contains("SHA-256 mismatch"));
        assert!(report.rejected_mods[1].1.contains("sandbox"));
        assert!(scripts.has_script("mod.workshop.glow_spin"));
        assert!(!scripts.has_script("mod.workshop.evil"));

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
