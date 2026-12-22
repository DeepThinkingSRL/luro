//! Production Asset Cooker & Commercial Multi-Platform Exporter (Steam, Android, iOS).
//!
//! Features:
//! - Platform quality/budget profiles (Steam Desktop BC7, Steam Deck, Android ASTC/ETC2, iOS Metal)
//! - `.lpak` v2 compressed archive with `streaming_index.json` chunk table & SHA-256 verification
//! - Automatic packing of `.lscene`, local `.lprefab`s, validated `--!strict` `.luau` scripts, and assets
//! - One-Click build scaffolds for Steamworks, Android (`cargo-ndk` + Gradle), and iOS (`XcodeGen` + Metal)

use crate::{LuroRuntime, RuntimeError};
use luro_core::{SceneDocument, UiWidgetKind};
use luro_scripting::{SandboxPolicy, ScriptHost};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExportTarget {
    SteamWindows,
    SteamLinuxDeck,
    SteamMacos,
    Android,
    Ios,
    WebWasm,
}

impl ExportTarget {
    pub fn all() -> &'static [ExportTarget] {
        &[
            ExportTarget::SteamWindows,
            ExportTarget::SteamLinuxDeck,
            ExportTarget::SteamMacos,
            ExportTarget::Android,
            ExportTarget::Ios,
            ExportTarget::WebWasm,
        ]
    }

    pub fn from_cli_name(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "steam-windows" | "windows" | "win" => Some(Self::SteamWindows),
            "steam-linux" | "steam-deck" | "linux" => Some(Self::SteamLinuxDeck),
            "steam-macos" | "macos" | "mac" => Some(Self::SteamMacos),
            "android" | "apk" | "aab" => Some(Self::Android),
            "ios" | "iphone" | "ipad" => Some(Self::Ios),
            "web" | "wasm" | "webgpu" | "itch" | "html5" => Some(Self::WebWasm),
            _ => None,
        }
    }

    pub fn folder_name(&self) -> &'static str {
        match self {
            Self::SteamWindows => "steam-windows",
            Self::SteamLinuxDeck => "steam-linux",
            Self::SteamMacos => "steam-macos",
            Self::Android => "android",
            Self::Ios => "ios",
            Self::WebWasm => "web-wasm",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::SteamWindows => "Steam Windows (DX12/Vulkan)",
            Self::SteamLinuxDeck => "Steam Linux / Steam Deck (Vulkan)",
            Self::SteamMacos => "Steam macOS (Metal)",
            Self::Android => "Android (APK/AAB - Vulkan/GLES3)",
            Self::Ios => "iOS (Metal - Xcode)",
            Self::WebWasm => "Web / itch.io (WebGPU + WASM PWA)",
        }
    }

    pub fn is_mobile(&self) -> bool {
        matches!(self, Self::Android | Self::Ios)
    }

    pub fn texture_compression(&self) -> &'static str {
        match self {
            Self::Android | Self::Ios => "ASTC_4x4 / ETC2",
            Self::WebWasm => "BasisU / WebP (WebGPU)",
            _ => "BC7 (Desktop HDR)",
        }
    }

    pub fn lod_distances(&self) -> [f32; 3] {
        match self {
            Self::Android | Self::Ios => [12.0, 26.0, 58.0],
            Self::WebWasm => [16.0, 36.0, 76.0],
            Self::SteamLinuxDeck => [18.0, 40.0, 82.0],
            Self::SteamWindows | Self::SteamMacos => [24.0, 52.0, 110.0],
        }
    }

    pub fn max_draw_call_budget(&self) -> usize {
        match self {
            Self::Android | Self::Ios => 90,
            Self::WebWasm => 140,
            Self::SteamLinuxDeck => 220,
            Self::SteamWindows | Self::SteamMacos => 600,
        }
    }

    pub fn target_fps(&self) -> u32 {
        match self {
            Self::Android | Self::Ios | Self::SteamLinuxDeck | Self::WebWasm => 60,
            Self::SteamWindows | Self::SteamMacos => 120,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamingChunkEntry {
    pub path: String,
    pub kind: String,
    pub uncompressed_bytes: usize,
    pub sha256: String,
    /// `0` = critical boot chunk, `1` = scene assets/prefabs, `2` = streaming models/textures.
    pub streaming_priority: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamingLpakIndex {
    pub schema_version: u32,
    pub game_title: String,
    pub target: ExportTarget,
    pub texture_compression: String,
    pub lod_distances: [f32; 3],
    pub target_fps: u32,
    pub chunks: Vec<StreamingChunkEntry>,
    pub bundle_sha256: String,
}

#[derive(Debug, Clone)]
pub struct CookReport {
    pub target: ExportTarget,
    pub output_dir: PathBuf,
    pub lpak_path: PathBuf,
    pub lpak_bytes: u64,
    pub bundle_sha256: String,
    pub chunks_packed: usize,
    pub prefabs_packed: usize,
    pub scripts_validated: usize,
    pub estimated_instanced_batches: usize,
    pub budget_passed: bool,
    pub budget_warnings: Vec<String>,
    pub generated_files: Vec<String>,
}

/// Cooks scene, prefabs, validated Luau scripts, and referenced assets into a `.lpak` v2 bundle
/// with streaming index + platform budget audit + commercial Steam/Android/iOS export scaffold.
pub fn cook_and_export(
    scene: &SceneDocument,
    target: ExportTarget,
    out_root: impl AsRef<Path>,
    project_root: Option<&Path>,
) -> Result<CookReport, RuntimeError> {
    let models = super::project_models(scene, project_root)?;
    let project_root = scene.asset_root.as_deref().filter(|p| p.is_dir()).or(project_root);
    let target_dir = out_root.as_ref().join(target.folder_name());
    std::fs::create_dir_all(&target_dir)?;

    // 1. Platform Performance & Mobile Readiness Budget Audit + Headless 30-frame Smoke Test
    let mut budget_warnings = Vec::new();
    let mut batches = HashSet::new();
    for e in &scene.entities {
        if let Some(m) = &e.mesh {
            batches.insert((
                m.mesh_uri.clone(),
                m.material_uri.clone().unwrap_or_default(),
            ));
        }
    }
    let estimated_instanced_batches = batches.len().max(1);
    if estimated_instanced_batches > target.max_draw_call_budget() {
        budget_warnings.push(format!(
            "Batches instanciados estimados ({}) superan presupuesto de {} ({})",
            estimated_instanced_batches,
            target.folder_name(),
            target.max_draw_call_budget()
        ));
    }
    if target.is_mobile() {
        let has_touch = scene.ui_canvas.enabled
            && scene.ui_canvas.widgets.iter().any(|w| {
                matches!(
                    w.kind,
                    UiWidgetKind::TouchJoystick { .. } | UiWidgetKind::TouchButton { .. }
                )
            });
        if !has_touch {
            budget_warnings.push(
                "Target móvil sin controles táctiles activos en UI Canvas (añade TouchJoystick / TouchButton)".into(),
            );
        }
    }

    // Run fast 30-frame headless smoke check before cooking
    let mut smoke_rt = LuroRuntime::from_scene(scene, 60);
    smoke_rt.run_headless_smoke_test(30)?;

    // 2. Pack `.lpak` v2 streaming archive
    let lpak_path = target_dir.join("game.lpak");
    let file = File::create(&lpak_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut chunks: Vec<StreamingChunkEntry> = Vec::new();
    let mut bundle_hasher = Sha256::new();

    let mut add_chunk = |zip: &mut ZipWriter<File>,
                         path: &str,
                         kind: &str,
                         priority: u8,
                         bytes: &[u8]|
     -> Result<(), RuntimeError> {
        let mut h = Sha256::new();
        h.update(bytes);
        let sha = format!("{:x}", h.finalize());
        bundle_hasher.update(path.as_bytes());
        bundle_hasher.update(bytes);

        zip.start_file(path, opts)?;
        zip.write_all(bytes)?;
        chunks.push(StreamingChunkEntry {
            path: path.to_string(),
            kind: kind.to_string(),
            uncompressed_bytes: bytes.len(),
            sha256: sha,
            streaming_priority: priority,
        });
        Ok(())
    };

    // Core boot chunk: main.lscene
    let scene_ron = scene.to_ron_pretty()?;
    add_chunk(&mut zip, "main.lscene", "scene", 0, scene_ron.as_bytes())?;

    let mut packed_paths = HashSet::new();
    for (uri, bytes) in models {
        add_chunk(&mut zip, uri, "mesh_glb", 2, &bytes)?;
        packed_paths.insert(uri.to_string());
    }

    // Pack local prefabs (`assets/prefabs/*.lprefab`) and validated `--!strict` Luau scripts (`scripts/*.luau`)
    let mut prefabs_packed = 0usize;
    let mut scripts_validated = 0usize;
    if let Some(root) = project_root {
        let prefabs_dir = root.join("assets/prefabs");
        if let Ok(entries) = std::fs::read_dir(&prefabs_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("lprefab") {
                    if let Ok(bytes) = std::fs::read(&p) {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("prefab.lprefab");
                        add_chunk(&mut zip, &format!("prefabs/{name}"), "prefab", 1, &bytes)?;
                        prefabs_packed += 1;
                    }
                }
            }
        }

        let scripts_dir = root.join("scripts");
        if let Ok(entries) = std::fs::read_dir(&scripts_dir) {
            let mut validator = ScriptHost::new(SandboxPolicy::default());
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().and_then(|e| e.to_str()) == Some("luau") {
                    if let Ok(src) = std::fs::read_to_string(&p) {
                        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("script.luau");
                        if validator.register_script(name, &src).is_ok() {
                            add_chunk(&mut zip, &format!("scripts/{name}"), "luau_script", 1, src.as_bytes())?;
                            scripts_validated += 1;
                        } else {
                            budget_warnings.push(format!("Script '{name}' omitido del bundle (no pasó validación --!strict)"));
                        }
                    }
                }
            }
        }

        // Pack referenced external `.glb` / `.png` files if present on disk
        for e in &scene.entities {
            if let Some(m) = &e.mesh {
                if !m.mesh_uri.starts_with("builtin://")
                    && !m.mesh_uri.starts_with("procedural://")
                    && packed_paths.insert(m.mesh_uri.clone())
                {
                    let full = root.join(&m.mesh_uri);
                    if let Ok(bytes) = std::fs::read(&full) {
                        let clean = m.mesh_uri.replace('\\', "/");
                        add_chunk(&mut zip, &clean, "mesh_glb", 2, &bytes)?;
                    }
                }
            }
            if let Some(s) = &e.sprite {
                if !s.texture_path.is_empty() && packed_paths.insert(s.texture_path.clone()) {
                    let full = root.join(&s.texture_path);
                    if let Ok(bytes) = std::fs::read(&full) {
                        let clean = s.texture_path.replace('\\', "/");
                        add_chunk(&mut zip, &clean, "texture_2d", 2, &bytes)?;
                    }
                }
            }
        }
    }

    let bundle_sha256 = format!("{:x}", bundle_hasher.finalize());
    let index = StreamingLpakIndex {
        schema_version: 2,
        game_title: scene.name.clone(),
        target,
        texture_compression: target.texture_compression().to_string(),
        lod_distances: target.lod_distances(),
        target_fps: target.target_fps(),
        chunks: chunks.clone(),
        bundle_sha256: bundle_sha256.clone(),
    };
    let index_json = serde_json::to_string_pretty(&index)
        .map_err(|e| RuntimeError::Window(format!("streaming index JSON error: {e}")))?;

    zip.start_file("streaming_index.json", opts)?;
    zip.write_all(index_json.as_bytes())?;

    zip.start_file("bundle.sha256", opts)?;
    zip.write_all(bundle_sha256.as_bytes())?;
    zip.finish()?;

    let lpak_bytes = std::fs::metadata(&lpak_path)?.len();
    if target == ExportTarget::WebWasm && lpak_bytes > 25 * 1024 * 1024 {
        budget_warnings.push(format!(
            "Bundle Web/WASM ({:.1} MB) supera los 25 MB recomendados para arranque instantáneo en itch.io",
            lpak_bytes as f64 / (1024.0 * 1024.0)
        ));
    }

    // 3. Emit Commercial Platform Export Scaffolds
    let mut generated_files = vec!["game.lpak".into()];
    match target {
        ExportTarget::SteamWindows | ExportTarget::SteamLinuxDeck | ExportTarget::SteamMacos => {
            write_steam_project(&target_dir, &scene.name, target, &bundle_sha256, &mut generated_files)?;
        }
        ExportTarget::Android => {
            write_android_project(&target_dir, &scene.name, &mut generated_files)?;
        }
        ExportTarget::Ios => {
            write_ios_project(&target_dir, &scene.name, &mut generated_files)?;
        }
        ExportTarget::WebWasm => {
            write_web_wasm_project(&target_dir, &scene.name, &bundle_sha256, lpak_bytes, &mut generated_files)?;
        }
    }

    Ok(CookReport {
        target,
        output_dir: target_dir,
        lpak_path,
        lpak_bytes,
        bundle_sha256,
        chunks_packed: chunks.len(),
        prefabs_packed,
        scripts_validated,
        estimated_instanced_batches,
        budget_passed: budget_warnings.is_empty(),
        budget_warnings,
        generated_files,
    })
}

/// Reads the `streaming_index.json` chunk table from a `.lpak` v2 bundle.
pub fn inspect_lpak_index(path: impl AsRef<Path>) -> Result<StreamingLpakIndex, RuntimeError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut json = String::new();
    archive
        .by_name("streaming_index.json")?
        .read_to_string(&mut json)?;
    serde_json::from_str(&json)
        .map_err(|e| RuntimeError::Window(format!("Invalid streaming_index.json: {e}")))
}

fn write_steam_project(
    dir: &Path,
    title: &str,
    target: ExportTarget,
    lpak_sha: &str,
    files: &mut Vec<String>,
) -> Result<(), RuntimeError> {
    std::fs::write(dir.join("steam_appid.txt"), "480\n")?;
    files.push("steam_appid.txt".into());

    let steam_cfg = format!(
        "[steamworks]\napp_id = 480\ngame_title = \"{title}\"\ntarget = \"{}\"\ncloud_saves_glob = \"saves/*.lsave\"\nrich_presence_status = \"Playing {title}\"\nworkshop_lpkg_dir = \"workshop_mods\"\n\n[steam_input]\nactions = [\"move_up\", \"move_down\", \"move_left\", \"move_right\", \"jump\", \"sprint\", \"interact\"]\n\n[achievements]\nids = [\"FIRST_CRYSTAL\", \"EXPLORER_100\", \"ZERO_DAMAGE_CLEAR\"]\n",
        target.folder_name()
    );
    std::fs::write(dir.join("steam_integration.toml"), steam_cfg)?;
    files.push("steam_integration.toml".into());

    let depot_vdf = "\"DepotBuildConfig\"\n{\n    \"DepotID\" \"481\"\n    \"ContentRoot\" \"./\"\n    \"FileMapping\"\n    {\n        \"LocalPath\" \"*\"\n        \"DepotPath\" \".\"\n        \"recursive\" \"1\"\n    }\n}\n";
    std::fs::write(dir.join("depot_build.vdf"), depot_vdf)?;
    files.push("depot_build.vdf".into());

    std::fs::create_dir_all(dir.join("workshop_mods"))?;

    let build_script = format!(
        "# One-Click Steam Release Build ({})\ncargo build --release -p luro-cli\n# Run with bundled game.lpak:\n# ./target/release/luro play dist/{}/game.lpak\n",
        target.folder_name(),
        target.folder_name()
    );
    std::fs::write(dir.join("build_steam.sh"), build_script)?;
    files.push("build_steam.sh".into());

    let readme = format!(
        "# Steam Build Package ({})\n\n- Game: {title}\n- Bundle: `game.lpak` v2 (SHA-256: `{lpak_sha}`)\n- Texture Profile: {}\n- Steamworks Config: `steam_integration.toml` + `steam_appid.txt`\n- Workshop `.lpkg` Mods: `./workshop_mods/`\n",
        target.folder_name(),
        target.texture_compression()
    );
    std::fs::write(dir.join("BUILD_INFO.md"), readme)?;
    files.push("BUILD_INFO.md".into());
    Ok(())
}

fn write_android_project(
    dir: &Path,
    title: &str,
    files: &mut Vec<String>,
) -> Result<(), RuntimeError> {
    let app_dir = dir.join("app/src/main");
    std::fs::create_dir_all(app_dir.join("assets"))?;
    std::fs::create_dir_all(app_dir.join("jniLibs/arm64-v8a"))?;
    std::fs::copy(dir.join("game.lpak"), app_dir.join("assets/game.lpak"))?;
    files.push("app/src/main/assets/game.lpak".into());

    let settings_gradle = format!(
        "pluginManagement {{\n    repositories {{ google(); mavenCentral(); gradlePluginPortal() }}\n}}\nrootProject.name = \"{}\"\ninclude(\":app\")\n",
        title.replace(' ', "")
    );
    std::fs::write(dir.join("settings.gradle.kts"), settings_gradle)?;
    files.push("settings.gradle.kts".into());

    let manifest = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <uses-feature android:name=\"android.hardware.vulkan.level\" android:required=\"false\" />\n    <uses-feature android:name=\"android.hardware.vulkan.version\" android:version=\"0x401000\" android:required=\"false\" />\n    <uses-feature android:glEsVersion=\"0x00030000\" android:required=\"true\" />\n    <application android:label=\"{title}\" android:hasCode=\"false\">\n        <activity android:name=\"android.app.NativeActivity\" android:exported=\"true\" android:screenOrientation=\"sensorLandscape\">\n            <meta-data android:name=\"android.app.lib_name\" android:value=\"luro_runtime\" />\n            <intent-filter>\n                <action android:name=\"android.intent.action.MAIN\" />\n                <category android:name=\"android.intent.category.LAUNCHER\" />\n            </intent-filter>\n        </activity>\n    </application>\n</manifest>\n"
    );
    std::fs::write(app_dir.join("AndroidManifest.xml"), manifest)?;
    files.push("app/src/main/AndroidManifest.xml".into());

    let gradle = "plugins {\n    id(\"com.android.application\") version \"8.7.2\"\n}\n\nandroid {\n    namespace = \"com.lurogames.app\"\n    compileSdk = 35\n    defaultConfig {\n        applicationId = \"com.lurogames.app\"\n        minSdk = 26\n        targetSdk = 35\n        versionCode = 1\n        versionName = \"1.0.0\"\n        ndk { abiFilters += listOf(\"arm64-v8a\", \"armeabi-v7a\") }\n    }\n    buildTypes {\n        release { isMinifyEnabled = false }\n    }\n}\n";
    std::fs::write(dir.join("app/build.gradle.kts"), gradle)?;
    files.push("app/build.gradle.kts".into());

    let build_sh = "#!/usr/bin/env bash\nset -e\ncargo ndk -t arm64-v8a -t armeabi-v7a -o app/src/main/jniLibs build --release -p luro-runtime\n./gradlew assembleRelease\n";
    std::fs::write(dir.join("build_android.sh"), build_sh)?;
    files.push("build_android.sh".into());

    let build_ps1 = "cargo ndk -t arm64-v8a -t armeabi-v7a -o app/src/main/jniLibs build --release -p luro-runtime\n.\\gradlew.bat assembleRelease\n";
    std::fs::write(dir.join("build_android.ps1"), build_ps1)?;
    files.push("build_android.ps1".into());
    Ok(())
}

fn write_ios_project(
    dir: &Path,
    title: &str,
    files: &mut Vec<String>,
) -> Result<(), RuntimeError> {
    let res_dir = dir.join("Resources");
    std::fs::create_dir_all(&res_dir)?;
    std::fs::copy(dir.join("game.lpak"), res_dir.join("game.lpak"))?;
    files.push("Resources/game.lpak".into());

    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>CFBundleDisplayName</key><string>{title}</string>\n    <key>CFBundleIdentifier</key><string>com.lurogames.app</string>\n    <key>UIRequiredDeviceCapabilities</key><array><string>metal</string><string>arm64</string></array>\n    <key>UIStatusBarHidden</key><true/>\n    <key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>\n</dict>\n</plist>\n"
    );
    std::fs::write(dir.join("Info.plist"), plist)?;
    files.push("Info.plist".into());

    let xcodegen = format!(
        "name: {}\noptions:\n  bundleIdPrefix: com.lurogames\ntargets:\n  {}:\n    type: application\n    platform: iOS\n    deploymentTarget: \"15.0\"\n    info:\n      path: Info.plist\n    resources:\n      - Resources/game.lpak\n    dependencies:\n      - sdk: Metal.framework\n      - sdk: QuartzCore.framework\n      - sdk: AudioToolbox.framework\n      - sdk: GameController.framework\n",
        title.replace(' ', ""),
        title.replace(' ', "")
    );
    std::fs::write(dir.join("project.yml"), xcodegen)?;
    files.push("project.yml".into());

    let build_sh = "#!/usr/bin/env bash\nset -e\ncargo build --release --target aarch64-apple-ios -p luro-runtime\nxcodegen generate\n";
    std::fs::write(dir.join("build_ios.sh"), build_sh)?;
    files.push("build_ios.sh".into());
    Ok(())
}

fn write_web_wasm_project(
    dir: &Path,
    title: &str,
    lpak_sha: &str,
    lpak_bytes: u64,
    files: &mut Vec<String>,
) -> Result<(), RuntimeError> {
    let index_html = format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n  <title>{title} — Luro Engine WebGPU</title>\n  <link rel=\"manifest\" href=\"manifest.json\" />\n  <style>\n    html, body {{ margin: 0; padding: 0; width: 100%; height: 100%; background: #0b0f18; color: #e2e8f0; font-family: system-ui, -apple-system, sans-serif; overflow: hidden; }}\n    #luro-canvas {{ width: 100vw; height: 100vh; display: block; }}\n    #hud-boot {{ position: fixed; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; background: rgba(11, 15, 24, 0.92); gap: 12px; }}\n    .btn {{ background: #0ea5e9; color: #fff; border: 0; border-radius: 6px; padding: 8px 16px; cursor: pointer; font-weight: 600; }}\n  </style>\n</head>\n<body>\n  <canvas id=\"luro-canvas\"></canvas>\n  <div id=\"hud-boot\">\n    <h2>{title}</h2>\n    <p id=\"boot-status\">Initializing WebGPU + Luro WASM Runtime ({:.1} KB bundle)...</p>\n    <button class=\"btn\" onclick=\"document.documentElement.requestFullscreen?.()\">Fullscreen</button>\n  </div>\n  <script type=\"module\" src=\"./luro_web.js\"></script>\n</body>\n</html>\n",
        lpak_bytes as f64 / 1024.0
    );
    std::fs::write(dir.join("index.html"), index_html)?;
    files.push("index.html".into());

    let luro_web_js = format!(
        "// Luro Engine WebGPU / WASM Runtime Loader (itch.io & PWA ready)\nexport const LURO_BUNDLE = {{ url: './game.lpak', sha256: '{lpak_sha}' }};\n\nasync function bootLuroWeb() {{\n  const status = document.getElementById('boot-status');\n  if (!navigator.gpu) {{\n    if (status) status.textContent = 'WebGPU not detected — enable WebGPU in Chrome/Edge/Firefox or play Desktop build.';\n    return;\n  }}\n  try {{\n    const resp = await fetch(LURO_BUNDLE.url);\n    const buf = await resp.arrayBuffer();\n    if (status) status.textContent = `Loaded game.lpak (${{(buf.byteLength / 1024).toFixed(1)}} KB). Starting WASM module...`;\n    const mod = await import('./pkg/luro_runtime.js');\n    await mod.default();\n    document.getElementById('hud-boot')?.remove();\n  }} catch (err) {{\n    if (status) status.textContent = 'Run build_wasm.ps1 / build_wasm.sh to compile ./pkg/luro_runtime.js (' + err + ')';\n  }}\n}}\n\nbootLuroWeb();\n"
    );
    std::fs::write(dir.join("luro_web.js"), luro_web_js)?;
    files.push("luro_web.js".into());

    let pwa_manifest = format!(
        "{{\n  \"name\": \"{title}\",\n  \"short_name\": \"{title}\",\n  \"start_url\": \"./index.html\",\n  \"display\": \"fullscreen\",\n  \"orientation\": \"landscape\",\n  \"background_color\": \"#0b0f18\",\n  \"theme_color\": \"#0ea5e9\"\n}}\n"
    );
    std::fs::write(dir.join("manifest.json"), pwa_manifest)?;
    files.push("manifest.json".into());

    let build_sh = "#!/usr/bin/env bash\nset -e\nrustup target add wasm32-unknown-unknown\ncargo build --release --target wasm32-unknown-unknown -p luro-runtime\nwasm-bindgen --out-dir ./pkg --target web ../../../target/wasm32-unknown-unknown/release/luro_runtime.wasm\nif command -v wasm-opt >/dev/null 2>&1; then wasm-opt -Oz ./pkg/luro_runtime_bg.wasm -o ./pkg/luro_runtime_bg.wasm; fi\nzip -r itch_upload.zip index.html luro_web.js manifest.json game.lpak pkg/\n";
    std::fs::write(dir.join("build_wasm.sh"), build_sh)?;
    files.push("build_wasm.sh".into());

    let build_ps1 = "rustup target add wasm32-unknown-unknown\ncargo build --release --target wasm32-unknown-unknown -p luro-runtime\nwasm-bindgen --out-dir ./pkg --target web ../../../target/wasm32-unknown-unknown/release/luro_runtime.wasm\nCompress-Archive -Force -Path index.html,luro_web.js,manifest.json,game.lpak,pkg -DestinationPath itch_upload.zip\n";
    std::fs::write(dir.join("build_wasm.ps1"), build_ps1)?;
    files.push("build_wasm.ps1".into());

    let readme = format!(
        "# WebGPU / WASM Export (itch.io & Browser PWA)\n\n- Game: {title}\n- Bundle: `game.lpak` v2 ({:.1} KB, SHA-256: `{lpak_sha}`)\n- Upload `itch_upload.zip` directly to itch.io with **This file will be played in the browser** checked.\n- Local test server: `python -m http.server 8080`\n",
        lpak_bytes as f64 / 1024.0
    );
    std::fs::write(dir.join("BUILD_WEB_ITCH.md"), readme)?;
    files.push("BUILD_WEB_ITCH.md".into());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

    #[test]
    fn cooker_exports_streaming_lpak_v2_and_android_gradle_scaffold() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let tmp_out = std::env::temp_dir().join("luro_cooker_test_dist");
        let _ = std::fs::remove_dir_all(&tmp_out);

        let report = cook_and_export(&doc, ExportTarget::Android, &tmp_out, None)
            .expect("cook android build");

        assert!(report.budget_passed, "Starter scene should pass Android mobile budget: {:?}", report.budget_warnings);
        assert!(report.lpak_path.exists());
        assert!(report.output_dir.join("app/build.gradle.kts").exists());
        assert!(report.output_dir.join("build_android.ps1").exists());

        let index = inspect_lpak_index(&report.lpak_path).expect("read streaming_index.json");
        assert_eq!(index.schema_version, 2);
        assert_eq!(index.target, ExportTarget::Android);
        assert_eq!(index.texture_compression, "ASTC_4x4 / ETC2");
        assert!(!index.chunks.is_empty());

        let _ = std::fs::remove_dir_all(&tmp_out);
    }

    #[test]
    fn cooker_exports_steam_and_ios_commercial_scaffolds() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let tmp_out = std::env::temp_dir().join("luro_cooker_steam_ios");
        let _ = std::fs::remove_dir_all(&tmp_out);

        let steam = cook_and_export(&doc, ExportTarget::SteamLinuxDeck, &tmp_out, None)
            .expect("cook steam deck");
        assert!(steam.output_dir.join("steam_integration.toml").exists());
        assert!(steam.output_dir.join("depot_build.vdf").exists());

        let ios = cook_and_export(&doc, ExportTarget::Ios, &tmp_out, None)
            .expect("cook ios");
        assert!(ios.output_dir.join("project.yml").exists());
        assert!(ios.output_dir.join("Info.plist").exists());

        let _ = std::fs::remove_dir_all(&tmp_out);
    }

    #[test]
    fn cooker_exports_webgpu_wasm_itchio_pwa_scaffold() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let tmp_out = std::env::temp_dir().join("luro_cooker_web_wasm");
        let _ = std::fs::remove_dir_all(&tmp_out);

        let web = cook_and_export(&doc, ExportTarget::WebWasm, &tmp_out, None)
            .expect("cook webgpu wasm");
        assert!(web.budget_passed, "Starter scene should pass WebGPU budget: {:?}", web.budget_warnings);
        assert!(web.output_dir.join("index.html").exists());
        assert!(web.output_dir.join("luro_web.js").exists());
        assert!(web.output_dir.join("manifest.json").exists());
        assert!(web.output_dir.join("build_wasm.ps1").exists());
        assert!(web.output_dir.join("build_wasm.sh").exists());
        assert_eq!(ExportTarget::from_cli_name("web"), Some(ExportTarget::WebWasm));

        let index = inspect_lpak_index(&web.lpak_path).expect("inspect web lpak index");
        assert_eq!(index.target, ExportTarget::WebWasm);
        assert_eq!(index.texture_compression, "BasisU / WebP (WebGPU)");

        let _ = std::fs::remove_dir_all(&tmp_out);
    }
}
