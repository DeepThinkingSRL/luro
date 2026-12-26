//! `luro_library_3d` `assets_*` operations: reusable, project-local asset library (characters, wearables,
//! accessories, environment sets, age/body variants and bone attachments).
use super::*;
use glam::{Mat4, Quat, Vec3};
use luro_core::asset_studio::{self as lib, AssetKind, AssetManifest, BoneAttachment, Library};
use luro_core::{EntityBlueprint, MeshComponent, Transform3D};
use luro_render::SkinnedAsset;
use serde::Deserialize;

/// Add the `assets_*` operations to the `luro_library_3d` schema. The server keeps its
/// published tool count, so the project library extends the existing library tool.
pub(super) fn extend(tools: &mut [Value]) {
    let Some(tool) = tools.iter_mut().find(|t| t["name"] == "luro_library_3d") else {
        return;
    };
    let v3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let extra = json!({
        "op":{"enum":["search","recipe","save","install","assets_list","assets_get","assets_validate","assets_apply"]},
        "kind":{"enum":["character","wearable","accessory","environment_set"]},
        "scene":{"type":"string","description":"assets_apply: project-relative scenes/*.lscene"},
        "name":{"type":"string","description":"assets_apply: new entity name (character) or name prefix (set)"},
        "actor":{"type":"string","description":"assets_apply: existing skinned entity for a wearable or accessory"},
        "position":v3,"yaw":{"type":"number"},"variant":{"type":"string"},
        "wear":{"type":"array","maxItems":16,"items":{"type":"string"}},"as_player":{"type":"boolean"},"preview":{"type":"boolean"},
        "grip_socket":{"type":"boolean","description":"assets_apply: replace the manifest offset and rotation with the handle socket of the Hand.L/Hand.R attach bone, solved from the actor rig. The model origin must be the handle centre, +X along the handle, +Y up."},
        "grip_radius":{"type":"number","minimum":0.004,"maximum":0.05,"description":"assets_apply with grip_socket: handle radius in metres, default 0.011"},
        "pen_socket":{"type":"boolean","description":"assets_apply: replace the manifest offset and rotation with the tripod pen socket of the Hand.L/Hand.R attach bone, solved from the actor rig for luro_direct_3d reach grasp pen. The model origin must be the pen tip with +Y along the shaft. Not with grip_socket."},
        "pen_radius":{"type":"number","minimum":0.003,"maximum":0.01,"description":"assets_apply with pen_socket: shaft radius in metres, default 0.005; use the same value as the reach keys"},
        "pen_tip":{"type":"number","minimum":0.01,"maximum":0.04,"description":"assets_apply with pen_socket: index pad to tip along the shaft in metres, default 0.022; use the same value as the reach keys"}});
    if let (Some(props), Some(extra)) = (
        tool["inputSchema"]["properties"].as_object_mut(),
        extra.as_object(),
    ) {
        for (k, v) in extra {
            props.insert(k.clone(), v.clone());
        }
    }
    let text = format!("{} Project library: assets_list, assets_get, assets_validate and assets_apply read manifests from <project_dir>/{}/<id>.json (schema luro.asset/1): character (mesh, age/body variants), wearable or accessory (mesh plus attach bone, offset, rotation_degrees [yaw,pitch,roll], scale) and environment_set (pieces). Meshes are builtin://<id> or project assets/models/*.glb; absolute paths, .. and symlinks are refused. assets_validate loads meshes and lists characters whose rig has each attach bone. assets_apply places a character (variant, wear, or as_player), a set, or a wearable on an existing actor into scenes/*.lscene; worn items follow their bone in game play, editor, storyboards and exports. grip_socket=true seats held items in the palm socket used by luro_direct_3d reach grasp; pen_socket=true seats a pen (origin at its tip, +Y along the shaft) in the tripod socket used by reach grasp pen. preview=true never saves.",
        tool["description"].as_str().unwrap_or_default(), lib::LIBRARY_DIR);
    tool["description"] = json!(text);
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    project_dir: PathBuf,
    #[serde(default)]
    query: String,
    kind: Option<AssetKind>,
    id: Option<String>,
    scene: Option<String>,
    name: Option<String>,
    actor: Option<String>,
    position: Option<[f32; 3]>,
    #[serde(default)]
    yaw: f32,
    variant: Option<String>,
    #[serde(default)]
    wear: Vec<String>,
    #[serde(default)]
    as_player: bool,
    #[serde(default)]
    preview: bool,
    #[serde(default)]
    grip_socket: bool,
    grip_radius: Option<f32>,
    #[serde(default)]
    pen_socket: bool,
    pen_radius: Option<f32>,
    pen_tip: Option<f32>,
}

/// Solved hand socket that replaces a manifest's attach offset and rotation.
#[derive(Clone, Copy)]
enum Socket {
    Grip(f32),
    Pen { radius: f32, tip: f32 },
}

/// Canonical project folder; it must contain `luro.toml`.
pub(super) fn project(dir: &Path) -> Result<PathBuf, String> {
    if !dir.join("luro.toml").is_file() {
        return Err("Expected a project folder containing luro.toml".into());
    }
    dir.canonicalize().map_err(|e| e.to_string())
}

fn library(root: &Path) -> Result<Library, String> {
    lib::load_library(root, |text| {
        serde_json::from_str(text).map_err(|e| e.to_string())
    })
}

fn check_mesh(root: &Path, uri: &str) -> Result<(), String> {
    lib::check_mesh(uri)?;
    if uri.starts_with("builtin://") {
        return luro_render::library::get(uri)
            .map(|_| ())
            .ok_or_else(|| format!("Unknown built-in asset {uri}"));
    }
    luro_render::load_gltf_asset(&lib::resolve_in_project(root, uri)?).map(|_| ())
}

fn rig(root: &Path, uri: &str) -> Result<SkinnedAsset, String> {
    if uri == "builtin://hero" {
        return Ok(SkinnedAsset::procedural_rigged_hero());
    }
    lib::check_mesh(uri)?;
    if uri.starts_with("builtin://") {
        SkinnedAsset::load_character(uri)
    } else {
        SkinnedAsset::load_character(lib::resolve_in_project(root, uri)?)
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err("Entity names need 1-64 printable characters".into());
    }
    Ok(())
}

fn summary(m: &AssetManifest) -> Value {
    json!({"id":m.id,"kind":m.kind,"name":m.name,"tags":m.tags,"mesh":m.mesh,"attach":m.attach,
        "variants":m.variants.iter().map(|v|&v.id).collect::<Vec<_>>(),"pieces":m.pieces.len()})
}

fn transform(m: Mat4) -> Transform3D {
    let (scale, rotation, position) = m.to_scale_rotation_translation();
    Transform3D {
        position,
        rotation,
        scale,
    }
}

fn mesh(uri: &str, color: Option<[f32; 4]>) -> MeshComponent {
    let mut c = MeshComponent::primitive(uri, color.unwrap_or([1.0; 4]));
    c.metallic = 0.08;
    c.roughness = 0.55;
    c
}

/// Add `item` to `actor` as a bone-following entity named `<actor>.<item id>`.
fn attach(
    root: &Path,
    doc: &mut SceneDocument,
    actor: &str,
    item: &AssetManifest,
    socket: Option<Socket>,
) -> Result<String, String> {
    let point = item
        .attach
        .as_ref()
        .ok_or_else(|| format!("{} is not a wearable or accessory", item.id))?;
    let uri = item.mesh.as_deref().ok_or("Missing mesh")?;
    check_mesh(root, uri)?;
    let carrier = doc
        .entities
        .iter()
        .find(|e| e.name == actor)
        .ok_or_else(|| format!("No entity named {actor}"))?;
    let actor_mesh = carrier
        .mesh
        .as_ref()
        .ok_or_else(|| format!("{actor} needs a skinned mesh"))?;
    let skeleton = rig(root, &actor_mesh.mesh_uri)?;
    let name = format!("{actor}.{}", item.id);
    if doc.entities.iter().any(|e| e.name == name)
        || doc.attachments.iter().any(|a| a.entity == name)
    {
        return Err(format!("{name} already exists"));
    }
    let (offset, rotation_degrees) = match socket {
        Some(Socket::Grip(radius)) => luro_render::grasp::socket_attachment(&skeleton, &point.bone, radius)
            .ok_or_else(|| {
                format!(
                    "grip_socket needs a Hand.L or Hand.R attach bone with finger joints ({} uses {})",
                    item.id, point.bone
                )
            })?,
        Some(Socket::Pen { radius, tip }) => {
            luro_render::pen::pen_socket_attachment(&skeleton, &point.bone, radius, tip)
                .ok_or_else(|| {
                    format!(
                        "pen_socket needs a Hand.L or Hand.R attach bone with finger joints ({} uses {})",
                        item.id, point.bone
                    )
                })?
        }
        None => (point.offset, point.rotation_degrees),
    };
    let att = BoneAttachment {
        entity: name.clone(),
        actor: actor.into(),
        bone: point.bone.clone(),
        offset,
        rotation_degrees,
        scale: item.scale * point.scale,
    };
    luro_render::attach::check(&skeleton, &att)?;
    // Store the bind-pose placement so tools without a renderer still see a sensible spot.
    let bone = luro_render::attach::bone_world(&skeleton, None, &att.bone).ok_or("Missing bone")?;
    let mut entity = EntityBlueprint::new(&name);
    entity.transform = transform(carrier.transform.to_matrix() * bone * att.local());
    entity.mesh = Some(mesh(uri, item.color));
    doc.entities.push(entity);
    doc.attachments.push(att);
    Ok(name)
}

impl McpServer {
    pub(super) fn assets_3d(&self, args: &Value) -> Result<Value, String> {
        let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
        let op = req
            .op
            .strip_prefix("assets_")
            .unwrap_or(&req.op)
            .to_string();
        let root = project(&req.project_dir)?;
        let (assets, errors) = library(&root)?;
        let invalid: Vec<_> = errors
            .iter()
            .map(|(p, e)| json!({"path":p,"error":e}))
            .collect();
        let find = |id: &str| {
            assets
                .iter()
                .find(|a| a.id == id)
                .ok_or_else(|| format!("No asset {id} in {}", lib::LIBRARY_DIR))
        };
        match op.as_str() {
            "list" => Ok(
                json!({"library":lib::LIBRARY_DIR,"invalid":invalid,"assets":assets.iter()
                .filter(|a| req.kind.is_none_or(|k| a.kind == k) && a.matches(&req.query)).map(summary).collect::<Vec<_>>()}),
            ),
            "get" => Ok(json!({"manifest":find(req.id.as_deref().ok_or("id is required")?)?})),
            "validate" => {
                let mut rigs = Vec::new();
                let mut report = Vec::new();
                for a in assets.iter().filter(|a| a.kind == AssetKind::Character) {
                    if let Ok(r) = rig(&root, a.mesh.as_deref().unwrap_or_default()) {
                        rigs.push((a.id.clone(), r));
                    }
                }
                for a in &assets {
                    let mut result = a.meshes().iter().try_for_each(|m| check_mesh(&root, m));
                    if a.kind == AssetKind::Character
                        && result.is_ok()
                        && !rigs.iter().any(|(id, _)| *id == a.id)
                    {
                        result = Err("The mesh has no usable skeleton".into());
                    }
                    let compatible: Vec<_> = a
                        .attach
                        .iter()
                        .flat_map(|p| {
                            rigs.iter()
                                .filter(|(_, r)| r.bones.iter().any(|b| b.name == p.bone))
                                .map(|(id, _)| id.clone())
                        })
                        .collect();
                    if a.attach.is_some() && compatible.is_empty() && result.is_ok() {
                        result = Err("No library character has the attach bone".into());
                    }
                    report.push(json!({"id":a.id,"kind":a.kind,"ok":result.is_ok(),"error":result.err(),"compatible":compatible}));
                }
                let valid = invalid.is_empty() && report.iter().all(|r| r["ok"] == true);
                Ok(json!({"valid":valid,"assets":report,"invalid":invalid}))
            }
            "apply" => self.apply_asset(
                &root,
                &req,
                find(req.id.as_deref().ok_or("id is required")?)?,
                &assets,
            ),
            _ => Err(
                "Unknown op: use assets_list, assets_get, assets_validate or assets_apply".into(),
            ),
        }
    }

    fn apply_asset(
        &self,
        root: &Path,
        req: &Request,
        item: &AssetManifest,
        assets: &[AssetManifest],
    ) -> Result<Value, String> {
        let scene = req.scene.as_deref().ok_or("scene is required")?;
        lib::check_relative(scene, "scenes/", &["lscene"])?;
        let path = lib::resolve_in_project(root, scene)?;
        let mut doc = SceneDocument::load_from_file(&path).map_err(|e| e.to_string())?;
        if doc.mode != SceneMode::D3 {
            return Err("Expected a 3D scene".into());
        }
        let taken = |doc: &SceneDocument, n: &str| doc.entities.iter().any(|e| e.name == n);
        let origin = Vec3::from_array(req.position.unwrap_or_default());
        let turn = Quat::from_rotation_y(req.yaw.to_radians());
        if !origin.is_finite() || !req.yaw.is_finite() || origin.abs().max_element() > 10_000.0 {
            return Err("Expected a finite position and yaw".into());
        }
        let socket = match (req.grip_socket, req.grip_radius) {
            (false, None) => None,
            (false, Some(_)) => return Err("grip_radius needs grip_socket".into()),
            (true, radius) => {
                let radius = radius.unwrap_or(luro_core::acting::HANDLE_RADIUS);
                if !(0.004..=0.05).contains(&radius) || item.kind == AssetKind::EnvironmentSet {
                    return Err(
                        "grip_socket needs a wearable or accessory and grip_radius 0.004-0.05 m"
                            .into(),
                    );
                }
                Some(radius)
            }
        };
        let pen = match (req.pen_socket, req.pen_radius, req.pen_tip) {
            (false, None, None) => None,
            (false, ..) => return Err("pen_radius and pen_tip need pen_socket".into()),
            (true, radius, tip) => {
                let radius = radius.unwrap_or(luro_core::pen::PEN_RADIUS);
                let tip = tip.unwrap_or(luro_core::pen::PEN_TIP);
                if !(0.003..=0.01).contains(&radius)
                    || !(0.01..=0.04).contains(&tip)
                    || socket.is_some()
                    || item.kind == AssetKind::EnvironmentSet
                {
                    return Err("pen_socket needs a wearable or accessory, no grip_socket, pen_radius 0.003-0.01 m and pen_tip 0.01-0.04 m".into());
                }
                Some(Socket::Pen { radius, tip })
            }
        };
        let socket = socket.map(Socket::Grip).or(pen);
        let mut created = Vec::new();
        match item.kind {
            AssetKind::Character => {
                let uri = item.mesh.as_deref().ok_or("Missing mesh")?;
                check_mesh(root, uri)?;
                rig(root, uri)?;
                let scale = Vec3::splat(item.scale)
                    * item
                        .variant(req.variant.as_deref())?
                        .map_or(Vec3::ONE, |v| v.scale());
                let actor = if req.as_player {
                    if req.name.is_some() || req.position.is_some() {
                        return Err("as_player keeps the Player name and position".into());
                    }
                    doc.set_character(uri, None)?;
                    let player = doc
                        .entities
                        .iter_mut()
                        .find(|e| e.tag.as_deref() == Some("Player"))
                        .ok_or("No Player")?;
                    player.transform.scale = scale;
                    player.name.clone()
                } else {
                    let name = req.name.clone().ok_or("name is required")?;
                    check_name(&name)?;
                    if taken(&doc, &name) {
                        return Err(format!("{name} already exists"));
                    }
                    let mut e = EntityBlueprint::new(&name);
                    e.transform = Transform3D {
                        position: origin,
                        rotation: turn,
                        scale,
                    };
                    e.mesh = Some(mesh(uri, item.color));
                    doc.entities.push(e);
                    created.push(name.clone());
                    name
                };
                for id in &req.wear {
                    let worn = assets
                        .iter()
                        .find(|a| a.id == *id)
                        .ok_or_else(|| format!("No asset {id}"))?;
                    created.push(attach(root, &mut doc, &actor, worn, socket)?);
                }
            }
            AssetKind::Wearable | AssetKind::Accessory => {
                if !req.wear.is_empty() || req.variant.is_some() || req.name.is_some() {
                    return Err("Wearables take actor only".into());
                }
                created.push(attach(
                    root,
                    &mut doc,
                    req.actor.as_deref().ok_or("actor is required")?,
                    item,
                    socket,
                )?);
            }
            AssetKind::EnvironmentSet => {
                let prefix = req.name.clone().ok_or("name is required")?;
                check_name(&prefix)?;
                let base = Mat4::from_rotation_translation(turn, origin);
                for (i, p) in item.pieces.iter().enumerate() {
                    check_mesh(root, &p.mesh)?;
                    let name = format!(
                        "{prefix}.{}",
                        p.name.clone().unwrap_or_else(|| i.to_string())
                    );
                    if taken(&doc, &name) {
                        return Err(format!("{name} already exists"));
                    }
                    let local = Mat4::from_scale_rotation_translation(
                        Vec3::splat(item.scale * p.scale),
                        Quat::from_rotation_y(p.yaw.to_radians()),
                        Vec3::from_array(p.position) * item.scale,
                    );
                    let mut e = EntityBlueprint::new(&name);
                    e.transform = transform(base * local);
                    e.mesh = Some(mesh(&p.mesh, p.color.or(item.color)));
                    doc.entities.push(e);
                    created.push(name);
                }
            }
        }
        let mut synced = false;
        if !req.preview {
            doc.save_to_file(&path).map_err(|e| e.to_string())?;
            synced = self.notify_editor_scene_saved(&path, "MCP · Assets");
        }
        let attachments: Vec<_> = doc
            .attachments
            .iter()
            .filter(|a| created.contains(&a.entity))
            .collect();
        Ok(
            json!({"saved":!req.preview,"editor_live_synced":synced,"scene":scene,"created":created,"attachments":attachments,
            "next":"Use the created names as luro_direct_3d actor targets; worn items follow automatically."}),
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn server() -> McpServer {
        McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    /// A fresh project with the shipped example manifests and an empty 3D scene.
    pub(crate) fn example_project() -> (PathBuf, Value) {
        let root = std::env::temp_dir().join(format!("luro_asset_lib_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join(lib::LIBRARY_DIR)).unwrap();
        std::fs::create_dir_all(root.join("scenes")).unwrap();
        std::fs::write(root.join("luro.toml"), "").unwrap();
        let example: Value =
            serde_json::from_str(include_str!("../studio/asset-library.json")).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), manifest.to_string()).unwrap();
        }
        SceneDocument::default_starter(SceneMode::D3)
            .save_to_file(root.join("scenes/camp.lscene"))
            .unwrap();
        (root, example)
    }

    fn run(server: &McpServer, root: &Path, mut args: Value) -> Result<Value, String> {
        args["project_dir"] = json!(root);
        server.assets_3d(&args)
    }

    #[test]
    fn shipped_example_builds_a_dressed_scene() {
        let (root, example) = example_project();
        let server = server();
        let scene = root.join("scenes/camp.lscene");
        let mut results = Vec::new();
        for (i, r) in example["requests"].as_array().unwrap().iter().enumerate() {
            let before = std::fs::read(&scene).unwrap();
            let out = run(&server, &root, r["arguments"].clone())
                .unwrap_or_else(|e| panic!("request {i}: {e}"));
            if r["arguments"]["preview"] == true {
                assert_eq!(
                    before,
                    std::fs::read(&scene).unwrap(),
                    "preview never saves"
                );
            }
            results.push(out);
        }
        assert_eq!(results[0]["valid"], true, "{}", results[0]);
        let lantern = results[0]["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "hand_lantern")
            .unwrap();
        assert_eq!(lantern["compatible"], json!(["elias", "mara_family"]));
        assert_eq!(
            results[1]["assets"].as_array().unwrap().len(),
            2,
            "two humanoid characters"
        );
        assert_eq!(results[3]["created"].as_array().unwrap().len(), 4);
        assert_eq!(
            results[4]["created"],
            json!(["Mara", "Mara.hand_lantern", "Mara.back_banner"])
        );
        assert_eq!(results[6]["created"], json!(["Elias.hand_lantern"]));

        let doc = SceneDocument::load_from_file(&scene).unwrap();
        assert_eq!(doc.attachments.len(), 3);
        let get = |n: &str| doc.entities.iter().find(|e| e.name == n).unwrap();
        assert!((get("Mara").transform.scale.y - 0.96).abs() < 1e-5);
        assert!(
            get("Mara").transform.scale.x > get("Mara").transform.scale.y,
            "elder build"
        );
        let hand = get("Mara.hand_lantern").transform.position;
        assert!(
            hand.distance(get("Mara").transform.position) < 1.5,
            "lantern starts at the hand: {hand}"
        );
        assert!((get("Camp.tent").transform.position - Vec3::new(-3.0, 0.0, -5.5)).length() < 1e-4);
        assert_eq!(
            luro_render::movie::validate(&doc).map(|_| ()).unwrap_err(),
            "Add a cinematic track first"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn apply_refuses_escapes_duplicates_and_bad_manifests_without_writing() {
        let (root, _) = example_project();
        let server = server();
        let scene = root.join("scenes/camp.lscene");
        let apply = |extra: Value| {
            let mut args =
                json!({"op":"apply","id":"elias","scene":"scenes/camp.lscene","name":"Elias"});
            for (k, v) in extra.as_object().unwrap() {
                args[k] = v.clone();
            }
            run(&server, &root, args)
        };
        apply(json!({})).unwrap();
        let saved = std::fs::read(&scene).unwrap();
        assert!(apply(json!({})).unwrap_err().contains("already exists"));
        assert!(apply(json!({"scene":"../camp.lscene"})).is_err());
        assert!(apply(json!({"scene":"scenes/../scenes/camp.lscene"})).is_err());
        assert!(apply(json!({"scene":"C:/scenes/camp.lscene"})).is_err());
        assert!(apply(json!({"name":"Other","variant":"giant"})).is_err());
        assert!(apply(json!({"id":"hand_lantern","name":null,"actor":"Missing"})).is_err());
        assert!(
            apply(json!({"id":"hand_lantern","name":null,"actor":"Elias","variant":"teen"}))
                .is_err()
        );
        assert_eq!(
            saved,
            std::fs::read(&scene).unwrap(),
            "failed requests leave the scene untouched"
        );

        std::fs::write(
            root.join("assets/library/sneaky.json"),
            r#"{"schema":"luro.asset/1","id":"sneaky","kind":"accessory","name":"S","mesh":"assets/models/../../secret.glb","attach":{"bone":"Head"}}"#,
        )
        .unwrap();
        let report = run(&server, &root, json!({"op":"validate"})).unwrap();
        assert_eq!(report["valid"], false);
        assert_eq!(report["invalid"][0]["path"], "assets/library/sneaky.json");
        assert!(run(&server, &root, json!({"op":"get","id":"sneaky"})).is_err());
        let mut no_project = json!({"op":"list"});
        no_project["project_dir"] = json!(root.join("scenes"));
        assert!(server.assets_3d(&no_project).is_err(), "luro.toml required");
        let mut srv = super::tests::server();
        let listed = srv.call_tool(
            "luro_library_3d",
            &json!({"op":"assets_list","project_dir":root,"kind":"character"}),
        );
        assert_eq!(listed["isError"], false, "{listed}");
        assert!(listed["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("mara_family"));
        let builtin = srv.call_tool(
            "luro_library_3d",
            &json!({"op":"search","query":"humanoid"}),
        );
        assert_eq!(
            builtin["isError"], false,
            "existing operations are unchanged"
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&scene, root.join("scenes/link.lscene")).unwrap();
            assert!(apply(json!({"scene":"scenes/link.lscene","name":"Linked"}))
                .unwrap_err()
                .contains("Symlink"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
