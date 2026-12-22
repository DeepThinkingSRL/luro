//! 2D/3D Audio Engine (`rodio`) + Dark-Fantasy Acoustic `.wav` Bank + 3-Layer Adaptive Music Mixer.

pub mod dark_fantasy_bank;
pub use dark_fantasy_bank::{ensure_dark_fantasy_audio_bank, write_wav_pcm16};

use glam::Vec3;
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioBus {
    Master,
    Music,
    Sfx,
    Ui,
    Ambience,
    Voice,
}

/// Priority level for queued Sovereign/Card voice lines (prevents overlapping speech).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum VoicePriority {
    Low = 0,
    Normal = 1,
    High = 2,
    Interrupt = 3,
}

/// Queued voice line request (supports `.ogg` Vorbis, `.wav`, or subtitle-only duration fallback).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceCueRequest {
    pub cue_id: String,
    pub clip_uri: String,
    pub subtitle_key: String,
    pub duration_secs: f32,
    pub priority: VoicePriority,
    pub volume: f32,
}

/// Combat intensity tier driving adaptive layered music stems (Eternum GDD Chapter 15.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CombatIntensity {
    CalmMenu,
    Opening,
    MidBattle,
    ClimaxLowHp,
    Victory,
}

/// Smoothed stem gains `(0.0..=1.0)` for adaptive multi-layer music playback.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveStemGains {
    pub base_pad: f32,
    pub percussion_pulse: f32,
    pub epic_lead: f32,
}

impl Default for AdaptiveStemGains {
    fn default() -> Self {
        Self {
            base_pad: 1.0,
            percussion_pulse: 0.0,
            epic_lead: 0.0,
        }
    }
}

/// Non-overlapping prioritized Voice Queue + Adaptive Music Stem Mixer.
#[derive(Debug, Clone, Default)]
pub struct AdaptiveAudioDirector {
    pub intensity: Option<CombatIntensity>,
    pub current_stems: AdaptiveStemGains,
    pub active_voice: Option<(VoiceCueRequest, f32)>,
    pub voice_queue: Vec<VoiceCueRequest>,
}

impl AdaptiveAudioDirector {
    /// Computes target combat intensity from Sovereign health ratio (`0.0..=1.0`) and turn number.
    pub fn update_combat_state(&mut self, min_sovereign_hp_ratio: f32, turn_number: u32, dt: f32) {
        let target_mode = if min_sovereign_hp_ratio <= 0.35 {
            CombatIntensity::ClimaxLowHp
        } else if turn_number >= 5 {
            CombatIntensity::MidBattle
        } else if turn_number >= 1 {
            CombatIntensity::Opening
        } else {
            CombatIntensity::CalmMenu
        };
        self.intensity = Some(target_mode);
        let goal = match target_mode {
            CombatIntensity::CalmMenu => AdaptiveStemGains { base_pad: 1.0, percussion_pulse: 0.0, epic_lead: 0.0 },
            CombatIntensity::Opening => AdaptiveStemGains { base_pad: 1.0, percussion_pulse: 0.45, epic_lead: 0.1 },
            CombatIntensity::MidBattle => AdaptiveStemGains { base_pad: 0.9, percussion_pulse: 0.85, epic_lead: 0.6 },
            CombatIntensity::ClimaxLowHp => AdaptiveStemGains { base_pad: 0.85, percussion_pulse: 1.0, epic_lead: 1.0 },
            CombatIntensity::Victory => AdaptiveStemGains { base_pad: 1.0, percussion_pulse: 0.25, epic_lead: 0.8 },
        };
        let s = (dt.max(0.0) * 3.0).min(1.0);
        self.current_stems.base_pad += (goal.base_pad - self.current_stems.base_pad) * s;
        self.current_stems.percussion_pulse +=
            (goal.percussion_pulse - self.current_stems.percussion_pulse) * s;
        self.current_stems.epic_lead += (goal.epic_lead - self.current_stems.epic_lead) * s;
    }

    /// Enqueues a voice line without overlapping currently speaking characters (`Interrupt` preempts immediately).
    pub fn enqueue_voice(&mut self, req: VoiceCueRequest) {
        if req.priority == VoicePriority::Interrupt {
            self.active_voice = Some((req, 0.0));
            return;
        }
        if self.active_voice.is_none() && self.voice_queue.is_empty() {
            self.active_voice = Some((req, 0.0));
        } else {
            self.voice_queue.push(req);
            self.voice_queue.sort_by(|a, b| b.priority.cmp(&a.priority));
        }
    }

    /// Advances the active voice timer and promotes the highest-priority waiting cue when finished.
    /// Returns `Some(cue)` whenever a new voice line starts playing.
    pub fn tick_voices(&mut self, dt: f32) -> Option<VoiceCueRequest> {
        if let Some((ref cur, ref mut elapsed)) = self.active_voice {
            *elapsed += dt.max(0.0);
            if *elapsed >= cur.duration_secs.max(0.1) {
                self.active_voice = None;
            }
        }
        if self.active_voice.is_none() && !self.voice_queue.is_empty() {
            let next = self.voice_queue.remove(0);
            self.active_voice = Some((next.clone(), 0.0));
            return Some(next);
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProceduralSfxPreset {
    Jump,
    CoinPickup,
    LaserHit,
    Footstep,
    UiClick,
    SwordSlash,
    EnemyHit,
    PlayerHurt,
    VictoryFanfare,
    ShieldParry,
    CrateBreak,
    Nova,
    Lightning,
    Charge,
    Dash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmbientMusicMood {
    Adventure,
    NeonArena,
    Dungeon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaySoundRequest {
    pub clip_uri: String,
    pub bus: AudioBus,
    pub volume: f32,
    pub spatial_position: Option<Vec3>,
}

/// Synthesizes crisp PCM audio samples deterministically at 44.1 kHz (0 AI tokens, 0 external files).
pub fn synthesize_sfx(preset: ProceduralSfxPreset) -> (u32, Vec<f32>) {
    let sample_rate = 44_100u32;
    let duration_s = match preset {
        ProceduralSfxPreset::Jump => 0.18,
        ProceduralSfxPreset::CoinPickup => 0.24,
        ProceduralSfxPreset::LaserHit => 0.16,
        ProceduralSfxPreset::Footstep => 0.08,
        ProceduralSfxPreset::UiClick => 0.05,
        ProceduralSfxPreset::SwordSlash => 0.19,
        ProceduralSfxPreset::EnemyHit => 0.14,
        ProceduralSfxPreset::PlayerHurt => 0.26,
        ProceduralSfxPreset::VictoryFanfare => 0.68,
        ProceduralSfxPreset::ShieldParry => 0.34,
        ProceduralSfxPreset::CrateBreak => 0.22,
        ProceduralSfxPreset::Nova => 1.28,
        ProceduralSfxPreset::Lightning => 0.61,
        ProceduralSfxPreset::Charge => 1.05,
        ProceduralSfxPreset::Dash => 0.31,
    };

    let count = (sample_rate as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(count);
    let mut phase = 0.0f32;
    let mut rng_state = 0x1234_5678u32;

    let mut air = 0.0;
    for i in 0..count {
        let t = i as f32 / count as f32;
        let env = (1.0 - t).powf(1.6);

        let sample = match preset {
            ProceduralSfxPreset::Jump => {
                let freq = 220.0 + 520.0 * t;
                phase += TAU * freq / sample_rate as f32;
                (if phase.sin() >= 0.0 { 0.35 } else { -0.35 }) * env
            }
            ProceduralSfxPreset::CoinPickup => {
                let freq = if t < 0.38 { 987.77 } else { 1318.51 }; // B5 -> E6
                phase += TAU * freq / sample_rate as f32;
                phase.sin() * 0.4 * env
            }
            ProceduralSfxPreset::LaserHit => {
                let freq = 880.0 * (1.0 - 0.78 * t);
                phase += TAU * freq / sample_rate as f32;
                ((phase / TAU).fract() * 2.0 - 1.0) * 0.35 * env
            }
            ProceduralSfxPreset::Footstep => {
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((rng_state >> 16) as f32 / 32768.0) - 1.0;
                noise * 0.28 * (1.0 - t).powf(2.5)
            }
            ProceduralSfxPreset::UiClick => {
                phase += TAU * 1200.0 / sample_rate as f32;
                phase.sin() * 0.3 * (1.0 - t).powf(3.0)
            }
            ProceduralSfxPreset::SwordSlash => {
                // Crisp metallic whoosh: downward pitch sweep + filtered air noise
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((rng_state >> 16) as f32 / 32768.0) - 1.0;
                let freq = 640.0 * (1.0 - 0.65 * t) + 180.0;
                phase += TAU * freq / sample_rate as f32;
                let blade = phase.sin() * 0.25 + noise * 0.30 * (1.0 - t);
                blade * (t * 14.0).min(1.0) * (1.0 - t).powf(1.3)
            }
            ProceduralSfxPreset::Nova | ProceduralSfxPreset::Lightning | ProceduralSfxPreset::Dash => {
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((rng_state >> 16) as f32 / 32768.0) - 1.0;
                air += (noise - air) * (0.036 + 0.2 * (1.0 - t).powi(9));
                phase += TAU * (48.0 + 148.0 * (-22.0 * t).exp()) / sample_rate as f32;
                let body = phase.sin() + 0.25 * (phase * 2.05).sin();
                let attack = (t * 240.0).min(1.0);
                match preset {
                    ProceduralSfxPreset::Nova => (0.48 * body + 0.77 * air) * env * attack,
                    ProceduralSfxPreset::Lightning => {
                        let crack = (t * 48.0).fract();
                        (0.3 * body + 0.5 * air + 0.54 * noise * (-7.0 * crack).exp()) * env * attack
                    }
                    _ => air * 1.7 * (t * 7.0).min(1.0) * env,
                }
            }
            ProceduralSfxPreset::Charge => {
                phase += TAU * (122.0 + 198.0 * t * t) / sample_rate as f32;
                let swell = (t * std::f32::consts::PI).sin();
                (phase.sin() + 0.55 * (phase * 1.504).sin() + 0.26 * (phase * 3.0).sin()) * 0.19 * swell
            }
            ProceduralSfxPreset::EnemyHit => {
                // Punchy impact thud + crisp harmonic click
                let freq = 180.0 * (1.0 - 0.6 * t) + 55.0;
                phase += TAU * freq / sample_rate as f32;
                (phase.sin() * 0.55 + (phase * 2.5).sin() * 0.18) * (1.0 - t).powf(2.0)
            }
            ProceduralSfxPreset::PlayerHurt => {
                // Low warning buzz descending
                let freq = 240.0 - 135.0 * t;
                phase += TAU * freq / sample_rate as f32;
                let saw = (phase / TAU).fract() * 2.0 - 1.0;
                saw * 0.42 * (1.0 - t).powf(1.4)
            }
            ProceduralSfxPreset::ShieldParry => {
                // Resonant golden metallic clang + harmonic bell shimmer
                let f1 = 1120.0 + 180.0 * (1.0 - t);
                phase += TAU * f1 / sample_rate as f32;
                let ring = phase.sin() * 0.42
                    + (phase * 1.52).sin() * 0.26
                    + (phase * 2.74).sin() * 0.16;
                let spark = if t < 0.08 { (1.0 - t / 0.08) * 0.25 } else { 0.0 };
                (ring + spark) * (1.0 - t).powf(1.4)
            }
            ProceduralSfxPreset::CrateBreak => {
                // Crisp wooden splinter crunch (burst noise + low wood snap)
                rng_state = rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = ((rng_state >> 16) as f32 / 32768.0) - 1.0;
                let freq = 165.0 * (1.0 - 0.55 * t) + 75.0;
                phase += TAU * freq / sample_rate as f32;
                (noise * 0.48 + phase.sin() * 0.35) * (1.0 - t).powf(2.1)
            }
            ProceduralSfxPreset::VictoryFanfare => {
                // C5 -> E5 -> G5 -> C6 heroic arpeggio
                let freq = if t < 0.22 {
                    523.25
                } else if t < 0.44 {
                    659.25
                } else if t < 0.66 {
                    783.99
                } else {
                    1046.50
                };
                phase += TAU * freq / sample_rate as f32;
                (phase.sin() * 0.34 + (phase * 2.0).sin() * 0.12) * (1.0 - t * 0.65)
            }
        };
        samples.push(sample);
    }

    (sample_rate, samples)
}

/// Synthesizes a seamless 4-second procedural ambient soundtrack loop at 22.05 kHz (0 AI tokens!).
pub fn synthesize_ambient_loop(mood: AmbientMusicMood) -> (u32, Vec<f32>) {
    let sample_rate = 22_050u32;
    let duration_s = 4.0f32;
    let count = (sample_rate as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(count);

    let chords: &[[f32; 3]] = match mood {
        AmbientMusicMood::Adventure => &[
            [261.63, 329.63, 392.00], // C major
            [220.00, 261.63, 329.63], // A minor
            [174.61, 220.00, 261.63], // F major
            [196.00, 246.94, 293.66], // G major
        ],
        AmbientMusicMood::NeonArena => &[
            [130.81, 196.00, 311.13], // Cm synth pad
            [116.54, 174.61, 293.66], // Bb
            [103.83, 155.56, 261.63], // Ab
            [98.00, 146.83, 246.94],  // G
        ],
        AmbientMusicMood::Dungeon => &[
            [146.83, 220.00, 261.63], // Dm7
            [130.81, 196.00, 233.08], // Cm7
            [116.54, 174.61, 220.00], // Bbmaj7
            [110.00, 164.81, 220.00], // Am
        ],
    };

    for i in 0..count {
        let t = i as f32 / sample_rate as f32;
        let chord_idx = ((t / 1.0) as usize).min(chords.len() - 1);
        let chord = chords[chord_idx];
        let local_t = t.fract();
        let pad_env = (local_t * 4.0).min(1.0) * ((1.0 - local_t) * 4.0).min(1.0);
        let pad = (TAU * chord[0] * t).sin() * 0.08
            + (TAU * chord[1] * t).sin() * 0.06
            + (TAU * chord[2] * t).sin() * 0.05;
        // Soft pulsing bass/arp
        let pulse_step = ((t * 4.0) as usize) % 3;
        let arp_freq = chord[pulse_step] * if matches!(mood, AmbientMusicMood::NeonArena) { 1.0 } else { 2.0 };
        let arp_env = (1.0 - (t * 4.0).fract()).powf(2.4);
        let arp = (TAU * arp_freq * t).sin() * 0.055 * arp_env;
        // Seamless loop crossfade edges
        let loop_fade = (t * 10.0).min(1.0) * ((duration_s - t) * 10.0).min(1.0);
        samples.push((pad * (0.45 + 0.55 * pad_env) + arp) * loop_fade);
    }

    (sample_rate, samples)
}

struct MovieStream<I>(I);
impl<I:Iterator<Item=f32>> Iterator for MovieStream<I>{
    type Item=f32;
    fn next(&mut self)->Option<f32>{self.0.next()}
}
impl<I:Iterator<Item=f32>> rodio::Source for MovieStream<I>{
    fn current_frame_len(&self)->Option<usize>{None}
    fn channels(&self)->u16{2}
    fn sample_rate(&self)->u32{44100}
    fn total_duration(&self)->Option<std::time::Duration>{None}
}

pub struct AudioEngine {
    pub muted: bool,
    pub master_volume: f32,
    pub bus_volumes: HashMap<AudioBus, f32>,
    pub played_count: u64,
    pub music_playing: bool,
    pub director: AdaptiveAudioDirector,
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
    music_sink: Option<Sink>,
    music_stem_sinks: [Option<Sink>; 3],
    voice_sink: Option<Sink>,
    movie_sink: Option<(Sink,f32)>,
    file_cache: HashMap<String, Arc<Vec<u8>>>,
    pitch_rng: u32,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new_silent()
    }
}

fn default_bus_volumes() -> HashMap<AudioBus, f32> {
    HashMap::from([
        (AudioBus::Master, 1.0),
        (AudioBus::Music, 0.45),
        (AudioBus::Sfx, 0.85),
        (AudioBus::Ui, 0.75),
        (AudioBus::Ambience, 0.55),
        (AudioBus::Voice, 0.95),
    ])
}

impl AudioEngine {
    pub fn has_output(&self)->bool {self.handle.is_some()&&!self.muted}
    pub fn start_movie(&mut self,stream:impl Iterator<Item=f32>+Send+'static,start:f32){
        self.stop_movie();
        let Some(handle)=&self.handle else{return};
        if let Ok(sink)=Sink::try_new(handle){
            sink.set_volume(self.master_volume);
            if let Some(music)=&self.music_sink{music.pause();}
            sink.append(MovieStream(stream));
            self.movie_sink=Some((sink,start));
        }
    }
    pub fn movie_position(&self)->Option<f32>{
        self.movie_sink.as_ref().map(|(s,start)|if s.empty(){f32::MAX}else{start+s.get_pos().as_secs_f32()})
    }
    pub fn stop_movie(&mut self){
        if let Some((s,_))=self.movie_sink.take(){
            s.stop();
            if let Some(music)=&self.music_sink{music.play();}
        }
    }

    /// Initializes audio hardware if available; degrades safely in headless environments.
    pub fn new_with_hardware() -> Self {
        match OutputStream::try_default() {
            Ok((stream, handle)) => Self {
                muted: false,
                master_volume: 0.75,
                bus_volumes: default_bus_volumes(),
                played_count: 0,
                music_playing: false,
                director: AdaptiveAudioDirector::default(),
                _stream: Some(stream),
                handle: Some(handle),
                music_sink: None,
                music_stem_sinks: [None, None, None],
                movie_sink: None,
                voice_sink: None,
                file_cache: HashMap::new(),
                pitch_rng: 0x5EED_CAFE,
            },
            Err(_) => Self::new_silent(),
        }
    }

    pub fn new_silent() -> Self {
        Self {
            muted: false,
            master_volume: 0.75,
            bus_volumes: default_bus_volumes(),
            played_count: 0,
            music_playing: false,
            director: AdaptiveAudioDirector::default(),
            _stream: None,
            handle: None,
            music_sink: None,
            music_stem_sinks: [None, None, None],
            voice_sink: None,
            movie_sink: None,
            file_cache: HashMap::new(),
            pitch_rng: 0x5EED_CAFE,
        }
    }

    pub fn set_bus_volume(&mut self, bus: AudioBus, volume: f32) {
        let clamped = volume.clamp(0.0, 1.5);
        self.bus_volumes.insert(bus, clamped);
        if bus == AudioBus::Master {
            self.master_volume = clamped;
            if let Some((sink,_))=&self.movie_sink {sink.set_volume(clamped);}
        }
        if let Some(sink) = &self.music_sink {
            sink.set_volume(self.effective_bus_gain(AudioBus::Music));
        }
    }

    pub fn effective_bus_gain(&self, bus: AudioBus) -> f32 {
        if self.muted {
            return 0.0;
        }
        let bus_vol = self.bus_volumes.get(&bus).copied().unwrap_or(1.0);
        (self.master_volume * bus_vol).clamp(0.0, 1.5)
    }

    pub fn start_ambient_music(&mut self, mood: AmbientMusicMood) {
        self.stop_music();
        self.music_playing = true;
        let Some(handle) = &self.handle else { return };
        let (sr, samples) = synthesize_ambient_loop(mood);
        if let Ok(sink) = Sink::try_new(handle) {
            sink.set_volume(self.effective_bus_gain(AudioBus::Music));
            sink.append(SamplesBuffer::new(1, sr, samples).repeat_infinite());
            self.music_sink = Some(sink);
        }
    }

    pub fn stop_music(&mut self) {
        self.music_playing = false;
        if let Some(sink) = self.music_sink.take() {
            sink.stop();
        }
        for slot in &mut self.music_stem_sinks {
            if let Some(s) = slot.take() {
                s.stop();
            }
        }
    }

    /// Starts synchronized 3-layer adaptive music stems (`.wav`/`.ogg`) mixed live by `AdaptiveAudioDirector`.
    pub fn start_adaptive_music_stems(
        &mut self,
        base_pad_path: &str,
        percussion_path: &str,
        epic_lead_path: &str,
    ) -> bool {
        self.stop_music();
        self.music_playing = true;
        let Some(handle) = &self.handle else { return false };
        let paths = [base_pad_path, percussion_path, epic_lead_path];
        let gains = [
            self.director.current_stems.base_pad,
            self.director.current_stems.percussion_pulse,
            self.director.current_stems.epic_lead,
        ];
        let bus_gain = self.effective_bus_gain(AudioBus::Music);
        let mut loaded_any = false;
        for i in 0..3 {
            if let Ok(bytes) = std::fs::read(paths[i]) {
                let arc = Arc::new(bytes);
                if let Ok(source) = Decoder::new(Cursor::new(arc.as_ref().clone())) {
                    if let Ok(sink) = Sink::try_new(handle) {
                        sink.set_volume((gains[i] * bus_gain).clamp(0.0, 1.5));
                        sink.append(source.repeat_infinite());
                        self.music_stem_sinks[i] = Some(sink);
                        loaded_any = true;
                    }
                }
            }
        }
        loaded_any
    }

    /// Plays a `.wav`/`.ogg` audio clip with memory caching + subtle organic pitch/volume jitter
    /// (`pitch_jitter = 0.06` varies playback speed in `0.94..=1.06` to eliminate ear fatigue!).
    pub fn play_audio_file_pitched(
        &mut self,
        path: &str,
        bus: AudioBus,
        volume: f32,
        pitch_jitter: f32,
    ) -> bool {
        self.played_count += 1;
        if self.muted {
            return false;
        }
        let Some(handle) = &self.handle else { return false };
        let data = if let Some(cached) = self.file_cache.get(path) {
            cached.clone()
        } else {
            let Ok(raw) = std::fs::read(path) else { return false };
            let arc = Arc::new(raw);
            self.file_cache.insert(path.to_string(), arc.clone());
            arc
        };
        let Ok(source) = Decoder::new(Cursor::new(data.as_ref().clone())) else {
            return false;
        };
        let Ok(sink) = Sink::try_new(handle) else { return false };

        self.pitch_rng = self.pitch_rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let rand_unit = ((self.pitch_rng >> 16) as f32 / 32768.0) - 1.0; // -1..1
        let speed = (1.0 + rand_unit * pitch_jitter.clamp(0.0, 0.25)).clamp(0.75, 1.25);
        let vol_jitter = 1.0 + rand_unit * (pitch_jitter * 0.5).clamp(0.0, 0.12);
        let gain = (volume * vol_jitter * self.effective_bus_gain(bus)).clamp(0.0, 1.5);
        sink.set_speed(speed);
        sink.set_volume(gain);
        sink.append(source);
        if bus == AudioBus::Voice {
            if let Some(prev) = self.voice_sink.take() {
                prev.stop();
            }
            self.voice_sink = Some(sink);
        } else {
            sink.detach();
        }
        true
    }

    pub fn play(&mut self, request: PlaySoundRequest) {
        if self.muted {
            return;
        }
        self.played_count += 1;

        let Some(handle) = &self.handle else { return };
        let gain = (request.volume * self.effective_bus_gain(request.bus)).clamp(0.0, 1.5);
        if let Ok(file) = File::open(&request.clip_uri) {
            if let Ok(source) = Decoder::new(BufReader::new(file)) {
                if let Ok(sink) = Sink::try_new(handle) {
                    sink.set_volume(gain);
                    sink.append(source);
                    sink.detach();
                }
            }
        }
    }

    /// Streams an `.ogg` (Vorbis) or `.wav` audio file directly on the chosen `AudioBus`.
    pub fn play_audio_file(&mut self, path: &str, bus: AudioBus, volume: f32) -> bool {
        self.played_count += 1;
        if self.muted {
            return false;
        }
        let Some(handle) = &self.handle else { return false };
        let Ok(file) = File::open(path) else { return false };
        let Ok(source) = Decoder::new(BufReader::new(file)) else { return false };
        let Ok(sink) = Sink::try_new(handle) else { return false };
        let gain = (volume * self.effective_bus_gain(bus)).clamp(0.0, 1.5);
        sink.set_volume(gain);
        sink.append(source);
        if bus == AudioBus::Voice {
            if let Some(prev) = self.voice_sink.take() {
                prev.stop();
            }
            self.voice_sink = Some(sink);
        } else {
            sink.detach();
        }
        true
    }

    /// Enqueues a non-overlapping voice cue (`.ogg`/`.wav`) and triggers playback if channel is free.
    pub fn enqueue_voice_cue(&mut self, cue: VoiceCueRequest) {
        let was_idle = self.director.active_voice.is_none();
        let is_interrupt = cue.priority == VoicePriority::Interrupt;
        let clip = cue.clip_uri.clone();
        let vol = cue.volume;
        self.director.enqueue_voice(cue);
        if (was_idle || is_interrupt) && !clip.is_empty() {
            self.play_audio_file(&clip, AudioBus::Voice, vol);
        }
    }

    /// Advances the adaptive music stem controller, live 3-layer stem gains, and non-overlapping voice queue.
    pub fn tick_adaptive(&mut self, dt: f32, min_sovereign_hp_ratio: f32, turn_number: u32) {
        self.director
            .update_combat_state(min_sovereign_hp_ratio, turn_number, dt);
        let bus_gain = self.effective_bus_gain(AudioBus::Music);
        let gains = [
            self.director.current_stems.base_pad,
            self.director.current_stems.percussion_pulse,
            self.director.current_stems.epic_lead,
        ];
        for i in 0..3 {
            if let Some(sink) = &self.music_stem_sinks[i] {
                sink.set_volume((gains[i] * bus_gain).clamp(0.0, 1.5));
            }
        }
        if let Some(next_voice) = self.director.tick_voices(dt) {
            if !next_voice.clip_uri.is_empty() {
                self.play_audio_file(&next_voice.clip_uri, AudioBus::Voice, next_voice.volume);
            }
        }
    }

    pub fn play_procedural(&mut self, preset: ProceduralSfxPreset, volume: f32) {
        if self.muted {
            return;
        }
        self.played_count += 1;

        let bus = match preset {
            ProceduralSfxPreset::UiClick => AudioBus::Ui,
            _ => AudioBus::Sfx,
        };
        let Some(handle) = &self.handle else { return };
        let (sample_rate, samples) = synthesize_sfx(preset);
        if let Ok(sink) = Sink::try_new(handle) {
            sink.set_volume((volume * self.effective_bus_gain(bus)).clamp(0.0, 1.5));
            sink.append(SamplesBuffer::new(1, sample_rate, samples));
            sink.detach();
        }
    }

    /// Plays a procedural 3D spatial sound with smooth distance attenuation and stereo L/R panning
    /// relative to the listener's world position and right vector.
    pub fn play_procedural_3d(
        &mut self,
        preset: ProceduralSfxPreset,
        listener_pos: Vec3,
        listener_right: Vec3,
        source_pos: Vec3,
        max_distance: f32,
        volume: f32,
    ) {
        if self.muted {
            return;
        }
        let (gain_l, gain_r) =
            compute_spatial_stereo_gains(listener_pos, listener_right, source_pos, max_distance);
        if gain_l <= 0.001 && gain_r <= 0.001 {
            return;
        }
        self.played_count += 1;

        let Some(handle) = &self.handle else { return };
        let (sample_rate, mono) = synthesize_sfx(preset);
        let mut stereo = Vec::with_capacity(mono.len() * 2);
        for s in mono {
            stereo.push(s * gain_l);
            stereo.push(s * gain_r);
        }
        if let Ok(sink) = Sink::try_new(handle) {
            sink.set_volume((volume * self.effective_bus_gain(AudioBus::Sfx)).clamp(0.0, 1.5));
            sink.append(SamplesBuffer::new(2, sample_rate, stereo));
            sink.detach();
        }
    }
}

/// Computes equal-power stereo `(left_gain, right_gain)` from a 3D listener and source position.
pub fn compute_spatial_stereo_gains(
    listener_pos: Vec3,
    listener_right: Vec3,
    source_pos: Vec3,
    max_distance: f32,
) -> (f32, f32) {
    let delta = source_pos - listener_pos;
    let dist = delta.length();
    let max_d = max_distance.max(0.5);
    if dist >= max_d {
        return (0.0, 0.0);
    }
    let atten = (1.0 - dist / max_d).powf(1.8);
    let dir = if dist > 1e-4 {
        delta / dist
    } else {
        Vec3::ZERO
    };
    let pan = dir.dot(listener_right.normalize_or_zero()).clamp(-1.0, 1.0); // -1 left, +1 right
    let angle = (pan + 1.0) * 0.25 * std::f32::consts::PI;
    (angle.cos() * atten, angle.sin() * atten)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_sfx_synthesizes_valid_pcm_samples() {
        let (sr, samples) = synthesize_sfx(ProceduralSfxPreset::CoinPickup);
        assert_eq!(sr, 44_100);
        assert!(samples.len() > 5_000);
        assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }

    #[test]
    fn spatial_3d_audio_pans_right_and_attenuates_beyond_max_distance() {
        let (l, r) = compute_spatial_stereo_gains(Vec3::ZERO, Vec3::X, Vec3::new(5.0, 0.0, 0.0), 20.0);
        assert!(r > l * 2.0, "Sound to the right should have higher right gain: L={l}, R={r}");
        let (far_l, far_r) = compute_spatial_stereo_gains(Vec3::ZERO, Vec3::X, Vec3::new(30.0, 0.0, 0.0), 20.0);
        assert_eq!(far_l, 0.0);
        assert_eq!(far_r, 0.0);
    }

    #[test]
    fn combat_sfx_ambient_music_and_bus_mixer_work() {
        for preset in [
            ProceduralSfxPreset::SwordSlash,
            ProceduralSfxPreset::EnemyHit,
            ProceduralSfxPreset::PlayerHurt,
            ProceduralSfxPreset::VictoryFanfare,
        ] {
            let (sr, samples) = synthesize_sfx(preset);
            assert_eq!(sr, 44_100);
            assert!(!samples.is_empty());
            assert!(samples.iter().all(|s| s.is_finite() && s.abs() <= 1.2));
        }
        let (msr, music) = synthesize_ambient_loop(AmbientMusicMood::Adventure);
        assert_eq!(msr, 22_050);
        assert!(music.len() > 80_000);

        let mut engine = AudioEngine::new_silent();
        engine.set_bus_volume(AudioBus::Music, 0.5);
        engine.set_bus_volume(AudioBus::Master, 0.8);
        assert!((engine.effective_bus_gain(AudioBus::Music) - 0.4).abs() < 1e-4);
        engine.start_ambient_music(AmbientMusicMood::NeonArena);
        assert!(engine.music_playing);
        engine.stop_music();
        assert!(!engine.music_playing);
    }

    #[test]
    fn adaptive_music_stems_and_prioritized_voice_queue_never_overlap() {
        let mut engine = AudioEngine::new_silent();
        engine.enqueue_voice_cue(VoiceCueRequest {
            cue_id: "card_1".into(),
            clip_uri: "voices/recruit.ogg".into(),
            subtitle_key: "vo.recruit".into(),
            duration_secs: 1.0,
            priority: VoicePriority::Normal,
            volume: 1.0,
        });
        engine.enqueue_voice_cue(VoiceCueRequest {
            cue_id: "card_low".into(),
            clip_uri: "voices/low.ogg".into(),
            subtitle_key: "vo.low".into(),
            duration_secs: 1.0,
            priority: VoicePriority::Low,
            volume: 1.0,
        });
        engine.enqueue_voice_cue(VoiceCueRequest {
            cue_id: "legendary_high".into(),
            clip_uri: "voices/aurelius.ogg".into(),
            subtitle_key: "vo.aurelius".into(),
            duration_secs: 1.5,
            priority: VoicePriority::High,
            volume: 1.0,
        });

        // card_1 plays first without being overlapped; legendary_high waits at front of queue!
        assert_eq!(engine.director.active_voice.as_ref().unwrap().0.cue_id, "card_1");
        engine.tick_adaptive(0.5, 0.85, 2);
        assert_eq!(engine.director.active_voice.as_ref().unwrap().0.cue_id, "card_1");
        assert_eq!(engine.director.intensity, Some(CombatIntensity::Opening));

        // After 1.0s, high-priority Aurelius promotes ahead of low-priority cue!
        engine.tick_adaptive(0.6, 0.25, 8);
        assert_eq!(engine.director.active_voice.as_ref().unwrap().0.cue_id, "legendary_high");
        assert_eq!(engine.director.intensity, Some(CombatIntensity::ClimaxLowHp));
        assert!(engine.director.current_stems.epic_lead > 0.5);
    }

    #[test]
    fn dark_fantasy_wav_bank_generates_valid_decodable_sfx_and_music_stems() {
        let tmp = std::env::temp_dir().join(format!("luro_v6_audio_bank_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        ensure_dark_fantasy_audio_bank(&tmp);

        for rel in [
            "sfx/card_hover.wav",
            "sfx/card_drag.wav",
            "sfx/card_place.wav",
            "sfx/card_draw.wav",
            "sfx/combat_hit_light.wav",
            "sfx/combat_hit_medium.wav",
            "sfx/combat_hit_heavy.wav",
            "sfx/shield_break.wav",
            "sfx/summon_legendary.wav",
            "sfx/summon_legion.wav",
            "sfx/mana_gain.wav",
            "sfx/spell_cast.wav",
            "sfx/sovereign_power.wav",
            "sfx/turn_end.wav",
            "sfx/victory_fanfare.wav",
            "music/eternum_stem_base.wav",
            "music/eternum_stem_percussion.wav",
            "music/eternum_stem_lead.wav",
        ] {
            let p = tmp.join(rel);
            assert!(p.exists(), "Missing audio clip {rel}");
            let file = File::open(&p).expect("open wav");
            let dec = Decoder::new(BufReader::new(file)).expect("rodio decodes wav");
            assert!(dec.sample_rate() >= 22_050);
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
