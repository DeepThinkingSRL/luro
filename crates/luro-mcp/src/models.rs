//! Static art pipeline. Blender is optional. MCP clients supply data, never Python.
use super::*;
use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    shape: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bone: Option<String>,
    position: [f32; 3],
    size: [f32; 3],
    color: String,
    #[serde(default)]
    rotation_deg: [f32; 3],
    #[serde(default)]
    bevel: f32,
    #[serde(default = "segments")]
    sides: u32,
    #[serde(default = "one")]
    repeat: u32,
}
fn segments() -> u32 {
    24
}
fn one() -> u32 {
    1
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    name: String,
    parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rig: Option<String>,
    #[serde(skip_serializing)]
    project_dir: PathBuf,
}

const BONES: [&str; 22] = [
    "Eye.L", "Eye.R", "Brow.L", "Brow.R", "Mouth",
    "Hips",
    "Spine",
    "Head",
    "Scarf",
    "ScarfTip",
    "UpperArm.L",
    "UpperArm.R",
    "Hand.L",
    "Hand.R",
    "Thigh.L",
    "Thigh.R",
    "Shin.L",
    "Shin.R",
    "Foot.L",
    "Foot.R",
    "Blade",
    "Cape",
];
const SHAPES: [&str; 6] = ["box", "cylinder", "cone", "torus", "gem", "sphere"];

fn valid_vec(v: [f32; 3]) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() <= 10000.0)
}
fn valid_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

impl Recipe {
    fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name) || !(1..=96).contains(&self.parts.len()) {
            return Err("Use a short asset name (letters, digits, _ or -) and 1–96 parts".into());
        }
        let rigged = match self.rig.as_deref() {
            Some("humanoid") => true,
            None => false,
            _ => return Err("Expected rig humanoid or omit rig".into()),
        };
        let mut count = 0;
        for (i, p) in self.parts.iter().enumerate() {
            if rigged != p.bone.is_some() || p.bone.as_deref().is_some_and(|b| !BONES.contains(&b))
            {
                return Err(format!(
                    "Part {i}: humanoid parts require one valid bone, static parts omit bone"
                ));
            }
            if !SHAPES.contains(&p.shape.as_str())
                || !valid_vec(p.position)
                || !valid_vec(p.size)
                || !valid_vec(p.rotation_deg)
                || p.size.iter().any(|v| *v < 0.001)
                || !(3..=48).contains(&p.sides)
                || !(1..=32).contains(&p.repeat)
                || !(0.0..=1.0).contains(&p.bevel)
                || p.color.len() != 7
                || !p.color.starts_with('#')
                || !p.color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
            {
                return Err(format!("Invalid part {i}. Check shape, dimensions, rotation, sides, repeats, bevel and #RRGGBB"));
            }
            count += p.repeat;
        }
        if count > 256 {
            return Err("Maximum 256 objects including radial copies".into());
        }
        Ok(())
    }
}

fn blender() -> PathBuf {
    if let Some(path) = std::env::var_os("LURO_BLENDER") {
        return path.into();
    }
    #[cfg(windows)]
    {
        let dir = PathBuf::from(
            std::env::var_os("ProgramFiles").unwrap_or_else(|| "C:/Program Files".into()),
        )
        .join("Blender Foundation");
        if let Ok(entries) = std::fs::read_dir(dir) {
            if let Some(path) = entries
                .flatten()
                .map(|e| e.path().join("blender.exe"))
                .filter(|p| p.is_file())
                .max()
            {
                return path;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let path = PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender");
        if path.is_file() {
            return path;
        }
    }
    "blender".into()
}

fn run_blender(recipe: &Path) -> Result<(), String> {
    let mut command = Command::new(blender());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    // No inherited stdio: exporter diagnostics must never enter the JSON-RPC stream.
    let log = std::fs::File::create(recipe.with_extension("log")).map_err(|e| e.to_string())?;
    let mut child = command
        .args([
            "--background",
            "--factory-startup",
            "--disable-autoexec",
            "--python-exit-code",
            "1",
            "--python-expr",
            concat!(
                include_str!("humanoid.py"),
                "\n",
                include_str!("model_blender.py")
            ),
            "--",
        ])
        .arg(recipe)
        .stdin(Stdio::null())
        .stderr(log.try_clone().map_err(|e| e.to_string())?)
        .stdout(log)
        .spawn()
        .map_err(|e| {
            format!("Unable to launch Blender. Set LURO_BLENDER to the executable. {e}")
        })?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) if s.success() => return Ok(()),
            Some(s) => {
                return Err(format!(
                    "Blender {s}. See {}",
                    recipe.with_extension("log").display()
                ))
            }
            None if start.elapsed() > Duration::from_secs(90) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Blender exceeded 90 seconds".into());
            }
            None => std::thread::sleep(Duration::from_millis(80)),
        }
    }
}

fn bounds(path: &Path) -> Result<(Vec3, Vec3, usize), String> {
    let asset = luro_render::load_gltf_asset(path)?;
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = -low;
    for v in &asset.mesh.vertices {
        let p = Vec3::from_array(v.position);
        if !p.is_finite() {
            return Err("Invalid vertex".into());
        }
        low = low.min(p);
        high = high.max(p);
    }
    if asset.mesh.indices.len() < 3 || high.y - low.y < 0.0001 {
        return Err("Expected a 3D model with positive height".into());
    }
    Ok((low, high, asset.mesh.indices.len() / 3))
}

pub(super) fn make(args: &Value) -> Result<Value, String> {
    let recipe: Recipe = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    recipe.validate()?;
    if !recipe.project_dir.join("luro.toml").is_file() {
        return Err("project_dir must contain luro.toml".into());
    }
    let root = recipe.project_dir.join("assets/models");
    let sources = recipe.project_dir.join("art/blender");
    for dir in [&root, &sources] {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // New revision per build so an artist's hand-edited .blend never gets replaced.
    let stem = format!(
        "{}_{}",
        recipe.name,
        &uuid::Uuid::new_v4().simple().to_string()[..12]
    );
    let path = sources.join(format!("{stem}.json"));
    let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut file, &recipe).map_err(|e| e.to_string())?;
    drop(file);
    run_blender(&std::path::absolute(&path).map_err(|e| e.to_string())?)?;
    let output = path.with_extension("glb");
    let (low, high, triangles) = bounds(&output)?;
    let animation = if recipe.rig.is_some() {
        let rig = luro_render::SkinnedAsset::load_character(&output)?;
        Some(animation::describe(&rig))
    } else {
        None
    };
    std::fs::rename(&output, root.join(format!("{stem}.glb"))).map_err(|e| e.to_string())?;
    Ok(
        json!({"mesh_uri":format!("assets/models/{stem}.glb"),"source":path.with_extension("blend"),"recipe":path,
        "min":low.to_array(),"max":high.to_array(),"triangles":triangles,"animation":animation,
        "next":if animation.is_some() {"luro_set_character_3d"} else {"luro_place_model_3d"}}),
    )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    scene_path: PathBuf,
    mesh_uri: String,
    name: String,
    points: Vec<[f32; 2]>,
    height: Option<f32>,
    #[serde(default)]
    yaw_deg: f32,
    #[serde(default)]
    preview: bool,
}

impl McpServer {
    pub(super) fn place_model(&self, args: &Value) -> Result<Value, String> {
        let req: Placement = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let builtin = luro_render::library::get(&req.mesh_uri).filter(|a| a.uri == req.mesh_uri);
        let _file = req
            .mesh_uri
            .strip_prefix("assets/models/")
            .and_then(|s| s.strip_suffix(".glb"))
            .filter(|s| {
                s.len() <= 100
                    && !s.is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
            .or_else(|| builtin.map(|a| a.id))
            .ok_or("Expected a library URI or assets/models/<name>.glb")?;
        if !valid_name(&req.name)
            || !req.yaw_deg.is_finite()
            || !(1..=64).contains(&req.points.len())
            || req
                .points
                .iter()
                .flatten()
                .any(|x| !x.is_finite() || x.abs() > 10000.0)
            || req.height.is_some_and(|h| !(0.01..=1000.0).contains(&h))
        {
            return Err("Invalid placement".into());
        }
        let mut doc = SceneDocument::load_from_file(&req.scene_path).map_err(|e| e.to_string())?;
        if doc.mode != SceneMode::D3 {
            return Err("A 3D scene is required".into());
        }
        let root = SceneDocument::project_dir(&req.scene_path);
        let source = if builtin.is_some() {
            PathBuf::from(&req.mesh_uri)
        } else {
            root.join(&req.mesh_uri)
        };
        let (low, high, triangles) = bounds(&source)?;
        let terrain = terrain_from_scene(&doc);
        let floor = doc.entities.iter().find(|e| {
            e.mesh
                .as_ref()
                .is_some_and(|m| m.mesh_uri == "procedural://terrain")
        });
        let ground = floor.map(|e| e.transform);
        let scale = req.height.map_or(1.0, |h| h / (high.y - low.y));
        let rotation = Quat::from_rotation_y(req.yaw_deg.to_radians());
        let center = (low + high) * 0.5;
        let anchor = if builtin.is_some_and(|a| a.character()) {
            Vec3::NEG_Y * 0.85 * scale
        } else {
            rotation * Vec3::new(center.x, low.y, center.z) * scale
        };
        let mut placed = Vec::new();
        for (i, &[x, z]) in req.points.iter().enumerate() {
            let name = if req.points.len() == 1 {
                req.name.clone()
            } else {
                format!("{}_{:02}", req.name, i + 1)
            };
            if doc
                .entities
                .iter()
                .any(|e| e.name.eq_ignore_ascii_case(&name))
            {
                return Err(format!("Name already used: {name}"));
            }
            let y = if let Some(t) = ground {
                let local = t
                    .to_matrix()
                    .inverse()
                    .transform_point3(Vec3::new(x, t.position.y, z));
                if !local.is_finite() || local.x.abs() > 0.5 || local.z.abs() > 0.5 {
                    return Err(format!("Point {i} outside terrain"));
                }
                t.position.y
                    + terrain
                        .sample_height(local.x * terrain.world_size, local.z * terrain.world_size)
                        * t.scale.y
            } else {
                0.0
            };
            let mut e = EntityBlueprint::new(&name);
            e.transform.position = Vec3::new(x, y, z) - anchor;
            e.transform.rotation = rotation;
            e.transform.scale = Vec3::splat(scale);
            e.mesh = Some(MeshComponent::primitive(&req.mesh_uri, [1.0; 4]));
            placed.push(json!({"name":name,"base":[x,y,z]}));
            doc.entities.push(e);
        }
        let synced = if !req.preview {
            doc.save_to_file(&req.scene_path)
                .map_err(|e| e.to_string())?;
            self.notify_editor_scene_saved(&req.scene_path, "MCP · Place models")
        } else {
            false
        };
        Ok(
            json!({"placements":placed,"triangles_per_model":triangles,"saved":!req.preview,"editor_live_synced":synced}),
        )
    }
}

pub(super) fn definitions() -> Vec<Value> {
    let vec3 = json!({"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3});
    let name = json!({"type":"string","pattern":"^[a-zA-Z0-9_-]{1,64}$"});
    vec![
        json!({"name":"luro_model_3d","description":"Build static art or an animated humanoid in Blender locally. For rig humanoid use one bone per part on a 1.7 m character facing +Z with feet at Y=-0.85, hips at -0.15, shoulders +0.2. Returns editable .blend, recipe and a GLB URI for luro_place_model_3d. Position and size are XYZ in metres (Y up). Each part is centered. Repeat distributes copies around the origin on Y. Color is sRGB hex. A new revision is created every time.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["project_dir","name","parts"],"properties":{
            "project_dir":{"type":"string"},"name":name,"rig":{"enum":["humanoid"]},"parts":{"type":"array","minItems":1,"maxItems":96,"items":{
                "type":"object","additionalProperties":false,"required":["shape","position","size","color"],"properties":{
                    "bone":{"enum":BONES},"shape":{"type":"string","enum":SHAPES},"position":vec3,"size":vec3,"rotation_deg":vec3,
                    "color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"},
                    "sides":{"type":"integer","minimum":3,"maximum":48},"bevel":{"type":"number","minimum":0,"maximum":1},
                    "repeat":{"type":"integer","minimum":1,"maximum":32}
                }}}}}}),
        json!({"name":"luro_place_model_3d","description":"Ground, center and instance a built-in library URI or project GLB at [x,z] points. Y is sampled from terrain or 0. Height in metres, yaw in degrees. Preview returns positions without saving. Each prop remains editable. No colliders added.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["scene_path","mesh_uri","points","name"],"properties":{
            "scene_path":{"type":"string"},"name":name,"mesh_uri":{"type":"string"},"height":{"type":"number","minimum":0.01,"maximum":1000},
            "yaw_deg":{"type":"number"},"preview":{"type":"boolean"},"points":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}}
        }}}),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn sanctuary() -> SceneDocument {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/world3d/sanctuary/scenes/main.lscene");
        SceneDocument::load_from_file(path).unwrap()
    }

    #[test]
    fn only_valid_geometry_is_sent_to_blender() {
        let mut spec = json!({"project_dir":"test","name":"Beacon","parts":[
            {"shape":"cone","position":[0,1,0],"size":[2,2,2],"color":"#aa1166"}
        ]});
        let valid = |data: &Value| {
            serde_json::from_value::<Recipe>(data.clone()).is_ok_and(|r| r.validate().is_ok())
        };
        assert!(valid(&spec));
        for (key, value) in [
            ("color", json!("#1122XX")),
            ("repeat", json!(33)),
            ("size", json!([-1, 1, 1])),
            ("shape", json!("python")),
            ("code", json!("unused")),
        ] {
            let mut invalid = spec.clone();
            invalid["parts"][0][key] = value;
            assert!(!valid(&invalid));
        }
        spec["name"] = json!("../file");
        assert!(!valid(&spec));
    }

    #[test]
    fn ground_models_and_validate_entire_batch_before_saving() {
        let mut srv = McpServer::new();
        srv.live_link_addr = "disabled".into();
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let scene = root.join("scenes/main.lscene");
        fs::create_dir_all(root.join("scenes")).unwrap();
        fs::create_dir_all(root.join("assets/models")).unwrap();
        let doc = sanctuary();
        let uri = "assets/models/prop.glb";
        let model = doc
            .entities
            .iter()
            .find(|e| e.name == "Lantern_01")
            .unwrap()
            .mesh
            .as_ref()
            .unwrap();
        fs::copy(
            doc.asset_root.as_ref().unwrap().join(&model.mesh_uri),
            root.join(uri),
        )
        .unwrap();
        doc.save_to_file(&scene).unwrap();
        let original = fs::read(&scene).unwrap();
        let mut req = json!({"scene_path":scene,"mesh_uri":uri,"name":"Prop","points":[[1,2],[6,4]],"height":2,"preview":true});
        let preview = srv.place_model(&req).unwrap();
        assert_eq!(preview["saved"], false);
        assert_eq!(fs::read(&scene).unwrap(), original);
        req["preview"] = json!(false);
        req["points"][1] = json!([500, 500]);
        assert!(srv.place_model(&req).is_err());
        assert_eq!(fs::read(&scene).unwrap(), original);
        req["points"][1] = json!([6, 4]);
        let commit = srv.place_model(&req).unwrap();
        assert_eq!(commit["placements"], preview["placements"]);
        assert!(srv.place_model(&req).is_err());
        let loaded = SceneDocument::load_from_file(&scene).unwrap();
        assert_eq!(loaded.entities.len(), doc.entities.len() + 2);
        let bad = json!({"scene_path":scene,"look":"noir","post_process":{"contrast":80}});
        assert!(srv.tool_set_environment(&bad).is_err());
        assert_eq!(SceneDocument::load_from_file(&scene).unwrap(), loaded);
        srv.tool_set_environment(
            &json!({"scene_path":scene,"look":"golden","post_process":{"exposure":0.68}}),
        )
        .unwrap();
        assert_eq!(
            SceneDocument::load_from_file(&scene)
                .unwrap()
                .post_process
                .exposure,
            0.68
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn both_packers_preserve_glbs_grading_and_player_camera() {
        let mut doc = sanctuary();
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let target = ExportTarget::SteamWindows;
        let report = cook_and_export(&doc, target, &root, None).unwrap();
        let simple = root.join("simple.lpak");
        luro_runtime::pack_scene_to_lpak(&doc, &simple).unwrap();
        for path in [&simple, &report.lpak_path] {
            let packed = luro_runtime::load_scene_from_lpak(path).unwrap();
            let world = LuroWorld::from_scene(&packed);
            assert_eq!(world.post_process, doc.post_process);
            let camera = world3d::player_camera(&world);
            assert!(camera.position.distance(Vec3::new(1.35, 2.35, 12.5)) < 0.001);
            let uris: std::collections::BTreeSet<_> = packed
                .entities
                .iter()
                .filter_map(|e| e.mesh.as_ref())
                .map(|m| &m.mesh_uri)
                .filter(|uri| uri.ends_with(".glb"))
                .collect();
            assert_eq!(uris.len(), 5);
            for uri in uris {
                let path = luro_render::model_uri(&world, uri);
                assert!(path.starts_with("lpak://"));
                assert!(!luro_render::load_gltf_asset(path)
                    .unwrap()
                    .mesh
                    .vertices
                    .is_empty());
            }
        }
        let original = fs::read(&report.lpak_path).unwrap();
        let model = doc
            .entities
            .iter_mut()
            .find_map(|e| e.mesh.as_mut())
            .unwrap();
        model.mesh_uri = "assets/models/missing.glb".into();
        assert!(cook_and_export(&doc, target, &root, None).is_err());
        assert_eq!(fs::read(&report.lpak_path).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }
}
