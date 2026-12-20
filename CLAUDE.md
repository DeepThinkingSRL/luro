# Luro Engine

Open-source (MIT) 2D/3D game engine in Rust: editor, runtime, CLI and MCP server in one Cargo
workspace. The repo is **public**.

Follow the `deepthinking` skill (company standard) and the `ub-mode` skill for every code change.
Read [`CONTEXT.md`](CONTEXT.md) before changing anything: it is the verified context of this repo.

## Product rules

- Every game must open, edit, run and export without AI. Try `luro-stdlib` and the Luro Vault
  before any model call, and keep a zero-token fallback.
- `luro-rules` stays deterministic (same state, seed and commands give the same events) and has no
  GPU, UI or network dependency.
- Never persist or log a user's AI key.
- Public repo: no internal hostnames, IPs, credentials or private project details in code, docs or
  examples.
- Never push a `v*` tag, publish a crate or create a release without the owner's explicit
  permission.

## Before pushing

```bash
cargo build --workspace
cargo test --workspace
cargo run -p luro-cli -- smoke --3d
cargo fmt --all -- --check                              # not clean yet (CONTEXT.md, Known debt)
cargo clippy --workspace --all-targets -- -D warnings   # not clean yet (CONTEXT.md, Known debt)
```

`main` is the only branch. Nothing deploys; a `v*` tag builds release archives.
