//! Opt-in, reversible correction of verified `wrong_side_self_reach` findings (Cinema 29).
//!
//! [`plan`] never mutates anything. It reruns the pure [`crate::motion_audit`] and, for each
//! sustained finding, proposes mirroring the local X of the arm reach keys anchored to the
//! actor itself that sit on the wrong side of the spine plane and influence the crossed
//! interval (a sign error: actors face +Z, their left is +X). [`apply`] writes such edits
//! only after checking every key still holds the expected `before` value, and [`inverse`]
//! returns the exact edits that undo them.

use crate::acting::{ActingTrack, Anchor, Limb, ReachKey};
use crate::direction::ActorTrack;
use crate::motion_audit::{self, SIDE_MARGIN};
use serde::{Deserialize, Serialize};

/// Edits accepted by one [`apply`] call.
pub const MAX_EDITS: usize = 256;

/// Which anchor of a reach key an edit changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Target,
    Pole,
}

/// One exact change of one reach key anchor, identified by actor, index and time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEdit {
    pub target: String,
    pub limb: Limb,
    /// Index in the actor's `acting.reach` list.
    pub index: usize,
    pub time: f32,
    pub field: Field,
    pub before: [f32; 3],
    pub after: [f32; 3],
}

/// A finding the plan corrects, with the times of the edited keys.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Corrected {
    pub target: String,
    pub limb: Limb,
    pub start: f32,
    pub end: f32,
    pub key_times: Vec<f32>,
}

/// A finding the plan leaves alone, with the reasons.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rejected {
    pub target: String,
    pub limb: Limb,
    pub start: f32,
    pub end: f32,
    pub reasons: Vec<String>,
}

/// Proposed edits; empty when nothing is verified and safe to change.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FixPlan {
    pub edits: Vec<KeyEdit>,
    pub corrected: Vec<Corrected>,
    pub rejected: Vec<Rejected>,
}

fn mirror(p: [f32; 3]) -> [f32; 3] {
    [-p[0], p[1], p[2]]
}

fn wrong_side(limb: Limb, p: [f32; 3]) -> bool {
    let cross = if limb.is_left() { -p[0] } else { p[0] };
    cross > SIDE_MARGIN
}

/// Why a key must not be mirrored automatically, if anything.
fn blocker(k: &ReachKey, me: &str) -> Option<String> {
    if k.grasp.is_some() {
        return Some("holds a grasp (special grip, pen or contact)".into());
    }
    if k.plant {
        return Some("is a plant resolved in the world".into());
    }
    match &k.pole {
        Some(p) if p.relative_to.as_deref() != Some(me) => Some(format!(
            "has a pole anchored to {}",
            p.relative_to.as_deref().unwrap_or("the world")
        )),
        _ => None,
    }
}

fn anchor(k: &ReachKey, field: Field) -> Option<&Anchor> {
    match field {
        Field::Target => Some(&k.target),
        Field::Pole => k.pole.as_ref(),
    }
}

fn same_slot(a: &KeyEdit, b: &KeyEdit) -> bool {
    a.target == b.target && a.index == b.index && a.field == b.field
}

/// Plans corrections over `[0, end]`; `only` limits them to the listed actor arms. Pure:
/// nothing is mutated. A finding is corrected only when every wrong-side self-relative key
/// that drives its interval can be mirrored and the mirrored track no longer has it.
pub fn plan(
    actors: &[ActorTrack],
    acting: &[ActingTrack],
    end: f32,
    only: &[(String, Limb)],
) -> FixPlan {
    let mut out = FixPlan::default();
    for f in motion_audit::audit(actors, acting, end) {
        if !only.is_empty() && !only.iter().any(|(t, l)| *t == f.target && *l == f.limb) {
            continue;
        }
        let Some(track) = acting.iter().find(|t| t.target == f.target) else {
            continue;
        };
        let me = track.target.as_str();
        let mut keys: Vec<usize> = (0..track.reach.len())
            .filter(|&i| track.reach[i].limb == f.limb)
            .collect();
        keys.sort_by(|&a, &b| track.reach[a].time.total_cmp(&track.reach[b].time));
        let (mut reasons, mut edits, mut times) = (Vec::new(), Vec::new(), Vec::new());
        for (j, &i) in keys.iter().enumerate() {
            let k = &track.reach[i];
            let lo = if j == 0 {
                f32::NEG_INFINITY
            } else {
                track.reach[keys[j - 1]].time
            };
            let hi = keys
                .get(j + 1)
                .map_or(f32::INFINITY, |&n| track.reach[n].time);
            // Only keys whose interpolation spans overlap the crossed interval drive it.
            if hi < f.start || lo > f.end {
                continue;
            }
            if k.target.relative_to.as_deref() != Some(me) || !wrong_side(f.limb, k.target.position)
            {
                continue;
            }
            if lo == k.time || hi == k.time {
                reasons.push(format!("two keys at {:.2} s are ambiguous", k.time));
                continue;
            }
            if let Some(why) = blocker(k, me) {
                reasons.push(format!("key at {:.2} s {why}", k.time));
                continue;
            }
            edits.push(KeyEdit {
                target: me.to_owned(),
                limb: f.limb,
                index: i,
                time: k.time,
                field: Field::Target,
                before: k.target.position,
                after: mirror(k.target.position),
            });
            if let Some(p) = &k.pole {
                edits.push(KeyEdit {
                    field: Field::Pole,
                    before: p.position,
                    after: mirror(p.position),
                    ..edits[edits.len() - 1].clone()
                });
            }
            times.push(k.time);
        }
        if reasons.is_empty() && edits.is_empty() {
            reasons
                .push("no wrong-side key anchored to the actor itself drives this interval".into());
        }
        if reasons.is_empty() {
            let mut trial = acting.to_vec();
            let clears = apply(&mut trial, &edits).is_ok()
                && !motion_audit::audit(actors, &trial, end)
                    .iter()
                    .any(|g| g.target == f.target && g.limb == f.limb);
            if !clears {
                reasons.push("mirroring the keys does not clear the finding".into());
            }
        }
        if !reasons.is_empty() {
            out.rejected.push(Rejected {
                target: f.target,
                limb: f.limb,
                start: f.start,
                end: f.end,
                reasons,
            });
            continue;
        }
        for e in edits {
            if !out.edits.iter().any(|o| same_slot(o, &e)) {
                out.edits.push(e);
            }
        }
        out.corrected.push(Corrected {
            target: f.target,
            limb: f.limb,
            start: f.start,
            end: f.end,
            key_times: times,
        });
    }
    out
}

fn check(acting: &[ActingTrack], e: &KeyEdit) -> Result<(), String> {
    let at = format!(
        "{} {:?} reach key {} at {} s",
        e.target, e.limb, e.index, e.time
    );
    if !(e.time.is_finite() && e.before.iter().chain(&e.after).all(|v| v.is_finite())) {
        return Err(format!("{at}: values must be finite"));
    }
    if e.after != mirror(e.before) {
        return Err(format!(
            "{at}: only mirroring local X (after = [-x, y, z] of before) is accepted"
        ));
    }
    let track = acting
        .iter()
        .find(|t| t.target == e.target)
        .ok_or(format!("{at}: unknown acting target"))?;
    let k = track
        .reach
        .get(e.index)
        .ok_or(format!("{at}: no such reach key"))?;
    if k.limb != e.limb || k.time != e.time {
        return Err(format!("{at}: stale, the key at that index has changed"));
    }
    if let Some(why) = blocker(k, &e.target) {
        return Err(format!("{at}: refused, the key {why}"));
    }
    let a = anchor(k, e.field).ok_or(format!("{at}: stale, the key has no pole"))?;
    if a.relative_to.as_deref() != Some(e.target.as_str()) {
        return Err(format!(
            "{at}: refused, the {:?} is not anchored to the actor itself",
            e.field
        ));
    }
    if a.position != e.before {
        return Err(format!(
            "{at}: stale, it holds {:?}, expected {:?}",
            a.position, e.before
        ));
    }
    Ok(())
}

/// Applies `edits` all or nothing after checking each key still holds `before`, is anchored
/// to its own actor and is no grasp or plant. Conflicting or unknown edits change nothing.
pub fn apply(acting: &mut [ActingTrack], edits: &[KeyEdit]) -> Result<(), String> {
    if edits.len() > MAX_EDITS {
        return Err(format!("at most {MAX_EDITS} edits per apply"));
    }
    for (i, e) in edits.iter().enumerate() {
        if edits[..i].iter().any(|o| same_slot(o, e)) {
            return Err(format!(
                "conflicting edits for {} reach key {} {:?}",
                e.target, e.index, e.field
            ));
        }
    }
    for e in edits {
        check(acting, e)?;
    }
    for e in edits {
        let key = acting
            .iter_mut()
            .find(|t| t.target == e.target)
            .and_then(|t| t.reach.get_mut(e.index));
        if let Some(k) = key {
            match e.field {
                Field::Target => k.target.position = e.after,
                Field::Pole => {
                    if let Some(p) = &mut k.pole {
                        p.position = e.after;
                    }
                }
            }
        }
    }
    Ok(())
}

/// The exact edits that undo `edits` (before and after swapped, in reverse order).
pub fn inverse(edits: &[KeyEdit]) -> Vec<KeyEdit> {
    edits
        .iter()
        .rev()
        .map(|e| KeyEdit {
            before: e.after,
            after: e.before,
            ..e.clone()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{Anchor, GazeKey, Grasp, ReachKey};
    use crate::direction::ActorKey;
    use crate::motion_audit;

    fn key(time: f32, z: f32, yaw: f32) -> ActorKey {
        ActorKey {
            time,
            position: [0., 0.85, z],
            yaw,
            clip: String::new(),
            speed: 1.,
            ease: false,
        }
    }

    /// MaraA stands until 10.6, walks to z 1.5 by 12.1 and turns 90 degrees 12.3-13.2.
    fn walker() -> ActorTrack {
        ActorTrack {
            target: "MaraA".into(),
            keys: vec![
                key(0., 0., 0.),
                key(10.6, 0., 0.),
                key(12.1, 1.5, 0.),
                key(12.3, 1.5, 0.),
                key(13.2, 1.5, 90.),
                key(14., 1.5, 90.),
            ],
        }
    }

    fn rk(time: f32, limb: Limb, p: [f32; 3], rel: Option<&str>, weight: f32) -> ReachKey {
        ReachKey {
            time,
            limb,
            target: Anchor {
                position: p,
                relative_to: rel.map(str::to_owned),
            },
            weight,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: None,
        }
    }

    /// The regression: a world stop at 7.5, then self-relative right-arm keys at +X (the
    /// actor's left) at full weight while she walks and turns. A left-arm world key and a
    /// gaze key are unrelated data that must survive untouched.
    fn regression() -> ActingTrack {
        ActingTrack {
            target: "MaraA".into(),
            reach: vec![
                rk(7.5, Limb::RightArm, [-0.25, 1.0, 0.35], None, 1.),
                rk(2., Limb::LeftArm, [0.3, 1.0, 0.4], None, 0.5),
                rk(7.85, Limb::RightArm, [0.2, -0.13, 0.], Some("MaraA"), 1.),
                rk(12.3, Limb::RightArm, [0.2, -0.13, 0.], Some("MaraA"), 1.),
            ],
            gaze: vec![GazeKey {
                time: 1.,
                target: Anchor {
                    position: [0., 1.6, 3.],
                    relative_to: None,
                },
                weight: 1.,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn reach_fix_plans_mirror_and_roundtrips_exactly() {
        let original = vec![regression()];
        assert_eq!(motion_audit::audit(&[walker()], &original, 14.).len(), 1);
        let p = plan(&[walker()], &original, 14., &[]);
        assert_eq!(p.corrected.len(), 1, "{p:#?}");
        assert!(p.rejected.is_empty(), "{p:#?}");
        assert_eq!(p.corrected[0].key_times, vec![7.85, 12.3]);
        assert_eq!(p.edits.len(), 2, "{p:#?}");
        for (e, index) in p.edits.iter().zip([2, 3]) {
            assert_eq!(
                (e.target.as_str(), e.limb, e.index, e.field),
                ("MaraA", Limb::RightArm, index, Field::Target)
            );
            assert_eq!(e.before, [0.2, -0.13, 0.]);
            assert_eq!(e.after, [-0.2, -0.13, 0.]);
        }
        // Planning never mutates.
        assert_eq!(original, vec![regression()]);

        let mut fixed = original.clone();
        apply(&mut fixed, &p.edits).unwrap();
        assert!(motion_audit::audit(&[walker()], &fixed, 14.).is_empty());
        // Only the two edited anchors changed.
        assert_eq!(fixed[0].reach[0], original[0].reach[0]);
        assert_eq!(fixed[0].reach[1], original[0].reach[1]);
        assert_eq!(fixed[0].gaze, original[0].gaze);
        assert_eq!(fixed[0].reach[2].weight, 1.);
        assert_eq!(
            fixed[0].reach[2].target.relative_to.as_deref(),
            Some("MaraA")
        );

        // A second apply of the same edits is stale and changes nothing.
        let snapshot = fixed.clone();
        assert!(apply(&mut fixed, &p.edits).unwrap_err().contains("stale"));
        assert_eq!(fixed, snapshot);

        let undo = inverse(&p.edits);
        assert_eq!(undo.len(), 2);
        apply(&mut fixed, &undo).unwrap();
        assert_eq!(fixed, original, "undo restores every key exactly");
        // Nothing left to plan after a fix.
        assert!(plan(&[walker()], &snapshot, 14., &[]).edits.is_empty());
    }

    #[test]
    fn reach_fix_leaves_grips_plants_and_foreign_poles_alone() {
        let variants: [(&str, fn(&mut ReachKey)); 3] = [
            ("grip", |k| k.grasp = Some(Grasp::default())),
            ("plant", |k| k.plant = true),
            ("pole", |k| {
                k.pole = Some(Anchor {
                    position: [0.5, 1., -0.3],
                    relative_to: Some("Lantern".into()),
                })
            }),
        ];
        for (why, edit) in variants {
            let mut t = regression();
            edit(&mut t.reach[2]);
            let p = plan(&[walker()], &[t], 14., &[]);
            assert!(p.edits.is_empty(), "{why}: {p:#?}");
            assert!(p.corrected.is_empty(), "{why}");
            assert_eq!(p.rejected.len(), 1, "{why}: {p:#?}");
            assert!(
                p.rejected[0].reasons.iter().any(|r| r.contains("7.85")),
                "{why}: {p:#?}"
            );
        }
        // A self-relative pole moves with the target, mirrored too.
        let mut t = regression();
        t.reach[2].pole = Some(Anchor {
            position: [0.4, 0., -0.3],
            relative_to: Some("MaraA".into()),
        });
        let p = plan(&[walker()], &[t.clone()], 14., &[]);
        assert_eq!(p.edits.len(), 3, "{p:#?}");
        let pole = p.edits.iter().find(|e| e.field == Field::Pole).unwrap();
        assert_eq!(
            (pole.index, pole.before, pole.after),
            (2, [0.4, 0., -0.3], [-0.4, 0., -0.3])
        );
        let mut fixed = vec![t.clone()];
        apply(&mut fixed, &p.edits).unwrap();
        apply(&mut fixed, &inverse(&p.edits)).unwrap();
        assert_eq!(fixed, vec![t]);
    }

    #[test]
    fn reach_fix_ignores_unflagged_motion_and_respects_selection() {
        let still = ActorTrack {
            target: "MaraA".into(),
            keys: vec![key(0., 0., 0.)],
        };
        assert_eq!(
            plan(&[still], &[regression()], 14., &[]),
            FixPlan::default()
        );
        // Props and world targets: the same keys anchored to another entity are never edited.
        let mut prop = regression();
        for k in &mut prop.reach[2..] {
            k.target.relative_to = Some("Lantern".into());
        }
        assert_eq!(plan(&[walker()], &[prop], 14., &[]), FixPlan::default());
        let brief = ActingTrack {
            target: "MaraA".into(),
            reach: vec![
                rk(10.9, Limb::RightArm, [-0.2, 0.1, 0.2], Some("MaraA"), 1.),
                rk(11.0, Limb::RightArm, [0.2, 0.1, 0.2], Some("MaraA"), 1.),
                rk(11.4, Limb::RightArm, [0.2, 0.1, 0.2], Some("MaraA"), 1.),
                rk(11.5, Limb::RightArm, [-0.2, 0.1, 0.2], Some("MaraA"), 1.),
            ],
            ..Default::default()
        };
        assert_eq!(plan(&[walker()], &[brief], 14., &[]), FixPlan::default());
        let left_only = [("MaraA".to_string(), Limb::LeftArm)];
        assert!(plan(&[walker()], &[regression()], 14., &left_only)
            .edits
            .is_empty());
        let right = [("MaraA".to_string(), Limb::RightArm)];
        assert_eq!(
            plan(&[walker()], &[regression()], 14., &right).edits.len(),
            2
        );
    }

    #[test]
    fn reach_fix_apply_rejects_conflicting_unknown_and_non_mirror_edits() {
        let p = plan(&[walker()], &[regression()], 14., &[]);
        let base = vec![regression()];
        let reject = |edits: Vec<KeyEdit>| {
            let mut t = base.clone();
            let err = apply(&mut t, &edits).unwrap_err();
            assert_eq!(t, base, "rejected edits must not write: {err}");
            err
        };
        let mut dup = p.edits.clone();
        dup.push(p.edits[0].clone());
        assert!(reject(dup).contains("conflict"));
        let mut unknown = p.edits.clone();
        unknown[0].target = "Ghost".into();
        reject(unknown);
        let mut moved = p.edits.clone();
        moved[1].time = 12.0;
        reject(moved);
        let mut wrong_limb = p.edits.clone();
        wrong_limb[0].limb = Limb::LeftArm;
        reject(wrong_limb);
        let mut out_of_range = p.edits.clone();
        out_of_range[0].index = 99;
        reject(out_of_range);
        let mut not_mirror = p.edits.clone();
        not_mirror[0].after = [-0.2, 0.5, 0.];
        reject(not_mirror);
        let mut world = p.edits.clone();
        world[0].index = 0;
        world[0].time = 7.5;
        world[0].before = [-0.25, 1.0, 0.35];
        world[0].after = [0.25, 1.0, 0.35];
        assert!(reject(world).contains("anchored"));
        let mut nan = p.edits.clone();
        nan[0].after = [f32::NAN, -0.13, 0.];
        reject(nan);
    }
}
