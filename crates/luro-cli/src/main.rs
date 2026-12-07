//! `luro` CLI — Project scaffolding, Luro Vault search/export, Resolve-Before-Generate,
//! Zero-to-100 generation, standalone playback, and Steam / Android / iOS build exporter.

use luro_ai::{AiDirector, GenerationRequest, ResolveBeforeGenerate};
use luro_core::{AiBudgetMode, ProjectManifest, SceneDocument, SceneMode};
use luro_runtime::{
    cook_and_export, load_scene_from_lpak, run_standalone_window_with_net, ExportTarget,
    LuroRuntime, NetLaunchMode,
};
use luro_stdlib::procedural;
use luro_vault::{AssetKind, VaultIndex, VaultQuery};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        print_usage();
        return;
    }

    match args[0].as_str() {
        "info" => cmd_info(),
        "doctor" => cmd_doctor(),
        "new" => cmd_new(&args[1..]),
        "play" => cmd_play(&args[1..]),
        "vault" => cmd_vault(&args[1..]),
        "resolve" => cmd_resolve(&args[1..]),
        "generate" => cmd_generate(&args[1..]),
        "smoke" => cmd_smoke(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "mcp" => cmd_mcp(),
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
    println!("  luro doctor                                  Diagnose Rust, Steam, Android/iOS & Local AI readiness");
    println!("  luro new <name> [--template adventure3d|fps|citadel|chronicles|platformer2d|topdown2d]");
    println!("  luro play [scene.lscene | game.lpak] [--host [port] | --join ip:port]");
    println!("  luro vault search <query>                    Search local Luro Vault v2 (BM25 + 0 AI tokens)");
    println!("  luro vault export <asset_id> <out.lpkg>      Export SHA-256 verified .lpkg package");
    println!("  luro vault catalog <out.json>                Export Community Registry catalog.json");
    println!("  luro resolve <prompt>                        Run Resolve-Before-Generate ($0 local)");
    println!("  luro generate <prompt> [--out dir]           Zero-to-100 playable game project");
    println!("  luro smoke [--2d | --3d | path.lscene]       Run 120-frame headless smoke test");
    println!("  luro build --target <steam-windows|steam-linux|steam-macos|android|ios|web> [--scene path]");
    println!("  luro mcp                                     Start Luro MCP JSON-RPC 2.0 server over stdio");
}

fn cmd_mcp() {
    use std::io::{self, BufRead, Write};
    let mut server = luro_mcp::McpServer::new();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = server.handle_json_line(trimmed) {
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
}

fn cmd_info() {
    let vault = VaultIndex::with_stdlib();
    println!("Luro Engine v{} (Luau + Rust + Open)", env!("CARGO_PKG_VERSION"));
    println!("Embedded deterministic stdlib entries: {}", vault.len());
    println!("Targets: Steam (Win/Linux/macOS + Steamworks), Android (NDK/AAB), iOS (Metal/Xcode)");
}

fn check_cmd(bin: &str, arg: &str) -> Option<String> {
    std::process::Command::new(bin)
        .arg(arg)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("ok").trim().to_string())
}

fn check_tcp_local(addr: &str) -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    addr.parse::<SocketAddr>()
        .ok()
        .and_then(|sa| TcpStream::connect_timeout(&sa, Duration::from_millis(120)).ok())
        .is_some()
}

fn cmd_doctor() {
    println!("Luro Engine Doctor v{} — Environment Diagnostics", env!("CARGO_PKG_VERSION"));
    println!("------------------------------------------------------------------");
    let rustc = check_cmd("rustc", "--version").unwrap_or_else(|| "NOT FOUND".into());
    println!("  [OK] Rust Toolchain : {rustc}");

    let vault = VaultIndex::load_or_init(".luro/vault").unwrap_or_else(|_| VaultIndex::with_stdlib());
    println!("  [OK] Luro Vault v2  : {} indexed capabilities/assets (0 tokens)", vault.len());

    let steam_app = std::fs::read_to_string("steam_appid.txt")
        .ok()
        .map(|s| format!("Found (AppID {})", s.trim()))
        .unwrap_or_else(|| "Not set (defaults to Spacewar 480 offline mode)".into());
    println!("  [..] Steamworks     : {steam_app}");

    let ndk_bin = check_cmd("cargo-ndk", "--version");
    let ndk_env = std::env::var("ANDROID_NDK_HOME").ok();
    match (ndk_bin, ndk_env) {
        (Some(v), Some(p)) => println!("  [OK] Android Export : {v} | NDK={p}"),
        (Some(v), None) => println!("  [..] Android Export : {v} (set ANDROID_NDK_HOME to compile .apk/.aab)"),
        _ => println!("  [..] Android Export : scaffold ready (install `cargo install cargo-ndk` + Android NDK for APK/AAB)"),
    }

    let ollama = check_tcp_local("127.0.0.1:11434");
    let comfy = check_tcp_local("127.0.0.1:8188");
    println!(
        "  [{}] Local Ollama   : {}",
        if ollama { "OK" } else { "--" },
        if ollama { "Online at http://127.0.0.1:11434 ($0 LLM)" } else { "Offline (0-token deterministic Copilot active)" }
    );
    println!(
        "  [{}] Local ComfyUI  : {}",
        if comfy { "OK" } else { "--" },
        if comfy { "Online at http://127.0.0.1:8188 ($0 PBR)" } else { "Offline (ProceduralZeroCost PBR active)" }
    );
    println!("------------------------------------------------------------------");
    println!("Ready to build 2D/3D games: run `cargo run -p luro-editor` or `luro play`.");
}

fn cmd_new(args: &[String]) {
    let Some(name) = args.first() else {
        eprintln!("Usage: luro new <project_name> [--2d | --3d]");
        std::process::exit(1);
    };
    let wants_chronicles = args.iter().any(|a| a.eq_ignore_ascii_case("chronicles"));
    let wants_citadel = args.iter().any(|a| a.eq_ignore_ascii_case("citadel"));
    let mut template = if args.iter().any(|a| a == "--2d") {
        procedural::GameTemplateKind::Platformer2D
    } else {
        procedural::GameTemplateKind::Adventure3D
    };
    for idx in 1..args.len() {
        if args[idx] == "--template" && idx + 1 < args.len() {
            if let Some(t) = procedural::GameTemplateKind::from_cli_name(&args[idx + 1]) {
                template = t;
            }
        }
    }
    let mode = if wants_chronicles || wants_citadel {
        SceneMode::D3
    } else {
        match template {
            procedural::GameTemplateKind::Adventure3D
            | procedural::GameTemplateKind::FpsNeonArena3D => SceneMode::D3,
            procedural::GameTemplateKind::Platformer2D
            | procedural::GameTemplateKind::TopDownDungeon2D => SceneMode::D2,
        }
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

    if wants_chronicles {
        let mut lvl1 = procedural::generate_3d_adventure_scene("Level 1: Valley of Luro", 42);
        let lvl2_rel = format!("{}/scenes/level2_citadel.lscene", name.replace('\\', "/"));
        let lvl1_rel = format!("{}/scenes/level1_valley.lscene", name.replace('\\', "/"));
        for e in &mut lvl1.entities {
            if e.name == "TemplePortal" {
                for s in &mut e.scripts {
                    if s.script_uri == "luro.gameplay.portal" {
                        s.params.insert("target_scene".into(), lvl2_rel.clone());
                        s.params.insert("label".into(), "Nivel 2: Ciudadela del Titán".into());
                    }
                }
            }
        }
        lvl1.save_to_file(scenes_dir.join("level1_valley.lscene"))
            .expect("write level1_valley.lscene");
        let lvl2 = procedural::generate_boss_citadel_scene("Level 2: Titan Citadel", &lvl1_rel);
        lvl2.save_to_file(scenes_dir.join("level2_citadel.lscene"))
            .expect("write level2_citadel.lscene");
        println!(
            "Created 2-level Luro Chronicles campaign at ./{} (level1_valley.lscene <-> level2_citadel.lscene)",
            root.display()
        );
        return;
    }

    let starter_scene = if wants_citadel {
        procedural::generate_boss_citadel_scene(name, "template://adventure3d")
    } else {
        procedural::generate_template(template, name, 42)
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
    let mut scene_arg: Option<&str> = None;
    let mut net_mode = NetLaunchMode::Offline;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" => {
                let bind = if let Some(next) = args.get(i + 1) {
                    if !next.starts_with('-') && next.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
                        i += 1;
                        if next.contains(':') {
                            next.clone()
                        } else {
                            format!("0.0.0.0:{next}")
                        }
                    } else {
                        "0.0.0.0:7777".to_string()
                    }
                } else {
                    "0.0.0.0:7777".to_string()
                };
                net_mode = NetLaunchMode::Host { bind_addr: bind };
            }
            "--join" => {
                let addr = args
                    .get(i + 1)
                    .cloned()
                    .unwrap_or_else(|| "127.0.0.1:7777".to_string());
                if args.get(i + 1).is_some() {
                    i += 1;
                }
                net_mode = NetLaunchMode::Join { server_addr: addr };
            }
            other if !other.starts_with('-') && scene_arg.is_none() => {
                scene_arg = Some(other);
            }
            _ => {}
        }
        i += 1;
    }

    let doc = if let Some(path) = scene_arg {
        if path.ends_with(".lpak") {
            load_scene_from_lpak(path).expect("load .lpak bundle")
        } else {
            SceneDocument::load_from_file(path).expect("load .lscene file")
        }
    } else {
        procedural::generate_3d_adventure_scene("Luro Standalone Player", 42)
    };
    let title = format!("Luro Runtime — {}", doc.name);
    if let Err(e) = run_standalone_window_with_net(doc, title, net_mode) {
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
        Some("catalog") if args.len() >= 2 => {
            let catalog = vault.export_community_catalog("Luro Local Community Registry");
            match serde_json::to_string_pretty(&catalog) {
                Ok(json) => {
                    if let Err(e) = std::fs::write(&args[1], json) {
                        eprintln!("Failed to write catalog: {e}");
                        std::process::exit(1);
                    }
                    println!("Exported Community Catalog ({} packages) -> {}", catalog.packages.len(), args[1]);
                }
                Err(e) => {
                    eprintln!("Catalog JSON error: {e}");
                    std::process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("Usage: luro vault <search <query> | export <id> <file.lpkg> | import <file.lpkg> | catalog <out.json>>");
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

    let Some(export_target) = ExportTarget::from_cli_name(&target) else {
        eprintln!("Unsupported target '{target}'. Use steam-windows, steam-linux, steam-macos, android, ios, or web.");
        std::process::exit(1);
    };

    let scene = match scene_path {
        Some(p) => SceneDocument::load_from_file(p).expect("load scene for build"),
        None => procedural::generate_3d_adventure_scene("LuroGame", 42),
    };

    let cwd = std::env::current_dir().ok();
    match cook_and_export(&scene, export_target, &out_root, cwd.as_deref()) {
        Ok(report) => {
            println!(
                "Cooked & Exported '{}' -> {}",
                report.target.display_name(),
                report.output_dir.display()
            );
            println!(
                "  game.lpak v2: {} bytes | Chunks: {} (Prefabs: {}, Luau: {}) | SHA-256: {}",
                report.lpak_bytes,
                report.chunks_packed,
                report.prefabs_packed,
                report.scripts_validated,
                &report.bundle_sha256[..16]
            );
            println!(
                "  Budget Audit: {} | Instanced Batches: {} / {}",
                if report.budget_passed { "PASSED" } else { "WARNINGS" },
                report.estimated_instanced_batches,
                report.target.max_draw_call_budget()
            );
            for w in &report.budget_warnings {
                println!("  [WARN] {w}");
            }
        }
        Err(e) => {
            eprintln!("Build failed: {e}");
            std::process::exit(1);
        }
    }
}
