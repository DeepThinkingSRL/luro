//! Opt-in reusable choreography for `luro_direct_3d` (Cinema 34 and 35).
//!
//! The `choreography` input compiles once, through the pure `luro_core::choreo`, into
//! ordinary tracks that play without this module: acting reach keys (two-bone IK with elbow
//! and knee poles, handle contacts on a held prop), prop actor keys and actor root keys.
//! Body landmarks and clip stride speeds come from the actors' rigs
//! (`luro_render::choreo`). Conflicts with authored keys, impossible staging and targets the
//! drawn arm cannot reach are refused before anything is saved. The response adds a
//! read-only `meta.choreography` measured on the final drawn poses.
use glam::Vec3;
use luro_core::acting::{Anchor, Limb};
use luro_core::choreo::{self, Compiled, Interaction, Locomotion, Move, PhaseReport, Stage};
use luro_core::{AutoFooting, CinematicTrack, SceneDocument};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Largest drawn wrist miss of a plain reach (hug, push, hold) before it is refused.
const MAX_WRIST_MISS: f32 = 0.05;

#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "RawChoreography")]
pub(crate) struct Choreography {
    pub interactions: Vec<Interaction>,
    pub locomotion: Vec<Locomotion>,
    /// Indices of the handoffs sent with `already_held: true` (`choreo::Options`).
    pub already_held: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChoreography {
    #[serde(default)]
    interactions: Vec<Value>,
    #[serde(default)]
    locomotion: Vec<Locomotion>,
}

impl TryFrom<RawChoreography> for Choreography {
    type Error = String;

    /// `already_held` is a request option of a handoff only; any other kind keeps refusing
    /// it as an unknown field.
    fn try_from(raw: RawChoreography) -> Result<Self, String> {
        let mut already_held = Vec::new();
        let mut interactions = Vec::with_capacity(raw.interactions.len());
        for (i, mut v) in raw.interactions.into_iter().enumerate() {
            if v.get("kind").and_then(Value::as_str) == Some("handoff") {
                if let Some(flag) = v.as_object_mut().and_then(|o| o.remove("already_held")) {
                    match flag.as_bool() {
                        Some(true) => already_held.push(i),
                        Some(false) => {}
                        None => return Err(format!("choreography interaction {i}: already_held must be true or false")),
                    }
                }
            }
            interactions.push(
                serde_json::from_value(v)
                    .map_err(|e| format!("choreography interaction {i}: {e}"))?,
            );
        }
        Ok(Self {
            interactions,
            locomotion: raw.locomotion,
            already_held,
        })
    }
}

fn names(c: &Choreography) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in &c.interactions {
        match i {
            Interaction::Hug(h) => out.extend(h.actors.iter().cloned()),
            Interaction::Push(p) => out.extend([p.pusher.clone(), p.recipient.clone()]),
            Interaction::Hold(h) => out.extend(h.hands.iter().map(|x| x.actor.clone())),
            Interaction::Handoff(h) => {
                out.extend([h.giver.actor.clone(), h.receiver.actor.clone()])
            }
        }
    }
    out.extend(c.locomotion.iter().map(|l| l.actor.clone()));
    out.sort();
    out.dedup();
    out
}

/// Compiles against the scene's track and merges the result into it. Returns the
/// compilation and the `footing_auto` requests asked for with `plant_feet`.
pub(crate) fn apply(
    doc: &mut SceneDocument,
    c: &Choreography,
) -> Result<(Compiled, Vec<AutoFooting>), String> {
    if doc.cinematic_track.is_none() {
        return Err("choreography needs the complete camera track".into());
    }
    let mut bodies = HashMap::new();
    for n in names(c) {
        let b = luro_render::choreo::body(doc, &n)?;
        bodies.insert(n, b);
    }
    let mut gaits = HashMap::new();
    for l in &c.locomotion {
        if l.moves
            .iter()
            .any(|m| matches!(m, Move::Run(_) | Move::Brake(_)))
        {
            let g = luro_render::choreo::gait(doc, &l.actor, &l.clips.walk, &l.clips.run)?;
            gaits.insert(l.actor.clone(), g);
        }
    }
    for i in &c.interactions {
        if let Interaction::Handoff(h) = i {
            if doc.entities.iter().filter(|e| e.name == h.prop).count() != 1 {
                return Err(format!(
                    "Handoff prop {} must exist exactly once in the scene",
                    h.prop
                ));
            }
            if let Some(a) = doc.attachments.iter().find(|a| a.entity == h.prop) {
                return Err(format!("Handoff prop {} is attached to a bone of {}; remove the attachment so the prop is not placed twice", h.prop, a.actor));
            }
        }
    }
    let bf = |n: &str| bodies.get(n).copied();
    let gf = |n: &str| gaits.get(n).copied();
    let compiled = {
        let track = doc.cinematic_track.as_ref().ok_or("Missing track")?;
        choreo::compile_with(
            &c.interactions,
            &c.locomotion,
            &Stage {
                actors: &track.actors,
                acting: &track.acting,
                body: &bf,
                gait: &gf,
            },
            &choreo::Options {
                already_held: c.already_held.clone(),
            },
        )?
    };
    let track = doc.cinematic_track.as_mut().ok_or("Missing track")?;
    choreo::merge(&compiled, &mut track.actors, &mut track.acting);
    let auto = c
        .locomotion
        .iter()
        .filter(|l| l.plant_feet)
        .map(|l| AutoFooting::new(&l.actor))
        .collect();
    Ok((compiled, auto))
}

fn mm(v: f32) -> f64 {
    ((v * 1e4).round() / 10.) as f64
}

fn deg(v: f32) -> f64 {
    ((v * 10.).round() / 10.) as f64
}

/// Inclusive 24 Hz samples from `a` to `b`, at most 481.
fn grid(a: f32, b: f32) -> Vec<f32> {
    let n = (((b - a) * 24.).ceil() as usize).clamp(1, 480);
    (0..=n).map(|i| a + (b - a) * i as f32 / n as f32).collect()
}

fn phase(p: &PhaseReport, k: &str) -> Result<f32, String> {
    p.times
        .get(k)
        .copied()
        .ok_or_else(|| format!("Missing choreography phase {k}"))
}

/// World point a reach of `limb` asks for at `t`, resolved like the renderer does.
fn wanted(track: &CinematicTrack, actor: &str, limb: Limb, t: f32) -> Option<Vec3> {
    let s = track.acting_for(actor)?.reach(limb, t)?;
    let at = |a: &Anchor, time: f32| -> Option<Vec3> {
        let p = Vec3::from_array(a.position);
        match &a.relative_to {
            Some(n) => Some(choreo::frame(&track.actors, n, time)?.to_world(p)),
            None => Some(p),
        }
    };
    Some(at(&s.from.target, s.from_time)?.lerp(at(&s.to.target, s.to_time)?, s.u))
}

/// Largest distance between the drawn wrist of each arm and its target over `times`;
/// refused as unreachable above [`MAX_WRIST_MISS`].
fn wrists(
    doc: &SceneDocument,
    track: &CinematicTrack,
    kind: &str,
    hands: &[(String, Limb)],
    times: &[f32],
) -> Result<(Vec<Value>, Vec<Vec<Vec3>>), String> {
    let (mut out, mut drawn) = (Vec::new(), Vec::new());
    for (actor, limb) in hands {
        let ends = luro_render::choreo::limb_joints(doc, actor, *limb, times)?;
        let mut miss = 0f32;
        for (j, &t) in ends.iter().zip(times) {
            let w = wanted(track, actor, *limb, t).ok_or_else(|| {
                format!("{kind}: {actor} {limb:?} has no reach target at {t:.2} s")
            })?;
            miss = miss.max((j[2] - w).length());
        }
        if miss > MAX_WRIST_MISS {
            return Err(format!("Unreachable on the drawn pose: {actor} {limb:?} misses its {kind} target by {:.0} mm between {:.2} and {:.2} s; stage the actors closer", miss * 1000., times[0], times[times.len() - 1]));
        }
        out.push(json!({"actor":actor,"limb":limb,"max_wrist_miss_mm":mm(miss)}));
        drawn.push(ends.iter().map(|j| j[2]).collect());
    }
    Ok((out, drawn))
}

fn interaction_report(
    i: &Interaction,
    p: &PhaseReport,
    doc: &SceneDocument,
    track: &CinematicTrack,
    held: bool,
) -> Result<Value, String> {
    let both = |a: &str| {
        [
            (a.to_string(), Limb::LeftArm),
            (a.to_string(), Limb::RightArm),
        ]
    };
    let mut out = json!({"kind":p.kind,"actors":p.actors,"times":p.times});
    match i {
        Interaction::Handoff(h) => {
            let (tm, tr) = (phase(p, "receiver_holds")?, phase(p, "giver_releases")?);
            let times = grid(tm, tr);
            let all = luro_render::contact::measure(doc, &times)?;
            let mut miss: HashMap<&str, f32> = HashMap::new();
            let (mut span, mut wrist) = (0f32, 0f32);
            let expected = (h.receiver.grip.unwrap_or(0.05) - h.giver.grip.unwrap_or(-0.05)).abs();
            for &t in &times {
                let at = |a: &str| {
                    all.iter()
                        .find(|m| m.actor == a && (m.time - t).abs() < 1e-6)
                };
                let (Some(g), Some(r)) = (at(&h.giver.actor), at(&h.receiver.actor)) else {
                    return Err(format!(
                        "handoff of {}: both hands must hold the prop at {t:.2} s",
                        h.prop
                    ));
                };
                for m in [g, r] {
                    let e = miss.entry(m.actor.as_str()).or_default();
                    *e = e.max(m.miss);
                }
                span = span.max(
                    ((Vec3::from_array(g.socket) - Vec3::from_array(r.socket)).length() - expected)
                        .abs(),
                );
                let wg = luro_render::choreo::limb_joints(doc, &g.actor, g.limb, &[t])?[0][2];
                let wr = luro_render::choreo::limb_joints(doc, &r.actor, r.limb, &[t])?[0][2];
                wrist = wrist.max((wg - wr).length());
            }
            let (start, end) = (phase(p, "giver_holds")?, phase(p, "prop_end")?);
            let prop = |t: f32| choreo::frame(&track.actors, &h.prop, t).map(|f| f.position);
            let mut step = 0f32;
            let mut last = prop(start).ok_or("Missing prop track")?;
            let n = (((end - start) * 1000.).ceil() as usize).min(120_000);
            for k in 1..=n {
                let q = prop(start + (end - start) * k as f32 / n as f32)
                    .ok_or("Missing prop track")?;
                step = step.max((q - last).length() * n as f32 / ((end - start) * 1000.).max(1e-3));
                last = q;
            }
            let jump = |t: f32| -> Result<f32, String> {
                Ok((prop(t + 1e-3).ok_or("Missing prop track")?
                    - prop(t - 1e-3).ok_or("Missing prop track")?)
                .length())
            };
            out["prop"] = json!(h.prop);
            out["prop_entities"] = json!(doc.entities.iter().filter(|e| e.name == h.prop).count());
            out["hands"] = json!(miss
                .iter()
                .map(|(a, v)| json!({"actor":a,"max_miss_mm":mm(*v)}))
                .collect::<Vec<_>>());
            out["samples"] = json!(times.len());
            out["max_grip_span_error_mm"] = json!(mm(span));
            out["max_wrist_distance_mm"] = json!(mm(wrist));
            out["prop_max_step_mm_per_ms"] = json!(mm(step));
            out["take_jump_mm"] = json!(mm(jump(tm)?));
            out["release_jump_mm"] = json!(mm(jump(tr)?));
            out["meet"] = json!(prop(h.transfer).map(|v| v.to_array()));
            out["already_held"] = json!(held);
            if held {
                // The giver's drawn hand must be on the prop from frame zero to the take.
                let early = grid(0., tm);
                let all = luro_render::contact::measure(doc, &early)?;
                let mut worst = 0f32;
                for &t in &early {
                    let m = all
                        .iter()
                        .find(|m| m.actor == h.giver.actor && (m.time - t).abs() < 1e-6)
                        .ok_or_else(|| format!("handoff of {}: already_held needs the giver's hand on the prop at {t:.2} s", h.prop))?;
                    worst = worst.max(m.miss);
                }
                out["giver_hold_from_zero_max_miss_mm"] = json!(mm(worst));
            }
        }
        _ => {
            let hands: Vec<(String, Limb)> = match i {
                Interaction::Hug(h) => h.actors.iter().flat_map(|a| both(a)).collect(),
                Interaction::Push(x) => both(&x.pusher).to_vec(),
                Interaction::Hold(h) => h.hands.iter().map(|x| (x.actor.clone(), x.arm)).collect(),
                Interaction::Handoff(_) => vec![],
            };
            let times = grid(phase(p, "touch")?, phase(p, "release")?);
            let (list, drawn) = wrists(doc, track, &p.kind, &hands, &times)?;
            out["hands"] = json!(list);
            out["samples"] = json!(times.len());
            if let Interaction::Hold(_) = i {
                let gap = drawn[0]
                    .iter()
                    .zip(&drawn[1])
                    .map(|(a, b)| (*a - *b).length())
                    .fold(0f32, f32::max);
                out["max_wrist_gap_mm"] = json!(mm(gap));
            }
            if let Interaction::Push(x) = i {
                let at = |t: f32| choreo::frame(&track.actors, &x.recipient, t).map(|f| f.position);
                let (a, b) = (at(phase(p, "touch")?), at(phase(p, "recoil_end")?));
                if let (Some(a), Some(b)) = (a, b) {
                    out["recoil_m"] = json!(((b - a).length() * 1000.).round() / 1000.);
                }
            }
        }
    }
    Ok(out)
}

fn locomotion_report(
    l: &Locomotion,
    p: &PhaseReport,
    doc: &SceneDocument,
    track: &CinematicTrack,
) -> Result<Value, String> {
    let keys: Vec<_> = track
        .actors
        .iter()
        .find(|a| a.target == l.actor)
        .ok_or("Missing locomotion actor")?
        .keys
        .iter()
        .filter(|k| k.time >= l.start - 1e-4)
        .collect();
    let speeds: Vec<(f32, f32)> = keys
        .windows(2)
        .map(|w| {
            let d = Vec3::from_array(w[1].position) - Vec3::from_array(w[0].position);
            let dt = (w[1].time - w[0].time).max(1e-4);
            (w[0].time, Vec3::new(d.x, 0., d.z).length() / dt)
        })
        .collect();
    let top = speeds.iter().map(|s| s.1).fold(0f32, f32::max);
    let accel = speeds
        .windows(2)
        .map(|w| (w[1].1 - w[0].1).abs() / (w[1].0 - w[0].0).max(1e-4))
        .fold(0f32, f32::max);
    // Planted feet: consecutive full-weight leg keys with the same world target.
    let mut plants = 0;
    let mut plant_error = 0f32;
    if let Some(acting) = track.acting_for(&l.actor) {
        for limb in [Limb::LeftLeg, Limb::RightLeg] {
            let legs: Vec<_> = acting
                .reach
                .iter()
                .filter(|k| k.limb == limb && k.weight >= 1. && k.time >= l.start - 1e-4)
                .collect();
            let mut times = Vec::new();
            let mut targets = Vec::new();
            for w in legs
                .windows(2)
                .filter(|w| w[0].target == w[1].target && w[0].target.relative_to.is_none())
            {
                plants += 1;
                for k in 0..=2 {
                    times.push(w[0].time + (w[1].time - w[0].time) * k as f32 / 2.);
                    targets.push(Vec3::from_array(w[0].target.position));
                }
            }
            times.truncate(300);
            if !times.is_empty() {
                let drawn = luro_render::choreo::limb_joints(doc, &l.actor, limb, &times)?;
                for (j, t) in drawn.iter().zip(&targets) {
                    plant_error = plant_error.max((j[2] - *t).length());
                }
            }
        }
    }
    let mut seats = Vec::new();
    for (i, m) in l.moves.iter().enumerate() {
        if let Move::Sit(s) = m {
            let t0 = phase(p, &format!("{i:02}_sit"))?;
            let at = t0 + s.duration + s.hold * 0.5;
            let left = luro_render::choreo::limb_joints(doc, &l.actor, Limb::LeftLeg, &[t0, at])?;
            let right = luro_render::choreo::limb_joints(doc, &l.actor, Limb::RightLeg, &[at])?;
            let [hip, knee, ankle] = left[1];
            let hips = (hip.y + right[0][0].y) * 0.5;
            seats.push(json!({"seat":s.seat.position,"sampled_at":at,
                "hips_above_seat_mm":mm(hips - s.seat.position[1]),
                "knee_bend_deg":deg((knee - hip).angle_between(ankle - knee).to_degrees()),
                "foot_slide_mm":mm((ankle - left[0][2]).length())}));
        }
    }
    Ok(
        json!({"kind":"locomotion","actor":l.actor,"times":p.times,"root_keys":keys.len(),
        "top_speed_mps":((top * 100.).round() / 100.),"max_root_accel_mps2":((accel * 10.).round() / 10.),
        "planted_steps":plants,"max_plant_error_mm":mm(plant_error),"seats":seats,
        "plant_feet":l.plant_feet}),
    )
}

/// The read-only `meta.choreography` report, measured on the final drawn poses.
pub(crate) fn report(
    c: &Choreography,
    compiled: &Compiled,
    doc: &SceneDocument,
) -> Result<Value, String> {
    let track = doc.cinematic_track.as_ref().ok_or("Missing track")?;
    let mut phases = compiled.phases.iter();
    let mut locomotion = Vec::new();
    for l in &c.locomotion {
        let p = phases.next().ok_or("Missing locomotion phases")?;
        locomotion.push(locomotion_report(l, p, doc, track)?);
    }
    let mut interactions = Vec::new();
    for (k, i) in c.interactions.iter().enumerate() {
        let p = phases.next().ok_or("Missing interaction phases")?;
        interactions.push(interaction_report(i, p, doc, track, c.already_held.contains(&k))?);
    }
    Ok(
        json!({"interactions":interactions,"locomotion":locomotion,"windows":compiled.windows,
        "notes":compiled.notes,
        "playback":"compiled to ordinary actor keys and acting reach keys; nothing here runs at playback"}),
    )
}

/// JSON schema for the `choreography` input of `luro_direct_3d`.
pub(crate) fn schema() -> Value {
    let time = json!({"type":"number","minimum":0,"maximum":600});
    let v3 = json!({"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}});
    let v2 = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"},"description":"ground point [x, z]"});
    let arm = json!({"enum":["left_arm","right_arm"]});
    let num = |lo: f64, hi: f64, d: &str| json!({"type":"number","minimum":lo,"maximum":hi,"description":d});
    let phases = json!({"type":"object","additionalProperties":false,
        "description":"Seconds around the touch: anticipation before the approach, approach to the touch, sustain held, release back to the animation",
        "properties":{"anticipation":num(0.05,2.,""),"approach":num(0.1,3.,""),"sustain":num(0.05,30.,""),"release":num(0.1,3.,"")}});
    let participant = json!({"type":"object","additionalProperties":false,"required":["actor"],"properties":{
        "actor":{"type":"string"},"arm":arm.clone(),"pole":v3.clone(),
        "grip":num(-0.3,0.3,"grip point along the prop +X from its origin; giver default -0.05, receiver 0.05, at least 0.06 m apart"),
        "carry":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"prop origin while this actor carries it, in the actor's yaw frame"},
        "palm":v3.clone(),"fingers":v3.clone()}});
    let hand = json!({"type":"object","additionalProperties":false,"required":["actor","arm"],"properties":{"actor":{"type":"string"},"arm":arm,"pole":v3.clone()}});
    json!({"type":"object","additionalProperties":false,
        "description":"Optional reusable choreography compiled once into ordinary editable tracks (actor root keys, prop actor keys, acting reach keys with poles and prop contacts); playback runs no choreography code. Needs the complete camera track. Locomotion compiles first, then interactions see the moved actors. Every limb window must be free of authored reach keys and root keys are only inserted where none exist; conflicts, impossible staging and arms that cannot reach on the drawn pose are refused and nothing is saved. meta.choreography reports phase times, limb windows and measured drawn errors.",
        "properties":{
        "interactions":{"type":"array","maxItems":32,"items":{"oneOf":[
            {"type":"object","additionalProperties":false,"required":["kind","actors","touch"],"properties":{
                "kind":{"const":"hug"},"actors":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"string"},"description":"first: arms over the partner's shoulders; second: around the waist. Stage 0.25 to 0.75 m apart, facing within 50 degrees"},
                "touch":time.clone(),"phases":phases.clone(),"grip":num(0.,1.,"finger curl, default 0.4")}},
            {"type":"object","additionalProperties":false,"required":["kind","pusher","recipient","touch"],"properties":{
                "kind":{"const":"push"},"pusher":{"type":"string"},"recipient":{"type":"string"},"touch":time.clone(),"phases":phases.clone(),
                "recoil":{"type":"object","additionalProperties":false,"properties":{"distance":num(0.05,1.5,"metres away from the pusher, default 0.35"),"duration":num(0.1,3.,"default 0.6"),"recover":num(0.2,5.,"seconds back onto the authored path; required when the recipient has later root keys")}}}},
            {"type":"object","additionalProperties":false,"required":["kind","hands","touch"],"properties":{
                "kind":{"const":"hold"},"hands":{"type":"array","minItems":2,"maxItems":2,"items":hand},"touch":time.clone(),"phases":phases.clone(),"grip":num(0.,1.,"default 0.6")}},
            {"type":"object","additionalProperties":false,"required":["kind","prop","giver","receiver","start","transfer"],"properties":{
                "kind":{"const":"handoff"},"prop":{"type":"string","description":"existing scene entity, not attached to a bone and not in actors; origin at the grip line, +X from giver to receiver while both hold it"},
                "giver":participant.clone(),"receiver":participant,"start":time.clone(),"transfer":time.clone(),"phases":phases,
                "meet":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"},"description":"world prop origin while both hold it; default midway at shoulder height minus 0.2 m"},
                "radius":num(0.004,0.05,"grip cylinder radius of the prop edge, default 0.005"),"fps":num(5.,60.,"prop and hand keys per second, default 20"),
                "already_held":{"type":"boolean","description":"default false. true: the giver already holds the prop when the shot starts; its hand grips it fully from 0 s (no blend-in, prop keyed in its carry from 0 s) until the release, its arm is claimed from 0 s and start may be 0. meta reports giver_hold_from_zero_max_miss_mm"}}}]}},
        "locomotion":{"type":"array","maxItems":32,"items":{"type":"object","additionalProperties":false,"required":["actor","start","moves"],"properties":{
            "actor":{"type":"string","description":"directed actor with no root keys after start"},"start":time,
            "rate":num(2.,30.,"root keys per second, default 20"),"plant_feet":{"type":"boolean","description":"also run footing_auto on this actor for the clip-driven run and brake"},
            "clips":{"type":"object","additionalProperties":false,"properties":{"idle":{"type":"string"},"walk":{"type":"string"},"run":{"type":"string"}}},
            "moves":{"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":[
                {"type":"object","additionalProperties":false,"required":["kind","to"],"properties":{"kind":{"const":"run"},"to":v2.clone(),"speed":num(1.,9.,"m/s, default 3.5"),"accel":num(0.2,4.,"seconds to full speed, default 0.8")}},
                {"type":"object","additionalProperties":false,"required":["kind","distance"],"properties":{"kind":{"const":"brake"},"distance":num(0.1,20.,"metres to rest; deceleration up to 7 m/s^2")}},
                {"type":"object","additionalProperties":false,"required":["kind","to"],"properties":{"kind":{"const":"backpedal"},"to":v2,"speed":num(0.3,2.5,"default 0.8")}},
                {"type":"object","additionalProperties":false,"required":["kind","seat"],"properties":{"kind":{"const":"sit"},
                    "seat":{"type":"object","additionalProperties":false,"required":["position"],"properties":{"position":v3,"yaw":{"type":"number","description":"seated facing, degrees"}}},
                    "duration":num(0.6,4.,"default 1.4"),"hold":num(0.,60.,"default 1")}},
                {"type":"object","additionalProperties":false,"required":["kind"],"properties":{"kind":{"const":"stand"},"duration":num(0.6,4.,"default 1.4"),"hold":num(0.,60.,"default 0")}},
                {"type":"object","additionalProperties":false,"required":["kind","duration"],"properties":{"kind":{"const":"wait"},"duration":num(0.,60.,"")}}]}}}}}}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::asset_studio as lib;
    use std::path::PathBuf;

    struct Run {
        root: PathBuf,
        scene: PathBuf,
        direction: Value,
        meta: Value,
        frames: usize,
    }

    fn run(text: &str) -> Run {
        let server = crate::assets::tests::server();
        let (root, _) = crate::assets::tests::example_project();
        let example: Value = serde_json::from_str(text).unwrap();
        for (file, manifest) in example["manifests"].as_object().unwrap() {
            std::fs::write(root.join(lib::LIBRARY_DIR).join(file), manifest.to_string()).unwrap();
        }
        let scene = root.join("scenes/camp.lscene");
        let (mut direction, mut out) = (Value::Null, Value::Null);
        for step in example["requests"].as_array().unwrap() {
            let mut args = step["arguments"].clone();
            if step["tool"] == "luro_library_3d" {
                args["project_dir"] = json!(root);
                server.assets_3d(&args).unwrap();
            } else {
                assert_eq!(step["tool"], "luro_direct_3d");
                args["scene_path"] = json!(scene);
                out = server.direct(&args).unwrap();
                direction = args;
            }
        }
        let content = out["content"].as_array().unwrap();
        Run {
            meta: serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap(),
            frames: content.iter().filter(|c| c["type"] == "image").count(),
            root,
            scene,
            direction,
        }
    }

    fn num(v: &Value) -> f64 {
        v.as_f64().unwrap_or(f64::NAN)
    }

    fn refused(r: &Run, cases: Vec<(&str, Value)>) {
        let server = crate::assets::tests::server();
        let before = std::fs::read(&r.scene).unwrap();
        for (what, args) in cases {
            assert!(server.direct(&args).is_err(), "{what} must be refused");
            assert_eq!(
                std::fs::read(&r.scene).unwrap(),
                before,
                "{what} wrote the scene"
            );
        }
    }

    fn with(base: &Value, pointer: &str, value: Value) -> Value {
        let mut v = base.clone();
        *v.pointer_mut(pointer)
            .unwrap_or_else(|| panic!("{pointer}")) = value;
        v
    }

    #[test]
    fn photo_handoff_recipe_passes_one_prop_between_two_drawn_hands() {
        let r = run(include_str!("../studio/photo-handoff.json"));
        assert_eq!(r.frames, 5);
        assert_eq!(r.meta["saved"], true);
        let c = &r.meta["choreography"]["interactions"][0];
        assert_eq!(c["kind"], "handoff", "{c}");
        assert_eq!(c["prop_entities"], 1);
        for h in c["hands"].as_array().unwrap() {
            assert!(num(&h["max_miss_mm"]) < 10., "{h}");
        }
        assert!(num(&c["max_grip_span_error_mm"]) < 15., "{c}");
        assert!(
            num(&c["take_jump_mm"]) < 3. && num(&c["release_jump_mm"]) < 3.,
            "{c}"
        );
        assert!(num(&c["prop_max_step_mm_per_ms"]) < 3., "{c}");
        assert!(num(&c["max_wrist_distance_mm"]) < 300., "{c}");
        // Save and reload: ordinary tracks, one prop track, same drawn grips.
        let saved = SceneDocument::load_from_file(&r.scene).unwrap();
        let track = saved.cinematic_track.as_ref().unwrap();
        assert_eq!(
            track
                .actors
                .iter()
                .filter(|a| a.target == "Photo.card")
                .count(),
            1
        );
        luro_render::movie::validate(&saved).unwrap();
        let at = luro_render::contact::measure(&saved, &[3.]).unwrap();
        assert_eq!(at.len(), 2, "both hands on the reloaded prop");
        assert!(at.iter().all(|m| m.miss < 0.01));
        let d = &r.direction;
        let mut conflict = d.clone();
        conflict["acting"] = json!([{"target":"Mara","reach":[{"time":2,"limb":"right_arm","target":{"position":[0,1,0.3]}}]}]);
        let mut doubled = d.clone();
        doubled["actors"]
            .as_array_mut()
            .unwrap()
            .push(json!({"target":"Photo.card","keys":[{"time":0,"position":[0,1,0.4]}]}));
        let mut unknown = d.clone();
        unknown["choreography"]["interactions"][0]["spin"] = json!(1);
        let mut preview = d.clone();
        preview["preview"] = json!(true);
        preview["choreography"]["interactions"][0]["transfer"] = json!(3.2);
        refused(
            &r,
            vec![
                ("arm already directed", conflict),
                ("prop animated twice", doubled),
                ("unknown field", unknown),
                (
                    "missing prop",
                    with(d, "/choreography/interactions/0/prop", json!("Ghost")),
                ),
                (
                    "too far apart",
                    with(d, "/actors/1/keys/0/position/2", json!(2.4)),
                ),
                (
                    "out of reach",
                    with(d, "/actors/1/keys/0/position/2", json!(1.5)),
                ),
                (
                    "overlapping grips",
                    with(d, "/choreography/interactions/0/giver/grip", json!(0.03)),
                ),
            ],
        );
        let server = crate::assets::tests::server();
        let before = std::fs::read(&r.scene).unwrap();
        assert!(server.direct(&preview).is_ok());
        assert_eq!(
            std::fs::read(&r.scene).unwrap(),
            before,
            "preview never writes"
        );
        std::fs::remove_dir_all(&r.root).ok();
    }

    #[test]
    fn photo_handoff_already_held_grips_the_card_from_frame_zero() {
        let r = run(include_str!("../studio/photo-handoff.json"));
        let c = &r.meta["choreography"]["interactions"][0];
        assert_eq!(c["already_held"], true, "{c}");
        assert_eq!(num(&c["times"]["giver_holds"]), 0., "{c}");
        assert!(num(&c["giver_hold_from_zero_max_miss_mm"]) < 10., "{c}");
        let saved = SceneDocument::load_from_file(&r.scene).unwrap();
        assert_eq!(saved.entities.iter().filter(|e| e.name.starts_with("Photo")).count(), 1);
        let hand = |t: f32| luro_render::contact::measure(&saved, &[t]).unwrap();
        for (t, who) in [(0., "Mara"), (0.1, "Mara"), (0.5, "Mara"), (4.1, "Elias"), (5.5, "Elias")] {
            let at = hand(t);
            assert_eq!(at.len(), 1, "one hand on the card at {t}");
            assert_eq!(at[0].actor, who, "at {t}");
            assert!(at[0].miss < 0.01, "{who} misses by {} at {t}", at[0].miss);
        }
        let d = &r.direction;
        let mut hug = d.clone();
        hug["choreography"]["interactions"] = json!([{"kind":"hug","actors":["Mara","Elias"],"touch":1.5,"already_held":true}]);
        let mut early = d.clone();
        early["acting"] = json!([{"target":"Mara","reach":[{"time":0.1,"limb":"right_arm","target":{"position":[0,1,0.3]}}]}]);
        refused(
            &r,
            vec![
                (
                    "non-boolean already_held",
                    with(d, "/choreography/interactions/0/already_held", json!("yes")),
                ),
                ("already_held on a hug", hug),
                ("arm directed inside the held window", early),
            ],
        );
        std::fs::remove_dir_all(&r.root).ok();
    }

    #[test]
    fn hug_push_and_hold_reach_the_partner_on_the_drawn_pose() {
        let base = run(include_str!("../studio/photo-handoff.json"));
        let mut d = base.direction.clone();
        d["actors"][1]["keys"] = json!([{"time":0,"position":[0,0.85,0.3],"yaw":180,"clip":"Idle"},
            {"time":3.5,"position":[0,0.85,0.5],"yaw":180,"clip":"Idle"}]);
        d["times"] = json!([1.5, 4.6]);
        d["cameras"][1]["time"] = json!(10);
        d["choreography"] = json!({"interactions":[
            {"kind":"hug","actors":["Mara","Elias"],"touch":1.5},
            {"kind":"push","pusher":"Mara","recipient":"Elias","touch":4.5,"recoil":{"distance":0.35,"duration":0.6,"recover":1.0}},
            {"kind":"hold","hands":[{"actor":"Mara","arm":"left_arm"},{"actor":"Elias","arm":"right_arm"}],"touch":7.0}]});
        let server = crate::assets::tests::server();
        let out = server.direct(&d).unwrap();
        let meta: Value =
            serde_json::from_str(out["content"][0]["text"].as_str().unwrap()).unwrap();
        let list = meta["choreography"]["interactions"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(list.len(), 3, "{meta}");
        for c in &list {
            for h in c["hands"].as_array().unwrap() {
                assert!(num(&h["max_wrist_miss_mm"]) < 20., "{c}");
            }
        }
        assert_eq!(
            list[0]["hands"].as_array().unwrap().len(),
            4,
            "four arms embrace"
        );
        assert!(
            (num(&list[1]["recoil_m"]) - 0.35).abs() < 0.01,
            "{}",
            list[1]
        );
        assert!(num(&list[2]["max_wrist_gap_mm"]) < 120., "{}", list[2]);
        let saved = SceneDocument::load_from_file(&base.scene).unwrap();
        luro_render::movie::validate(&saved).unwrap();
        let elias = saved
            .cinematic_track
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.target == "Elias")
            .unwrap();
        assert_eq!(elias.keys[0].position, [0., 0.85, 0.3], "authored key kept");
        assert_eq!(elias.keys[1].position, [0., 0.85, 0.5], "authored key kept");
        assert_eq!(elias.keys.len(), 5, "recoil inserts three keys");
        // Unreachable staging is refused on the drawn pose or by the compiler, unsaved.
        let before = std::fs::read(&base.scene).unwrap();
        let mut far = d.clone();
        far["actors"][1]["keys"][0]["position"] = json!([0, 0.85, 0.74]);
        let e = server.direct(&far).unwrap_err();
        assert!(e.contains("Unreachable") || e.contains("apart"), "{e}");
        assert_eq!(std::fs::read(&base.scene).unwrap(), before);
        std::fs::remove_dir_all(&base.root).ok();
    }

    #[test]
    fn chair_recipe_runs_brakes_backpedals_sits_and_stands() {
        let r = run(include_str!("../studio/chair-sit.json"));
        assert_eq!(r.frames, 5);
        let l = &r.meta["choreography"]["locomotion"][0];
        assert!((num(&l["top_speed_mps"]) - 3.5).abs() < 0.05, "{l}");
        assert!(num(&l["max_root_accel_mps2"]) < 9., "{l}");
        assert!(num(&l["planted_steps"]) >= 4., "{l}");
        assert!(num(&l["max_plant_error_mm"]) < 10., "{l}");
        let seat = &l["seats"][0];
        assert!(
            (num(&seat["hips_above_seat_mm"]) - 80.).abs() < 30.,
            "{seat}"
        );
        assert!(num(&seat["knee_bend_deg"]) > 45., "{seat}");
        assert!(num(&seat["foot_slide_mm"]) < 10., "{seat}");
        let saved = SceneDocument::load_from_file(&r.scene).unwrap();
        luro_render::movie::validate(&saved).unwrap();
        let mara = saved
            .cinematic_track
            .as_ref()
            .unwrap()
            .actors
            .iter()
            .find(|a| a.target == "Mara")
            .unwrap();
        assert!(mara.keys.iter().any(|k| k.clip == "Run") && mara.keys.len() > 40);
        let d = &r.direction;
        let mut later = d.clone();
        later["actors"][0]["keys"]
            .as_array_mut()
            .unwrap()
            .push(json!({"time":3,"position":[0,0.85,1],"clip":"Idle"}));
        refused(
            &r,
            vec![
                (
                    "seat away from the stand point",
                    with(
                        d,
                        "/choreography/locomotion/0/moves/3/seat/position/2",
                        json!(5.0),
                    ),
                ),
                (
                    "run without brake",
                    with(
                        d,
                        "/choreography/locomotion/0/moves",
                        json!([{"kind":"run","to":[0,6]}]),
                    ),
                ),
                ("authored keys after start", later),
                ("missing clip", {
                    let mut v = d.clone();
                    v["choreography"]["locomotion"][0]["clips"] = json!({"run":"Sprint"});
                    v
                }),
            ],
        );
        std::fs::remove_dir_all(&r.root).ok();
    }
}
