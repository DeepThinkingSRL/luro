//! Opt-in reversible correction of `wrong_side_self_reach` for `luro_direct_3d` (Cinema 29).
//!
//! `reach_fix: {"mode":"preview"}` reviews the saved track and returns the proposed key
//! edits, the rejected findings with reasons, the exact inverse and a track fingerprint; it
//! never writes. `{"mode":"apply","fingerprint":...,"edits":[...]}` re-checks the
//! fingerprint and every edit's `before` value, validates the edited timeline and only then
//! saves, returning the inverse edits and the new fingerprint for an undo.
use crate::McpServer;
use luro_core::acting::Limb;
use luro_core::reach_fix::{self, KeyEdit};
use luro_core::{CinematicTrack, SceneDocument};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Preview,
    Apply,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Arm {
    target: String,
    limb: Limb,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    mode: Mode,
    #[serde(default)]
    arms: Vec<Arm>,
    fingerprint: Option<String>,
    edits: Option<Vec<KeyEdit>>,
}

/// JSON schema for the `reach_fix` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    json!({"type":"object","additionalProperties":false,"required":["mode"],
        "description":"Reversible fix for wrong_side_self_reach on the saved track; send only scene_path and reach_fix. preview (optional arms) never writes and returns edits, corrected, rejected (grasps, plants, poles anchored elsewhere, ambiguous keys), inverse and fingerprint. apply needs that fingerprint and the edits to write; each edit must still hold its before value. The response holds inverse edits and the new fingerprint: apply them the same way to undo.",
        "properties":{
            "mode":{"enum":["preview","apply"]},
            "arms":{"type":"array","maxItems":32,"description":"preview only: limit to these actor arms","items":{"type":"object","additionalProperties":false,"required":["target","limb"],"properties":{"target":{"type":"string"},"limb":{"enum":["left_arm","right_arm"]}}}},
            "fingerprint":{"type":"string","description":"apply only: fingerprint returned by the preview or the previous apply"},
            "edits":{"type":"array","minItems":1,"maxItems":reach_fix::MAX_EDITS,"description":"apply only: edits or inverse returned earlier","items":{"type":"object","additionalProperties":false,
                "required":["target","limb","index","time","field","before","after"],"properties":{
                "target":{"type":"string"},"limb":{"enum":["left_arm","right_arm"]},"index":{"type":"integer","minimum":0},
                "time":{"type":"number"},"field":{"enum":["target","pole"]},"before":v,"after":v}}}}})
}

/// FNV-1a 64 of the track as JSON: changes whenever any track data changes.
fn fingerprint(track: &CinematicTrack) -> Result<String, String> {
    let text = serde_json::to_string(track).map_err(|e| e.to_string())?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    Ok(format!("{h:016x}"))
}

fn respond(meta: Value) -> Value {
    json!({"content":[{"type":"text","text":meta.to_string()}],"isError":false})
}

/// Runs the reach fix mode. Only `scene_path` and `reach_fix` are accepted together.
pub(crate) fn run(server: &McpServer, args: &Value) -> Result<Value, String> {
    let obj = args.as_object().ok_or("arguments must be an object")?;
    if let Some(other) = obj.keys().find(|k| *k != "scene_path" && *k != "reach_fix") {
        return Err(format!(
            "reach_fix works on the saved track only; remove {other}"
        ));
    }
    let path = args["scene_path"]
        .as_str()
        .ok_or("scene_path is required")?;
    if !path.ends_with(".lscene") {
        return Err("reach_fix needs a saved .lscene timeline".into());
    }
    let opts: Options =
        serde_json::from_value(args["reach_fix"].clone()).map_err(|e| format!("reach_fix: {e}"))?;
    let mut doc = SceneDocument::load_from_file(path).map_err(|e| e.to_string())?;
    let duration = luro_render::movie::validate(&doc)?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("reach_fix needs a cinematic track")?;
    let current = fingerprint(track)?;
    match opts.mode {
        Mode::Preview => {
            if opts.fingerprint.is_some() || opts.edits.is_some() {
                return Err(
                    "reach_fix preview takes no fingerprint or edits; use mode apply".into(),
                );
            }
            let mut only: Vec<(String, Limb)> = Vec::new();
            for a in &opts.arms {
                if !a.limb.is_arm() {
                    return Err(format!("reach_fix arms: {:?} is not an arm", a.limb));
                }
                if !track.acting.iter().any(|t| t.target == a.target) {
                    return Err(format!("reach_fix arms: {} has no acting track", a.target));
                }
                let pair = (a.target.clone(), a.limb);
                if only.contains(&pair) {
                    return Err(format!(
                        "reach_fix arms: {} {:?} is repeated",
                        a.target, a.limb
                    ));
                }
                only.push(pair);
            }
            let findings = luro_core::motion_audit::audit(&track.actors, &track.acting, duration);
            let plan = reach_fix::plan(&track.actors, &track.acting, duration, &only);
            Ok(respond(json!({"saved":false,"reach_fix":{
                "mode":"preview","fingerprint":current,"findings":findings,
                "edits":plan.edits,"corrected":plan.corrected,"rejected":plan.rejected,
                "inverse":reach_fix::inverse(&plan.edits),
                "limitations":LIMITATIONS}})))
        }
        Mode::Apply => {
            if !opts.arms.is_empty() {
                return Err("reach_fix apply takes explicit edits, not arms".into());
            }
            let expected = opts
                .fingerprint
                .ok_or("reach_fix apply needs the fingerprint returned by the preview")?;
            let edits = opts.edits.unwrap_or_default();
            if edits.is_empty() {
                return Err("reach_fix apply needs at least one edit".into());
            }
            if expected != current {
                return Err(
                    "reach_fix: stale fingerprint, the saved track changed; preview again".into(),
                );
            }
            let mut acting = track.acting.clone();
            reach_fix::apply(&mut acting, &edits)?;
            if let Some(t) = &mut doc.cinematic_track {
                t.acting = acting;
            }
            let duration = luro_render::movie::validate(&doc)?;
            doc.save_to_file(path).map_err(|e| e.to_string())?;
            let synced = server.notify_editor_scene_saved(Path::new(path), "MCP · Cine");
            let saved = SceneDocument::load_from_file(path).map_err(|e| e.to_string())?;
            let track = saved
                .cinematic_track
                .as_ref()
                .ok_or("saved track is missing")?;
            let after = luro_core::motion_audit::audit(&track.actors, &track.acting, duration);
            Ok(respond(
                json!({"saved":true,"editor_live_synced":synced,"reach_fix":{
                "mode":"apply","fingerprint":fingerprint(track)?,"applied":edits,
                "inverse":reach_fix::inverse(&edits),"motion_audit":after,
                "limitations":LIMITATIONS}}),
            ))
        }
    }
}

/// Limitations reported with every reach fix response.
const LIMITATIONS: &str = "Edits only arm reach keys anchored to their own actor that the motion audit flags as wrong_side_self_reach (weight >= 0.5 for 0.75 s while moving or turning), mirroring local X of the target and of a self-relative pole. Grasps, pens, contacts, plants, poles anchored elsewhere, keys on other entities or world points and duplicate key times are never edited; such findings are rejected with reasons. A correction is proposed only if the mirrored track no longer has the finding. Apply checks the track fingerprint and every key's before value, accepts only mirror edits, validates the timeline before saving and changes nothing else.";

#[cfg(test)]
mod tests {
    use crate::McpServer;
    use luro_core::acting::Limb;
    use luro_core::{SceneDocument, SceneMode};
    use luro_vault::VaultIndex;
    use serde_json::{json, Value};

    fn server() -> McpServer {
        McpServer {
            vault: VaultIndex::with_stdlib(),
            live_link_addr: String::new(),
        }
    }

    fn meta(out: &Value) -> Value {
        serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// The regression saved to disk: right-arm self-relative keys at +X while MaraA walks and
    /// turns, plus an unrelated left-arm world key and a gaze key.
    fn saved_scene(server: &McpServer) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("luro_reach_fix_{}.lscene", uuid::Uuid::new_v4()));
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = luro_core::EntityBlueprint::new("MaraA");
        e.mesh = Some(luro_core::MeshComponent::primitive(
            "builtin://mara",
            [1.; 4],
        ));
        doc.entities.push(e);
        doc.save_to_file(&path).unwrap();
        let k = |t: f32, z: f32, yaw: f32| json!({"time":t,"position":[0,0.85,z],"yaw":yaw,"clip":"Idle"});
        let self_key = |t: f32| json!({"time":t,"limb":"right_arm","target":{"position":[0.2,-0.13,0],"relative_to":"MaraA"}});
        let save = json!({"scene_path":path,"preview":false,
            "cameras":[{"time":0,"camera_pos":[0,1.5,5],"camera_target":[0,1,0],"fov_degrees":40},
                {"time":14,"camera_pos":[0.5,1.5,5],"camera_target":[0,1,0],"fov_degrees":40}],
            "actors":[{"target":"MaraA","keys":[k(0.,0.,0.),k(10.6,0.,0.),k(12.1,1.5,0.),k(12.3,1.5,0.),k(13.2,1.5,90.),k(14.,1.5,90.)]}],
            "acting":[{"target":"MaraA","reach":[{"time":7.5,"limb":"right_arm","target":{"position":[-0.25,1.0,0.35]}},
                {"time":2,"limb":"left_arm","weight":0.5,"target":{"position":[0.3,1.0,0.4]}},
                self_key(7.85),self_key(12.3)],
                "gaze":[{"time":1,"target":{"position":[0,1.6,3]}}]}]});
        assert_eq!(meta(&server.direct(&save).unwrap())["saved"], true);
        path
    }

    fn track(path: &std::path::Path) -> luro_core::CinematicTrack {
        SceneDocument::load_from_file(path)
            .unwrap()
            .cinematic_track
            .unwrap()
    }

    fn fix(path: &std::path::Path, options: Value) -> Value {
        json!({"scene_path":path,"reach_fix":options})
    }

    #[test]
    fn reach_fix_preview_never_writes_and_apply_roundtrips_with_undo() {
        let server = server();
        let path = saved_scene(&server);
        let bytes = std::fs::read(&path).unwrap();
        let original = track(&path);
        let review = meta(&server.direct(&json!({"scene_path":path})).unwrap());
        assert!(
            review.get("reach_fix").is_none(),
            "default response must not change"
        );

        let preview = meta(
            &server
                .direct(&fix(&path, json!({"mode":"preview"})))
                .unwrap(),
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "preview never writes");
        assert_eq!(preview["saved"], false);
        let r = &preview["reach_fix"];
        let edits = r["edits"].clone();
        assert_eq!(edits.as_array().unwrap().len(), 2, "{r}");
        assert_eq!(r["corrected"][0]["limb"], "right_arm");
        assert_eq!(r["inverse"].as_array().unwrap().len(), 2);
        assert_eq!(r["findings"].as_array().unwrap().len(), 1);
        let fp = r["fingerprint"].as_str().unwrap().to_owned();

        // Wrong fingerprint, empty edits and mixed direction inputs are refused without writing.
        let bad = fix(
            &path,
            json!({"mode":"apply","fingerprint":"0000","edits":edits}),
        );
        assert!(server.direct(&bad).unwrap_err().contains("stale"));
        assert!(server
            .direct(&fix(
                &path,
                json!({"mode":"apply","fingerprint":fp,"edits":[]})
            ))
            .is_err());
        let mut mixed = fix(&path, json!({"mode":"preview"}));
        mixed["preview"] = json!(true);
        assert!(server.direct(&mixed).is_err());
        assert!(server.direct(&fix(&path, json!({"mode":"guess"}))).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        let applied = meta(
            &server
                .direct(&fix(
                    &path,
                    json!({"mode":"apply","fingerprint":fp,"edits":edits}),
                ))
                .unwrap(),
        );
        assert_eq!(applied["saved"], true);
        let a = &applied["reach_fix"];
        assert_eq!(a["motion_audit"], json!([]), "{a}");
        let fixed = track(&path);
        let (before, after) = (&original.acting[0], &fixed.acting[0]);
        assert_eq!(before.gaze, after.gaze);
        assert_eq!(before.reach.len(), after.reach.len());
        for (o, n) in before.reach.iter().zip(&after.reach) {
            if o.limb == Limb::RightArm && o.target.relative_to.is_some() {
                assert_eq!(n.target.position, [-0.2, -0.13, 0.]);
                assert_eq!(
                    (n.time, n.weight, &n.target.relative_to),
                    (o.time, o.weight, &o.target.relative_to)
                );
            } else {
                assert_eq!(o, n, "unrelated keys are unchanged");
            }
        }
        assert_eq!(fixed.actors, original.actors);
        assert_eq!(fixed.keyframes, original.keyframes);
        let new_fp = a["fingerprint"].as_str().unwrap().to_owned();
        assert_ne!(new_fp, fp);

        // Replaying the same edits is stale with either fingerprint.
        let fixed_bytes = std::fs::read(&path).unwrap();
        assert!(server
            .direct(&fix(
                &path,
                json!({"mode":"apply","fingerprint":fp,"edits":edits})
            ))
            .is_err());
        assert!(server
            .direct(&fix(
                &path,
                json!({"mode":"apply","fingerprint":new_fp,"edits":edits})
            ))
            .is_err());
        assert_eq!(std::fs::read(&path).unwrap(), fixed_bytes);

        let undo = fix(
            &path,
            json!({"mode":"apply","fingerprint":new_fp,"edits":a["inverse"]}),
        );
        let undone = meta(&server.direct(&undo).unwrap());
        assert_eq!(undone["saved"], true);
        assert_eq!(track(&path), original, "undo restores the track exactly");
        assert_eq!(undone["reach_fix"]["fingerprint"].as_str().unwrap(), fp);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn reach_fix_preview_respects_arm_selection_and_rejects_unknown_arms() {
        let server = server();
        let path = saved_scene(&server);
        let left = meta(
            &server
                .direct(&fix(
                    &path,
                    json!({"mode":"preview","arms":[{"target":"MaraA","limb":"left_arm"}]}),
                ))
                .unwrap(),
        );
        assert_eq!(left["reach_fix"]["edits"], json!([]));
        assert!(server
            .direct(&fix(
                &path,
                json!({"mode":"preview","arms":[{"target":"Ghost","limb":"right_arm"}]})
            ))
            .is_err());
        assert!(server
            .direct(&fix(
                &path,
                json!({"mode":"preview","arms":[{"target":"MaraA","limb":"left_leg"}]})
            ))
            .is_err());
        std::fs::remove_file(path).unwrap();
    }
}
