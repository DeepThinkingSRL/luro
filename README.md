# Luro Engine

Luro Engine (**Lu**au + **R**ust + **O**pen) is an open-source 2D and 3D game engine written in
Rust. It includes a visual editor, a standalone runtime, a CLI and an MCP server, with local-first,
optional AI assistance. Part of [DeepThinking](https://deepthinking.do).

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
