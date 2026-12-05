use luro_core::{SceneDocument, SceneMode};

fn main() {
    let starter = SceneDocument::default_starter(SceneMode::D3);
    println!(
        "Luro Editor v{} (Phase 0 workspace ready — Phase 1/2 attaches wgpu + egui viewport)",
        env!("CARGO_PKG_VERSION")
    );
    println!(
        "Starter 3D scene '{}' initialized with {} entities.",
        starter.name,
        starter.entities.len()
    );
}
