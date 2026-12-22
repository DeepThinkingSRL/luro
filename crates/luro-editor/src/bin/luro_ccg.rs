//! Standalone native 3D CCG client (`luro-ccg`) powered by `luro_editor::ccg_runtime::LuroCcgApp`.
//! Shares 100% of its code with `luro-editor`'s Play-In-Editor CCG Viewport mode.

use eframe::egui;
use luro_editor::ccg_runtime::LuroCcgApp;
use std::path::PathBuf;

fn main() -> eframe::Result<()> {
    let project_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("examples/eternum_vertical_slice"));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Eternum: The War of Realms — Living 3D Cards (Luro Engine)")
            .with_inner_size([1480.0, 880.0])
            .with_min_inner_size([1160.0, 720.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Eternum — Living 3D Cards",
        options,
        Box::new(move |cc| Ok(Box::new(LuroCcgApp::new(cc, project_dir)))),
    )
}
