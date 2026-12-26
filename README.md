# Luro Engine

Luro Engine (**Lu**au + **R**ust + **O**pen) is an open-source 2D and 3D game engine written in
Rust. It includes a visual editor, a standalone runtime, a CLI and an MCP server, with local-first,
optional AI assistance. Part of [DeepThinking](https://deepthinking.do).

## Cinema Studio (08–47)

[Import Bob props and MakeHuman/MPFB characters](docs/ASSET_IMPORT.md) into the project library.
Start with the [studio guide](crates/luro-mcp/studio/README.md) and its editable recipes.
Use luro_library_3d to validate character and prop manifests, luro_direct_3d to plan acting,
contacts, shots and focus, then luro_export_video for preflight and assembly. The editor
and renderer share timeline data. No external model service is required for playback.

- For close-ups, try [facial acting](crates/luro-mcp/studio/facial-closeup.json). The rig
  must supply compatible bones or morphs; verify rendered frames as well as pose tests.
- For lighting, weather, surfaces and final grading, see the mirror, storm, materials and
  finish recipes. Review camera coverage in each target aspect ratio.
- Cinema 46–47 adds gait diagnostics, optional grounded strides and experimental lower
  garment fitting. An audit is not a correction; inspect the actual costume in motion.
  See [technical limits](CONTEXT.md#known-debt) before relying on these features.

## Run locally

Requires [Rust](https://rustup.rs/) (current stable). On Linux, install the audio and windowing
libraries first:

```bash
sudo apt-get install -y pkg-config libasound2-dev libxkbcommon-dev libwayland-dev libx11-dev \
  libxcb-shape0-dev libxcb-xfixes0-dev
```

```bash
cargo run -p luro-cli -- doctor        # check the local toolchain and optional tools
cargo run -p luro-editor               # open the editor
cargo run -p luro-editor -- examples/luro_chronicles/scenes/level1_valley.lscene
cargo run -p luro-cli -- play examples/luro_chronicles/scenes/level1_valley.lscene
cargo run -p luro-cli -- new my_game --template chronicles
cargo run -p luro-editor --bin luro-ccg   # Eternum card-game client
```

To connect an AI client over MCP, see [`docs/MCP_GUIDE.md`](docs/MCP_GUIDE.md).

## Start a film with an AI agent

Give the agent the [studio quick start](crates/luro-mcp/studio/README.md) or the MCP resource
`luro://studio/guide`. To try the [editable scene recipe](crates/luro-mcp/studio/shot.json),
run these commands from the repository root with Python 3.10+ and a wgpu adapter.

```sh
cargo build --locked -p luro-mcp
python tools/luro_studio.py --wav
```

The command prints the path to a fresh project, a stereo mix, a JSON report and storyboards
for both 16:9 and 9:16. Add `--export` to render MP4 files with FFmpeg. To keep your work,
set `--out` to a new folder outside the temporary `target/` directory.

## Create a 3D game

![Sanctuary, rendered by Luro](examples/world3d/sanctuary/preview.png)

On Windows, [edit](examples/world3d/Editar%20Santuario.cmd) or [play](examples/world3d/Jugar%20Santuario.cmd)
the sanctuary. On any desktop, run the first command below to open it. The other two commands
generate and open a separate adventure.

```bash
cargo run -p luro-editor -- examples/world3d/sanctuary
cargo run -p luro-cli -- generate "Aventura 3D en un oasis" --out mi_oasis
cargo run -p luro-editor -- mi_oasis
```

Use **Proyectos → 3D desde una descripción** or **Copiloto IA → Nuevo 3D** in the editor.
Pick a forest, oasis, alpine or neon environment, choose adventure or FPS, and set a seed to
reproduce the terrain. Select **Aceptar** and then **Play**.

| [Oasis adventure](examples/world3d/oasis/scenes/main.lscene) | [Neon FPS](examples/world3d/neon/scenes/main.lscene) |
| --- | --- |
| ![Oasis](examples/world3d/oasis/preview.png) | ![Neon arena](examples/world3d/neon/preview.png) |

[Try the demos](examples/world3d/README.md) or [create a game over MCP](docs/MCP_GUIDE.md).
The [sanctuary](examples/world3d/sanctuary) includes Blender sources, JSON recipes and GLBs.
You can play and edit it without Blender.

## Animation and filmmaking

![Seven animated characters in Luro](examples/world3d/personajes.png)

Browse seven animated characters and 32 props in **Assets → Biblioteca 3D**.
Direct actors, cameras and effects in **Animador → Cine y video** or through MCP.
The [audio studio](docs/ESTUDIO_AUDIO.md) supports local Spanish and English voices,
phoneme timing, stereo music and ambience.

- [La tercera luz](examples/world3d/sanctuary/La-tercera-luz/README.md) includes five editable scenes, a five-minute film and subtitles.
- El último guardián has [Spanish](examples/world3d/sanctuary/Guardian-es.mp4) and [English](examples/world3d/sanctuary/Guardian-en.mp4) versions. [Edit the scene](examples/world3d/Editar%20Guardian.cmd).
- [Watch the duel](examples/world3d/sanctuary/Duelo-Final.mp4), [edit it on Windows](examples/world3d/Editar%20Duelo.cmd) or read the [studio guide](docs/STUDIO_3D.md).

The example videos use Git LFS. Run `git lfs pull --include="examples/world3d/**/*.mp4"`
to download them if your checkout contains only pointers.

## Test

```bash
cargo build --workspace
cargo test --workspace
cargo run -p luro-cli -- smoke --3d
```

## Release

Nothing deploys. Pushing a `v*` tag runs `.github/workflows/release.yml`, which builds the editor
and CLI for Windows, Linux and macOS and attaches the archives to the workflow run. Tags need the
owner's permission.

## More

Architecture, crates, glossary, product rules and known debt: [`CONTEXT.md`](CONTEXT.md).
Agents and contributors follow the DeepThinking company standard (see [`CLAUDE.md`](CLAUDE.md)).

## License

[MIT](License).
