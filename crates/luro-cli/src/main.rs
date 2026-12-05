//! `luro` CLI — Project scaffolding, Luro Vault search/export, Resolve-Before-Generate,
//! Zero-to-100 generation, standalone playback, and Steam / Android / iOS build exporter.

use luro_ai::{AiDirector, GenerationRequest, ResolveBeforeGenerate};
use luro_core::{AiBudgetMode, ProjectManifest, SceneDocument, SceneMode};
use luro_runtime::{load_scene_from_lpak, pack_scene_to_lpak, run_standalone_window, LuroRuntime};
use luro_stdlib::procedural;
use luro_vault::{AssetKind, VaultIndex, VaultQuery};
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return;
    }

    match args[0].as_str() {
        "info" => cmd_info(),
        "new" => cmd_new(&args[1..]),
        "play" => cmd_play(&args[1..]),
        "vault" => cmd_vault(&args[1..]),
        "resolve" => cmd_resolve(&args[1..]),
        "generate" => cmd_generate(&args[1..]),
        "smoke" => cmd_smoke(&args[1..]),
        "build" => cmd_build(&args[1..]),
        _ => {
            eprintln!("Unknown command: {}", args[0]);
            print_usage();
            std::process::exit(1);
        }
    }
}

fn print_usage() {
    println!("Luro Engine CLI v{} (Luau + Rust + Open)", env!("CARGO_PKG_VERSION"));
    println!("Usage:");
    println!("  luro info                                    Show engine & stdlib summary");
    println!("  luro new <name> [--2d | --3d]                Scaffold a new playable Luro project");
    println!("  luro play [scene.lscene | game.lpak]         Launch standalone native wgpu runtime");
    println!("  luro vault search <query>                    Search local Luro Vault (0 AI tokens)");
    println!("  luro vault export <asset_id> <out.lpkg>      Export SHA-256 verified .lpkg package");
    println!("  luro resolve <prompt>                        Run Resolve-Before-Generate ($0 local)");
    println!("  luro generate <prompt> [--out dir]           Zero-to-100 playable game project");
    println!("  luro smoke [--2d | --3d | path.lscene]       Run 120-frame headless smoke test");
    println!("  luro build --target <steam-windows|steam-linux|steam-macos|android|ios> [--scene path]");
}

fn cmd_info() {
    let vault = VaultIndex::with_stdlib();
    println!("Luro Engine v{} (Luau + Rust + Open)", env!("CARGO_PKG_VERSION"));
    println!("Embedded deterministic stdlib entries: {}", vault.len());
    println!("Targets: Steam (Win/Linux/macOS + Steamworks), Android (NDK/AAB), iOS (Metal/Xcode)");
}

fn cmd_new(args: &[String]) {
    let Some(name) = args.first() else {
        eprintln!("Usage: luro new <project_name> [--2d | --3d]");
        std::process::exit(1);
    };
    let mode = if args.iter().any(|a| a == "--2d") {
        SceneMode::D2
    } else {
        SceneMode::D3
    };

    let root = PathBuf::from(name);
    let scenes_dir = root.join("scenes");
    let scripts_dir = root.join("scripts");
    let assets_dir = root.join("assets");

    for dir in [&scenes_dir, &scripts_dir, &assets_dir] {
        if let Err(err) = std::fs::create_dir_all(dir) {
            eprintln!("Failed to create {}: {err}", dir.display());
            std::process::exit(1);
        }
    }

    let manifest = ProjectManifest::new(name, mode);
    if let Err(err) = manifest.save_to_file(root.join("luro.toml")) {
        eprintln!("Failed to write luro.toml: {err}");
        std::process::exit(1);
    }

    let starter_scene = match mode {
        SceneMode::D3 => procedural::generate_3d_adventure_scene(name, 42),
        SceneMode::D2 => procedural::generate_2d_scene(name, true),
    };
    if let Err(err) = starter_scene.save_to_file(scenes_dir.join("main.lscene")) {
        eprintln!("Failed to write main.lscene: {err}");
        std::process::exit(1);
    }

    let sample_script = "--!strict\n-- Custom entity script (runs inside Luro sandboxed VM)\nfunction on_update(dt: number)\n    -- Example: move(0.0, 0.0, 0.0)\nend\n";
    let _ = std::fs::write(scripts_dir.join("custom_behavior.luau"), sample_script);

    println!(
        "Created playable Luro {:?} project '{}' at ./{}",
        mode,
        name,
        root.display()
    );
}

fn cmd_play(args: &[String]) {
    let doc = if let Some(path) = args.first() {
        if path.ends_with(".lpak") {
            load_scene_from_lpak(path).expect("load .lpak bundle")
        } else {
            SceneDocument::load_from_file(path).expect("load .lscene file")
        }
    } else {
        procedural::generate_3d_adventure_scene("Luro Standalone Player", 42)
    };
    let title = format!("Luro Runtime — {}", doc.name);
    if let Err(e) = run_standalone_window(doc, title) {
        eprintln!("Runtime error: {e}");
        std::process::exit(1);
    }
}

fn cmd_vault(args: &[String]) {
    let mut vault = VaultIndex::load_or_init(".luro/vault").unwrap_or_else(|_| VaultIndex::with_stdlib());
    match args.first().map(String::as_str) {
        Some("search") if args.len() >= 2 => {
            let query_text = args[1..].join(" ");
            let results = vault.search(&VaultQuery::from_text(&query_text));
            if results.is_empty() {
                println!("No matches in local Vault for '{}'.", query_text);
                return;
            }
            println!("Local Vault matches for '{}' (0 AI tokens):", query_text);
            for m in results.iter().take(6) {
                println!(
                    "  - {} [tier={:?}, score={:.2}] — {}",
                    m.manifest.id, m.tier, m.score, m.manifest.summary
                );
            }
        }
        Some("export") if args.len() >= 3 => {
            match vault.export_lpkg(&args[1], &args[2]) {
                Ok(sha) => println!("Exported '{}' to {} (SHA-256: {})", args[1], args[2], sha),
                Err(e) => {
                    eprintln!("Export failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("import") if args.len() >= 2 => {
            match vault.import_lpkg(&args[1]) {
                Ok(m) => println!("Imported verified package '{}' ({})", m.id, m.version),
                Err(e) => {
                    eprintln!("Import failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("Usage: luro vault <search <query> | export <id> <file.lpkg> | import <file.lpkg>>");
            std::process::exit(1);
        }
    }
}

fn cmd_resolve(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: luro resolve <prompt>");
        std::process::exit(1);
    }
    let prompt = args.join(" ");
    let mut vault = VaultIndex::load_or_init(".luro/vault").unwrap_or_else(|_| VaultIndex::with_stdlib());
    let rbg = ResolveBeforeGenerate::new(AiBudgetMode::ZeroCostLocal);
    let req = GenerationRequest {
        prompt: prompt.clone(),
        scene_mode: SceneMode::D3,
        kind: AssetKind::Script,
        required_capabilities: Vec::new(),
    };
    match rbg.resolve(&mut vault, None, &req) {
        Ok(outcome) => println!("RBG Resolution for '{}': {:?}", prompt, outcome),
        Err(err) => println!(
            "No existing stdlib/Vault match for '{}' ({err}). Would invoke Generate Once when a provider is configured.",
            prompt
        ),
    }
}

fn cmd_generate(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: luro generate <prompt> [--out <dir>]");
        std::process::exit(1);
    }
    let mut out_dir = PathBuf::from("generated_game");
    let mut prompt_parts = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--out" && i + 1 < args.len() {
            out_dir = PathBuf::from(&args[i + 1]);
            i += 2;
        } else {
            prompt_parts.push(args[i].clone());
            i += 1;
        }
    }
    let prompt = prompt_parts.join(" ");
    let mut vault = VaultIndex::load_or_init(".luro/vault").unwrap_or_else(|_| VaultIndex::with_stdlib());
    let director = AiDirector::new(AiBudgetMode::ZeroCostLocal);
    let result = director.build_game_from_prompt(&prompt, &mut vault, None);

    let scenes_dir = out_dir.join("scenes");
    let _ = std::fs::create_dir_all(&scenes_dir);
    let manifest = ProjectManifest::new(&result.spec.title, result.spec.mode);
    manifest
        .save_to_file(out_dir.join("luro.toml"))
        .expect("write luro.toml");
    result
        .scene
        .save_to_file(scenes_dir.join("main.lscene"))
        .expect("write main.lscene");

    // Run automatic 60-frame headless smoke test
    let mut rt = LuroRuntime::from_scene(&result.scene, 60);
    let stats = rt.run_headless_smoke_test(60).expect("smoke test");

    println!(
        "Zero-to-100 Generated '{}' ({}) in ./{}",
        result.spec.title,
        result.spec.genre,
        out_dir.display()
    );
    println!(
        "  Reuse: {:.0}% | Tokens Used: {} | Est. Tokens Saved: ~{} | Smoke Test: PASSED ({} entities)",
        result.reuse_percentage,
        result.total_tokens_used,
        result.total_tokens_saved,
        stats.rendered_entities
    );
}

fn cmd_smoke(args: &[String]) {
    let doc = if let Some(first) = args.first() {
        if first == "--2d" {
            procedural::generate_2d_scene("Smoke2D", true)
        } else if first == "--3d" {
            procedural::generate_3d_adventure_scene("Smoke3D", 42)
        } else {
            SceneDocument::load_from_file(first).expect("load scene")
        }
    } else {
        procedural::generate_3d_adventure_scene("Smoke3D", 42)
    };

    let mode = doc.mode;
    let mut runtime = LuroRuntime::from_scene(&doc, 60);
    match runtime.run_headless_smoke_test(120) {
        Ok(stats) => println!(
            "Smoke test PASSED ({:?}): {} frames, {} entities rendered.",
            mode,
            runtime.clock.frame_count(),
            stats.rendered_entities
        ),
        Err(err) => {
            eprintln!("Smoke test FAILED: {err}");
            std::process::exit(1);
        }
    }
}

fn cmd_build(args: &[String]) {
    let mut target = String::from("steam-windows");
    let mut scene_path: Option<String> = None;
    let mut out_root = PathBuf::from("dist");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" if i + 1 < args.len() => {
                target = args[i + 1].clone();
                i += 2;
            }
            "--scene" if i + 1 < args.len() => {
                scene_path = Some(args[i + 1].clone());
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_root = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            _ => i += 1,
        }
    }

    let scene = match scene_path {
        Some(p) => SceneDocument::load_from_file(p).expect("load scene for build"),
        None => procedural::generate_3d_adventure_scene("LuroGame", 42),
    };

    let target_dir = out_root.join(&target);
    std::fs::create_dir_all(&target_dir).expect("create build output dir");

    let lpak_path = target_dir.join("game.lpak");
    let sha = pack_scene_to_lpak(&scene, &lpak_path).expect("pack game.lpak");

    match target.as_str() {
        "steam-windows" | "steam-linux" | "steam-macos" => {
            write_steam_scaffold(&target_dir, &scene.name, &target, &sha);
        }
        "android" => {
            write_android_scaffold(&target_dir, &scene.name);
        }
        "ios" => {
            write_ios_scaffold(&target_dir, &scene.name);
        }
        other => {
            eprintln!("Unsupported target '{other}'. Use steam-windows, steam-linux, steam-macos, android, or ios.");
            std::process::exit(1);
        }
    }

    println!(
        "Built target '{}' -> {} (game.lpak SHA-256: {})",
        target,
        target_dir.display(),
        &sha[..16]
    );
}

fn write_steam_scaffold(dir: &Path, title: &str, target: &str, lpak_sha: &str) {
    let _ = std::fs::write(dir.join("steam_appid.txt"), "480\n");
    let depot_vdf = format!(
        "\"DepotBuildConfig\"\n{{\n    \"DepotID\" \"481\"\n    \"ContentRoot\" \"./\"\n    \"FileMapping\"\n    {{\n        \"LocalPath\" \"*\"\n        \"DepotPath\" \".\"\n        \"recursive\" \"1\"\n    }}\n}}\n"
    );
    let _ = std::fs::write(dir.join("depot_build.vdf"), depot_vdf);
    let _ = std::fs::create_dir_all(dir.join("workshop_mods"));
    let readme = format!(
        "# Steam Build Package ({target})\n\n- Game: {title}\n- Bundle: game.lpak (SHA-256: {lpak_sha})\n- Steamworks AppID placeholder: 480 (Spacewar test ID — replace in steam_appid.txt)\n- Workshop mods folder: ./workshop_mods/ (drop verified .lpkg files here)\n"
    );
    let _ = std::fs::write(dir.join("BUILD_INFO.md"), readme);
}

fn write_android_scaffold(dir: &Path, title: &str) {
    let app_dir = dir.join("app/src/main");
    let _ = std::fs::create_dir_all(app_dir.join("assets"));
    let _ = std::fs::copy(dir.join("game.lpak"), app_dir.join("assets/game.lpak"));

    let manifest = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n    <uses-feature android:name=\"android.hardware.vulkan.level\" android:required=\"false\" />\n    <uses-feature android:glEsVersion=\"0x00030000\" android:required=\"true\" />\n    <application android:label=\"{title}\" android:hasCode=\"false\">\n        <activity android:name=\"android.app.NativeActivity\" android:exported=\"true\" android:screenOrientation=\"sensorLandscape\">\n            <meta-data android:name=\"android.app.lib_name\" android:value=\"luro_runtime\" />\n            <intent-filter>\n                <action android:name=\"android.intent.action.MAIN\" />\n                <category android:name=\"android.intent.category.LAUNCHER\" />\n            </intent-filter>\n        </activity>\n    </application>\n</manifest>\n"
    );
    let _ = std::fs::write(app_dir.join("AndroidManifest.xml"), manifest);

    let gradle = "plugins {\n    id(\"com.android.application\")\n}\n\nandroid {\n    namespace = \"com.lurogames.app\"\n    compileSdk = 35\n    defaultConfig {\n        minSdk = 26\n        targetSdk = 35\n        ndk { abiFilters += listOf(\"arm64-v8a\", \"armeabi-v7a\") }\n    }\n}\n";
    let _ = std::fs::write(dir.join("app/build.gradle.kts"), gradle);
}

fn write_ios_scaffold(dir: &Path, title: &str) {
    let plist = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n    <key>CFBundleDisplayName</key><string>{title}</string>\n    <key>CFBundleIdentifier</key><string>com.lurogames.app</string>\n    <key>UIRequiredDeviceCapabilities</key><array><string>metal</string><string>arm64</string></array>\n    <key>UIStatusBarHidden</key><true/>\n</dict>\n</plist>\n"
    );
    let _ = std::fs::write(dir.join("Info.plist"), plist);
}
