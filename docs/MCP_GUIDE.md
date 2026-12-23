# Luro Engine MCP server (`luro-mcp`) — connection guide

`luro-mcp` exposes Luro Engine to AI clients (Claude Code, Claude Desktop, Cursor and any other MCP
client) over the Model Context Protocol: JSON-RPC 2.0 on `stdio`. Clients can create and edit
scenes, render real GPU screenshots, run QA and export builds.

For short films, start with the [agent workflow](../crates/luro-mcp/studio/README.md) or
request `luro://studio/guide` through `resources/read`. Clients without resource support can
read the same Markdown and [JSON recipe](../crates/luro-mcp/studio/shot.json) from disk.

## 1. Build

```bash
cargo build --release -p luro-mcp
```

The binary is `target/release/luro-mcp` (`luro-mcp.exe` on Windows). You can also start it through
the CLI: `cargo run -p luro-cli -- mcp`.

## 2. Client configuration

Add this to your client's MCP config (for example `.mcp.json` for Claude Code,
`claude_desktop_config.json` for Claude Desktop, `.cursor/mcp.json` for Cursor), with the absolute
path of your clone:

```json
{
  "mcpServers": {
    "luro-engine": {
      "command": "<path-to-luro>/target/release/luro-mcp",
      "cwd": "<path-to-luro>"
    }
  }
}
```

Replace both placeholders with absolute paths and append `.exe` to the binary on Windows.
After updating the engine, rebuild the configured binary and restart your MCP client.
Or run it through `cargo`, as in [`mcp_config.example.json`](../mcp_config.example.json) (set `cwd`
to your clone).

## 3. Live-Link with the editor

1. Open the editor: `cargo run -p luro-editor`.
2. The top bar shows **`MCP: ON`**; the editor listens on `127.0.0.1:7799`.
3. Save manual changes with **Ctrl+S** before editing via MCP. The server edits the file on
   disk. Reloading the same scene preserves the camera, selection of surviving objects and
   undo history. Save again to persist an undo. Opening a different project resets history.
4. Stop **Play** before live editing. If a tool returns `editor_live_synced: false` during play,
   reopen the saved scene after stopping.
5. With the editor closed, the server works directly on project files.

## 4. Create a 3D game in two calls

Ask your agent to preview a neon FPS with seed 42 and create a new project after you pick
a variant. The server recognizes English and Spanish keywords and can build the world offline.

Call `luro_preview_3d` to render a 960 × 540 PNG with wgpu and inspect the world settings
without saving or modifying the editor.

```json
{"prompt":"FPS de neón","name":"Umbral","seed":42}
```

Call `luro_create_game_3d` with the same settings and a fresh folder. You can skip preview
if you lack a compatible graphics adapter.

```json
{"prompt":"FPS de neón","name":"Umbral","seed":42,"project_dir":"juegos/umbral"}
```

| Parameter | Meaning |
| --- | --- |
| `prompt` | Required. Defaults to forest adventure or neon for an FPS without an environment. |
| `style` | Overrides the prompt. Choose `forest`, `oasis`, `alpine` or `neon`. |
| `gameplay` | Overrides the prompt. Choose `adventure` or `fps`. |
| `seed` | Integer from 0 to 4294967295, derived from the prompt if omitted. Reuse the style, mode and seed to reproduce terrain and layout with new IDs. |
| `name` | Optional title. |
| `project_dir` | Required for creation. Existing paths are never overwritten. |

Creation includes a 60-frame simulation and returns paths, controls, settings and audit results.
Use `luro_render_screenshot` with `scene_path` and `view: "player"` to follow the hero instead
of seeing the adventure overview. Screenshots omit the runtime HUD.

Use Live-Link to edit the new scene. Reuse meshes with `luro_spawn_entity` and
`builtin://halo_gate`, `builtin://spire`, `builtin://basalt`, `builtin://summit`,
`builtin://desert_palm` or `builtin://meadow`. Their origins are at ground level.

### 3D art with Blender

For model creation, install Blender in its standard Windows or macOS location, put `blender`
on PATH or set `LURO_BLENDER` to the executable before launching MCP. The editor and player
load GLBs directly.

1. Call `luro_model_3d` in a project containing `luro.toml`. This recipe builds a two-meter beacon.

```json
{
  "project_dir": "projects/valle",
  "name": "Baliza",
  "parts": [
    {"shape":"cylinder","position":[0,0.12,0],"size":[0.85,0.24,0.85],"sides":8,"color":"#243453","bevel":0.03},
    {"shape":"box","position":[0.21,0.74,0],"size":[0.08,1.1,0.08],"color":"#E3A653","repeat":4},
    {"shape":"gem","position":[0,0.82,0],"size":[0.32,0.72,0.32],"color":"#74E6E4"},
    {"shape":"cone","position":[0,1.55,0],"size":[0.95,0.9,0.95],"color":"#BD4039","sides":8}
  ]
}
```

Each part uses its center as origin, XYZ in meters with Y up, `rotation_deg` in degrees and
sRGB color. Supported shapes are `box`, `cylinder`, `cone`, `torus`, `gem` and `sphere`.
Use `repeat` for radial copies around Y. Limits are 96 parts and 256 total objects.
For characters, set `rig: "humanoid"` and give each part a `bone`. Request a complete recipe
from `luro_library_3d` with `{"op":"recipe","id":"kaze"}`. Each revision stores the Blender
source and recipe in `art/blender` and a GLB in `assets/models`. Add `project_dir` to reuse
a [sanctuary recipe](../examples/world3d/sanctuary/art/blender).

2. Pass the returned `mesh_uri` to `luro_place_model_3d`. Preview first and set `preview` to
   `false` to save.

```json
{"scene_path":"projects/valle/scenes/main.lscene","mesh_uri":"assets/models/Baliza_ID.glb","name":"Baliza","height":2,"points":[[-3,4],[3,4]],"preview":true}
```

Each [x,z] point follows the terrain with optional `yaw_deg`. You can select each instance
in the viewport. Animate actors with `luro_direct_3d` or replace the hero with
`luro_set_character_3d`.

3. Call `luro_review_3d` with a scene or .lpak. Compare player, overview and overhead views.
   The overhead map disables fog, vignette and blur. Check `model_errors` and `issues`.

```json
{"scene_path":"projects/valle/scenes/main.lscene","look":"golden","post_process":{"exposure":0.85,"contrast":1.04}}
```

Review is read-only. Pass the same arguments to `luro_set_environment` on a .lscene to apply
them. Choose `cinematic`, `golden`, `neon`, `noir` or `fantasy` and fine-tune the settings.
To reframe an adventure, call `luro_edit_entity` with player controller parameters.
The sanctuary uses these settings.

```json
{"scene_path":"projects/valle/scenes/main.lscene","target_name":"HeroPlayer","attach_script":"luro.movement.tps_3d","script_params":{"camera_shoulder":1.35,"camera_height":1.5,"camera_distance":6,"camera_focus":1.75,"camera_lead":10.5}}
```

4. Run `luro_run_qa_and_smoke`, export locally with `luro_export_game` and review `game.lpak`
   with `luro_review_3d`. The package includes each referenced GLB under `assets/models/`
   once. Blender sources stay in the project.

### Preview and export for landscape and portrait screens

Call `luro_direct_3d` with a saved timeline to compare the same moments. With `both`, the
first group of PNGs shows the requested times at 640 × 360, followed by the same times at 360 × 640.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/guardian.lscene","times":[4,9],"format":"both","framing":"auto"}
```

Then call `luro_export_video` with a fresh file name. This example creates `guardian.mp4`
and `guardian-vertical.mp4` from the same timeline and stereo mix. Read `videos` for paths,
dimensions and frame counts. Existing files are protected.

```json
{"scene_path":"examples/world3d/sanctuary/scenes/guardian.lscene","output_path":"guardian.mp4","format":"both","resolution":1080,"fps":30,"framing":"auto"}
```

- `format` accepts `horizontal` (default), `vertical` or `both`. A single output always uses the given path.
- `resolution` sets the short side to 720 (default) or 1080. The long side is 1280 or 1920.
  Alternatively specify even `width` and `height` without `format` or `resolution`. FPS ranges from 1 to 60 and defaults to 30.
- `framing` affects portrait rendering only. `auto` samples visible actors and holds a zoom factor
  per shot. `fit` preserves the full 16:9 width. `native` retains the keyed vertical field of view.
  Preview fast action and props near the edges before rendering. No platform account is required.

## 5. Tools (34)

See the [3D studio](STUDIO_3D.md) and [audio studio](ESTUDIO_AUDIO.md) guides for workflows.

| Tool | What it does |
| :--- | :--- |
| `luro_library_3d` | Searches models, returns recipes and shares GLBs across projects |
| `luro_set_character_3d` | Changes an adventure character and checks available actions |
| `luro_preview_animation_3d` | Inspects a skeleton and returns up to four clip frames |
| `luro_playtest_3d` | Simulates input and returns poses, score, cooldowns and screenshots |
| `luro_direct_3d` | Directs cameras, actors and effects. Choose cameras, camera_move (orbit/follow/dolly_zoom/crane) or dialogue. Optional camera_rail and lens for manual shots. Preview up to six frames |
| `luro_score_3d` | Generates speech, dubbing and stereo mixes with optional WAV preview |
| `luro_export_video` | Renders MP4 with dialogue, music, ambience and effects |
| `luro_model_3d` | Creates editable Blender sources and a GLB |
| `luro_place_model_3d` | Previews or places up to 64 instances on terrain |
| `luro_review_3d` | Checks models and returns an audit and three scene or package views |
| `luro_preview_3d` | Previews an adventure or FPS in memory |
| `luro_create_game_3d` | Creates a playable project and returns its audit and controls |
| `luro_new_project` | Creates a project (`luro.toml` + `scenes/main.lscene`) from a playable template |
| `luro_inspect_scene` | Returns the whole scene (entities, scripts, weather, terrain, UI) as JSON |
| `luro_spawn_entity` | Creates 2D/3D entities with mesh or sprite, PBR, Rapier physics, lights, GPU particles and scripts |
| `luro_edit_entity` | Changes an entity's transform, PBR material, tag or scripts |
| `luro_delete_entities` | Deletes entities by name, tag or substring |
| `luro_apply_ai_tools` | Runs a batch of `AiToolCall` (`dress_biome`, `sculpt_terrain`, `spawn_water`, …) |
| `luro_sculpt_or_paint_terrain` | Sculpts hills and valleys or paints the 4-layer splat map |
| `luro_set_environment` | Sets the visual look, post-processing, sun hour (0–24), GPU weather (`clear`/`rain`/`snow`/`embers`) and day/night cycle |
| `luro_create_material` | Creates a reusable PBR `.lmat` material and optionally applies it |
| `luro_create_blueprint` | Creates a visual `.lblueprint`, compiles it to validated `--!strict` Luau and attaches it |
| `luro_write_luau_script` | Validates a `--!strict` Luau script in the sandbox, saves it and attaches it |
| `luro_validate_wgsl` | Validates custom WGSL shaders or `ShaderGraph` presets with `naga` |
| `luro_search_vault_and_stdlib` | Searches existing mechanics in the Luro Vault and `luro-stdlib` |
| `luro_render_screenshot` | Renders the scene on the GPU to PNG and returns the image |
| `luro_generate_2d_sprite` | Synthesizes cartoon-style 2D sprites as transparent PNG |
| `luro_run_qa_and_smoke` | Runs the AI QA audit and a deterministic headless simulation of 60+ frames |
| `luro_export_game` | Cooks the `.lpak` and exports for `steam-windows`, `steam-linux`, `steam-macos`, `android`, `ios` or `web` |
| `luro_rules_define_card` | Creates or updates a card (and optionally a Sovereign) in a `luro-rules` catalog and validates it |
| `luro_rules_validate_catalog` | Audits a card catalog: structure, cross-references, missing art, balance, deck legality |
| `luro_rules_simulate_matches` | Runs deterministic bot-vs-bot balance simulations and returns a matchup matrix |
| `luro_rules_inspect_replay` | Steps through a match replay and can verify bit-for-bit determinism |
| `luro_ui_generate_screen` | Creates or updates a declarative `luro-ui` screen from widgets or a preset |

### Resources (`resources/read`)

- `luro://studio/guide` — agent workflow in Markdown, including working copies, QA and export.
- `luro://studio/shot` — editable JSON recipe for the sanctuary actors, with times and export settings.
- `luro://stdlib/capabilities` — every built-in `luro.*` script and its parameters.
- `luro://vault/catalog` — the local Luro Vault catalog.
- `luro://templates/list` — available playable templates.
- `luro://editor/status` — live status of the editor Live-Link bridge.

## 6. Conventions for new projects

1. **One clean folder per project.** Start from `blank_2d` or `blank_3d` (`luro.toml` +
   `scenes/main.lscene` + `assets/sprites/` or `assets/models/`). The editor detects 2D or 3D,
   scopes the Content Browser to the open project and hides the other mode's tools.
2. **2D framing.** The standard 16:9 orthographic canvas covers `x ∈ [-7.11, +7.11]` and
   `y ∈ [-4.0, +4.0]` (`ortho_size = 8.0`). For fixed-screen games, tag an entity `FixedCamera` (or
   use an arcade controller such as `luro.arcade.cannon_defense_2d`) so Play Mode keeps the camera
   at `(0, 0)`.
3. **2D layers.** Always set `sorting_layer` explicitly (background `-10`, decoration `-5`,
   entities `2..7`) and keep sprite PNGs in `<project>/assets/sprites/`.
4. **Verify before delivering.** Render a real GPU screenshot with `luro_render_screenshot`, check
   it, then run `luro_run_qa_and_smoke` and `luro_export_game`.
