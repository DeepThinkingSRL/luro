//! Sample-accurate stereo mix shared by interactive playback, WAV and video.
use crate::foley::preset;
use base64::{engine::general_purpose::STANDARD, Engine};
use glam::Vec3;
use luro_core::{
    score::{BedKind, Room, Surface, Theme},
    CinematicTrack, FxKind,
};
use std::{f32::consts::TAU, sync::Arc};

pub const RATE: usize = 44100;
const BLOCK: usize = 441;
fn frame(t: f32) -> usize {
    (t * RATE as f32).round() as usize
}

enum Position {
    Center,
    Point(Vec3),
    Actor(usize),
}
struct Clip {
    start: usize,
    data: Arc<[f32]>,
    gain: f32,
    pos: Position,
    speech: bool,
}

pub struct Mix {
    track: CinematicTrack,
    clips: Vec<Clip>,
    cursor: usize,
    end: usize,
    buf: [f32; BLOCK * 2],
    at: usize,
    n: usize,
    tail: Vec<[f32; 2]>,
    air: [f32; 2],
    rumble: f32,
}
fn noise(i: usize) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9e3779b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85ebca6b);
    (x ^ (x >> 13)) as i32 as f32 / i32::MAX as f32
}
fn step(surface: Surface) -> Arc<[f32]> {
    let (pitch, air, decay, ring) = match surface {
        Surface::Grass => (114., 0.27, 22., 0.),
        Surface::Wood => (174., 0.09, 29., 358.),
        Surface::Stone => (255., 0.17, 38., 625.),
        Surface::Sand => (86., 0.34, 16., 0.),
        Surface::Metal => (174., 0.14, 26., 1175.),
    };
    (0..RATE / 4)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let hit = (TAU * pitch * t * (1. - t * 1.8)).sin() * 0.38 + noise(i) * air;
            (hit * (-decay * t).exp() + 0.088 * (TAU * ring * t).sin() * (-13. * t).exp())
                * (t * 800.).min(1.)
        })
        .collect::<Vec<_>>()
        .into()
}

fn pan(camera: Vec3, right: Vec3, position: Vec3, voice: bool) -> [f32; 2] {
    let offset = position - camera;
    let d = offset.length();
    let x = right.dot(offset.normalize_or_zero()).clamp(-1., 1.) * if voice { 0.58 } else { 0.93 };
    let gain = 1. / (1. + (d - 2.).max(0.) * if voice { 0.038 } else { 0.14 });
    [(1. - x).sqrt() * gain, (1. + x).sqrt() * gain]
}

fn score(theme: Theme, t: f32, tense: f32, battle: f32) -> f32 {
    // Two-second harmonic changes, with a common downbeat across transitions.
    let bar = (t / 2.) as usize;
    let (roots, melody, timbre) = match theme {
        Theme::Loto => (
            [73.416, 58.27, 87.307, 65.406],
            [293.66, 440., 523.25, 392., 349.23, 329.63, 261.63, 220.],
            2.01,
        ),
        Theme::Aurora => (
            [65.406, 98., 110., 87.307],
            [329.63, 392., 523.25, 659.25, 587.33, 493.88, 392., 293.66],
            3.005,
        ),
        Theme::Eclipse => (
            [55., 51.913, 43.654, 41.203],
            [220., 329.63, 261.63, 246.94, 207.65, 293.66, 246.94, 164.81],
            1.502,
        ),
    };
    let bass = roots[bar % 4];
    let phase = t % 2.;
    let beat = t % 0.5;
    let tick = t % 0.25;
    let chord = (phase * 4.).min(1.) * ((2. - phase) * 3.).min(1.);
    let pad = chord
        * ((TAU * bass * phase).sin() * 0.085
            + (TAU * bass * 1.498 * phase).sin() * 0.046
            + (TAU * bass * 2.004 * phase).sin() * 0.039);
    let pitch = melody[(t * 2.) as usize % 8];
    let bell = ((TAU * pitch * beat).sin() + 0.36 * (TAU * pitch * timbre * beat).sin())
        * (-8. * beat).exp()
        * (beat * 142.).min(1.)
        * 0.119;
    let strings =
        (TAU * bass * 2. * tick).sin() * (-13. * tick).exp() * (tick * 210.).min(1.) * 0.15;
    let drum =
        (TAU * (51. * beat + 1.54 * (1. - (-54. * beat).exp()))).sin() * (-10. * beat).exp() * 0.34;
    let hat = noise(frame(t)) * 0.09 * (-50. * tick).exp();
    pad + bell * (1. - 0.76 * tense) + strings * tense + (drum + hat) * battle
}

impl Mix {
    pub fn new(track: &CinematicTrack, start: f32) -> Result<Self, String> {
        track.check_takes()?;
        let mut clips = vec![];
        let s = &track.score;
        for fx in &track.effects {
            let (_, samples) = luro_audio::synthesize_sfx(preset(fx.kind));
            clips.push(Clip {
                start: frame(fx.time),
                data: samples.into(),
                pos: Position::Point(Vec3::from_array(fx.origin)),
                gain: 0.88 * s.effects,
                speech: false,
            });
        }
        for (line, take) in s.lines.iter().zip(&track.takes) {
            let bytes = STANDARD.decode(&take.pcm).map_err(|e| e.to_string())?;
            if bytes.len().abs_diff(frame(take.duration)) > 1 || bytes.len() % 2 != 0 {
                return Err("Invalid voice PCM".into());
            }
            let mut data = Vec::with_capacity(bytes.len());
            let mut last = 0.;
            for pair in bytes.chunks_exact(2) {
                let v = i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.;
                data.extend([(v + last) * 0.5, v]);
                last = v;
            }
            let (pos, gain) = if line.speaker == "Narrator" {
                (Position::Center, s.narration)
            } else {
                (
                    Position::Actor(
                        track
                            .actors
                            .iter()
                            .position(|a| a.target == line.speaker)
                            .ok_or("Unknown speaker")?,
                    ),
                    s.dialogue,
                )
            };
            clips.push(Clip {
                start: frame(line.time),
                data: data.into(),
                gain: gain * line.gain,
                pos,
                speech: true,
            });
        }
        if s.footsteps {
            let foot = step(s.surface);
            for (id, a) in track.actors.iter().enumerate() {
                let mut next = 0.;
                for (i, k) in a.keys.iter().enumerate() {
                    let stride = match k.clip.to_ascii_lowercase().as_str() {
                        "walk" => 0.40,
                        "run" => 0.267,
                        _ => {
                            next = 0.;
                            continue;
                        }
                    };
                    if k.speed <= 0. {
                        continue;
                    }
                    let end = a.keys.get(i + 1).map_or(track.duration(), |k| k.time);
                    let mut time = if next >= k.time && next > 0. {
                        next
                    } else {
                        k.time + 0.07
                    };
                    while time < end {
                        if clips.len() >= 32000 {
                            return Err("Too many footsteps".into());
                        }
                        clips.push(Clip {
                            start: frame(time),
                            data: foot.clone(),
                            gain: s.effects * 0.64,
                            pos: Position::Actor(id),
                            speech: false,
                        });
                        time += stride / k.speed.min(3.);
                    }
                    next = time;
                }
            }
        }
        clips.sort_by_key(|c| c.start);
        let mut snapshot = track.clone();
        snapshot.takes.clear();
        Ok(Self {
            track: snapshot,
            clips,
            cursor: frame(start),
            end: frame(track.duration()),
            buf: [0.; BLOCK * 2],
            at: 0,
            n: 0,
            tail: vec![[0.; 2]; RATE / 2],
            air: [0.; 2],
            rumble: 0.,
        })
    }

    fn block(&mut self) {
        let base = self.cursor;
        let n = (self.end - base).min(BLOCK);
        let t = base as f32 / RATE as f32;
        let s = &self.track.score;
        let Some(cam) = self.track.sample(t) else {
            return;
        };
        let camera = Vec3::from_array(cam.camera_pos);
        let right = (Vec3::from_array(cam.camera_target) - camera)
            .cross(Vec3::Y)
            .normalize_or_zero();
        self.buf.fill(0.);
        let mut duck = 0.0_f32;
        for c in &self.clips {
            if c.start > base + RATE / 8 {
                break;
            }
            let end = c.start + c.data.len();
            if c.speech && c.gain > 0. {
                let lead =
                    (1. + (base as f32 - c.start as f32) / (RATE as f32 * 0.10)).clamp(0., 1.);
                let release =
                    (1. + (end as f32 - base as f32) / (RATE as f32 * 0.27)).clamp(0., 1.);
                duck = duck.max(lead.min(release));
            }
            if c.start >= base + n || end <= base {
                continue;
            }
            let pos = match c.pos {
                Position::Center => None,
                Position::Point(v) => Some(v),
                Position::Actor(i) => self.track.actors[i]
                    .sample(t, Vec3::ONE)
                    .map(|k| k.model.w_axis.truncate()),
            };
            let gains = pos.map_or([1., 1.], |v| pan(camera, right, v, c.speech));
            for i in base.max(c.start)..(base + n).min(end) {
                let v = c.data[i - c.start] * c.gain;
                self.buf[(i - base) * 2] += v * gains[0];
                self.buf[(i - base) * 2 + 1] += v * gains[1];
            }
        }
        let mut energy = 0.0f32;
        for fx in &self.track.effects {
            if matches!(
                fx.kind,
                FxKind::Lightning | FxKind::Nova | FxKind::Slash | FxKind::Impact
            ) {
                energy = energy.max((1. - ((t - fx.time) / 1.55).abs()).max(0.));
            }
        }
        let mut layers = [0.; 8];
        for bed in &s.beds {
            if t + 0.01 < bed.time || t >= bed.time + bed.duration {
                continue;
            }
            let dt = t + 0.005 - bed.time;
            let gain = bed.gain * (dt.min(bed.duration - dt) / bed.fade.max(0.01)).clamp(0., 1.);
            match bed.kind {
                BedKind::Adaptive => {
                    layers[0] += gain;
                    layers[1] += gain * (energy * 1.8).min(1.);
                    layers[2] += gain * energy;
                }
                BedKind::Calm => layers[0] += gain,
                BedKind::Tension => {
                    layers[0] += gain;
                    layers[1] += gain;
                }
                BedKind::Combat => {
                    layers[0] += gain;
                    layers[1] += gain;
                    layers[2] += gain;
                }
                BedKind::Wind => layers[3] += gain,
                BedKind::Rain => layers[4] += gain,
                BedKind::Storm => {
                    layers[4] += gain;
                    layers[3] += gain;
                    layers[5] += gain;
                }
                BedKind::Nature => {
                    layers[6] += gain;
                    layers[3] += gain * 0.45;
                }
            }
        }
        let [music, tense, fight, wind, rain, storm, birds, _] = layers;
        let (delay, feedback, wet) = match s.room {
            Room::Outdoors => (3473, 0.08, 0.027),
            Room::Interior => (1579, 0.39, 0.19),
            Room::Cave => (7169, 0.61, 0.33),
        };
        for j in 0..n {
            let i = base + j;
            let t = i as f32 / RATE as f32;
            let fade = ((self.end - i) as f32 / 500.).min(1.);
            let bed = if music > 0. {
                music
                    * s.music
                    * (1. - duck * (1. - s.duck))
                    * score(s.theme, t, tense / music, fight / music)
            } else {
                0.
            };
            let mut field = 0.;
            if storm > 0. {
                let dt = (t + 6.) % 7.5;
                self.rumble += 0.012 * (noise(i + 358) - self.rumble);
                field +=
                    storm * (-1.3 * dt).exp() * (self.rumble * 2. + 0.125 * (TAU * 47. * dt).sin());
            }
            if birds > 0. {
                let chirp = (t + 1.65) % 2.73;
                if chirp < 0.41 {
                    let u = chirp % 0.207;
                    field += birds
                        * (TAU * (1820. * u + 2250. * u * u)).sin()
                        * 0.043
                        * (15.1 * u).sin().powi(4);
                }
            }
            let k = i % self.tail.len();
            for ch in 0..2 {
                let raw = noise(i * 2 + ch);
                self.air[ch] += 0.032 * (raw - self.air[ch]);
                let ambient = s.ambience
                    * (field
                        + wind * self.air[ch] * (0.21 + 0.11 * (1.73 * t).sin())
                        + rain * (raw * 0.037 + self.air[ch] * 0.09));
                let echo =
                    self.tail[(k + self.tail.len() - delay - 193 * ch) % self.tail.len()][1 - ch];
                let dry = self.buf[j * 2 + ch];
                self.tail[k][ch] = dry + feedback * echo;
                self.buf[j * 2 + ch] = (dry + echo * wet + bed + ambient).tanh() * fade * 0.93;
            }
        }
        self.at = 0;
        self.n = n * 2;
        self.cursor += n;
    }
}
impl Iterator for Mix {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.at == self.n {
            if self.cursor >= self.end {
                return None;
            }
            self.block();
            if self.at == self.n {
                return None;
            }
        }
        let sample = self.buf[self.at];
        self.at += 1;
        Some(sample)
    }
}
pub fn sync(
    audio: &mut luro_audio::AudioEngine,
    track: &CinematicTrack,
    time: f32,
    dt: f32,
) -> f32 {
    if !track.has_audio() || !audio.has_output() {
        audio.stop_movie();
        return time + dt;
    }
    if let Some(position) = audio.movie_position() {
        return position.max(time).min(time + 0.15);
    }
    if let Ok(mix) = Mix::new(track, time) {
        audio.start_movie(mix, time);
    }
    time + dt
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::score::{Bed, Speech, Take};
    use luro_core::{ActorKey, ActorTrack};

    fn with_music() -> CinematicTrack {
        let mut track = CinematicTrack::preset_boss_reveal();
        track.score.beds.push(Bed {
            kind: BedKind::Calm,
            time: 0.,
            duration: 1.,
            fade: 0.02,
            gain: 1.,
        });
        track
    }
    #[test]
    fn panning_moves_with_camera_and_drops_with_distance() {
        let left = pan(Vec3::ZERO, Vec3::X, -Vec3::X, false);
        let right = pan(Vec3::ZERO, -Vec3::X, -Vec3::X, false);
        let distant = pan(Vec3::ZERO, Vec3::X, -Vec3::X * 18., false);
        assert!(left[0] > left[1] && left[0] == right[1] && left[0] > distant[0]);
    }
    #[test]
    fn voices_duck_music_and_expired_takes_are_rejected() {
        let mut t = with_music();
        let clean = Mix::new(&t, 0.).unwrap().take(RATE * 2).collect::<Vec<_>>();
        let line = Speech {
            time: 0.2,
            text: "Hola".into(),
            ..Default::default()
        };
        t.takes.push(Take {
            text: line.text.clone(),
            duration: 0.3,
            phones: vec![],
            pcm: STANDARD.encode(vec![0u8; 13230]),
            key: t.score.key(&line),
        });
        t.score.lines.push(line);
        let mixed = Mix::new(&t, 0.).unwrap().take(RATE * 2).collect::<Vec<_>>();
        let power = |v: &[f32], s: usize| v[s..s + 2048].iter().map(|x| x * x).sum::<f32>();
        assert!(power(&mixed, 27000) < power(&clean, 27000) * 0.09);
        assert_eq!(power(&mixed, 75000), power(&clean, 75000));
        t.score.lines[0].gain = 0.7;
        assert!(t.check_takes().is_ok());
        t.score.lines[0].text = "Changed".into();
        assert!(Mix::new(&t, 0.).is_err());
    }
    #[test]
    fn different_surfaces_rooms_and_themes_change_the_audio() {
        let mut t = with_music();
        let render =
            |t: &CinematicTrack| Mix::new(t, 0.).unwrap().take(RATE / 2).collect::<Vec<_>>();
        let music = render(&t);
        t.score.theme = Theme::Eclipse;
        assert_ne!(music, render(&t));
        t.score.beds.clear();
        t.actors.push(ActorTrack {
            target: "Actor".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0.; 3],
                yaw: 0.,
                clip: "Run".into(),
                speed: 1.,
                ease: false,
            }],
        });
        assert!(render(&t).iter().all(|v| *v == 0.));
        t.score.footsteps = true;
        let steps = render(&t);
        assert_eq!(steps, render(&t));
        t.score.surface = Surface::Metal;
        let metal = render(&t);
        assert_ne!(steps, metal);
        t.score.room = Room::Cave;
        assert_ne!(metal, render(&t));
    }
}
