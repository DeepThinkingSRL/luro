//! `luro_export_video` with `op`: deterministic multi-shot assembly with trims and transitions, QA,
//! portable interchange, composited previews, MP4 export and analysis of an existing
//! user-provided PCM WAV mix. No audio is generated or modified.
use super::*;
use luro_core::asset_studio::{check_relative, resolve_in_project};
use luro_core::production::{self as prod, Edit, Level, Program, WavInfo};
use luro_render::movie;
use serde::Deserialize;
use std::collections::BTreeMap;

const MAX_EDIT_BYTES: u64 = 1 << 20;
const MAX_WAV_BYTES: u64 = 1 << 30;

/// Add the production operations to the `luro_export_video` schema. Without `op` the tool
/// keeps its original single-scene export behaviour.
pub(super) fn extend(tools: &mut [Value]) {
    let Some(tool) = tools.iter_mut().find(|t| t["name"] == "luro_export_video") else {
        return;
    };
    let def = definition();
    if let Some(schema) = tool["inputSchema"].as_object_mut() {
        // scene_path/output_path stay required at runtime for the single-scene mode only.
        schema.remove("required");
        if let (Some(props), Some(extra)) = (
            schema.get_mut("properties").and_then(Value::as_object_mut),
            def["inputSchema"]["properties"].as_object(),
        ) {
            for (k, v) in extra {
                props.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
    }
    let text = format!(
        "{} Multi-shot mode (set op): {}",
        tool["description"].as_str().unwrap_or_default(),
        def["description"].as_str().unwrap_or_default()
    );
    tool["description"] = json!(text);
}

fn definition() -> Value {
    let transition = json!({"type":"object","additionalProperties":false,"properties":{
        "kind":{"enum":["cut","crossfade","dip_to_black"]},"duration":{"type":"number","minimum":0,"maximum":2}}});
    let edit = json!({"type":"object","additionalProperties":false,"required":["fps","shots"],"properties":{
        "title":{"type":"string"},"fps":{"type":"integer","minimum":1,"maximum":60},
        "shots":{"type":"array","minItems":1,"maxItems":256,"items":{"type":"object","additionalProperties":false,"required":["scene","in","out"],"properties":{
            "scene":{"type":"string","description":"Project-relative .lscene with a saved film"},"in":{"type":"number","minimum":0},"out":{"type":"number","maximum":600},
            "transition":transition,"label":{"type":"string"}}}},
        "mix":{"type":"object","additionalProperties":false,"required":["path"],"properties":{
            "path":{"type":"string","description":"Existing project-relative PCM .wav provided by the user"},"offset":{"type":"number"}}}}});
    json!({"name":"luro_edit_3d","description":"Assemble saved films into a frame-exact multi-shot program: trims (in/out seconds of each track), cut, crossfade or dip_to_black transitions (up to 2 s), with dialogue, subtitle, action and effect timing mapped to program time. assemble runs QA (framing, continuity, media duration, interpenetration, mix sync and silence) and returns portable JSON interchange (format luro.edit), optionally written to a new interchange_path. preview renders 1-6 composited program times. export writes new MP4 files whose only audio is the existing user WAV in mix (or none); QA errors block export. analyze_mix reads WAV levels and silences. Never generates or alters audio. All paths are project-relative; traversal and symlinks are refused.",
    "inputSchema":{"type":"object","required":["op","project_dir"],"additionalProperties":false,"properties":{
        "op":{"enum":["assemble","preview","export","analyze_mix"]},"project_dir":{"type":"string"},
        "edit":edit,"edit_path":{"type":"string","description":"Project-relative .json holding an edit object"},
        "path":{"type":"string","description":"analyze_mix: project-relative .wav when no edit is given"},
        "times":{"type":"array","minItems":1,"maxItems":6,"items":{"type":"number"}},
        "format":{"enum":["horizontal","vertical","both"]},"framing":{"enum":["auto","native","fit"]},"resolution":{"enum":[720,1080]},
        "output_path":{"type":"string","description":"New project-relative .mp4 in an existing folder"},
        "interchange_path":{"type":"string","description":"New project-relative .json in an existing folder"}}}})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    op: String,
    project_dir: PathBuf,
    edit: Option<Edit>,
    edit_path: Option<String>,
    path: Option<String>,
    times: Option<Vec<f32>>,
    #[serde(default)]
    format: movie::VideoFormat,
    #[serde(default)]
    framing: movie::Framing,
    resolution: Option<u32>,
    output_path: Option<String>,
    interchange_path: Option<String>,
}

fn read_limited(
    root: &Path,
    rel: &str,
    ext: &str,
    limit: u64,
) -> Result<(PathBuf, Vec<u8>), String> {
    check_relative(rel, "", &[ext])?;
    let path = resolve_in_project(root, rel)?;
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > limit {
        return Err(format!("{rel} must be a file of at most {limit} bytes"));
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    Ok((path, bytes))
}

/// A path for a file that does not exist yet, inside an existing project folder.
fn new_file(root: &Path, rel: &str, ext: &str) -> Result<PathBuf, String> {
    check_relative(rel, "", &[ext])?;
    let (dir, name) = rel
        .rsplit_once('/')
        .map_or((None, rel), |(d, n)| (Some(d), n));
    let parent = match dir {
        Some(d) => resolve_in_project(root, d)?,
        None => root.to_path_buf(),
    };
    let path = parent.join(name);
    if !parent.is_dir() || std::fs::symlink_metadata(&path).is_ok() {
        return Err(format!(
            "Choose a new file in an existing project folder: {rel}"
        ));
    }
    Ok(path)
}

struct Loaded {
    edit: Edit,
    program: Program,
    docs: Vec<SceneDocument>,
    mix: Option<(PathBuf, WavInfo, f32)>,
}

impl Loaded {
    fn tracks(&self) -> Vec<&luro_core::CinematicTrack> {
        self.docs
            .iter()
            .filter_map(|d| d.cinematic_track.as_ref())
            .collect()
    }

    fn issues(&self) -> Vec<prod::Issue> {
        prod::qa(
            &self.program,
            &self.tracks(),
            self.mix.as_ref().map(|(_, info, offset)| (info, *offset)),
        )
    }
}

fn load_edit(root: &Path, req: &Request) -> Result<Edit, String> {
    match (&req.edit, &req.edit_path) {
        (Some(edit), None) => Ok(edit.clone()),
        (None, Some(rel)) => {
            let (_, bytes) = read_limited(root, rel, "json", MAX_EDIT_BYTES)?;
            serde_json::from_slice(&bytes).map_err(|e| format!("{rel}: {e}"))
        }
        _ => Err("Pass exactly one of edit or edit_path".into()),
    }
}

fn load_mix(root: &Path, rel: &str) -> Result<(PathBuf, WavInfo), String> {
    let (path, bytes) = read_limited(root, rel, "wav", MAX_WAV_BYTES)?;
    Ok((
        path,
        prod::analyze_wav(&bytes).map_err(|e| format!("{rel}: {e}"))?,
    ))
}

fn load(root: &Path, req: &Request) -> Result<Loaded, String> {
    let edit = load_edit(root, req)?;
    let program = edit.assemble()?;
    let mut scenes: BTreeMap<&str, SceneDocument> = BTreeMap::new();
    for s in &program.segments {
        if !scenes.contains_key(s.scene.as_str()) {
            let path = resolve_in_project(root, &s.scene)?;
            let doc =
                SceneDocument::load_from_file(&path).map_err(|e| format!("{}: {e}", s.scene))?;
            movie::validate(&doc).map_err(|e| format!("{}: {e}", s.scene))?;
            scenes.insert(&s.scene, doc);
        }
    }
    let docs = program
        .segments
        .iter()
        .map(|s| scenes[s.scene.as_str()].clone())
        .collect();
    let mix = match &edit.mix {
        Some(m) => {
            let (path, info) = load_mix(root, &m.path)?;
            Some((path, info, m.offset))
        }
        None => None,
    };
    Ok(Loaded {
        edit,
        program,
        docs,
        mix,
    })
}

fn respond(meta: Value, frames: Vec<Vec<u8>>) -> Value {
    let mut content =
        vec![json!({"type":"text","text":serde_json::to_string_pretty(&meta).unwrap_or_default()})];
    for png in frames {
        content.push(json!({"type":"image","mimeType":"image/png","data":encode_base64(&png)}));
    }
    json!({"content":content,"isError":false})
}

fn count(issues: &[prod::Issue], level: Level) -> usize {
    issues.iter().filter(|i| i.level == level).count()
}

pub(super) fn edit_3d(args: &Value) -> Result<Value, String> {
    let req: Request = serde_json::from_value(args.clone()).map_err(|e| e.to_string())?;
    let root = crate::assets::project(&req.project_dir)?;
    if req.op == "analyze_mix" && req.edit.is_none() && req.edit_path.is_none() {
        let rel = req.path.as_deref().ok_or("Pass path, edit or edit_path")?;
        let (_, info) = load_mix(&root, rel)?;
        return Ok(respond(json!({"path":rel,"mix":info}), vec![]));
    }
    let job = load(&root, &req)?;
    let issues = job.issues();
    let summary = json!({"frames":job.program.frames,"fps":job.program.fps,"duration":job.program.duration(),
        "errors":count(&issues, Level::Error),"warnings":count(&issues, Level::Warning)});
    match req.op.as_str() {
        "assemble" => {
            let doc = prod::interchange(
                &job.edit,
                &job.program,
                &job.tracks(),
                job.mix.as_ref().map(|m| &m.1),
                issues,
            );
            let written = match &req.interchange_path {
                Some(rel) => {
                    let path = new_file(&root, rel, "json")?;
                    let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
                    std::fs::write(path, text + "\n").map_err(|e| e.to_string())?;
                    Some(rel.clone())
                }
                None => None,
            };
            Ok(respond(
                json!({"summary":summary,"written":written,"interchange":doc}),
                vec![],
            ))
        }
        "preview" => {
            let times = req.times.as_deref().ok_or("times is required")?;
            let frames = movie::program::storyboard(
                &job.docs,
                &job.program,
                times,
                req.format,
                req.framing,
            )?;
            Ok(respond(
                json!({"summary":summary,"times":times,"format":req.format,"framing":req.framing,
                "sizes":req.format.sizes(360),"issues":issues}),
                frames,
            ))
        }
        "export" => {
            if count(&issues, Level::Error) > 0 {
                let list: Vec<_> = issues
                    .iter()
                    .filter(|i| i.level == Level::Error)
                    .map(|i| i.message.as_str())
                    .collect();
                return Err(format!("Fix QA errors before export: {}", list.join("; ")));
            }
            let rel = req
                .output_path
                .as_deref()
                .ok_or("output_path is required")?;
            let out = new_file(&root, rel, "mp4")?;
            let outputs = req.format.outputs(&out, req.resolution.unwrap_or(720))?;
            let mix = job
                .mix
                .as_ref()
                .map(|(p, _, offset)| (p.as_path(), *offset));
            let videos =
                movie::program::export(&job.docs, &job.program, outputs, req.framing, mix)?;
            Ok(respond(
                json!({"summary":summary,"videos":videos,"audio":job.edit.mix,"issues":issues}),
                vec![],
            ))
        }
        "analyze_mix" => {
            let (_, info, offset) = job.mix.as_ref().ok_or("The edit has no mix")?;
            let sync: Vec<_> = issues
                .iter()
                .filter(|i| i.segment.is_none() || i.code.contains("silence"))
                .collect();
            Ok(respond(
                json!({"summary":summary,"mix":info,"offset":offset,"sync":sync}),
                vec![],
            ))
        }
        _ => Err("Unknown op: use assemble, preview, export or analyze_mix".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::tests::{example_project, server};

    fn text(response: &Value) -> Value {
        assert_eq!(response["isError"], false);
        serde_json::from_str(response["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// Test fixture standing in for a user's own mix: 10 s of a constant level with a
    /// one-second gap. The product never writes audio; only this test does.
    fn fixture_wav(path: &Path) {
        let rate = 8000u32;
        let samples: Vec<i16> = (0..rate * 10)
            .map(|i| if (36000..44000).contains(&i) { 0 } else { 1600 })
            .collect();
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + samples.len() as u32 * 2).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        for v in [16u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [1u16, 1] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [rate, rate * 2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [2u16, 16] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(samples.len() as u32 * 2).to_le_bytes());
        for s in samples {
            out.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    fn prepared() -> (PathBuf, Value) {
        let (root, assets) = example_project();
        let server = server();
        for r in assets["requests"].as_array().unwrap() {
            let mut args = r["arguments"].clone();
            args["project_dir"] = json!(root);
            server.assets_3d(&args).unwrap();
        }
        let example: Value = serde_json::from_str(include_str!("../studio/edit.json")).unwrap();
        let mut direction = example["direction"]["arguments"].clone();
        direction["scene_path"] = json!(root.join("scenes/camp.lscene"));
        server.direct(&direction).unwrap();
        for dir in ["edits", "audio", "exports"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(
            root.join("edits/night_camp.json"),
            example["edit"].to_string(),
        )
        .unwrap();
        fixture_wav(&root.join("audio/mix.wav"));
        (root, example)
    }

    fn call(root: &Path, mut args: Value) -> Result<Value, String> {
        args["project_dir"] = json!(root);
        edit_3d(&args)
    }

    #[test]
    fn shipped_edit_assembles_previews_and_analyses_the_mix() {
        let (root, example) = prepared();
        let requests = example["requests"].as_array().unwrap();
        let assembled = text(&call(&root, requests[0]["arguments"].clone()).unwrap());
        let doc = &assembled["interchange"];
        assert_eq!(doc["format"], "luro.edit");
        assert_eq!(
            doc["frames"], 240,
            "96 + 84 + 72 frames at 24 fps minus a 12-frame crossfade"
        );
        assert_eq!(doc["shots"][1]["record_in_frame"], 84);
        assert_eq!(doc["audio"]["path"], "audio/mix.wav");
        assert_eq!(assembled["summary"]["errors"], 0, "{}", doc["issues"]);
        let codes: Vec<_> = doc["issues"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["code"].as_str().unwrap().to_string())
            .collect();
        assert!(codes.contains(&"repeated_action".into()), "{codes:?}");
        assert!(
            !codes.iter().any(|c| c.starts_with("mix_")),
            "10 s mix over a 10 s cut is in sync: {codes:?}"
        );
        assert!(
            doc["events"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["kind"] == "dialogue"),
            "director subtitles are dialogue timing"
        );
        assert!(doc["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "action" && e["text"] == "Walk"));
        let written =
            std::fs::read_to_string(root.join("edits/night_camp.interchange.json")).unwrap();
        assert_eq!(&serde_json::from_str::<Value>(&written).unwrap(), doc);
        assert!(
            call(&root, requests[0]["arguments"].clone())
                .unwrap_err()
                .contains("new file"),
            "never overwrites"
        );

        let again = text(
            &call(
                &root,
                json!({"op":"assemble","edit_path":"edits/night_camp.json"}),
            )
            .unwrap(),
        );
        assert_eq!(again["interchange"], *doc, "deterministic");

        let mut srv = server();
        let mut via_tool = requests[0]["arguments"].clone();
        via_tool.as_object_mut().unwrap().remove("interchange_path");
        via_tool["project_dir"] = json!(root);
        let routed = srv.call_tool("luro_export_video", &via_tool);
        assert_eq!(
            text(&routed)["interchange"],
            *doc,
            "luro_export_video routes op requests here"
        );
        let tools = srv
            .handle_json_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#)
            .unwrap();
        assert!(
            tools.contains("edit_path") && tools.contains("assets_apply"),
            "schemas advertise the new operations"
        );

        let preview = call(&root, requests[1]["arguments"].clone()).unwrap();
        assert_eq!(
            preview["content"].as_array().unwrap().len(),
            4,
            "meta plus three frames"
        );

        let mix = text(&call(&root, requests[2]["arguments"].clone()).unwrap());
        assert!((mix["mix"]["duration"].as_f64().unwrap() - 10.0).abs() < 1e-4);
        assert_eq!(mix["mix"]["silences"].as_array().unwrap().len(), 1);
        let direct =
            text(&call(&root, json!({"op":"analyze_mix","path":"audio/mix.wav"})).unwrap());
        assert_eq!(direct["mix"], mix["mix"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn export_and_inputs_are_guarded_before_rendering() {
        let (root, example) = prepared();
        let mut edit = example["edit"].clone();
        let export = |edit: &Value, out: &str| {
            call(&root, json!({"op":"export","edit":edit,"output_path":out}))
        };
        edit["shots"][2]["out"] = json!(12);
        assert!(
            export(&edit, "exports/a.mp4")
                .unwrap_err()
                .contains("QA errors"),
            "trim past the film"
        );
        std::fs::write(root.join("exports/taken.mp4"), b"").unwrap();
        assert!(export(&example["edit"], "exports/taken.mp4")
            .unwrap_err()
            .contains("new file"));
        assert!(export(&example["edit"], "missing/a.mp4").is_err());
        assert!(export(&example["edit"], "../a.mp4").is_err());
        let mut escape = example["edit"].clone();
        escape["shots"][0]["scene"] = json!("../camp.lscene");
        assert!(call(&root, json!({"op":"assemble","edit":escape})).is_err());
        let mut no_wav = example["edit"].clone();
        no_wav["mix"]["path"] = json!("audio/none.wav");
        assert!(call(&root, json!({"op":"assemble","edit":no_wav})).is_err());
        std::fs::write(root.join("audio/fake.wav"), b"OggS not a wav").unwrap();
        assert!(call(&root, json!({"op":"analyze_mix","path":"audio/fake.wav"})).is_err());
        assert!(call(
            &root,
            json!({"op":"assemble","edit":example["edit"],"edit_path":"edits/night_camp.json"})
        )
        .is_err());
        assert!(call(
            &root,
            json!({"op":"preview","edit":example["edit"],"times":[99]})
        )
        .is_err());
        let silent = {
            let mut e = example["edit"].clone();
            e.as_object_mut().unwrap().remove("mix");
            e
        };
        let doc = text(&call(&root, json!({"op":"assemble","edit":silent})).unwrap());
        assert!(doc["interchange"]["audio"].is_null());
        std::fs::remove_dir_all(root).unwrap();
    }
}
