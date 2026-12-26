//! Fixed-rate offscreen capture. No wall-clock dependency or editor chrome.
use crate::{EditableTerrain, SkinnedAsset, ViewportCamera};
use glam::Vec3;
use luro_core::{LuroWorld, SceneDocument, SceneMode};
use std::{
    path::Path,
    process::{Command, Stdio},
};

mod layout;
pub(crate) mod lens;
pub mod program;
pub use layout::{export_batch, preview_camera, Framing, VideoFormat, VideoOutput};

/// The camera an exported frame uses at `time` for an output of `aspect` (width / height):
/// the shot framing of the authored keys plus the lens handheld drift, as in offline capture.
/// Read-only; used by preflight projection checks.
pub fn frame_camera(
    track: &luro_core::CinematicTrack,
    time: f32,
    aspect: f32,
    framing: Framing,
) -> Result<ViewportCamera, String> {
    let mut camera = layout::CameraSampler::default().camera(track, time, aspect, framing)?;
    let _ = lens::apply(&mut camera, luro_core::PostProcessSettings::default(), track, time);
    Ok(camera)
}
pub fn validate(doc: &SceneDocument) -> Result<f32, String> {
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("Add a cinematic track first")?;
    let duration = track.duration();
    if doc.mode != SceneMode::D3
        || !(0.1..=600.0).contains(&duration)
        || !(2..=1024).contains(&track.keyframes.len())
        || track.actors.len() > 64
    {
        return Err(
            "Expected a 3D sequence, 2–1024 camera keys, 0.1–600 s and up to 64 actors".into(),
        );
    }
    if let Some(lens) = &track.lens { lens.validate(duration)?; }
    let mut last = -1.;
    for k in &track.keyframes {
        let dir = Vec3::from_array(k.camera_target) - Vec3::from_array(k.camera_pos);
        if !k.time.is_finite()
            || k.time < 0.
            || k.time <= last
            || !(10.0..=135.).contains(&k.fov_degrees)
            || !dir.is_finite()
            || dir.length_squared() < 0.0001
        {
            return Err("Invalid camera, FOV or timestamp. Use increasing times.".into());
        }
        last = k.time;
    }
    if track
        .cuts
        .iter()
        .any(|t| !track.keyframes.iter().any(|k| k.time == *t))
    {
        return Err("Each cut must match a camera key".into());
    }
    if track.effects.len() > 256
        || track.effects.iter().any(|fx| {
            !(0.0..duration).contains(&fx.time)
                || !(0.01..=30.).contains(&fx.duration)
                || !(0.01..=100.).contains(&fx.radius)
                || !Vec3::from_array(fx.origin).is_finite()
                || fx.target.is_some_and(|v| !Vec3::from_array(v).is_finite())
                || fx.color.iter().any(|v| !(0.0..=4.0).contains(v))
        })
    {
        return Err("Invalid effect time, geometry or color".into());
    }
    let world = LuroWorld::from_scene(doc);
    let mut seen = std::collections::HashSet::new();
    for actor in &track.actors {
        let mut found = doc.entities.iter().filter(|e| e.name == actor.target);
        let entity = found
            .next()
            .ok_or_else(|| format!("Missing actor {}", actor.target))?;
        if found.next().is_some()
            || !seen.insert(&actor.target)
            || !(1..=512).contains(&actor.keys.len())
        {
            return Err(format!(
                "Expected one track per unique actor with 1–512 keys: {}",
                actor.target
            ));
        }
        let mesh = entity.mesh.as_ref().ok_or("Actors require a mesh")?;
        let rig = if actor.keys.iter().any(|k| !k.clip.is_empty()) {
            Some(if mesh.mesh_uri == "builtin://hero" {
                SkinnedAsset::procedural_rigged_hero()
            } else {
                SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
            })
        } else {
            None
        };
        last = -1.;
        for key in &actor.keys {
            if !(0.0..=duration).contains(&key.time)
                || key.time <= last
                || !(0.0..=10.).contains(&key.speed)
                || !key.yaw.is_finite()
                || !Vec3::from_array(key.position).is_finite()
            {
                return Err(format!("Invalid actor key for {}", actor.target));
            }
            if !key.clip.is_empty()
                && !rig.as_ref().is_some_and(|r| {
                    r.clips
                        .iter()
                        .any(|c| c.name.eq_ignore_ascii_case(&key.clip))
                })
            {
                return Err(format!("{} has no clip {}", actor.target, key.clip));
            }
            last = key.time;
        }
    }
    track.validate_acting(&|n| doc.entities.iter().any(|e| e.name == n))?;
    for acting in &track.acting {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == acting.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Acting actor {} requires a skinned mesh", acting.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_acting(acting)?;
        for m in &acting.motions {
            crate::mocap::load_clip(&crate::motion_uri(&world, &m.source), &m.clip, &rig, &m.bones)
                .map_err(|e| format!("{} motion {}: {e}", acting.target, m.source))?;
        }
    }
    track.validate_facial()?;
    for layer in &track.facial {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == layer.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Facial actor {} requires a skinned mesh", layer.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_facial(layer)?;
    }
    track.validate_presence(&|n| doc.entities.iter().any(|e| e.name == n))?;
    for layer in &track.presence {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == layer.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Presence actor {} requires a skinned mesh", layer.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_presence(layer)?;
    }
    track.validate_secondary()?;
    for secondary in &track.secondary {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == secondary.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Secondary actor {} requires a skinned mesh", secondary.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_secondary(secondary)?;
    }
    track.validate_strands()?;
    for strands in &track.strands {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == strands.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Strand actor {} requires a skinned mesh", strands.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_strands(strands)?;
        let shared = track.secondary_for(&strands.target).and_then(|secondary| {
            secondary.chains.iter().flat_map(|c| &c.bones).find(|b| {
                strands
                    .strands
                    .iter()
                    .flat_map(|s| &s.bones)
                    .any(|s| s.eq_ignore_ascii_case(b))
            })
        });
        if let Some(bone) = shared {
            return Err(format!(
                "Bone {bone} of {} is driven by both secondary chains and strands; use one",
                strands.target
            ));
        }
    }
    track.validate_garments()?;
    for g in &track.garments {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == g.target)
            .and_then(|e| e.mesh.as_ref())
            .filter(|m| m.mesh_uri != "builtin://hero")
            .ok_or_else(|| format!("Garment fit actor {} requires a skinned GLB mesh", g.target))?;
        let uri = crate::model_uri(&world, &mesh.mesh_uri);
        let rig = SkinnedAsset::load_character(&uri)?;
        crate::garment_fit::prepared(&uri, &rig, g)?;
    }
    track.validate_footing()?;
    track.validate_terrain()?;
    for footing in &track.footing {
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == footing.target)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Footing actor {} requires a skinned mesh", footing.target))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        rig.check_footing(footing)?;
    }
    if let Some(lighting) = &track.lighting {
        lighting.validate(&|n| doc.entities.iter().any(|e| e.name == n))?;
    }
    if let Some(stage) = &doc.cinema_stage {
        stage.validate(&|n| doc.entities.iter().any(|e| e.name == n))?;
    }
    if let Some(atmosphere) = &doc.cinema_atmosphere {
        atmosphere.validate()?;
    }
    if let Some(materials) = &doc.cinema_materials {
        materials.validate(&|n| doc.entities.iter().any(|e| e.name == n))?;
    }
    if let Some(finish) = &doc.cinema_finish {
        finish.validate()?;
        finish.check_track(Some(track))?;
    }
    for att in &doc.attachments {
        if doc.entities.iter().filter(|e| e.name == att.entity).count() != 1 {
            return Err(format!("Attachment entity {} must exist exactly once", att.entity));
        }
        let mesh = doc
            .entities
            .iter()
            .find(|e| e.name == att.actor)
            .and_then(|e| e.mesh.as_ref())
            .ok_or_else(|| format!("Attachment actor {} requires a skinned mesh", att.actor))?;
        let rig = if mesh.mesh_uri == "builtin://hero" {
            SkinnedAsset::procedural_rigged_hero()
        } else {
            SkinnedAsset::load_character(crate::model_uri(&world, &mesh.mesh_uri))?
        };
        crate::attach::check(&rig, att)?;
    }
    crate::pen::check_reach(doc)?;
    crate::contact::check_reach(doc)?;
    track.score.validate(track)?;
    Ok(duration)
}

pub(crate) fn frames(
    doc: &SceneDocument,
    times: &[f32],
    width: u32,
    height: u32,
    framing: Framing,
    sink: Option<&mut dyn std::io::Write>,
) -> Result<Vec<Vec<u8>>, String> {
    let track = doc.cinematic_track.as_ref().ok_or("Missing track")?;
    let world = LuroWorld::from_scene(doc);
    let terrain = EditableTerrain::from_data(doc.terrain_data.as_ref(), 64);
    let mut sampler = layout::CameraSampler::default();
    let mut cameras = times
        .iter()
        .map(|&time| sampler.camera(track, time, width as f32 / height as f32, framing))
        .collect::<Result<Vec<_>, _>>()?;
    let views = cameras
        .iter_mut()
        .zip(times)
        .map(|(c, &time)| {
            let post = lens::apply(c, world.post_process, track, time);
            (&*c, post)
        })
        .collect::<Vec<_>>();
    crate::wgpu_renderer::render_frames(
        &world,
        Some(&terrain),
        &views,
        &[],
        width,
        height,
        times,
        sink,
    )
    .map_err(|e| e.to_string())
}

pub fn storyboard(doc: &SceneDocument, times: &[f32]) -> Result<Vec<Vec<u8>>, String> {
    storyboard_for(doc, times, VideoFormat::Horizontal, Framing::Auto)
}

pub fn storyboard_for(
    doc: &SceneDocument,
    times: &[f32],
    format: VideoFormat,
    framing: Framing,
) -> Result<Vec<Vec<u8>>, String> {
    let len = validate(doc)?;
    if !(1..=6).contains(&times.len()) || times.iter().any(|t| !(0.0..=len).contains(t)) {
        return Err("Choose 1–6 times inside the track".into());
    }
    let mut images = Vec::new();
    for (w, h) in format.sizes(360) {
        images.extend(frames(doc, times, w, h, framing, None)?);
    }
    Ok(images)
}

pub fn export(
    doc: &SceneDocument,
    path: &Path,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<usize, String> {
    export_framed(doc, path, width, height, fps, Framing::Auto)
}

fn validate_output(
    path: &Path,
    width: u32,
    height: u32,
    fps: u32,
) -> Result<std::path::PathBuf, String> {
    if !(64..=1920).contains(&width.max(height))
        || !(64..=1080).contains(&width.min(height))
        || width % 2 != 0
        || height % 2 != 0
        || !(1..=60).contains(&fps)
    {
        return Err(
            "Use even sides of at least 64 px, up to 1920x1080 or 1080x1920, 1–60 fps".into(),
        );
    }
    let out = std::path::absolute(path).map_err(|e| e.to_string())?;
    if out.extension().and_then(|s| s.to_str()) != Some("mp4") || out.exists() {
        return Err(format!("Choose a new .mp4 file: {}", out.display()));
    }
    Ok(out)
}

fn export_framed(
    doc: &SceneDocument,
    path: &Path,
    width: u32,
    height: u32,
    fps: u32,
    framing: Framing,
) -> Result<usize, String> {
    let out = validate_output(path, width, height, fps)?;
    let duration = validate(doc)?;
    let count = (duration * fps as f32).ceil() as usize;
    let times: Vec<_> = (0..count).map(|i| i as f32 / fps as f32).collect();
    let mut cmd = Command::new(std::env::var_os("LURO_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let tmp = out.with_extension(format!("{}.partial.mp4", uuid::Uuid::new_v4()));
    cmd.args([
        "-nostdin",
        "-v",
        "error",
        "-n",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        &format!("{width}x{height}"),
        "-r",
        &fps.to_string(),
        "-i",
        "pipe:0",
    ]);
    let track = doc.cinematic_track.as_ref().ok_or("Missing track")?;
    let _audio = if !track.has_audio() {
        cmd.arg("-an");
        None
    } else {
        let audio = crate::foley::TemporaryAudio::new(track, &tmp).map_err(|e| e.to_string())?;
        cmd.args(["-f", "s16le", "-ar", "44100", "-ac", "2", "-i"])
            .arg(&audio.0)
            .args(["-c:a", "aac", "-b:a", "160k"]);
        Some(audio)
    };
    let mut child = cmd
        .args([
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-crf",
            "17",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(&tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(|e| format!("Install FFmpeg or set LURO_FFMPEG: {e}"))?;
    let mut input = child.stdin.take().ok_or("FFmpeg input unavailable")?;
    let result = frames(doc, &times, width, height, framing, Some(&mut input));
    drop(input);
    let status = child.wait().map_err(|e| e.to_string())?;
    if result.is_err() || !status.success() {
        let _ = std::fs::remove_file(&tmp);
        result?;
        return Err(format!("FFmpeg exited with {status}"));
    }
    // Create the final path exclusively, including when two renders finish together.
    std::fs::hard_link(&tmp, &out).map_err(|e| {
        format!(
            "Cannot publish {}. Render at {}: {e}",
            out.display(),
            tmp.display()
        )
    })?;
    let _ = std::fs::remove_file(tmp);
    Ok(count)
}
