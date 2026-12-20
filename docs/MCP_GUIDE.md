# Luro Engine MCP server (`luro-mcp`) — connection guide

`luro-mcp` exposes Luro Engine to AI clients (Claude Code, Claude Desktop, Cursor and any other MCP
client) over the Model Context Protocol: JSON-RPC 2.0 on `stdio`. Clients can create and edit
scenes, render real GPU screenshots, run QA and export builds.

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
      "command": "<path-to-luro>/target/release/luro-mcp"
    }
  }
}
```

Or run it through `cargo`, as in [`mcp_config.example.json`](../mcp_config.example.json) (set `cwd`
to your clone).

## 3. Live-Link with the editor

1. Open the editor: `cargo run -p luro-editor`.
2. The top bar shows **`MCP: ON`**; the editor listens on `127.0.0.1:7799`.
3. Every scene change `luro-mcp` makes shows up in the editor viewport at once, as one undo step
   (`Ctrl+Z`).
4. With the editor closed, `luro-mcp` works headless directly on the project files.

## 4. Tools (22)

| Tool | What it does |
| :--- | :--- |
| `luro_new_project` | Creates a project (`luro.toml` + `scenes/main.lscene`) from a playable template |
| `luro_inspect_scene` | Returns the whole scene (entities, scripts, weather, terrain, UI) as JSON |
| `luro_spawn_entity` | Creates 2D/3D entities with mesh or sprite, PBR, Rapier physics, lights, GPU particles and scripts |
| `luro_edit_entity` | Changes an entity's transform, PBR material, tag or scripts |
| `luro_delete_entities` | Deletes entities by name, tag or substring |
| `luro_apply_ai_tools` | Runs a batch of `AiToolCall` (`dress_biome`, `sculpt_terrain`, `spawn_water`, …) |
| `luro_sculpt_or_paint_terrain` | Sculpts hills and valleys or paints the 4-layer splat map |
| `luro_set_environment` | Sets the sun hour (0–24), GPU weather (`clear`/`rain`/`snow`/`embers`) and day/night cycle |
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

- `luro://stdlib/capabilities` — every built-in `luro.*` script and its parameters.
- `luro://vault/catalog` — the local Luro Vault catalog.
- `luro://templates/list` — available playable templates.
- `luro://editor/status` — live status of the editor Live-Link bridge.

## 5. Conventions for new projects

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
