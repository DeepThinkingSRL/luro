//! Export a player's animation clips to a PNG sequence for visual review.
//! cargo run -p luro-mcp --example motion_reel -- scene.lscene output_dir Idle Walk Run
use glam::Vec3;
use luro_core::{LuroWorld, SceneDocument};
use luro_render::{EditableTerrain, SkinnedAsset, ViewportCamera};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("Expected a .lscene or .lpak")?;
    let out = PathBuf::from(args.next().ok_or("Expected a new output directory")?);
    let doc = if path.ends_with(".lpak") {
        luro_runtime::load_scene_from_lpak(path)?
    } else {
        SceneDocument::load_from_file(path)?
    };
    let player = doc
        .entities
        .iter()
        .find(|e| e.tag.as_deref() == Some("Player"))
        .ok_or("No Player")?;
    let world = LuroWorld::from_scene(&doc);
    let uri = &player
        .mesh
        .as_ref()
        .ok_or("Player has no visible mesh")?
        .mesh_uri;
    let rig = if uri == "builtin://hero" {
        SkinnedAsset::procedural_rigged_hero()
    } else {
        SkinnedAsset::load_character(luro_render::model_uri(&world, uri))?
    };
    let mut poses = vec![];
    for name in args {
        let (idx, clip) = rig
            .clips
            .iter()
            .enumerate()
            .find(|(_, c)| c.name.eq_ignore_ascii_case(&name))
            .ok_or_else(|| format!("Unknown clip {name}"))?;
        let count = (clip.duration * 30.0).round().max(1.0) as usize;
        if count > 600 - poses.len() {
            return Err("Maximum 20 seconds per reel".into());
        }
        poses.extend((0..count).map(|f| (idx, f as f32 / 30.0)));
    }
    if poses.is_empty() {
        return Err("Supply clip names in playback order".into());
    }
    let t = player.transform;
    let camera = ViewportCamera {
        target: t.position,
        position: t.position + t.rotation * Vec3::new(-1.68, 0.54, 2.31) * t.scale.y.abs().max(0.1),
        fov_degrees: 48.0,
        ..Default::default()
    };
    let terrain = EditableTerrain::from_data(doc.terrain_data.as_ref(), 64);
    std::fs::create_dir(&out)?;
    for (batch, slice) in poses.chunks(60).enumerate() {
        let frames =
            luro_render::render_player_poses(&world, Some(&terrain), &camera, slice, 768, 432)?;
        for (idx, bytes) in frames.into_iter().enumerate() {
            let frame = batch * 60 + idx;
            std::fs::write(out.join(format!("{frame:04}.png")), bytes)?;
        }
    }
    println!("{} frames at 30 fps in {}", poses.len(), out.display());
    Ok(())
}
