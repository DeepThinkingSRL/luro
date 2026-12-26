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

Optional acting tracks (`luro_core::acting`, applied by `luro-render` in `acting`, `mocap`
and `morph`) add per-actor two-bone IK with poles, grip, moving contacts and planted feet,
gaze, facial presets, blinks, glTF morphs, viseme keys imported offline from character
timestamps, and BVH or glTF motions retargeted by bone name. An optional `grasp` on arm
reach keys (`luro-render` `grasp`) wraps per-digit curls and an opposing thumb around a
horizontal handle in a canonical palm socket and can orient the wrist; the scalar grip is
unchanged without it. MCP `assets_apply` `grip_socket` seats held props in that socket, and
`tools/cinema_lantern.py` generates a matching storm lantern GLB with Blender.
An optional `pen` inside that grasp (`luro_core::pen`, applied by `luro-render` `pen`) holds
a straight pen in a tripod grasp solved against the rig's skinned finger vertices; the key
target becomes the pen tip, the arm and wrist follow a world path relative to the paper
normal, and pen keys whose tip cannot reach are refused. MCP `assets_apply` `pen_socket`
seats a pen whose origin is its tip, and `tools/cinema_pen.py` generates one. Optional `ink` on
pen keys (`luro_core::ink`, sampled from the final drawn tip by `luro-render` `ink`) deposits
strokes only where the tip is within `contact` of the paper plane, cut at timeline time and
drawn as an ordinary depth-tested mesh ribbon while the cinematic cursor is set; scenes without
ink render and serialize as before. Optional `contact` on a grasp (`luro_core::contact`, solved by
`luro-render` `contact`) turns the key target into a handle-axis or palm-skin point with world
palm and finger directions; the arm, wrist and fingers are solved so the drawn socket meets it,
and held contacts more than 10 mm off are refused at validation. The opt-in MCP `contacts` input
of `luro_direct_3d` bakes two-hand handle holds (handle actor keys plus prop-relative grip keys)
and two-actor palm contacts into those ordinary tracks and reports measured errors. They are stored in
`CinematicTrack.acting`, omitted when empty, and evaluated purely from timeline time.
Optional `CinematicTrack.footing` (`luro_core::footing`, applied by `luro-render` in
`footing` inside the shared body pose, after motion layers and before reach IK) locks feet to
a flat ground during user-timed plants; no gait phase is assumed for any rig. The opt-in MCP
`footing_auto` input of `luro_direct_3d` detects those plants once from the uncorrected
shared pose (`luro_render::footing::detect_footing`, pure `luro_core::footing::detect_plants`)
and stores them as ordinary plants. Optional `CinematicTrack.terrain` (`luro_core::terrain`:
static support boxes for ramps and stair treads, shared pure math; applied by `luro-render`
`ground` inside that lock) fits plants and sole tilt to the support under them, lowers and
shifts the pelvis for reach and weight transfer and keeps swing clearance; with it,
detection (`detect_plants_on`) measures soles against those supports. Actor roots still
follow their keys only; without `terrain` poses and files are unchanged. The opt-in
`grounded` of a terrain actor (`luro_core::terrain::Grounded`, Cinema 47a; measured by
`luro-render` `grounding`, applied first in `ground`) moves the pelvis vertically every frame
so the lower skinned sole of the final pose rests on the support during selected clips, holds
plants in X and Z only and lifts a travelling released foot on a short arc; `footing_auto`
then uses `detect_grounded_plants` (holds every near-ground sample, eases at the swing apex,
splits holds the body walks away from). The opt-in `stride` of a grounded terrain actor
(`luro_core::stride`, pure planner; `luro-render` `stride_walk`, applied in `ground`) replaces
that height-based support for walking: alternating short steps are timed from route motion
(released at motion onset, about 56 % stance, one foot always down, a closing step after the
stop), holds keep the lateral spacing in the rotating hip frame and swings bow around the
standing foot, the pelvis height comes from the rig's standing height lowered at most
`max_drop` for reach, and `footing_auto` stores the planned holds as ordinary plants.
Roots, routes and yaw are never edited. Optional `CinematicTrack.garments`
(`luro_core::garment`, Cinema 47c; `luro-render` `garment_fit`, MCP `garments` input of
`luro_direct_3d`) rebuilds the lower band of selected garment materials from its rest shape
carried by the posed pelvis and widens it into a smooth convex envelope around both final
skinned legs; the fit is written as bind-space positions into the actor's own GPU vertex
buffer (main, shadow and mirror passes) and `gait_audit` samples the same geometry. Pure per
frame, omitted from files when absent.

Optional `CinematicTrack.secondary` (`luro_core::secondary`, applied by `luro-render` in
`secondary`) adds seek-stable damped bone chains with body capsules, breathing and idle sway.
Optional `CinematicTrack.strands` (`luro_core::strands`, applied by `luro-render` `strands`
after secondary in the shared body pose) simulates scarf, garment-panel, hair and pendant bone
chains as point masses at a fixed 240 Hz with exact lengths, bend limits, damping, gravity,
wind, lateral links and body capsules, integrated over a bounded window ending at timeline
time (seek-stable, no cache); it is not cloth. `tools/cinema_strands.py` extends
`tools/cinema_scarf.py` into a separate 64-joint Mara GLB with hair and pendant chains.
Optional `CinematicTrack.facial` (`luro_core::facial`, applied by `luro-render` `facial` in
the shared face pass) adds per-actor overlapping weighted emotions, short microexpressions,
small eye darts and eased blinks on top of the acting face, plus optional speech dynamics for
imported visemes (coarticulation, held bilabial closures, lagged jaw) that keep key times.
The opt-in `articulation` of an MCP `lipsync` line imports existing Spanish character timing
while skipping bracketed tags and closing the mouth only for real pauses. Both are pure
functions of timeline time; without them faces and files are unchanged.
Optional `CinematicTrack.presence` (`luro_core::presence`, applied by `luro-render` `presence`
in the shared body pose) adds per-actor asymmetric breathing, restrained weight transfer,
seeded micro-movement, timed emotional beats (fear, nervous, surprise, anger, sadness) with a
face response and choreographed body language, and eye-led looks whose head follows after a
lead. The body runs after motion layers and before footing and reach IK with the feet put
back by leg IK and the root untouched; looks run before the acting gaze, which keeps priority;
lip-synced mouth shapes and blinks are kept. Rigs without eye joints turn the head only. A
directed actor with presence is posed and drawn even when its sample has no clip, including
imported project GLBs (`luro_render::attach::directed`, shared by the renderer and
`attach::drawn_pose`); its body starts from the rig's Idle clip or, without one, its first
clip. Without presence, clip-less non-bundled meshes keep their static draw. It is
identity outside its windows; the MCP `presence` input of `luro_direct_3d` stores it and adds
a read-only `meta.presence`. Cinema references treat it as part of the actor's acting layer and
its look anchors as gaze anchors.
The opt-in `choreography` input of `luro_direct_3d` (pure `luro_core::choreo`, rig
measurements and drawn probes in `luro_render::choreo`, MCP `luro-mcp` `choreo`) compiles
hug, push with recoil, holding hands and a one-prop handoff (Cinema 34), and run, brake,
backpedal, sit and stand (Cinema 35) once into ordinary actor, prop and acting reach keys with
poles and prop contacts; it claims limb windows, never edits authored keys, refuses conflicts,
impossible staging and drawn wrists more than 50 mm off, and adds a read-only
`meta.choreography` measured on the drawn poses. A handoff sent with `already_held: true`
(`choreo::compile_with` `Options`) has the giver grip the prop fully from 0 s until the release,
claims that arm from 0 s and keys the prop in its carry from 0 s. Without it nothing changes.
The opt-in `beats` and `focus` of the MCP `director` (pure camera-move and focus math in
`luro_core::film_direction`, planning in `luro-mcp` `film` and `director`, Cinema 36 to 38)
plan motivated coverage from narrative beats (establish, dialogue, tension, reveal, reaction,
action; inserts on small moving props), bake locked, follow, band-limited handheld,
leading steadicam and push-in moves into ordinary rail keys, and bake focus that tracks named
eyes or prop origins with eased rack pulls into lens focus keys measured from
`movie::frame_camera`. With `choreography` they compile after it, so compiled prop keys count;
`meta.director.film` reports reasons, measured framing, camera steps and focus samples.
Without them the director is unchanged; playback needs nothing new. The opt-in
`director.editorial` (`luro-mcp` `editorial`, Cinema 40) plans cuts and shot choices from
supplied line, silence, action, transfer, tension and protected timing (no audio is generated
or read) and compiles them to those beats, with explanations in `meta.director.editorial`.
The opt-in `continuity` of `luro_direct_3d` and preflight check `continuity` (`luro-mcp`
`continuity`, Cinema 39) compare the export camera and world state on both sides of every cut
(screen order and line, eyeline from authored gaze, actor and prop jumps, prop holders with
expected windows) and focus targets that leave the frame during a cue; read-only, never edits.
Optional `CinematicTrack.lighting` (`luro_core::grade`) adds a key/fill/rim rig, genre looks
graded through a 3D LUT, depth fog with light shafts and shadow softness in the shared
renderer; without it the post-process path is unchanged.
Optional scene-level `SceneDocument.cinema_stage` (`luro_core::stage`, Cinema 41 and 42; drawn
by `luro-render` `stage_render` and `wgpu_renderer`; MCP `stage` input of `luro_direct_3d`,
`luro-mcp` `stage`, read-only `meta.stage`) adds a photographic light rig, whose directional
key replaces the sun for the frame and drives the shadow map (softness, bias, strength) with
shadowless fill, rim and ambient (`neutral`, `warm_practical`, `cool_night` presets with
validated overrides), and one static vertical planar mirror: a second scene pass from the
camera reflected in the mirror plane, clipped at the plane, shown on the depth-tested mirror
rectangle, without recursion, with optional per-entity exclusion from the reflection only.
It applies while the cinematic cursor is set (or always with `scope: always`), never edits
scene lights, survives later direction edits and is omitted from files when absent; editor
renames and deletions keep exclusions consistent (`luro_editor::cinema_edit`).
Recipe: `crates/luro-mcp/studio/hotel-mirror.json`. Optional scene-level
`SceneDocument.cinema_atmosphere` (`luro_core::atmosphere`, Cinema 43; drawn by `luro-render`
`atmosphere_render` and `wgpu_renderer`; MCP `atmosphere` input of `luro_direct_3d`, `luro-mcp`
`atmosphere`, read-only `meta.atmosphere`) adds a depth-aware post-process fog (start, density,
color, cap, exponential height falloff) and up to 8 bounded world-space particle volumes (rain
streaks along wind plus terminal fall speed, dust motes, snow; at most 12000 particles). Each
particle is a pure function of seed, volume name, index and timeline time and wraps inside its
box, so seeking and cuts are exact; particles use the depth-tested particle pass, so walls and
actors hide them. It follows the stage scope rule and is omitted from files when absent.
Recipe: `crates/luro-mcp/studio/hotel-storm.json`. Optional scene-level
`SceneDocument.cinema_materials` (`luro_core::material_look`, Cinema 44; drawn by `luro-render`
`material_render`, `wgpu_renderer` and `shaders.wgsl` surface modes 7 to 11; MCP `materials` input
of `luro_direct_3d`, `luro-mcp` `materials`, read-only `meta.materials`) assigns skin, hair, cloth,
metal or glass shading to a whole entity or, by glTF material name or index, to only those
primitives of a skinned GLB actor (index ranges read from the same GLB in the skinned loader's
order). The profile is per-draw instance data: source assets and shared GPU meshes are never
modified, other actors using the same GLB keep their draw, and unselected primitives keep their
vertex colors. Glass is drawn after opaque surfaces, back to front, as a multiplicative
transmission draw plus an additive Fresnel draw without depth writes. It follows the stage scope
rule, is omitted from files when absent, and editor renames and deletions keep it consistent.
Recipe: `crates/luro-mcp/studio/cinema-materials.json`. The stage mirror reflection draws every
entity with its original shading, so opaque profiles appear unprofiled there and glass is absent
(`meta.materials` warns). Optional scene-level `SceneDocument.cinema_finish` (`luro_core::finish`,
Cinema 45; applied by `luro-render` `finish_render` and `wgpu_renderer`; MCP `finish` input of
`luro_direct_3d`, `luro-mcp` `finish`, read-only `meta.finish`) is a reusable film look
(`neutral`, `hotel_noir`, `archival_photo`) built from existing post controls and applied once:
exposure multiplied by `2^exposure_ev` (-3 to +3 EV), the profile grade with color overrides
baked into the lighting LUT, a vignette and depth of field that either follows the track lens
focus keys (moving focus included) or is a fixed focus on tracks without them. Lens optics run
first and are kept; a fixed focus over lens focus keys, `follow_lens` without them and grading
together with grading track lighting are refused. It follows the stage scope rule and is omitted
from files when absent. Recipe: `crates/luro-mcp/studio/hotel-noir-finish.json`. The MCP `director` input of
`luro_direct_3d` bakes cues over moving actors into ordinary camera keys, cuts and subtitles.
Its opt-in `visibility` (`luro-mcp` `visibility`) reads the scene's static meshes (transformed
`builtin://cube` boxes, other built-in static meshes as renderer triangles; GLBs and terrain
are reported as ignored) and faces measured from the drawn head bone, keeps the camera out of
surfaces, checks every key face over whole shots of moving action, re-aims or goes wide,
composes for 9:16 native or 16:9 safe areas with headroom, plays on the camera rail and
refuses takes with no clear view; without it the director is unchanged.
The opt-in `motion_audit: true` of `luro_direct_3d` (pure `luro_core::motion_audit`, MCP
`luro-mcp` `motion_audit`) adds a read-only `meta.motion_audit` when reviewing, previewing or
saving: code `wrong_side_self_reach` marks arm reach keys anchored to their own actor that keep
a hand past the spine plane on the wrong side (actors face +Z, right is -X) at weight 0.5 or
more for 0.75 s while the actor moves or turns. It samples playback interpolation, never edits
tracks or files and is an advisory, not a collision test.
The opt-in `surface_audit: true` (`luro-render` `surface_audit`, MCP `luro-mcp` `surface_audit`)
adds a read-only `meta.surface_audit`: each distinct scene GLB (bundled or project
`assets/models/`, through the checked project paths, embedded buffers only) is scanned once in
bind/rest space for faces of different materials of one mesh that are near-coplanar and overlap
with positive clipped area (z-fighting risk), with bounded work and explicit partial coverage.
The opt-in `pose_audit` (true or options; `luro-render` `pose_audit`, MCP `luro-mcp` `pose_audit`)
adds a read-only `meta.pose_audit`: forearm and hand centre lines of the final drawn poses
(`attach::drawn_pose`, reach IK included) tested against the actor's own abdomen and chest
ellipsoids measured from rig landmarks and skinned vertices, with depth, interval, peak, reach
weight and unsupported rigs as partial coverage; an abdomen whose skinned band is narrower than
half the hip joint spacing is raised to it and labelled `hip_joint_landmarks`. The opt-in `gait_audit` (true or options; `luro-render`
`gait_audit`, MCP `luro-mcp` `gait_audit`, also an opt-in preflight check `gait`, Cinema 46) adds
a read-only `meta.gait_audit` from the final drawn poses with the mesh CPU-skinned every sample:
leg vertices outside every covering layer of selected garment materials (sleeves, seams, a hip
band and rest-pose crossings excluded) whose body path from the hip joint passes through that
layer, with proper leg and garment triangle-triangle intersections (rest versus animated, seams
and coplanar contacts excluded) as independent evidence in `garment_check`, leg crossing across the hip axis, inter-leg capsule
penetration, and foot sinking, stance drift, hovering and both feet off the ground (airborne or
hover) from evaluated sole vertices, with motion phases, budgets and partial coverage; it fixes
nothing. The opt-in
`motion_quality` (`luro-render` `motion_quality`, MCP `luro-mcp` `motion_quality`) adds a
read-only `meta.motion_quality` of pops, angular snaps and implausible arm poses in the final
drawn poses with fixed thresholds, skipping sample windows that span camera cuts; it is also a
preflight check run only when listed. The opt-in `reach_fix` mode of `luro_direct_3d` (pure
`luro_core::reach_fix`, MCP `luro-mcp` `reach_fix`) previews, and applies only with the
preview's track fingerprint, a mirror of local X on self-relative arm reach keys that cause
`wrong_side_self_reach`, refusing grasps, plants, foreign poles and stale or conflicting edits,
and returns exact inverse edits for undo. The opt-in preflight (`luro-mcp` `preflight`:
`preflight` on `luro_direct_3d`, `preflight_only` on `luro_export_video`, which then renders and
writes nothing) combines timeline gaps, framing and static occlusion of selected subjects with
the export camera (`movie::frame_camera`) and the motion, surface and pose audits into one
report with severities, coverage and a status that is `clean` only with complete coverage.

Reusable project assets (`luro_core::asset_studio`) are JSON manifests in
`assets/library/<id>.json` for characters with age/body variants, wearables, accessories and
environment sets. Paths are checked as project-relative and resolved without symlinks or
escapes. Worn items are stored in the optional `SceneDocument.attachments` (omitted when
empty) and placed every frame by `luro-render` (`attach`) on the carrier's final drawn bone,
in game play and in cutscenes. The renderer and `attach` share one pose function (crossfade,
motion layers, acting IK and gaze, face, secondary, strands), so worn items never diverge from the
body; they are rigid and ignore morphs. MCP exposes them as `assets_*` operations of
`luro_library_3d`.

The production pipeline (`luro_core::production`, rendered by `luro-render`
`movie::program`) assembles trimmed shots of saved films with cuts, crossfades and dips into a
frame-exact program, maps dialogue and action timing, runs QA and writes a portable
`luro.edit` JSON interchange. Its only audio is an existing user PCM WAV, analysed and muxed
by FFmpeg; nothing is synthesised. MCP exposes it as the `op` mode of `luro_export_video`.
The studio guide documents the combined workflow and its limitations.

Cinematic data refers to scene entities by name. `luro_core::cinema_refs` (pure) finds those
references in every layer and in attachments, renames them atomically and plans deletions as
owned layers versus blocking references of other entities; the editor
(`luro_editor::cinema_edit`, Inspector rename, Del, timeline pose removal and the Cinema
layers panel in `panels/cinema.rs`) applies them as single snapshot undo steps and refuses
unsafe edits with nothing changed. The panel's foot plant baking calls the same
`luro_render::footing::detect_in_scene` as MCP `footing_auto`. See the studio guide for the
exact workflow and limits.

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
| LURO_BOB | Optional Bob executable for [offline asset import](docs/ASSET_IMPORT.md) | developer machine |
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
(`examples/eternum_vertical_slice/ui/i18n.json`). The editor's Cinema tools use it through
`luro_editor::cinema_i18n` (all new copy in `es` and `en`); the rest of the editor and the CLI
are not localized (see Known debt).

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
  mixed). Since 2026-12-24 only the Cinema tools (`luro_editor::cinema_i18n`) are localized;
  their language choice is not persisted.
- 2026-12-24 — **Cinema reference guard scope:** renames and deletions keep cinema references
  consistent only through the editor Inspector, Del and the timeline pose list. Whole-scene or
  whole-track replacements (Live-Link reloads, MCP directions, hand edits) rely on their own
  validation, and deleting a parent still leaves its children with a missing parent.
- 2026-12-24 — **Cinema stage scope:** the light rig and mirror have no editor panel (MCP and
  scene files only), one static vertical mirror per scene, and the reflection pass is an
  unculled second scene pass. See the studio guide for the full list.
- 2026-12-25 — **Cinema atmosphere scope:** no editor panel (MCP and scene files only);
  particles are unlit, additive, not reflected by the stage mirror and hidden by the viewport
  particle toggle; no splashes, wet surfaces or collisions inside a volume. See the studio guide.
- 2026-12-25 — **Cinema materials scope:** no editor panel (MCP and scene files only); profiles
  are shading approximations (no subsurface diffusion, hair direction assumed from world up,
  glass without refraction, per-entity glass sorting; the stage mirror shows opaque profiles
  with original shading and omits glass); per-material selectors only on posed skinned GLB
  actors. See the studio guide.
- 2026-12-25 — **Cinema finish scope:** no editor panel (MCP and scene files only); static over
  the timeline; 16^3 8-bit LUT; depth of field is the existing single-pass depth blur; no grain
  or film emulation. See the studio guide.
- 2026-12-25 — **Gait audit scope:** advisory only (no auto-fix, no editor panel); discrete
  samples, flat ground, capsule estimate for inter-leg depth, garment crossings judged within
  `search_depth` of a covering triangle and only when the hip-to-vertex body path crosses it;
  samples cut by a budget report no crossing and surface intersection counts are then lower
  bounds; morphs, attachments and cloth are not tested. See the
  studio guide.
- 2026-12-25 — **Grounded locomotion scope:** without `stride`, turning while walking still
  drifts and briefly crosses the legs and a walk start from Idle keeps some slide. With
  `stride`, the pelvis ignores the clip's own vertical hip motion, held soles stay level (no
  heel strike or toe-off roll), the clip's leg phase is not matched to the plan, flat or box
  supports only were tested, and garments are not deformed unless `garments` is set (Cinema
47c: a geometric drape, not cloth). See the studio guide.
- 2026-12-26 — **Garment fit scope:** radial envelope (no split skirts, wind, folds or
  self-collision), shallow hem dents near a knee, no editor panel, renames do not update its
  targets; storyboard pixels of skinned humanoids did not reflect the fit in the headless test
  environment (see the storyboard debt below), only the GPU upload is tested. See the studio guide.
- 2026-12-20 — **Line endings:** 181 tracked text files are stored with CRLF, while
  `.editorconfig` asks for LF. Renormalize in a separate commit.
- 2026-12-20 — **Hard-coded endpoints:** `luro-runtime` and `luro-net` embed example remote URLs
  for content packs and a platform API. Move them to project configuration.
- 2026-12-20 — **Binaries in git:** `assets/` and `legacy/go-ebiten/assets/` hold the same 1 MB WAV
  twice; `legacy/go-ebiten/` is an archived prototype kept in the tree.
- 2026-12-20 — **Branches:** a stale remote branch `agent_mode_v0` (last commit 2025-07). The
  standard has no model yet for a public engine released by tags from `main`.
- 2026-12-24 — **Storyboard close-ups of bundled humanoids:** in the headless test environment,
  storyboards of `builtin://elias` and `builtin://mara` at `[0,0.85,0]` showed the same figure
  for both rigs, about 0.94 m tall (rows 172-359 of 360 from `[0,1,2.4]` at 40 degrees), with
  pixels identical with or without acting visemes and the facial layer. Cameras aimed at the
  head (about 1.54 m in the drawn pose) showed almost no actor pixels. The CPU-skinned pose
  that the renderer uploads does move the face, so the face tests measure vertices. The cause
  in the GPU path was not found.

## Security history

- 2026-12-20 — gitleaks v8.30.1 over the full history (77 commits): one finding, a false positive
  (a well-known public sample value from an RFC, not a credential). It is allowlisted by fingerprint
  in `.gitleaksignore`. No real secret was found and nothing is pending rotation.


### Shared humanoid assets

The editor and MCP enumerate library::all(), combining the original catalog and the 53-joint
humanoid pack. The product ships the GLBs; generator sources and regeneration instructions
are in tools/humanoids. The examples/world3d/cinema project demonstrates bundled characters
and project-local animated GLBs. No Blender or model provider is needed for playback.
