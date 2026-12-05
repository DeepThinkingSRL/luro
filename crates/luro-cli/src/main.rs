//! `luro` CLI — Project scaffolding, Luro Vault search, and headless scene validation.

use luro_ai::{GenerationRequest, ResolveBeforeGenerate};
use luro_core::{AiBudgetMode, ProjectManifest, SceneDocument, SceneMode};
use luro_runtime::LuroRuntime;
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
        "new" => cmd_new(&args[1..]),
        "vault" => cmd_vault(&args[1..]),
        "resolve" => cmd_resolve(&args[1..]),
        "smoke" => cmd_smoke(&args[1..]),
        _ => {
            eprintln!("Unknown command: {}", args[0]);
            print_usage();
            std::process::exit(1);
        }
    }
}

fn print_usage() {
    println!("Luro Engine CLI v{}", env!("CARGO_PKG_VERSION"));
    println!("Usage:");
    println!("  luro info                         Show engine & stdlib summary");
    println!("  luro new <name> [--2d | --3d]     Scaffold a new Luro game project");
    println!("  luro vault search <query>         Search local Luro Vault (0 AI tokens)");
    println!("  luro resolve <prompt>             Run Resolve-Before-Generate in ZeroCostLocal mode");
    println!("  luro smoke [--2d | --3d]          Run 120-frame headless smoke test");
}

fn cmd_info() {
    let vault = VaultIndex::with_stdlib();
    println!("Luro Engine v{} (Luau + Rust + Open)", env!("CARGO_PKG_VERSION"));
    println!("Embedded deterministic stdlib entries: {}", vault.len());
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

    let starter_scene = SceneDocument::default_starter(mode);
    if let Err(err) = starter_scene.save_to_file(scenes_dir.join("main.lscene")) {
        eprintln!("Failed to write main.lscene: {err}");
        std::process::exit(1);
    }

    println!(
        "Created Luro {:?} project '{}' at ./{}",
        mode,
        name,
        root.display()
    );
}

fn cmd_vault(args: &[String]) {
    if args.first().map(String::as_str) != Some("search") || args.len() < 2 {
        eprintln!("Usage: luro vault search <query>");
        std::process::exit(1);
    }
    let query_text = args[1..].join(" ");
    let vault = VaultIndex::with_stdlib();
    let results = vault.search(&VaultQuery::from_text(&query_text));

    if results.is_empty() {
        println!("No matches in local Vault for '{}'.", query_text);
        return;
    }

    println!("Local Vault matches for '{}' (0 AI tokens):", query_text);
    for m in results.iter().take(5) {
        println!(
            "  - {} [tier={:?}, score={:.2}] — {}",
            m.manifest.id, m.tier, m.score, m.manifest.summary
        );
    }
}

fn cmd_resolve(args: &[String]) {
    if args.is_empty() {
        eprintln!("Usage: luro resolve <prompt>");
        std::process::exit(1);
    }
    let prompt = args.join(" ");
    let mut vault = VaultIndex::with_stdlib();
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

fn cmd_smoke(args: &[String]) {
    let mode = if args.iter().any(|a| a == "--2d") {
        SceneMode::D2
    } else {
        SceneMode::D3
    };
    let doc = SceneDocument::default_starter(mode);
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
