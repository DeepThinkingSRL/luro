# Luro Engine — Context

> Single source of context for people and AI agents. Verified against the code: when a change
> makes this file wrong, the same change fixes it. It extends the DeepThinking standard
> (`deepthinking` skill) and only records what is specific here.
> It wins over any older doc in this repo.

## What it is

Luro Engine (**Lu**au + **R**ust + **O**pen) is an open-source (MIT) 2D and 3D game engine written
in Rust. It ships a visual editor, a standalone runtime, a CLI, and an MCP server so AI clients can
build and inspect scenes. Its AI features are local-first: deterministic built-in systems and a
local asset store ("Luro Vault") are tried before any model is called, and a model is optional
(local Ollama, or a key the user brings). The main showcase is *Eternum*, a card-game vertical
slice in `examples/eternum_vertical_slice`. It has no hosted service and no customers of its own.

## Shared cinematic tracks

Game cutscenes, editor playback, storyboards and exports use the same scene actors and camera
keys. Rail interpolation and lenses are opt-in. Live optics affect a temporary view only while
the cinematic cursor is set. MCP camera moves and two-person dialogue compile to ordinary
tracks, with no model, audio service or Python dependency at playback. See the studio guide
for framing, focus distances and cue constraints.

## Architecture

- **Stack:** Rust, edition 2021, one Cargo workspace (`Cargo.toml`) with 16 crates under
  `crates/`, version `0.2.0-alpha.1`. No toolchain pin: it builds on current stable. The dev profile
  compiles dependencies at `opt-level = 3` so the editor runs smoothly in debug builds.
- **Crates:**

  | Crate | Role |
  |---|---|
  | `luro-core` | ECS (`hecs`), 2D/3D transforms, `.lscene` / `.lprefab` / `.lmat` (RON), `luro.toml` project manifest, clock, event bus |
  | `luro-render` | `wgpu` 2D/3D renderer: PBR, shadows, post-processing, glTF/GLB with GPU skinning, shader graph validated with `naga`, offscreen PNG render |
  | `luro-physics` | Rapier 2D/3D, character controller, terrain height field, A\* nav grid |
  | `luro-audio` | `rodio` playback, buses, procedural SFX, adaptive music |
  | `luro-input` | action-based input map (keyboard, gamepad, touch); also checked for `wasm32` |
  | `luro-scripting` | sandboxed Lua VM (`piccolo`) with instruction budgets, hot reload, visual blueprints |
  | `luro-stdlib` | deterministic controllers, cameras, combat, behavior trees, tabletop helpers |
  | `luro-vault` | local asset and capability store (BM25 + offline embeddings, `.lpkg` packages checked by SHA-256) |
  | `luro-ai` | AI tool-calling protocol, deterministic world dressing, providers (Ollama, OpenAI-compatible), QA playtester |
  | `luro-rules` | deterministic rules engine for card and turn-based games (no GPU, UI or network) |
  | `luro-ui` | in-game UI framework: screens, rich text, virtual scroll, i18n, accessibility |
  | `luro-net` | UDP/LAN co-op, WebSocket match server (RFC 6455), reconnect, spectator, replays |
  | `luro-runtime` | standalone player, headless smoke tester, asset cooker (`.lpak`), store export scaffolds |
  | `luro-editor` | visual editor (`eframe`/`egui` + `egui_dock`); binaries `luro-editor` (default) and `luro-ccg` |
  | `luro-cli` | binary `luro`: `info`, `doctor`, `new`, `play`, `vault`, `resolve`, `generate`, `smoke`, `build`, `mcp` |
  | `luro-mcp` | MCP server (JSON-RPC 2.0 over stdio), 34 tools and 6 resources, including the [AI studio guide](crates/luro-mcp/studio/README.md). See [`docs/MCP_GUIDE.md`](docs/MCP_GUIDE.md) |

- **Local ports:** the editor's Live-Link bridge listens on `127.0.0.1:7799` for `luro-mcp`.
  `luro doctor` only probes local Ollama (`127.0.0.1:11434`) and ComfyUI (`127.0.0.1:8188`).
- **Other folders:** `examples/` (sample projects, packaged into release archives), `assets/`,
  `legacy/go-ebiten/` (the archived Go + Ebiten prototype, not built by Cargo), and
  `GENERATIVE_ARCHITECTURE.md` (design notes for the Vault and "Resolve-Before-Generate").
- **Branch model:** `main` only. There is no dev or prod environment and nothing is deployed.
- **CI and release (`.github/workflows/`):**
  - `ci.yml` runs on every pull request and on push to `main`: gitleaks,
    build, test and CLI smoke on Linux, Windows and macOS (blocking), plus a `wasm32` check,
    `cargo audit`, rustfmt and clippy (not blocking yet). It publishes nothing.
  - `release.yml` runs only on a `v*` tag push or a manual run. It builds `luro-editor` and `luro`
    in release mode on three OSes and uploads the archives as **workflow artifacts**. It does not
    create a GitHub Release and does not publish crates.

## Glossary

| Term | Meaning |
|---|---|
| scene | A `.lscene` file (RON): entities, components, terrain, UI canvas. |
| Luro Vault | The local, offline store of reusable capabilities and assets, searched before any AI call. |
| Resolve-Before-Generate | Reuse from `luro-stdlib` or the Vault first; call a model only when nothing fits. |
| `.lpak` | Cooked asset pack produced by `luro-runtime` for a build target. |
| `.lpkg` | Vault package, verified by SHA-256. |
| Live-Link | Local TCP bridge that lets `luro-mcp` edit the scene open in the editor, with undo. |
| vertical slice | A complete playable sample (here, *Eternum*) built only from engine features and data files. |

## Configuration and secrets

The engine reads almost nothing from the environment.

| Variable | Purpose | Source |
|---|---|---|
| `LURO_BLENDER` | Optional Blender executable for creating 3D models | developer machine |
| `LURO_FFMPEG` | Optional FFmpeg executable for video export | developer machine |
| `LURO_VOICES` | Local voice environment and models, defaults to `.luro/voices` | developer machine |
| `LURO_MODEL_LIBRARY` | Optional shared GLB directory for the Vault | developer machine |
| `ANDROID_NDK_HOME` | Android NDK path, reported by `luro doctor` for Android export | developer machine |

An AI provider key (BYOK) is typed into the editor at runtime and kept in memory only; it is never
written to disk or read from the environment. `mcp_config.example.json` is an example MCP client
config with no secrets.

## Locales

`luro-ui` ships an i18n catalog with default `es` and fallback `en`; the *Eternum* slice uses it
(`examples/eternum_vertical_slice/ui/i18n.json`). The editor and CLI copy is not localized (see
Known debt).

## Product rules (extend the DeepThinking standard)

- **Engine first, AI as a copilot.** Every game must open, edit, run and export without any AI.
  Scene and asset formats stay human-readable and versionable.
- **Deterministic before generative.** Prefer `luro-stdlib` and the Vault; a model call is the last
  resort and must have a zero-token fallback.
- **`luro-rules` stays deterministic:** the same state, seed and commands give the same events, and
  replays verify bit for bit. It has no GPU, UI or network dependency.
- **Never persist a user's AI key.** Keep it in memory; never log it.
- The repo is **public**: no internal hostnames, IPs or credentials in code, docs or examples.

## Known debt

- 2026-12-20 — **Formatting:** `cargo fmt --all -- --check` reports 1352 hunks in 71 files. CI
  reports it without blocking; make it blocking after one `cargo fmt --all` commit.
- 2026-12-20 — **Clippy:** `cargo clippy --workspace --all-targets` reports about 80 distinct
  warnings in 11 crates (most in `luro-editor` and `luro-render`); with `-D warnings` it stops at
  `luro-rules`. CI reports it without blocking until it is clean.
- 2026-12-20 — **Dependency audit:** `cargo audit` (first run, in CI) reports 9 vulnerabilities in
  `serde_json` and `zip`, plus 15 warnings (unsound `heapless`, yanked `serde`/`ttf-parser` versions, unmaintained
  `paste`). CI reports it without blocking; upgrade in a separate PR. No `cargo deny`.
- 2026-12-20 — **wasm32 check fails:** `cargo check -p luro-core -p luro-input --target
  wasm32-unknown-unknown` fails because `uuid` has no randomness feature for that target. It has
  failed on `main` since at least 2026-12-07; CI runs it without blocking.
- 2026-12-20 — **Toolchain not pinned:** no `rust-toolchain.toml`; CI and release use floating
  `stable`.
- 2026-12-20 — **Workflows:** `release.yml` uses `actions/checkout@v4` and `upload-artifact@v4`
  and asks for `contents: write`, which it does not need.
- 2026-12-20 — **License file:** named `License` instead of `LICENSE`, and the copyright holder is
  "Luro Engine", which is not a legal entity. The terms (MIT) match `README.md` and
  `Cargo.toml`. The license was not changed.
- 2026-12-20 — **Language:** `GENERATIVE_ARCHITECTURE.md`, the example READMEs, the
  `legacy/go-ebiten` docs, code comments and editor copy are mostly Spanish. Translate when touched.
- 2026-12-20 — **No i18n in the editor and CLI:** their copy is hard-coded (Spanish and English
  mixed).
- 2026-12-20 — **Line endings:** 181 tracked text files are stored with CRLF, while
  `.editorconfig` asks for LF. Renormalize in a separate commit.
- 2026-12-20 — **Hard-coded endpoints:** `luro-runtime` and `luro-net` embed example remote URLs
  for content packs and a platform API. Move them to project configuration.
- 2026-12-20 — **Binaries in git:** `assets/` and `legacy/go-ebiten/assets/` hold the same 1 MB WAV
  twice; `legacy/go-ebiten/` is an archived prototype kept in the tree.
- 2026-12-20 — **Branches:** a stale remote branch `agent_mode_v0` (last commit 2025-07). The
  standard has no model yet for a public engine released by tags from `main`.

## Security history

- 2026-12-20 — gitleaks v8.30.1 over the full history (77 commits): one finding, a false positive
  (a well-known public sample value from an RFC, not a credential). It is allowlisted by fingerprint
  in `.gitleaksignore`. No real secret was found and nothing is pending rotation.


### Shared humanoid assets

The editor and MCP enumerate library::all(), combining the original catalog and the 53-joint
humanoid pack. The product ships the GLBs; generator sources and regeneration instructions
are in tools/humanoids. The examples/world3d/cinema project demonstrates bundled characters
and project-local animated GLBs. No Blender or model provider is needed for playback.
