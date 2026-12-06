//! 2D/3D Audio Engine (`rodio`) + Deterministic Procedural Retro SFX Synthesizer (0 AI tokens).

use glam::Vec3;
use rodio::buffer::SamplesBuffer;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::fs::File;
use std::io::BufReader;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioBus {
    Master,
    Music,
    Sfx,
    Ui,
    Ambience,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProceduralSfxPreset {
    Jump,
    CoinPickup,
    LaserHit,
    Footstep,
    UiClick,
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
    };

    let count = (sample_rate as f32 * duration_s) as usize;
    let mut samples = Vec::with_capacity(count);
    let mut phase = 0.0f32;
    let mut rng_state = 0x1234_5678u32;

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
        };
        samples.push(sample);
    }

    (sample_rate, samples)
}

pub struct AudioEngine {
    pub muted: bool,
    pub master_volume: f32,
    pub played_count: u64,
    _stream: Option<OutputStream>,
    handle: Option<OutputStreamHandle>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new_silent()
    }
}

impl AudioEngine {
    /// Initializes audio hardware if available; degrades safely in headless environments.
    pub fn new_with_hardware() -> Self {
        match OutputStream::try_default() {
            Ok((stream, handle)) => Self {
                muted: false,
                master_volume: 0.75,
                played_count: 0,
                _stream: Some(stream),
                handle: Some(handle),
            },
            Err(_) => Self::new_silent(),
        }
    }

    pub fn new_silent() -> Self {
        Self {
            muted: false,
            master_volume: 0.75,
            played_count: 0,
            _stream: None,
            handle: None,
        }
    }

    pub fn play(&mut self, request: PlaySoundRequest) {
        if self.muted {
            return;
        }
        self.played_count += 1;

        let Some(handle) = &self.handle else { return };
        if let Ok(file) = File::open(&request.clip_uri) {
            if let Ok(source) = Decoder::new(BufReader::new(file)) {
                if let Ok(sink) = Sink::try_new(handle) {
                    sink.set_volume((request.volume * self.master_volume).clamp(0.0, 1.5));
                    sink.append(source);
                    sink.detach();
                }
            }
        }
    }

    pub fn play_procedural(&mut self, preset: ProceduralSfxPreset, volume: f32) {
        if self.muted {
            return;
        }
        self.played_count += 1;

        let Some(handle) = &self.handle else { return };
        let (sample_rate, samples) = synthesize_sfx(preset);
        if let Ok(sink) = Sink::try_new(handle) {
            sink.set_volume((volume * self.master_volume).clamp(0.0, 1.5));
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
            sink.set_volume((volume * self.master_volume).clamp(0.0, 1.5));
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
}
