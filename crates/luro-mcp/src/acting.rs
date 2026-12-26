//! MCP input for acting tracks: JSON schema and import of text-to-speech character timing
//! (for example the ElevenLabs `alignment` object) into viseme keys. Nothing is requested
//! from any service and no audio is generated; only the supplied timing is used.
use luro_core::acting::{visemes_from_alignment, ActingTrack, Alignment, Viseme};
use luro_core::facial::{visemes_from_alignment_articulated, Articulation};
use serde::Deserialize;
use serde_json::{json, Value};

/// A lipsync line without articulation (the legacy form, kept for tests of that path).
#[cfg(test)]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LipSync {
    pub target: String,
    /// Timeline seconds at which the audio line starts.
    pub time: f32,
    pub alignment: Alignment,
}

/// A `lipsync` line of `luro_direct_3d`: [`LipSync`] plus optional articulation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LipSyncLine {
    pub target: String,
    pub time: f32,
    pub alignment: Alignment,
    #[serde(default)]
    pub articulation: Option<Articulation>,
}

/// Appends viseme keys for each line to the actor's acting track, in time order.
#[cfg(test)]
pub(crate) fn merge_lipsync(
    acting: &mut Vec<ActingTrack>,
    lines: Vec<LipSync>,
) -> Result<(), String> {
    let lines = lines
        .into_iter()
        .map(|l| LipSyncLine {
            target: l.target,
            time: l.time,
            alignment: l.alignment,
            articulation: None,
        })
        .collect();
    merge_lines(acting, lines).map(|_| ())
}

/// Like [`merge_lipsync`]; lines with `articulation` use the articulated Spanish import.
/// Returns per-line timing diagnostics.
pub(crate) fn merge_lines(
    acting: &mut Vec<ActingTrack>,
    mut lines: Vec<LipSyncLine>,
) -> Result<Vec<Value>, String> {
    if lines.len() > 256 || lines.iter().any(|l| !l.time.is_finite()) {
        return Err("Use up to 256 lipsync lines with finite times".into());
    }
    lines.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut diagnostics = Vec::new();
    for line in lines {
        let (keys, report) = match &line.articulation {
            Some(a) => visemes_from_alignment_articulated(&line.alignment, line.time, a)
                .map(|(k, r)| (k, Some(r))),
            None => visemes_from_alignment(&line.alignment, line.time).map(|k| (k, None)),
        }
        .map_err(|e| format!("lipsync for {}: {e}", line.target))?;
        diagnostics.push(json!({"target":line.target,"time":line.time,
            "articulated":report.is_some(),"keys":keys.len(),
            "first_key":keys.first().map(|k| k.time),"last_key":keys.last().map(|k| k.time),
            "report":report}));
        if keys.is_empty() {
            // Only tags or silence: nothing is animated for this line.
            continue;
        }
        let index = match acting.iter().position(|a| a.target == line.target) {
            Some(i) => i,
            None => {
                acting.push(ActingTrack {
                    target: line.target.clone(),
                    ..Default::default()
                });
                acting.len() - 1
            }
        };
        let track = &mut acting[index];
        // A line that starts where the previous one closes replaces that closing rest.
        if let (Some(last), Some(first)) = (track.visemes.last(), keys.first()) {
            if last.viseme == Viseme::Rest && (first.time - last.time).abs() <= 1e-4 {
                track.visemes.pop();
            }
        }
        if let (Some(last), Some(first)) = (track.visemes.last(), keys.first()) {
            if first.time <= last.time {
                return Err(format!(
                    "lipsync for {} overlaps earlier visemes at {:.3} s",
                    line.target, first.time
                ));
            }
        }
        track.visemes.extend(keys);
    }
    Ok(diagnostics)
}

/// Timing diagnostics of the facial layers of a track, in timeline seconds.
pub(crate) fn facial_report(track: &luro_core::CinematicTrack) -> Value {
    let out: Vec<Value> = track
        .facial
        .iter()
        .map(|f| {
            let visemes = track.acting_for(&f.target).map_or(&[][..], |a| &a.visemes[..]);
            let closures: Vec<Value> = f
                .speech
                .map(|s| {
                    visemes
                        .iter()
                        .enumerate()
                        .filter(|(_, k)| k.viseme == Viseme::Mbp)
                        .map(|(i, k)| {
                            let next = visemes.get(i + 1).map_or(f32::INFINITY, |n| n.time);
                            json!({"time":k.time,"until":k.time + s.bilabial.min(next - k.time),"weight":k.weight})
                        })
                        .collect()
                })
                .unwrap_or_default();
            let spans = |v: Vec<[f32; 2]>| v;
            let emotions = spans(f.emotions.iter().map(|c| [c.start, c.end + c.release]).collect());
            let micro = spans(f.micro.iter().map(|m| [m.time, m.time + m.onset + m.hold + m.release]).collect());
            let darts = spans(f.darts.iter().map(|d| [d.time, d.time + 2. * d.saccade + d.hold]).collect());
            let blinks = spans(f.blinks.iter().map(|b| [b.time - b.close, b.time + b.release]).collect());
            let neutral_after = emotions
                .iter()
                .chain(&micro)
                .chain(&darts)
                .chain(&blinks)
                .map(|s| s[1])
                .fold(0f32, f32::max);
            json!({"target":f.target,"emotions":emotions,"micro":micro,"darts":darts,"blinks":blinks,
                "speech":f.speech.is_some(),"closures":closures,"layer_neutral_after":neutral_after})
        })
        .collect();
    json!(out)
}

/// JSON schema for the `facial` input of `luro_direct_3d`.
pub(crate) fn facial_schema() -> Value {
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let expr = json!({"enum":["neutral","smile","sad","angry","fear","surprise"]});
    let num = |lo: f64, hi: f64, d: &str| json!({"type":"number","minimum":lo,"maximum":hi,"description":d});
    let list = |props: Value, required: &[&str]| json!({"type":"array","maxItems":1024,"items":{"type":"object","additionalProperties":false,"required":required,"properties":props}});
    json!({"type":"array","maxItems":64,
        "description":"Optional additive facial layer per actor, on top of its acting face (an empty acting track is added when missing). Emotions may overlap and add per channel (each channel clamps to 1, all channels together to 1.6). Microexpressions are short eased peaks. Eye darts turn both eyes after gaze and return. Blinks close fast and release slowly and combine with acting blinks. speech switches the actor's imported visemes to coarticulation, held bilabial closures and a lagged jaw; key times are kept and emotions do not reopen a closure. Needs a Mouth bone for emotions, micro and speech, Eye bones for darts and blinks. Pure function of timeline time (seekable); playback uses no model or service. Omitted when empty; without it nothing changes.",
        "items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
        "target":{"type":"string"},
        "emotions":list(json!({"expression":expr,"start":time,"end":time,"weight":num(0.,1.,"default 1"),
            "attack":num(0.,3.,"eased rise seconds, default 0.25"),"release":num(0.,3.,"eased fade after end, default 0.4")}),&["expression","start","end"]),
        "micro":list(json!({"time":time,"expression":expr,"weight":num(0.,0.6,"peak, default 0.35"),
            "onset":num(0.02,0.12,"default 0.05"),"hold":num(0.,0.25,"default 0.08"),"release":num(0.05,0.3,"default 0.16")}),&["time","expression"]),
        "darts":list(json!({"time":time,"yaw":num(-12.,12.,"degrees toward the actor's left"),"pitch":num(-8.,8.,"degrees up"),
            "hold":num(0.,3.,"default 0.2"),"saccade":num(0.015,0.08,"seconds per jump, default 0.035")}),&["time"]),
        "blinks":list(json!({"time":time,"weight":num(0.,1.,"default 1"),"close":num(0.03,0.2,"default 0.07"),"release":num(0.06,0.5,"default 0.15")}),&["time"]),
        "speech":{"type":"object","additionalProperties":false,"properties":{
            "coarticulation":num(0.,1.,"default 0.5"),"bilabial":num(0.02,0.12,"full closure seconds, default 0.06"),
            "jaw":num(0.01,0.2,"jaw time constant, default 0.045"),"lips":num(0.01,0.2,"lip width time constant, default 0.03"),
            "lead":num(0.,0.1,"anticipation seconds, default 0.03")}}}}})
}

/// JSON schema for the `footing` input of `luro_direct_3d`.
pub(crate) fn footing_schema() -> Value {
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    json!({"type":"array","maxItems":64,
        "description":"Optional ground foot lock per directed actor. Off unless listed. Each plant holds that ankle where the animated pose puts it at the anchor time (default the middle of the plant), fits the lowest sole point to ground, and eases in before start and out after end over blend seconds. No gait phase is assumed: give the contact times of your clip and keys (measure them in a storyboard). Applied after motion layers and before acting reach keys, which override it. Needs Thigh/Shin/Foot bones (.L/.R or Left*/Right*) and mesh bound to the foot. Plants per leg increase and blends may not overlap.",
        "items":{"type":"object","additionalProperties":false,"required":["target","plants"],"properties":{
        "target":{"type":"string"},
        "ground":{"type":"number","description":"World ground height in metres, default 0"},
        "plants":{"type":"array","maxItems":1024,"items":{"type":"object","additionalProperties":false,"required":["limb","start","end"],"properties":{
            "limb":{"enum":["left_leg","right_leg"]},"start":time,"end":time,
            "blend":{"type":"number","minimum":0,"maximum":1,"description":"Plant and release seconds, default 0.06"},
            "anchor":{"type":"number","description":"Time whose animated ankle position is held, within start..end"},
            "weight":unit}}}}}})
}

/// JSON schema for the `footing_auto` input of `luro_direct_3d`.
pub(crate) fn footing_auto_schema() -> Value {
    json!({"type":"array","minItems":1,"maxItems":64,
        "description":"Optional automatic foot plants. For each listed actor the shared posed animation (clip, speed, crossfade, orientation, motion layers, acting) is sampled once at fps without any foot lock, and every interval where a sole stays low relative to the body and the ground without outrunning the body becomes an ordinary footing plant, saved like manual ones. The response lists contacts (frames, times, blend, uncorrected slide and sole heights) in footing_detection. Actors given here may not also have manual footing. Needs Thigh/Shin/Foot bones (.L/.R or Left*/Right*) and mesh bound to each foot.",
        "items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
        "target":{"type":"string"},
        "ground":{"type":"number","description":"World ground height in metres, default 0"},
        "fps":{"type":"number","minimum":1,"maximum":120,"description":"Samples per second, default 24; use the export frame rate"},
        "blend":{"type":"number","minimum":0,"maximum":1,"description":"Shortest plant and release seconds, default 0.06; each plant then picks the smoothest blend that fits its neighbours"},
        "height":{"type":"number","exclusiveMinimum":0,"maximum":0.5,"description":"Contact height tolerance in leg lengths, default 0.04"},
        "speed":{"type":"number","exclusiveMinimum":0,"maximum":10,"description":"How much faster than the body a low foot may move, in leg lengths per second, default 2.5"},
        "min_contact":{"type":"number","minimum":0,"maximum":2,"description":"Shortest locked contact in seconds, default 0.08 (at least two samples)"}}}})
}

/// JSON schema for the `terrain` input of `luro_direct_3d`.
pub(crate) fn terrain_schema() -> Value {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let tilt = json!({"type":"number","minimum":-40,"maximum":40,"description":"Degrees: pitch about local X after yaw (positive lowers the local +Z end), roll about local Z after pitch (positive raises the local +X end)"});
    json!({"type":"object","additionalProperties":false,
        "description":"Optional static support surfaces for directed locomotion. Only the top face of each box supports feet; the highest top (or the footing ground) under a point wins. Listed actors need footing or footing_auto plants: each plant then holds its anchor X/Z and fits every sole point onto the support under it, tilting the sole to the slope without turning it; the pelvis lowers only when a planted foot would be out of reach and shifts toward the single stance foot; swinging feet keep a soft clearance above supports. footing_auto then measures contacts against the support under each ankle. The actor root still follows its keys: give keys the approximate grade height (root height plus support height). Not collision: other bones, props and cameras ignore it.",
        "properties":{
        "surfaces":{"type":"array","maxItems":64,"items":{"type":"object","additionalProperties":false,"required":["name","center","size"],"properties":{
            "name":{"type":"string"},"center":v,
            "size":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":0.001,"maximum":1000},"description":"Full extents along local X, Y, Z in metres"},
            "yaw":{"type":"number","minimum":-360,"maximum":360,"description":"Degrees about world Y"},
            "pitch":tilt.clone(),"roll":tilt}}},
        "actors":{"type":"array","maxItems":64,"items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
            "target":{"type":"string"},
            "tilt":unit,"lower":unit,
            "transfer":{"type":"number","minimum":0,"maximum":1,"description":"Lateral pelvis shift toward the stance foot as a fraction of half the hip width, default 0.35"},
            "transfer_blend":{"type":"number","minimum":0.02,"maximum":1,"description":"Seconds to move the load onto or off a foot, default 0.25"},
            "clearance":{"type":"number","minimum":0,"maximum":0.2,"description":"Soft swing sole clearance in metres, default 0.025"},
            "grounded":{"type":"object","additionalProperties":false,"required":["clips"],
                "description":"Opt-in grounded locomotion (Cinema 47a): while the actor's clip is listed (and inside windows), the pelvis moves vertically every frame so the lower skinned sole rests on the support, plants hold only X/Z, an easing foot that must travel lifts on a short arc while the other foot is planted, and footing_auto (send speed 10 to detect contacts by height) holds every near-ground sample and eases around the swing apex, splitting a hold the body walks away from. Route, yaw and root are never edited; outside the selection nothing changes.",
                "properties":{
                "clips":{"type":"array","minItems":1,"maxItems":16,"items":{"type":"string"},"description":"Clip names to ground, for example [\"Walk\",\"Idle\"]"},
                "windows":{"type":"array","maxItems":32,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0}},"description":"Optional increasing [start,end] seconds limiting the selection"},
                "ramp":{"type":"number","minimum":0.02,"maximum":2,"description":"Ease seconds at selection edges inside the take, default 0.3"},
                "smoothing":{"type":"number","minimum":0,"maximum":0.1,"description":"Smooth minimum width between soles in metres, default 0.03"},
                "max_offset":{"type":"number","minimum":0.01,"maximum":0.5,"description":"Largest pelvis correction in metres, default 0.25"}}},
            "stride":{"type":"object","additionalProperties":false,
                "description":"Opt-in phase-aware walking for a grounded actor (needs grounded). Alternating short steps are timed from the route motion only (never from sole heights): a foot is released when the root starts moving, each foot stands for about `stance` of its cycle with one foot always down, holds keep the lateral foot spacing in the rotating hip frame and swings bow around the standing foot, and a closing step brings the feet together after the root stops. The pelvis height comes from the rig's standing height above the support, lowered at most max_drop for reach; held soles stay level on the planned heading. footing_auto then stores the planned holds as ordinary plants. Deterministic and seek-stable; route, yaw and root are never edited.",
                "properties":{
                "step":{"type":"number","minimum":0.15,"maximum":1.2,"description":"Longest body travel per step in metres, default 0.45"},
                "stance":{"type":"number","minimum":0.5,"maximum":0.7,"description":"Share of each foot's cycle spent standing, default 0.56"},
                "lift":{"type":"number","minimum":0.01,"maximum":0.2,"description":"Highest swing sole lift in metres, default 0.06"},
                "width":{"type":"number","minimum":0.05,"maximum":0.5,"description":"Lateral foot spacing in metres; default the rig's hip joint spacing"},
                "min_speed":{"type":"number","minimum":0.01,"maximum":0.5,"description":"Root speed in m/s (turning counted at the feet) below which the body stands, default 0.06"},
                "max_drop":{"type":"number","minimum":0,"maximum":0.15,"description":"Largest pelvis lowering for reach in metres, default 0.06"},
                "reach":{"type":"number","minimum":0.3,"maximum":0.9,"description":"Largest horizontal foot distance from the hip in leg lengths, default 0.6"}}}}}}}})
}

/// JSON schemas for the `acting` and `lipsync` inputs of `luro_direct_3d`.
pub(crate) fn schema() -> (Value, Value) {
    let v = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let unit = json!({"type":"number","minimum":0,"maximum":1});
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let anchor = json!({"type":"object","additionalProperties":false,"required":["position"],"properties":{
        "position":v,
        "relative_to":{"type":"string","description":"Actor or entity name. Position is then in its yaw and translation frame at the same time, so contacts follow moving objects."}}});
    let keys = |props: Value, required: &[&str], max: usize| json!({"type":"array","maxItems":max,"items":{"type":"object","additionalProperties":false,"required":required,"properties":props}});
    let acting = json!({"type":"array","maxItems":64,
        "description":"Optional per-actor acting, persisted in the scene and played by game cutscenes, editor, preview and export. Target must be in actors. Keys use timeline seconds, increasing per list (per limb for reach). Requires named bones: UpperArm/Forearm/Hand, Thigh/Shin/Foot (.L/.R or Left*), Head, Neck, Eye, Brow, Mouth. Rig space is Y up, facing +Z.",
        "items":{"type":"object","additionalProperties":false,"required":["target"],"properties":{
        "target":{"type":"string"},
        "crossfade":{"type":"number","minimum":0,"maximum":2,"description":"Body clip crossfade seconds, default 0.10"},
        "reach":keys(json!({"time":time,"limb":{"enum":["left_arm","right_arm","left_leg","right_leg"]},"target":anchor,"pole":anchor,
            "weight":unit,"grip":unit,"plant":{"type":"boolean","description":"Resolve the target once at the key time and hold it in the world (foot planting)."},
            "grasp":{"type":"object","additionalProperties":false,
                "description":"Optional handle grasp, arms only. Fingers wrap a horizontal cylindrical handle with per-digit curls and an opposing thumb; the scalar grip fades out while a grasp is present and is unchanged without one. The socket is centred on the handle axis inside the curled fingers, +X along the knuckles, +Y toward the wrist, +Z out of the palm; attach the held model there with luro_library_3d assets_apply grip_socket:true. Keys without grasp fade it in or out.",
                "properties":{"radius":{"type":"number","minimum":0.004,"maximum":0.05,"description":"Handle radius in metres, default 0.011"},
                "amount":unit,"thumb":unit,
                "wrist":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number","minimum":-90,"maximum":90},"description":"Extra wrist [yaw,pitch,roll] degrees about the socket Y, X and Z axes"},
                "upright":{"type":"boolean","description":"Bend the wrist so the socket +Y points to world up (a hanging lantern stays upright). The grasp adds at most an 80 degree wrist bend; keep the forearm pointing down rather than level."},
                "pen":{"type":"object","additionalProperties":false,
                    "description":"Optional precision tripod pen grip, arms only. The key target is then the position of the pen TIP (world, or relative_to), not the wrist: arm IK with the key pole, wrist and fingers are solved so the tip lands there with the shaft at incline above the paper plane; thumb and index pads oppose on the shaft, the middle finger supports it, ring and little curl. Seat the pen with luro_library_3d assets_apply pen_socket:true (model origin at the tip, +Y along the shaft). upright and wrist must be unset. A neighbouring key without grasp fades from the animated arm and its target is ignored; separate cylinder and pen grasp keys with such a key. Keys whose tip would miss by more than 10 mm are refused.",
                    "properties":{"radius":{"type":"number","minimum":0.003,"maximum":0.01,"description":"Shaft radius in metres, default 0.005"},
                    "tip":{"type":"number","minimum":0.01,"maximum":0.04,"description":"Index pad to tip along the shaft in metres, default 0.022"},
                    "paper":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"World paper plane normal, any non-zero length, default [0,1,0]"},
                    "incline":{"type":"number","minimum":30,"maximum":80,"description":"Shaft angle above the paper in degrees, default 55"},
                    "heading":{"type":"number","minimum":-90,"maximum":90,"description":"Degrees the shaft's upper end turns from pointing back at the writer toward the writing hand's side, default 20"},
                    "roll":{"type":"number","minimum":-60,"maximum":60,"description":"Hand roll about the shaft toward the body midline in degrees, default 0"},
                    "ink":{"type":"object","additionalProperties":false,"required":["point"],
                        "description":"Optional visible ink. While both neighbouring pen keys of the arm carry the same ink, the drawn pen tip (final body pose, sampled at 120 Hz between the first and last inked key, at most 2400 samples) writes wherever it lies within contact of the paper plane through point with this key's paper normal. Lifts end a stroke; nothing is bridged or drawn in the air. The ink is a flat world-space ribbon on the paper, seekable and identical in editor, cutscene, preview and export. Every inked key of one arm must use the same ink and paper. Seat the pen with pen_socket using the same radius and tip.",
                        "properties":{"point":v.clone(),
                        "width":{"type":"number","minimum":0.0002,"maximum":0.004,"description":"Line width in metres, default 0.0009"},
                        "color":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number","minimum":0,"maximum":1},"description":"Linear RGBA, default dark blue [0.035,0.05,0.2,1]"},
                        "contact":{"type":"number","minimum":0.0003,"maximum":0.005,"description":"Largest tip distance from the paper that still writes, metres, default 0.0015"}}}}}}}}),&["time","limb","target"],1024),
        "gaze":keys(json!({"time":time,"target":anchor,"weight":unit}),&["time","target"],1024),
        "face":keys(json!({"time":time,"expression":{"enum":["neutral","smile","sad","angry","fear","surprise"]},"weight":unit}),&["time","expression"],1024),
        "blinks":{"type":"array","maxItems":1024,"items":time,"description":"Times when the eyes are fully closed."},
        "visemes":keys(json!({"time":time,"viseme":{"enum":["rest","a","e","i","o","u","mbp","fv","l","s"]},"weight":unit}),&["time","viseme"],8192),
        "motions":keys(json!({"time":time,"source":{"type":"string","description":"Project-relative .bvh/.glb/.gltf or builtin://mara|elias|hollow"},
            "clip":{"type":"string","description":"glTF animation name; ignored for BVH"},"speed":{"type":"number","minimum":0.05,"maximum":4},"weight":unit,
            "fade":{"type":"number","minimum":0,"maximum":5},"looping":{"type":"boolean"},"duration":{"type":"number","minimum":0,"maximum":600},
            "bones":{"type":"object","additionalProperties":{"type":"string"},"description":"Target bone name to source joint name overrides"}}),&["time","source"],1024)}}});
    let lipsync = json!({"type":"array","maxItems":256,
        "description":"Import Spanish character timestamps (the alignment object of an ElevenLabs with-timestamps response, saved locally) as viseme keys for an actor. Offline, no audio generated.",
        "items":{"type":"object","additionalProperties":false,"required":["target","time","alignment"],"properties":{
        "target":{"type":"string"},"time":time,
        "articulation":{"type":"object","additionalProperties":false,
            "description":"Optional Spanish articulation for this line; without it the import is unchanged. Skips bracketed direction tags (also split over entries), closes the mouth only for silences of at least pause seconds, n before b/v/m/p closes the lips and b/v between vowels nearly closes them. Onsets keep their imported times. The response lists timing diagnostics in lipsync.",
            "properties":{"pause":{"type":"number","minimum":0.04,"maximum":2,"description":"default 0.18"},
            "tags":{"type":"boolean","description":"default true"},"assimilation":{"type":"boolean","description":"default true"}}},
        "alignment":{"type":"object","additionalProperties":false,"required":["characters","character_start_times_seconds","character_end_times_seconds"],"properties":{
            "characters":{"type":"array","maxItems":20000,"items":{"type":"string"}},
            "character_start_times_seconds":{"type":"array","maxItems":20000,"items":{"type":"number"}},
            "character_end_times_seconds":{"type":"array","maxItems":20000,"items":{"type":"number"}}}}}}});
    (acting, lipsync)
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::acting::Viseme;

    /// One line of `text` whose characters each last `step` seconds from `time`.
    fn line(time: f32, text: &str, step: f32) -> LipSync {
        let characters: Vec<String> = text.chars().map(String::from).collect();
        let n = characters.len();
        LipSync {
            target: "Mara".into(),
            time,
            alignment: Alignment {
                characters,
                character_start_times_seconds: (0..n).map(|i| i as f32 * step).collect(),
                character_end_times_seconds: (1..=n).map(|i| i as f32 * step).collect(),
            },
        }
    }

    #[test]
    fn back_to_back_lipsync_lines_merge_at_the_shared_instant() {
        // "si" closes with a rest at 0.4 + 0.2 = 0.6 s; the next line starts at that instant.
        let mut acting = Vec::new();
        merge_lipsync(&mut acting, vec![line(0.4, "si", 0.1), line(0.6, "no", 0.1)])
            .unwrap();
        let keys = &acting[0].visemes;
        assert!(keys.windows(2).all(|w| w[0].time < w[1].time), "{keys:?}");
        assert!(keys.iter().any(|k| k.time == 0.6 && k.viseme == Viseme::L), "{keys:?}");
        assert_eq!(keys.last().map(|k| k.viseme), Some(Viseme::Rest));
        // A line that starts before the previous one ends is still refused.
        let overlap = vec![line(0.4, "si", 0.1), line(0.5, "no", 0.1)];
        assert!(merge_lipsync(&mut Vec::new(), overlap).is_err());
    }
}
