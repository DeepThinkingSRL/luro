//! Optional ink left on the paper by a pen grip ([`crate::pen::PenGrip::ink`]).
//!
//! Ink is not keyed by hand. It is deposited wherever the drawn pen tip really touches the
//! paper plane while both neighbouring pen keys of the same arm carry the same `ink`. The
//! renderer samples the final drawn tip at a fixed rate between the first and the last inked
//! key ([`sample_times`]); this module turns those samples into strokes that break whenever
//! the tip lifts ([`deposit`]), cuts them at a timeline time ([`visible`]) and builds a flat,
//! bounded ribbon just above the paper ([`ribbon`]). Everything here is pure and depends only
//! on timeline time, so seeking, editor playback, previews and exports draw identical ink.
//! Pen keys without `ink` behave exactly as before.
use crate::acting::{ActingTrack, Limb, ReachKey};
use serde::{Deserialize, Serialize};

/// Default ribbon width in metres (a fine ballpoint line).
pub const INK_WIDTH: f32 = 0.0009;
/// Default largest tip distance from the paper plane that still deposits ink, in metres.
pub const INK_CONTACT: f32 = 0.0015;
/// Default ink colour (dark blue, linear RGBA).
pub const INK_COLOR: [f32; 4] = [0.035, 0.05, 0.2, 1.];
/// Tip samples per second of timeline.
pub const INK_RATE: f32 = 120.;
/// Upper bound of tip samples per arm; longer spans are sampled more coarsely.
pub const MAX_INK_SAMPLES: usize = 2400;
/// Height of the ribbon above the paper plane, in metres, so it never fights the paper.
pub const INK_LIFT: f32 = 0.0003;
/// A point closer than this to the previous kept point of its stroke is skipped, metres.
const MERGE: f32 = 0.00005;

fn width() -> f32 {
    INK_WIDTH
}
fn color() -> [f32; 4] {
    INK_COLOR
}
fn contact() -> f32 {
    INK_CONTACT
}

/// Ink of a pen grip. The paper plane passes through `point` with the grip's `paper` normal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PenInk {
    /// A world point on the paper surface.
    pub point: [f32; 3],
    /// Line width in metres, 0.0002 to 0.004 (default 0.0009).
    #[serde(default = "width")]
    pub width: f32,
    /// Linear RGBA, each 0 to 1 (default dark blue).
    #[serde(default = "color")]
    pub color: [f32; 4],
    /// Largest tip distance from the plane that still writes, 0.0003 to 0.005 m
    /// (default 0.0015).
    #[serde(default = "contact")]
    pub contact: f32,
}

impl PenInk {
    /// Bounded, finite values.
    pub fn valid(&self) -> bool {
        self.point.iter().all(|v| v.is_finite() && v.abs() <= 1e4)
            && (0.0002..=0.004).contains(&self.width)
            && self.color.iter().all(|c| (0.0..=1.).contains(c))
            && (0.0003..=0.005).contains(&self.contact)
    }
}

/// One deposited point, on the paper plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InkPoint {
    pub time: f32,
    pub position: [f32; 3],
}

/// The ink of one arm: style, unit paper normal and the inked time span.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InkPlan {
    pub limb: Limb,
    pub ink: PenInk,
    pub normal: [f32; 3],
    pub start: f32,
    pub end: f32,
}

fn inked(k: &ReachKey) -> Option<(PenInk, [f32; 3])> {
    let pen = k.grasp?.pen?;
    Some((pen.ink?, pen.normal()))
}

/// Ink plans of a track, one per arm whose pen keys carry ink, left arm first.
pub fn plans(track: &ActingTrack) -> Vec<InkPlan> {
    let mut out = Vec::new();
    for limb in [Limb::LeftArm, Limb::RightArm] {
        let mut keys = track
            .reach
            .iter()
            .filter(|k| k.limb == limb)
            .filter_map(|k| Some((k.time, inked(k)?)));
        let Some((start, (ink, normal))) = keys.next() else {
            continue;
        };
        let end = keys.last().map_or(start, |(t, _)| t);
        out.push(InkPlan {
            limb,
            ink,
            normal,
            start,
            end,
        });
    }
    out
}

/// Every inked pen key of an arm must use the same ink and paper normal.
pub fn check(track: &ActingTrack) -> Result<(), String> {
    for p in plans(track) {
        let same = track
            .reach
            .iter()
            .filter(|k| k.limb == p.limb)
            .filter_map(inked)
            .all(|(i, n)| i == p.ink && n == p.normal);
        if !same {
            return Err(format!(
                "Invalid acting pen ink for {}: every inked pen key of one arm needs the same ink and paper normal",
                track.target
            ));
        }
    }
    Ok(())
}

/// Whether ink may be deposited at `time`: both neighbouring keys of `limb` carry ink.
pub fn inking(track: &ActingTrack, limb: Limb, time: f32) -> bool {
    track
        .reach(limb, time)
        .is_some_and(|s| inked(s.from).is_some() && inked(s.to).is_some())
}

/// Fixed, bounded sample times from `start` to `end` inclusive.
pub fn sample_times(start: f32, end: f32) -> Vec<f32> {
    if !(start.is_finite() && end.is_finite() && end >= start) {
        return Vec::new();
    }
    let n = (((end - start) * INK_RATE).ceil() as usize).clamp(1, MAX_INK_SAMPLES - 1);
    (0..=n)
        .map(|i| start + (end - start) * i as f32 / n as f32)
        .collect()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    a.map(|v| v * s)
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-9).then(|| scale(a, 1. / l))
}

/// Strokes from `(time, tip, inking)` samples in time order. A sample writes only while
/// `inking` and the tip lies within `ink.contact` of the plane; it is projected onto the
/// plane. Any other sample ends the stroke, so lifted strokes are never bridged. Strokes
/// with fewer than two points are dropped.
pub fn deposit(
    ink: &PenInk,
    normal: [f32; 3],
    samples: &[(f32, [f32; 3], bool)],
) -> Vec<Vec<InkPoint>> {
    let Some(n) = unit(normal) else {
        return Vec::new();
    };
    let mut strokes = Vec::new();
    let mut cur: Vec<InkPoint> = Vec::new();
    let mut flush = |cur: &mut Vec<InkPoint>| {
        if cur.len() >= 2 {
            strokes.push(std::mem::take(cur));
        }
        cur.clear();
    };
    for &(time, tip, on) in samples.iter().take(MAX_INK_SAMPLES) {
        let d = dot(sub(tip, ink.point), n);
        if !(on && time.is_finite() && d.abs() <= ink.contact) {
            flush(&mut cur);
            continue;
        }
        let position = sub(tip, scale(n, d));
        let near = cur.last().is_some_and(|l| {
            let v = sub(l.position, position);
            dot(v, v) < MERGE * MERGE
        });
        if !near {
            cur.push(InkPoint { time, position });
        }
    }
    flush(&mut cur);
    strokes
}

/// The polylines written by timeline time `t`; the last point of the stroke being written
/// is interpolated to `t`.
pub fn visible(strokes: &[Vec<InkPoint>], t: f32) -> Vec<Vec<[f32; 3]>> {
    let mut out = Vec::new();
    for s in strokes {
        let n = s.partition_point(|p| p.time <= t);
        if n == 0 {
            break;
        }
        let mut line: Vec<[f32; 3]> = s[..n].iter().map(|p| p.position).collect();
        if let Some(b) = s.get(n) {
            let a = s[n - 1];
            let u = ((t - a.time) / (b.time - a.time)).clamp(0., 1.);
            if u > 0. {
                line.push(add(a.position, scale(sub(b.position, a.position), u)));
            }
        }
        if line.len() >= 2 {
            out.push(line);
        }
    }
    out
}

/// Flat two-sided ribbon of `ink.width` along each polyline, [`INK_LIFT`] above the plane:
/// positions and triangle indices.
pub fn ribbon(
    ink: &PenInk,
    normal: [f32; 3],
    lines: &[Vec<[f32; 3]>],
) -> (Vec<[f32; 3]>, Vec<u32>) {
    let (mut pos, mut idx) = (Vec::new(), Vec::new());
    let Some(n) = unit(normal) else {
        return (pos, idx);
    };
    // Any direction in the plane, used only when a polyline has no usable tangent.
    let fallback = unit(cross(n, [1., 0., 0.]))
        .or_else(|| unit(cross(n, [0., 0., 1.])))
        .unwrap_or([0., 0., 1.]);
    let half = ink.width * 0.5;
    let mut budget = MAX_INK_SAMPLES;
    for line in lines {
        if line.len() < 2 || line.len() > budget {
            continue;
        }
        budget -= line.len();
        let base = pos.len() as u32;
        let mut side = fallback;
        for i in 0..line.len() {
            let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
            if let Some(s) = unit(cross(n, sub(b, a))) {
                side = s;
            }
            let p = add(line[i], scale(n, INK_LIFT));
            pos.push(add(p, scale(side, half)));
            pos.push(sub(p, scale(side, half)));
        }
        for i in 0..line.len() as u32 - 1 {
            let (l0, r0, l1, r1) = (
                base + 2 * i,
                base + 2 * i + 1,
                base + 2 * i + 2,
                base + 2 * i + 3,
            );
            // Front faces wind counter-clockwise seen from the normal side; the back copy
            // keeps the line visible whatever the culling convention.
            idx.extend([l0, r0, r1, l0, r1, l1, l0, r1, r0, l0, l1, r1]);
        }
    }
    (pos, idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acting::{Anchor, Grasp};
    use crate::pen::PenGrip;

    const PAPER: f32 = 1.05;

    fn ink() -> PenInk {
        PenInk {
            point: [0., PAPER, 0.3],
            width: INK_WIDTH,
            color: INK_COLOR,
            contact: INK_CONTACT,
        }
    }
    fn key(time: f32, ink: Option<PenInk>) -> ReachKey {
        ReachKey {
            time,
            limb: Limb::RightArm,
            target: Anchor {
                position: [-0.1, PAPER, 0.3],
                relative_to: None,
            },
            weight: 1.,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: Some(Grasp {
                pen: Some(PenGrip {
                    ink,
                    ..PenGrip::default()
                }),
                ..Grasp::default()
            }),
        }
    }
    fn track(reach: Vec<ReachKey>) -> ActingTrack {
        ActingTrack {
            target: "Mara".into(),
            reach,
            ..Default::default()
        }
    }
    /// Air, a contact stroke, a lift through the air, a second stroke, a final lift.
    fn samples() -> Vec<(f32, [f32; 3], bool)> {
        let mut out = Vec::new();
        for i in 0..=100 {
            let t = i as f32 * 0.01;
            let x = -0.15 + t * 0.1;
            let y = match i {
                0..=19 => PAPER + 0.04 - i as f32 * 0.002,
                20..=44 => PAPER + 0.0004 * ((i as f32) * 0.7).sin(),
                45..=59 => PAPER + 0.01,
                60..=89 => PAPER - 0.0005,
                _ => PAPER + 0.03,
            };
            out.push((t, [x, y, 0.3], true));
        }
        out
    }

    #[test]
    fn pen_ink_is_optional_roundtrips_and_validates() {
        let plain = PenGrip::default();
        assert!(plain.ink.is_none());
        assert!(
            !ron::to_string(&plain).unwrap().contains("ink"),
            "grips without ink serialize unchanged"
        );
        let p: PenGrip = ron::from_str("(ink:Some((point:(0.0,1.05,0.3))))").unwrap();
        assert_eq!(p.ink.unwrap(), ink());
        let text = ron::to_string(&p).unwrap();
        assert_eq!(ron::from_str::<PenGrip>(&text).unwrap(), p);
        assert!(ron::from_str::<PenInk>("(point:(0.0,1.0,0.0),glow:1.0)").is_err());
        let known = |_: &str| false;
        assert!(track(vec![key(1., Some(ink()))])
            .validate(5., &known)
            .is_ok());
        let bad: [fn(&mut PenInk); 7] = [
            |i| i.width = 0.0001,
            |i| i.width = 0.01,
            |i| i.contact = 0.,
            |i| i.contact = 0.02,
            |i| i.color[3] = 1.5,
            |i| i.point[1] = f32::NAN,
            |i| i.point[0] = 1e9,
        ];
        for (n, f) in bad.iter().enumerate() {
            let mut i = ink();
            f(&mut i);
            assert!(
                track(vec![key(1., Some(i))]).validate(5., &known).is_err(),
                "case {n}"
            );
        }
        let mixed = track(vec![
            key(1., Some(ink())),
            key(
                2.,
                Some(PenInk {
                    width: 0.002,
                    ..ink()
                }),
            ),
        ]);
        assert!(mixed.validate(5., &known).is_err(), "one ink per arm");
        assert!(check(&mixed).is_err());
    }

    #[test]
    fn plans_and_inking_follow_the_inked_keys() {
        let t = track(vec![
            key(0.5, None),
            key(1., Some(ink())),
            key(2., Some(ink())),
            key(3., None),
        ]);
        let p = plans(&t);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].limb, p[0].start, p[0].end), (Limb::RightArm, 1., 2.));
        assert_eq!(p[0].normal, [0., 1., 0.]);
        assert!(
            !inking(&t, Limb::RightArm, 0.8),
            "a span from a key without ink"
        );
        assert!(inking(&t, Limb::RightArm, 1.5));
        assert!(!inking(&t, Limb::RightArm, 2.5));
        assert!(!inking(&t, Limb::LeftArm, 1.5));
        assert!(plans(&track(vec![key(1., None)])).is_empty());
        let s = sample_times(1., 2.);
        assert_eq!(s.len(), 121);
        assert_eq!((s[0], *s.last().unwrap()), (1., 2.));
        assert!(sample_times(0., 600.).len() <= MAX_INK_SAMPLES);
        assert!(sample_times(2., 1.).is_empty());
    }

    #[test]
    fn ink_is_only_left_in_contact_and_never_bridges_lifts() {
        let strokes = deposit(&ink(), [0., 1., 0.], &samples());
        assert_eq!(strokes.len(), 2, "two separate strokes");
        for s in &strokes {
            assert!(s.len() >= 2);
            for p in s {
                assert!(
                    (p.position[1] - PAPER).abs() < 1e-6,
                    "projected on the paper"
                );
            }
        }
        let (first, second) = (&strokes[0], &strokes[1]);
        assert!(first[0].time >= 0.19 && first.last().unwrap().time <= 0.44 + 1e-6);
        assert!(second[0].time >= 0.6 - 1e-6 && second.last().unwrap().time <= 0.89 + 1e-6);
        // Nothing written while the tip is in the air.
        for (t, tip, _) in samples() {
            let air = (tip[1] - PAPER).abs() > INK_CONTACT;
            let written = strokes.iter().flatten().any(|p| p.time == t);
            assert!(!(air && written), "ink in the air at {t}");
        }
        // Samples outside an inked span write nothing even in contact.
        let off: Vec<_> = samples()
            .into_iter()
            .map(|(t, p, _)| (t, p, false))
            .collect();
        assert!(deposit(&ink(), [0., 1., 0.], &off).is_empty());
    }

    #[test]
    fn visible_ink_grows_with_time_and_is_seek_stable() {
        let strokes = deposit(&ink(), [0., 1., 0.], &samples());
        assert!(visible(&strokes, 0.1).is_empty(), "before contact");
        let during = visible(&strokes, 0.3);
        assert_eq!(during.len(), 1);
        let tip = during[0].last().unwrap();
        assert!(
            (tip[0] - (-0.15 + 0.3 * 0.1)).abs() < 1e-5,
            "ends at the tip"
        );
        assert_eq!(visible(&strokes, 0.3), during, "seek-stable");
        assert_eq!(visible(&strokes, 0.5).len(), 1, "during the lift");
        let after = visible(&strokes, 5.);
        assert_eq!(after.len(), 2);
        assert_eq!(after[0].len(), strokes[0].len());
        assert_eq!(after[1].len(), strokes[1].len());
        let mut last = 0;
        for i in 0..=100 {
            let n: usize = visible(&strokes, i as f32 * 0.01)
                .iter()
                .map(Vec::len)
                .sum();
            assert!(n >= last, "ink never disappears");
            last = n;
        }
    }

    #[test]
    fn ribbon_is_bounded_flat_and_just_above_the_paper() {
        let i = ink();
        let lines = visible(&deposit(&i, [0., 1., 0.], &samples()), 5.);
        let points: usize = lines.iter().map(Vec::len).sum();
        let (pos, idx) = ribbon(&i, [0., 1., 0.], &lines);
        assert_eq!(pos.len(), points * 2);
        let segments = points - lines.len();
        assert_eq!(
            idx.len(),
            segments * 12,
            "two triangles per side per segment"
        );
        assert!(idx.iter().all(|&k| (k as usize) < pos.len()));
        for p in &pos {
            assert!((p[1] - (PAPER + INK_LIFT)).abs() < 1e-6);
        }
        let w = |a: [f32; 3], b: [f32; 3]| {
            ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        assert!((w(pos[0], pos[1]) - i.width).abs() < 1e-5);
        assert_eq!(ribbon(&i, [0., 1., 0.], &[]).0.len(), 0);
    }
}
