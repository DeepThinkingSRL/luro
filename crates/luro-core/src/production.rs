//! Deterministic multi-shot production pipeline.
//!
//! An [`Edit`] lists shots taken from saved cinematic tracks with trims and transitions. It
//! assembles into a frame-exact [`Program`] that renderers, QA and the portable interchange
//! share. An optional external mix is a user-provided PCM WAV that is only analysed and
//! synchronised here, never generated or altered. Everything is pure and seek-stable.

use crate::asset_studio::check_relative;
use crate::CinematicTrack;
use glam::{Mat4, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Interchange format identifier and version.
pub const FORMAT: &str = "luro.edit";
pub const VERSION: u32 = 1;
pub const MAX_SHOTS: usize = 256;
/// Longest transition, in seconds.
pub const MAX_TRANSITION: f32 = 2.0;
/// Longest program, in seconds.
pub const MAX_PROGRAM: f32 = 3600.0;
/// Mix level treated as silence, in dBFS, and the shortest reported silent span.
pub const SILENCE_DB: f32 = -50.0;
pub const MIN_SILENCE: f32 = 0.5;

/// How a shot begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Cut,
    /// Dissolve: the previous shot's tail overlaps this shot's head.
    Crossfade,
    /// Fade the previous shot out and this one in (or fade in from black on the first shot).
    DipToBlack,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    #[serde(default)]
    pub kind: TransitionKind,
    /// Seconds; rounded to whole frames. Zero for cuts.
    #[serde(default)]
    pub duration: f32,
}

/// A trimmed range of a saved cinematic track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// Project-relative `.lscene` path holding the track.
    pub scene: String,
    /// Source in point, seconds of the track timeline.
    #[serde(rename = "in")]
    pub source_in: f32,
    /// Source out point (exclusive), seconds.
    #[serde(rename = "out")]
    pub source_out: f32,
    #[serde(default)]
    pub transition: Transition,
    #[serde(default)]
    pub label: String,
}

/// A user-provided PCM WAV mix placed on the program timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixImport {
    /// Project-relative `.wav` path.
    pub path: String,
    /// Program time, in seconds, where the WAV starts. Negative skips its beginning.
    #[serde(default)]
    pub offset: f32,
}

/// The editable multi-shot timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    #[serde(default)]
    pub title: String,
    pub fps: u32,
    pub shots: Vec<Shot>,
    #[serde(default)]
    pub mix: Option<MixImport>,
}

/// A shot placed on the program timeline, in whole frames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub scene: String,
    pub label: String,
    pub source_in: f32,
    pub frames: u32,
    /// First program frame.
    pub start: u32,
    pub transition: TransitionKind,
    pub transition_frames: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub fps: u32,
    pub frames: u32,
    pub segments: Vec<Segment>,
}

/// One rendered source frame contributing to a program frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    pub segment: usize,
    pub source_time: f32,
    pub weight: f32,
}

/// Layers (one, or two during a crossfade) and the black-fade gain of a program frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePlan {
    pub layers: Vec<Layer>,
    pub gain: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Cut,
    Transition,
    Dialogue,
    Action,
    Effect,
}

/// A timed event mapped to program time, for post-production and QA.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub kind: EventKind,
    pub frame: u32,
    pub time: f32,
    pub timecode: String,
    pub segment: usize,
    /// Speaker, actor or effect kind.
    pub who: String,
    /// Line text, clip name or transition kind.
    pub text: String,
}

/// Summary of a PCM WAV file. Nothing is decoded beyond levels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WavInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub frames: u64,
    pub duration: f32,
    pub peak: f32,
    pub rms: f32,
    /// Samples at or above 99.9% of full scale.
    pub clipped: u64,
    /// `[start, end]` seconds of spans quieter than [`SILENCE_DB`] lasting [`MIN_SILENCE`].
    pub silences: Vec<[f32; 2]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Error,
    Warning,
    Info,
}

/// A QA finding. Errors block export; warnings and info are advisory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    pub level: Level,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<usize>,
    /// Program time in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f32>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterchangeShot {
    pub index: usize,
    pub label: String,
    pub scene: String,
    pub source_in: f32,
    pub source_out: f32,
    pub record_in: f32,
    pub record_out: f32,
    pub record_in_frame: u32,
    pub record_out_frame: u32,
    pub timecode_in: String,
    pub timecode_out: String,
    pub transition: TransitionKind,
    pub transition_frames: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterchangeAudio {
    pub path: String,
    pub offset: f32,
    pub duration: f32,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
}

/// Portable, path-relative description of the cut for external post-production.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interchange {
    pub format: String,
    pub version: u32,
    pub title: String,
    pub fps: u32,
    pub frames: u32,
    pub duration: f32,
    pub timecode_out: String,
    pub shots: Vec<InterchangeShot>,
    pub events: Vec<Event>,
    pub audio: Option<InterchangeAudio>,
    pub issues: Vec<Issue>,
}

impl Edit {
    /// Validate and place every shot on whole program frames.
    pub fn assemble(&self) -> Result<Program, String> {
        let fps = self.fps;
        if !(1..=60).contains(&fps) {
            return Err("Expected fps 1-60".into());
        }
        if self.shots.is_empty() || self.shots.len() > MAX_SHOTS {
            return Err(format!("Expected 1-{MAX_SHOTS} shots"));
        }
        if let Some(mix) = &self.mix {
            check_relative(&mix.path, "", &["wav"])?;
            if !mix.offset.is_finite() || mix.offset.abs() > MAX_PROGRAM {
                return Err("Mix offset must be finite seconds".into());
            }
        }
        let f = fps as f32;
        let mut segments: Vec<Segment> = Vec::with_capacity(self.shots.len());
        for (i, s) in self.shots.iter().enumerate() {
            let fail = |m: &str| Err(format!("Shot {i}: {m}"));
            check_relative(&s.scene, "", &["lscene"]).map_err(|e| format!("Shot {i}: {e}"))?;
            if !s.source_in.is_finite()
                || !s.source_out.is_finite()
                || s.source_in < 0.0
                || s.source_out <= s.source_in
                || s.source_out > 600.0
            {
                return fail("expected 0 <= in < out <= 600 seconds");
            }
            let frames = ((s.source_out - s.source_in) * f).round() as u32;
            if frames == 0 {
                return fail("shorter than one frame");
            }
            let t = s.transition;
            if !t.duration.is_finite() || !(0.0..=MAX_TRANSITION).contains(&t.duration) {
                return fail("transition must last 0-2 seconds");
            }
            let tf = (t.duration * f).round() as u32;
            let (head, prev_tail) = match (t.kind, i) {
                (TransitionKind::Cut, _) if t.duration != 0.0 => {
                    return fail("cuts have no duration")
                }
                (TransitionKind::Cut, _) => (0, 0),
                (TransitionKind::Crossfade, 0) => return fail("the first shot cannot crossfade"),
                (TransitionKind::Crossfade, _) if tf == 0 => {
                    return fail("crossfade shorter than one frame")
                }
                (TransitionKind::Crossfade, _) => (tf, tf),
                (TransitionKind::DipToBlack, 0) if tf == 0 => {
                    return fail("fade shorter than one frame")
                }
                (TransitionKind::DipToBlack, 0) => (tf, 0),
                (TransitionKind::DipToBlack, _) if tf < 2 => {
                    return fail("dip to black needs two frames")
                }
                (TransitionKind::DipToBlack, _) => (tf / 2, tf - tf / 2),
            };
            if head > frames || (t.kind == TransitionKind::Crossfade && tf >= frames) {
                return fail("transition longer than the shot");
            }
            let start = match segments.last() {
                None => 0,
                Some(prev) => {
                    let prev_head = head_frames(prev, i - 1);
                    if prev_tail + prev_head > prev.frames
                        || (t.kind == TransitionKind::Crossfade && tf >= prev.frames)
                    {
                        return fail("transition longer than the previous shot");
                    }
                    prev.end()
                        - if t.kind == TransitionKind::Crossfade {
                            tf
                        } else {
                            0
                        }
                }
            };
            segments.push(Segment {
                scene: s.scene.clone(),
                label: s.label.clone(),
                source_in: s.source_in,
                frames,
                start,
                transition: t.kind,
                transition_frames: tf,
            });
        }
        let frames = segments.last().map_or(0, Segment::end);
        if frames as f32 / f > MAX_PROGRAM {
            return Err("Program longer than one hour".into());
        }
        Ok(Program {
            fps,
            frames,
            segments,
        })
    }
}

/// Frames at the start of segment `i` used by its incoming transition.
fn head_frames(s: &Segment, i: usize) -> u32 {
    match s.transition {
        TransitionKind::Cut => 0,
        TransitionKind::Crossfade => s.transition_frames,
        TransitionKind::DipToBlack if i == 0 => s.transition_frames,
        TransitionKind::DipToBlack => s.transition_frames / 2,
    }
}

/// Frames at the end of a segment used by the next segment's transition.
fn tail_frames(next: Option<&Segment>) -> u32 {
    match next {
        Some(n) if n.transition == TransitionKind::Crossfade => n.transition_frames,
        Some(n) if n.transition == TransitionKind::DipToBlack => {
            n.transition_frames - n.transition_frames / 2
        }
        _ => 0,
    }
}

fn kind_name(kind: TransitionKind) -> &'static str {
    match kind {
        TransitionKind::Cut => "cut",
        TransitionKind::Crossfade => "crossfade",
        TransitionKind::DipToBlack => "dip_to_black",
    }
}

impl Segment {
    pub fn end(&self) -> u32 {
        self.start + self.frames
    }

    /// Source time of local frame `k`.
    pub fn source_time(&self, k: u32, fps: u32) -> f32 {
        self.source_in + k as f32 / fps as f32
    }

    pub fn source_out(&self, fps: u32) -> f32 {
        self.source_time(self.frames, fps)
    }
}

impl Program {
    pub fn duration(&self) -> f32 {
        self.frames as f32 / self.fps as f32
    }

    /// Program frame shown at `time` seconds.
    pub fn frame_at(&self, time: f32) -> u32 {
        let last = self.frames.saturating_sub(1) as f32;
        (time * self.fps as f32).floor().clamp(0.0, last) as u32
    }

    pub fn plan(&self, frame: u32) -> FramePlan {
        let mut layers = Vec::with_capacity(2);
        let mut gain = 1.0_f32;
        let ramp = |step: u32, len: u32| step as f32 / (len + 1) as f32;
        for (i, s) in self.segments.iter().enumerate() {
            if frame < s.start || frame >= s.end() {
                continue;
            }
            let k = frame - s.start;
            let next = self.segments.get(i + 1);
            let mut weight = 1.0;
            if s.transition == TransitionKind::Crossfade && k < s.transition_frames {
                weight = ramp(k + 1, s.transition_frames);
            }
            if let Some(n) =
                next.filter(|n| n.transition == TransitionKind::Crossfade && frame >= n.start)
            {
                weight = 1.0 - ramp(frame - n.start + 1, n.transition_frames);
            }
            let head = head_frames(s, i);
            if s.transition == TransitionKind::DipToBlack && k < head {
                gain = gain.min(ramp(k + 1, head));
            }
            let tail = tail_frames(next);
            if next.is_some_and(|n| n.transition == TransitionKind::DipToBlack)
                && k + tail >= s.frames
            {
                gain = gain.min(ramp(s.frames - k, tail));
            }
            layers.push(Layer {
                segment: i,
                source_time: s.source_time(k, self.fps),
                weight,
            });
        }
        FramePlan { layers, gain }
    }

    /// Dialogue, action, effect and cut events of the cut. `tracks[i]` is segment `i`'s track.
    pub fn events(&self, tracks: &[&CinematicTrack]) -> Vec<Event> {
        let fps = self.fps;
        let f = fps as f32;
        let mut out = Vec::new();
        let mut push = |kind, frame: u32, segment, who: &str, text: &str| {
            out.push(Event {
                kind,
                frame,
                time: frame as f32 / f,
                timecode: timecode(frame, fps),
                segment,
                who: who.into(),
                text: text.into(),
            })
        };
        for (i, (s, t)) in self.segments.iter().zip(tracks).enumerate() {
            if i > 0 || s.transition != TransitionKind::Cut {
                let kind = if s.transition == TransitionKind::Cut {
                    EventKind::Cut
                } else {
                    EventKind::Transition
                };
                push(kind, s.start, i, "", kind_name(s.transition));
            }
            let (a, b) = (s.source_in, s.source_out(fps));
            let at =
                |time: f32| (s.start + ((time - a) * f).round().max(0.0) as u32).min(s.end() - 1);
            for line in &t.score.lines {
                if (a..b).contains(&line.time) {
                    push(
                        EventKind::Dialogue,
                        at(line.time),
                        i,
                        &line.speaker,
                        &line.text,
                    );
                }
            }
            for actor in &t.actors {
                let active = actor.keys.iter().rev().find(|k| k.time <= a);
                if let Some(k) = active.filter(|k| !k.clip.is_empty()) {
                    push(EventKind::Action, s.start, i, &actor.target, &k.clip);
                }
                for pair in actor.keys.windows(2) {
                    let k = &pair[1];
                    if k.time > a && k.time < b && !k.clip.is_empty() && k.clip != pair[0].clip {
                        push(EventKind::Action, at(k.time), i, &actor.target, &k.clip);
                    }
                }
            }
            if let Some(k) = t
                .keyframes
                .iter()
                .rev()
                .find(|k| k.time <= a)
                .filter(|k| !k.subtitle.is_empty())
            {
                push(EventKind::Dialogue, s.start, i, "subtitle", &k.subtitle);
            }
            for pair in t.keyframes.windows(2) {
                let k = &pair[1];
                if k.time > a
                    && k.time < b
                    && !k.subtitle.is_empty()
                    && k.subtitle != pair[0].subtitle
                {
                    push(EventKind::Dialogue, at(k.time), i, "subtitle", &k.subtitle);
                }
            }
            for fx in &t.effects {
                if (a..b).contains(&fx.time) {
                    push(
                        EventKind::Effect,
                        at(fx.time),
                        i,
                        &format!("{:?}", fx.kind).to_lowercase(),
                        "",
                    );
                }
            }
        }
        out.sort_by_key(|e| e.frame);
        out
    }
}

/// `HH:MM:SS:FF` non-drop-frame timecode.
pub fn timecode(frame: u32, fps: u32) -> String {
    let fps = fps.max(1);
    let seconds = frame / fps;
    format!(
        "{:02}:{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        frame % fps
    )
}

/// Parse an integer PCM WAV (8/16/24/32-bit, 1-8 channels) and measure levels and silence.
pub fn analyze_wav(bytes: &[u8]) -> Result<WavInfo, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Expected a RIFF/WAVE file".into());
    }
    let u16_at = |b: &[u8], i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |b: &[u8], i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let (mut pos, mut fmt, mut data) = (12usize, None, None);
    while pos + 8 <= bytes.len() {
        let size = u32_at(bytes, pos + 4) as usize;
        let body = pos + 8;
        let end = body
            .checked_add(size)
            .filter(|e| *e <= bytes.len())
            .ok_or("Truncated WAV chunk")?;
        match &bytes[pos..pos + 4] {
            b"fmt " => fmt = Some(&bytes[body..end]),
            b"data" => data = Some(&bytes[body..end]),
            _ => {}
        }
        pos = end + (size & 1);
    }
    let fmt = fmt
        .filter(|f| f.len() >= 16)
        .ok_or("Missing WAV fmt chunk")?;
    let (tag, channels, rate) = (u16_at(fmt, 0), u16_at(fmt, 2), u32_at(fmt, 4));
    let (align, bits) = (u16_at(fmt, 12), u16_at(fmt, 14));
    let pcm = tag == 1 || (tag == 0xFFFE && fmt.len() >= 26 && u16_at(fmt, 24) == 1);
    if !pcm {
        return Err("Only integer PCM WAV is supported".into());
    }
    if !(1..=8).contains(&channels)
        || !(8000..=192_000).contains(&rate)
        || ![8, 16, 24, 32].contains(&bits)
        || align as usize != channels as usize * bits as usize / 8
    {
        return Err("Expected 1-8 channels, 8-192 kHz and 8/16/24/32-bit samples".into());
    }
    let data = data.ok_or("Missing WAV data chunk")?;
    let frame_bytes = align as usize;
    let frames = data.len() / frame_bytes;
    if frames == 0 {
        return Err("The WAV has no samples".into());
    }
    let width = (bits / 8) as usize;
    let sample = |b: &[u8]| -> f32 {
        match width {
            1 => (b[0] as f32 - 128.0) / 128.0,
            2 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            3 => (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0,
            _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
        }
    };
    let window = (rate as usize / 20).max(1);
    let threshold = 10f64.powf(SILENCE_DB as f64 / 20.0);
    let (mut peak, mut total, mut clipped) = (0f32, 0f64, 0u64);
    let (mut silences, mut run): (Vec<[f32; 2]>, Option<usize>) = (Vec::new(), None);
    let seconds = |frame: usize| frame as f32 / rate as f32;
    let close = |start: usize, end: usize, out: &mut Vec<[f32; 2]>| {
        if (end - start) as f32 >= MIN_SILENCE * rate as f32 {
            out.push([seconds(start), seconds(end)]);
        }
    };
    for w in (0..frames).step_by(window) {
        let last = (w + window).min(frames);
        let mut sum = 0f64;
        for b in data[w * frame_bytes..last * frame_bytes].chunks_exact(width) {
            let v = sample(b);
            peak = peak.max(v.abs());
            clipped += (v.abs() >= 0.999) as u64;
            sum += (v as f64) * (v as f64);
        }
        total += sum;
        let quiet = (sum / ((last - w) * channels as usize) as f64).sqrt() < threshold;
        match (quiet, run) {
            (true, None) => run = Some(w),
            (false, Some(start)) => {
                close(start, w, &mut silences);
                run = None;
            }
            _ => {}
        }
    }
    if let Some(start) = run {
        close(start, frames, &mut silences);
    }
    Ok(WavInfo {
        sample_rate: rate,
        channels,
        bits,
        frames: frames as u64,
        duration: seconds(frames),
        peak,
        rms: (total / (frames * channels as usize) as f64).sqrt() as f32,
        clipped,
        silences,
    })
}

/// QA of framing, continuity, media duration, geometry and an optional mix `(info, offset)`.
pub fn qa(
    program: &Program,
    tracks: &[&CinematicTrack],
    mix: Option<(&WavInfo, f32)>,
) -> Vec<Issue> {
    let mut out = Vec::new();
    let mut issue =
        |level, code: &str, segment: Option<usize>, time: Option<f32>, message: String| {
            out.push(Issue {
                level,
                code: code.into(),
                segment,
                time,
                message,
            })
        };
    if tracks.len() != program.segments.len() {
        issue(
            Level::Error,
            "missing_source",
            None,
            None,
            "Every shot needs its cinematic track".into(),
        );
        return out;
    }
    let fps = program.fps;
    let f = fps as f32;
    let half = 0.5 / f + 1e-4;
    for (i, (s, t)) in program.segments.iter().zip(tracks).enumerate() {
        let seg = Some(i);
        let rec = |k: u32| Some((s.start + k) as f32 / f);
        let source = t.duration();
        if s.source_out(fps) > source + half {
            issue(
                Level::Error,
                "trim_exceeds_source",
                seg,
                rec(0),
                format!(
                    "Shot {i} ends at {:.3} s but its track lasts {source:.3} s",
                    s.source_out(fps)
                ),
            );
        }
        let (mut empty, mut clearance, mut overlap) = (false, false, false);
        for k in [0, s.frames / 2, s.frames - 1] {
            let time = s.source_time(k, fps);
            let Some((vp, eye)) = view(t, time) else {
                continue;
            };
            let spots: Vec<(&str, Vec3)> = t
                .actors
                .iter()
                .filter_map(|a| Some((a.target.as_str(), actor_at(a, time)?)))
                .collect();
            if !empty && !spots.is_empty() && spots.iter().all(|(_, p)| screen_x(vp, *p).is_none())
            {
                empty = true;
                issue(
                    Level::Warning,
                    "empty_frame",
                    seg,
                    rec(k),
                    format!("No actor is in frame in shot {i}"),
                );
            }
            if let Some((name, _)) = spots
                .iter()
                .find(|(_, p)| p.distance(eye) < 0.6)
                .filter(|_| !clearance)
            {
                clearance = true;
                issue(
                    Level::Warning,
                    "camera_clearance",
                    seg,
                    rec(k),
                    format!("Camera is closer than 0.6 m to {name}"),
                );
            }
            for (n, (a, pa)) in spots.iter().enumerate() {
                for (b, pb) in &spots[n + 1..] {
                    if !overlap && pa.distance(*pb) < 0.35 {
                        overlap = true;
                        issue(
                            Level::Warning,
                            "interpenetration",
                            seg,
                            rec(k),
                            format!("{a} and {b} are closer than 0.35 m"),
                        );
                    }
                }
            }
        }
        for line in &t.score.lines {
            let (a, b) = (s.source_in, s.source_out(fps));
            let Some(actor) = t.actors.iter().find(|x| x.target == line.speaker) else {
                continue;
            };
            if !(a..b).contains(&line.time) {
                continue;
            }
            let seen = view(t, line.time)
                .zip(actor_at(actor, line.time))
                .is_some_and(|((vp, _), p)| screen_x(vp, p).is_some());
            if !seen {
                let k = ((line.time - a) * f).round() as u32;
                issue(
                    Level::Info,
                    "speaker_off_screen",
                    seg,
                    rec(k.min(s.frames - 1)),
                    format!("{} speaks off screen", line.speaker),
                );
            }
        }
        let Some(p) = i.checked_sub(1).map(|j| (&program.segments[j], tracks[j])) else {
            continue;
        };
        if p.0.scene != s.scene {
            continue;
        }
        let (t_out, t_in) = (p.0.source_time(p.0.frames - 1, fps), s.source_in);
        if t_in + 1e-3 < t_out {
            issue(
                Level::Info,
                "repeated_action",
                seg,
                rec(0),
                format!("Shot {i} repeats {:.2} s of action", t_out - t_in),
            );
        }
        let both: Vec<(&str, Vec3, Vec3)> = t
            .actors
            .iter()
            .filter_map(|a| {
                let before = p.1.actors.iter().find(|b| b.target == a.target)?;
                Some((
                    a.target.as_str(),
                    actor_at(before, t_out)?,
                    actor_at(a, t_in)?,
                ))
            })
            .collect();
        if let Some((name, a, b)) = both.iter().find(|(_, a, b)| a.distance(*b) > 0.5) {
            issue(
                Level::Warning,
                "position_jump",
                seg,
                rec(0),
                format!("{name} jumps {:.2} m across the cut", a.distance(*b)),
            );
        }
        if let (Some((vp0, _)), Some((vp1, _))) = (view(p.1, t_out), view(t, t_in)) {
            let xs: Vec<_> = both
                .iter()
                .filter_map(|(n, a, b)| Some((*n, screen_x(vp0, *a)?, screen_x(vp1, *b)?)))
                .collect();
            let flipped = xs.iter().enumerate().find_map(|(n, (a, a0, a1))| {
                xs[n + 1..]
                    .iter()
                    .find(|(_, b0, b1)| (a0 - b0) * (a1 - b1) < 0.0)
                    .map(|(b, ..)| (*a, *b))
            });
            if let Some((a, b)) = flipped {
                issue(
                    Level::Warning,
                    "screen_direction",
                    seg,
                    rec(0),
                    format!("{a} and {b} swap screen sides across the cut"),
                );
            }
        }
    }
    let Some((info, offset)) = mix else {
        return out;
    };
    let end = program.duration();
    let mix_end = offset + info.duration;
    if offset > half {
        issue(
            Level::Warning,
            "mix_starts_late",
            None,
            Some(0.0),
            format!("The mix starts {offset:.3} s after the picture"),
        );
    } else if offset < 0.0 {
        issue(
            Level::Info,
            "mix_head_skipped",
            None,
            Some(0.0),
            format!("The first {:.3} s of the mix are skipped", -offset),
        );
    }
    if mix_end < end - half {
        issue(
            Level::Warning,
            "mix_ends_early",
            None,
            Some(mix_end.max(0.0)),
            format!("The mix ends {:.3} s before the picture", end - mix_end),
        );
    } else if mix_end > end + half {
        issue(
            Level::Info,
            "mix_trimmed",
            None,
            Some(end),
            format!(
                "{:.3} s of mix after the picture are trimmed",
                mix_end - end
            ),
        );
    }
    if info.clipped > 0 {
        issue(
            Level::Warning,
            "clipping",
            None,
            None,
            format!("{} samples reach full scale", info.clipped),
        );
    }
    let mut quiet: Vec<[f32; 2]> = info
        .silences
        .iter()
        .map(|[a, b]| [a + offset, b + offset])
        .collect();
    if offset > 0.0 {
        quiet.push([0.0, offset]);
    }
    if mix_end < end {
        quiet.push([mix_end.max(0.0), end]);
    }
    for e in program
        .events(tracks)
        .iter()
        .filter(|e| e.kind == EventKind::Dialogue)
    {
        if quiet.iter().any(|[a, b]| (*a..*b).contains(&e.time)) {
            issue(
                Level::Warning,
                "dialogue_in_silence",
                Some(e.segment),
                Some(e.time),
                format!("{} line {:?} falls in silence of the mix", e.who, e.text),
            );
        }
    }
    for [a, b] in info
        .silences
        .iter()
        .map(|[a, b]| [(a + offset).max(0.0), (b + offset).min(end)])
    {
        if b - a >= 2.0 {
            issue(
                Level::Info,
                "long_silence",
                None,
                Some(a),
                format!("{:.2} s of silence in the mix", b - a),
            );
        }
    }
    out
}

/// View-projection (16:9) and eye position of a track at `time`.
fn view(t: &CinematicTrack, time: f32) -> Option<(Mat4, Vec3)> {
    let s = t.sample(time)?;
    let (eye, target) = (
        Vec3::from_array(s.camera_pos),
        Vec3::from_array(s.camera_target),
    );
    if (target - eye).length_squared() < 1e-8 || !eye.is_finite() || !target.is_finite() {
        return None;
    }
    let proj = Mat4::perspective_rh(s.fov_degrees.to_radians(), 16.0 / 9.0, 0.05, 1000.0);
    Some((proj * Mat4::look_at_rh(eye, target, Vec3::Y), eye))
}

fn actor_at(a: &crate::ActorTrack, time: f32) -> Option<Vec3> {
    a.sample(time, Vec3::ONE).map(|s| s.model.w_axis.truncate())
}

/// Horizontal screen position (-1 to 1) of a visible point, `None` when out of frame.
fn screen_x(vp: Mat4, p: Vec3) -> Option<f32> {
    let c: Vec4 = vp * p.extend(1.0);
    if c.w <= 1e-4 {
        return None;
    }
    let n = c.truncate() / c.w;
    (n.x.abs() <= 1.0 && n.y.abs() <= 1.0).then_some(n.x)
}

/// Build the portable interchange document.
pub fn interchange(
    edit: &Edit,
    program: &Program,
    tracks: &[&CinematicTrack],
    mix: Option<&WavInfo>,
    issues: Vec<Issue>,
) -> Interchange {
    let fps = program.fps;
    let f = fps as f32;
    let shots = program
        .segments
        .iter()
        .enumerate()
        .map(|(index, s)| InterchangeShot {
            index,
            label: s.label.clone(),
            scene: s.scene.clone(),
            source_in: s.source_in,
            source_out: s.source_out(fps),
            record_in: s.start as f32 / f,
            record_out: s.end() as f32 / f,
            record_in_frame: s.start,
            record_out_frame: s.end(),
            timecode_in: timecode(s.start, fps),
            timecode_out: timecode(s.end(), fps),
            transition: s.transition,
            transition_frames: s.transition_frames,
        })
        .collect();
    let audio = edit
        .mix
        .as_ref()
        .zip(mix)
        .map(|(m, info)| InterchangeAudio {
            path: m.path.clone(),
            offset: m.offset,
            duration: info.duration,
            sample_rate: info.sample_rate,
            channels: info.channels,
            bits: info.bits,
        });
    Interchange {
        format: FORMAT.into(),
        version: VERSION,
        title: edit.title.clone(),
        fps,
        frames: program.frames,
        duration: program.duration(),
        timecode_out: timecode(program.frames, fps),
        shots,
        events: program.events(tracks),
        audio,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ActorKey, ActorTrack, CinematicKeyframe};

    fn shot(scene: &str, a: f32, b: f32, kind: TransitionKind, duration: f32) -> Shot {
        Shot {
            scene: scene.into(),
            source_in: a,
            source_out: b,
            transition: Transition { kind, duration },
            label: String::new(),
        }
    }

    fn edit(shots: Vec<Shot>) -> Edit {
        Edit {
            title: "Test".into(),
            fps: 24,
            shots,
            mix: None,
        }
    }

    fn sample_edit() -> Edit {
        edit(vec![
            shot("scenes/a.lscene", 0.0, 2.0, TransitionKind::Cut, 0.0),
            shot("scenes/a.lscene", 1.0, 3.0, TransitionKind::Crossfade, 0.5),
            shot("scenes/b.lscene", 0.0, 1.0, TransitionKind::DipToBlack, 0.5),
        ])
    }

    fn actor(name: &str, keys: &[(f32, [f32; 3], &str)]) -> ActorTrack {
        ActorTrack {
            target: name.into(),
            keys: keys
                .iter()
                .map(|&(time, position, clip)| ActorKey {
                    time,
                    position,
                    yaw: 0.0,
                    clip: clip.into(),
                    speed: 1.0,
                    ease: false,
                })
                .collect(),
        }
    }

    fn track(duration: f32, target: [f32; 3], actors: Vec<ActorTrack>) -> CinematicTrack {
        let key = |time| CinematicKeyframe {
            time,
            camera_pos: [0.0, 1.5, 5.0],
            camera_target: target,
            fov_degrees: 40.0,
            weather: None,
            subtitle: String::new(),
        };
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes = vec![key(0.0), key(duration)];
        t.actors = actors;
        t.cuts.clear();
        t.effects.clear();
        t.score = Default::default();
        t
    }

    fn two_shot() -> CinematicTrack {
        track(
            4.0,
            [0.0, 1.0, 0.0],
            vec![
                actor(
                    "Mara",
                    &[
                        (0.0, [-0.6, 1.0, 0.0], "Idle"),
                        (1.5, [-0.6, 1.0, 0.0], "Walk"),
                    ],
                ),
                actor("Elias", &[(0.0, [0.6, 1.0, 0.0], "")]),
            ],
        )
    }

    fn wav(rate: u32, channels: u16, bits: u16, samples: &[f32]) -> Vec<u8> {
        let bytes = (bits / 8) as usize;
        let mut data = Vec::new();
        for s in samples {
            let v = (s.clamp(-1.0, 1.0) * ((1i64 << (bits - 1)) - 1) as f32) as i32;
            data.extend_from_slice(&v.to_le_bytes()[..bytes]);
        }
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(4 + 24 + 12 + 8 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * channels as u32 * bytes as u32).to_le_bytes());
        out.extend_from_slice(&(channels * bytes as u16).to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        // An odd-sized chunk before the data checks RIFF padding.
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(b"abc\0");
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    fn tone_gap_tone() -> Vec<f32> {
        let rate = 8000.0;
        (0..20000)
            .map(|i| {
                let t = i as f32 / rate;
                if (1.0..2.0).contains(&t) {
                    0.0
                } else {
                    0.5 * (t * 440.0 * std::f32::consts::TAU).sin()
                }
            })
            .collect()
    }

    #[test]
    fn assembly_is_frame_exact_with_overlapping_crossfades() {
        let p = sample_edit().assemble().unwrap();
        let starts: Vec<_> = p
            .segments
            .iter()
            .map(|s| (s.start, s.frames, s.transition_frames))
            .collect();
        assert_eq!(starts, [(0, 48, 0), (36, 48, 12), (84, 24, 12)]);
        assert_eq!(p.frames, 108);
        assert!((p.duration() - 4.5).abs() < 1e-6);
        assert_eq!(p.frame_at(4.5), 107);
        assert_eq!(p.frame_at(1.0), 24);
        assert_eq!(timecode(108, 24), "00:00:04:12");
        assert_eq!(timecode(24 * 3661 + 5, 24), "01:01:01:05");
        assert_eq!(sample_edit().assemble().unwrap(), p, "deterministic");
    }

    #[test]
    fn frame_plans_blend_and_fade_deterministically() {
        let p = sample_edit().assemble().unwrap();
        let single = p.plan(10);
        assert_eq!(
            single.layers,
            vec![Layer {
                segment: 0,
                source_time: 10.0 / 24.0,
                weight: 1.0
            }]
        );
        assert_eq!(single.gain, 1.0);
        let first = p.plan(36);
        assert_eq!(first.layers.len(), 2);
        assert_eq!((first.layers[0].segment, first.layers[1].segment), (0, 1));
        assert!((first.layers[1].weight - 1.0 / 13.0).abs() < 1e-6);
        assert!((first.layers[0].weight + first.layers[1].weight - 1.0).abs() < 1e-6);
        assert!(
            (first.layers[1].source_time - 1.0).abs() < 1e-6,
            "incoming starts at its in point"
        );
        assert_eq!(p.plan(48).layers.len(), 1);
        // Dip: the last six frames of segment 1 fade out, the first six of segment 2 fade in.
        assert!((p.plan(78).gain - 6.0 / 7.0).abs() < 1e-6);
        assert!((p.plan(83).gain - 1.0 / 7.0).abs() < 1e-6);
        assert!((p.plan(84).gain - 1.0 / 7.0).abs() < 1e-6);
        assert!((p.plan(89).gain - 6.0 / 7.0).abs() < 1e-6);
        assert_eq!(p.plan(90).gain, 1.0);
        assert_eq!(p.plan(77).gain, 1.0);
    }

    #[test]
    fn invalid_edits_are_rejected() {
        let bad = |shots| edit(shots).assemble().is_err();
        let s = |a, b| shot("scenes/a.lscene", a, b, TransitionKind::Cut, 0.0);
        assert!(bad(vec![]));
        assert!(
            bad(vec![shot(
                "scenes/a.lscene",
                0.0,
                1.0,
                TransitionKind::Crossfade,
                0.5
            )]),
            "nothing to dissolve from"
        );
        assert!(bad(vec![s(1.0, 1.0)]));
        assert!(bad(vec![s(-1.0, 1.0)]));
        assert!(bad(vec![s(0.0, f32::NAN)]));
        assert!(bad(vec![shot(
            "../a.lscene",
            0.0,
            1.0,
            TransitionKind::Cut,
            0.0
        )]));
        assert!(bad(vec![shot(
            "scenes/a.mp4",
            0.0,
            1.0,
            TransitionKind::Cut,
            0.0
        )]));
        assert!(
            bad(vec![shot(
                "scenes/a.lscene",
                0.0,
                1.0,
                TransitionKind::Cut,
                0.5
            )]),
            "cuts have no duration"
        );
        assert!(
            bad(vec![
                s(0.0, 1.0),
                shot("scenes/a.lscene", 0.0, 1.0, TransitionKind::Crossfade, 1.0)
            ]),
            "longer than a shot"
        );
        assert!(bad(vec![
            s(0.0, 4.0),
            shot("scenes/a.lscene", 0.0, 4.0, TransitionKind::Crossfade, 2.5)
        ]));
        assert!(
            bad(vec![
                s(0.0, 1.0),
                shot(
                    "scenes/a.lscene",
                    0.0,
                    1.0,
                    TransitionKind::DipToBlack,
                    0.04
                )
            ]),
            "dip needs two frames"
        );
        let mut e = edit(vec![s(0.0, 1.0)]);
        e.fps = 0;
        assert!(e.assemble().is_err());
        e.fps = 24;
        e.mix = Some(MixImport {
            path: "audio/../mix.wav".into(),
            offset: 0.0,
        });
        assert!(e.assemble().is_err());
        e.mix = Some(MixImport {
            path: "audio/mix.wav".into(),
            offset: f32::INFINITY,
        });
        assert!(e.assemble().is_err());
        e.mix = Some(MixImport {
            path: "audio/mix.wav".into(),
            offset: -0.5,
        });
        assert!(e.assemble().is_ok());
        assert!(
            edit(vec![shot(
                "scenes/a.lscene",
                0.0,
                1.0,
                TransitionKind::DipToBlack,
                0.5
            )])
            .assemble()
            .is_ok(),
            "fade in from black"
        );
    }

    #[test]
    fn events_map_dialogue_and_action_to_program_time() {
        let mut a = two_shot();
        a.score.lines.push(crate::score::Speech {
            time: 1.0,
            speaker: "Mara".into(),
            text: "Hola".into(),
            ..Default::default()
        });
        let b = track(1.0, [0.0, 1.0, 0.0], vec![]);
        let p = sample_edit().assemble().unwrap();
        let events = p.events(&[&a, &a, &b]);
        let of = |k: EventKind| {
            events
                .iter()
                .filter(|e| e.kind == k)
                .map(|e| (e.frame, e.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            of(EventKind::Dialogue),
            [(24, "Hola".to_string()), (36, "Hola".to_string())]
        );
        let actions = of(EventKind::Action);
        assert!(actions.contains(&(0, "Idle".into())) && actions.contains(&(36, "Walk".into())));
        assert!(actions.contains(&(36, "Idle".into())) && actions.contains(&(48, "Walk".into())));
        assert_eq!(
            of(EventKind::Transition),
            [(36, "crossfade".into()), (84, "dip_to_black".into())]
        );
        assert!(
            events.windows(2).all(|w| w[0].frame <= w[1].frame),
            "sorted by frame"
        );
        assert_eq!(
            events.iter().find(|e| e.frame == 24).unwrap().timecode,
            "00:00:01:00"
        );
    }

    #[test]
    fn subtitles_on_camera_keys_are_dialogue_events() {
        let mut t = track(2.0, [0.0, 1.0, 0.0], vec![]);
        t.keyframes[0].subtitle = "Hola".into();
        t.keyframes.insert(
            1,
            CinematicKeyframe {
                time: 1.0,
                subtitle: "Hola".into(),
                ..t.keyframes[0].clone()
            },
        );
        t.keyframes.insert(
            2,
            CinematicKeyframe {
                time: 1.5,
                subtitle: "Adios".into(),
                ..t.keyframes[0].clone()
            },
        );
        let p = edit(vec![shot(
            "scenes/a.lscene",
            0.5,
            2.0,
            TransitionKind::Cut,
            0.0,
        )])
        .assemble()
        .unwrap();
        let lines: Vec<_> = p
            .events(&[&t])
            .into_iter()
            .filter(|e| e.kind == EventKind::Dialogue)
            .map(|e| (e.frame, e.text))
            .collect();
        assert_eq!(lines, [(0, "Hola".to_string()), (24, "Adios".to_string())]);
    }

    #[test]
    fn wav_analysis_reads_pcm_levels_and_silence_only() {
        let info = analyze_wav(&wav(8000, 1, 16, &tone_gap_tone())).unwrap();
        assert_eq!(
            (info.sample_rate, info.channels, info.bits, info.frames),
            (8000, 1, 16, 20000)
        );
        assert!((info.duration - 2.5).abs() < 1e-6);
        assert!((info.peak - 0.5).abs() < 0.01);
        assert_eq!(info.clipped, 0);
        assert_eq!(info.silences.len(), 1);
        assert!(
            (info.silences[0][0] - 1.0).abs() < 0.051 && (info.silences[0][1] - 2.0).abs() < 0.051
        );
        let stereo: Vec<f32> = tone_gap_tone().iter().flat_map(|s| [*s, 1.0]).collect();
        let loud = analyze_wav(&wav(8000, 2, 24, &stereo)).unwrap();
        assert_eq!((loud.channels, loud.bits, loud.frames), (2, 24, 20000));
        assert!(loud.silences.is_empty() && loud.clipped == 20000);
        let mut float = wav(8000, 1, 16, &[0.0; 8]);
        float[20] = 3;
        assert!(analyze_wav(&float).is_err(), "only integer PCM");
        let full = wav(8000, 1, 16, &[0.1; 8]);
        assert!(
            analyze_wav(&full[..full.len() - 3]).is_err(),
            "truncated data"
        );
        assert!(analyze_wav(b"RIFF\0\0\0\0WAVE").is_err());
        assert!(analyze_wav(b"OggS").is_err());
    }

    #[test]
    fn qa_reports_framing_continuity_duration_geometry_and_mix() {
        let code = |issues: &[Issue], c: &str| issues.iter().filter(|i| i.code == c).count();
        let good = two_shot();
        let clean = edit(vec![
            shot("scenes/a.lscene", 0.0, 2.0, TransitionKind::Cut, 0.0),
            shot("scenes/a.lscene", 2.0, 4.0, TransitionKind::Cut, 0.0),
        ])
        .assemble()
        .unwrap();
        let issues = qa(&clean, &[&good, &good], None);
        assert!(issues.iter().all(|i| i.level != Level::Error), "{issues:?}");
        assert_eq!(
            code(&issues, "empty_frame") + code(&issues, "position_jump"),
            0,
            "{issues:?}"
        );

        let away = track(2.0, [0.0, 1.0, 10.0], good.actors.clone());
        let long = edit(vec![
            shot("scenes/away.lscene", 0.0, 2.0, TransitionKind::Cut, 0.0),
            shot("scenes/a.lscene", 0.0, 5.0, TransitionKind::Cut, 0.0),
        ])
        .assemble()
        .unwrap();
        let issues = qa(&long, &[&away, &good], None);
        assert!(code(&issues, "empty_frame") >= 1);
        let err = issues
            .iter()
            .find(|i| i.code == "trim_exceeds_source")
            .unwrap();
        assert_eq!((err.level, err.segment), (Level::Error, Some(1)));

        let moving = track(
            4.0,
            [0.0, 1.0, 0.0],
            vec![
                actor(
                    "Mara",
                    &[(0.0, [-0.6, 1.0, 0.0], ""), (4.0, [3.4, 1.0, 0.0], "")],
                ),
                actor("Elias", &[(0.0, [0.6, 1.0, 0.0], "")]),
            ],
        );
        let jump = edit(vec![
            shot("scenes/m.lscene", 0.0, 1.0, TransitionKind::Cut, 0.0),
            shot("scenes/m.lscene", 2.9, 4.0, TransitionKind::Cut, 0.0),
        ])
        .assemble()
        .unwrap();
        let issues = qa(&jump, &[&moving, &moving], None);
        assert_eq!(code(&issues, "position_jump"), 1, "{issues:?}");
        assert_eq!(code(&issues, "screen_direction"), 1, "{issues:?}");

        let close = track(
            1.0,
            [0.0, 1.0, 0.0],
            vec![
                actor("Mara", &[(0.0, [0.0, 1.0, 0.0], "")]),
                actor("Elias", &[(0.0, [0.2, 1.0, 0.0], "")]),
            ],
        );
        let one = edit(vec![shot(
            "scenes/c.lscene",
            0.0,
            1.0,
            TransitionKind::Cut,
            0.0,
        )])
        .assemble()
        .unwrap();
        assert!(code(&qa(&one, &[&close], None), "interpenetration") >= 1);

        let mut talk = two_shot();
        talk.score.lines.push(crate::score::Speech {
            time: 1.5,
            speaker: "Mara".into(),
            text: "Hola".into(),
            ..Default::default()
        });
        let info = analyze_wav(&wav(8000, 1, 16, &tone_gap_tone())).unwrap();
        let program = edit(vec![shot(
            "scenes/a.lscene",
            0.0,
            4.0,
            TransitionKind::Cut,
            0.0,
        )])
        .assemble()
        .unwrap();
        let issues = qa(&program, &[&talk], Some((&info, 0.0)));
        assert_eq!(code(&issues, "dialogue_in_silence"), 1, "{issues:?}");
        assert_eq!(code(&issues, "mix_ends_early"), 1);
        let issues = qa(&program, &[&talk], Some((&info, 2.0)));
        assert_eq!(code(&issues, "mix_starts_late"), 1);
        assert_eq!(
            code(&issues, "dialogue_in_silence"),
            1,
            "before the mix starts is silent too"
        );
    }

    #[test]
    fn interchange_is_relative_and_roundtrips() {
        let mut e = sample_edit();
        e.mix = Some(MixImport {
            path: "audio/mix.wav".into(),
            offset: 0.25,
        });
        let p = e.assemble().unwrap();
        let a = two_shot();
        let b = track(1.0, [0.0, 1.0, 0.0], vec![]);
        let info = analyze_wav(&wav(8000, 1, 16, &tone_gap_tone())).unwrap();
        let doc = interchange(&e, &p, &[&a, &a, &b], Some(&info), vec![]);
        assert_eq!(
            (doc.format.as_str(), doc.version, doc.frames, doc.fps),
            (FORMAT, VERSION, 108, 24)
        );
        assert_eq!(doc.timecode_out, "00:00:04:12");
        let s1 = &doc.shots[1];
        assert_eq!(
            (
                s1.record_in_frame,
                s1.record_out_frame,
                s1.transition_frames
            ),
            (36, 84, 12)
        );
        assert!((s1.source_out - 3.0).abs() < 1e-6 && (s1.record_in - 1.5).abs() < 1e-6);
        assert_eq!(s1.timecode_in, "00:00:01:12");
        let audio = doc.audio.as_ref().unwrap();
        assert_eq!(
            (audio.path.as_str(), audio.offset, audio.sample_rate),
            ("audio/mix.wav", 0.25, 8000)
        );
        assert!(doc
            .shots
            .iter()
            .all(|s| !s.scene.starts_with('/') && !s.scene.contains(':')));
        let text = ron::to_string(&doc).unwrap();
        assert_eq!(ron::from_str::<Interchange>(&text).unwrap(), doc);
    }
}
