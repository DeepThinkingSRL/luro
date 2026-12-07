//! Dark-Fantasy Acoustic SFX & 3-Layer Adaptive Music Bank Synthesizer (`.wav` PCM 16-bit).
//!
//! Generates real `.wav` assets on disk inside `<project_dir>/assets/audio/` (`sfx/` + `music/`)
//! when missing, without ever overwriting artist-supplied recordings. Reusable for any Luro game.

use std::f32::consts::TAU;
use std::fs::File;
use std::io::Write;
use std::path::Path;

/// Writes mono 16-bit PCM `.wav` audio to `path`.
pub fn write_wav_pcm16(path: &Path, sample_rate: u32, samples: &[f32]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * 2;

    let mut f = File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&riff_size.to_le_bytes())?;
    f.write_all(b"WAVE")?;
    f.write_all(b"fmt ")?;
    f.write_all(&16u32.to_le_bytes())?; // PCM chunk size
    f.write_all(&1u16.to_le_bytes())?; // PCM format
    f.write_all(&1u16.to_le_bytes())?; // Mono
    f.write_all(&sample_rate.to_le_bytes())?;
    f.write_all(&byte_rate.to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?; // Block align
    f.write_all(&16u16.to_le_bytes())?; // Bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;

    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &s in samples {
        let clamped = s.clamp(-0.99, 0.99);
        let i16_val = (clamped * 32767.0) as i16;
        pcm.extend_from_slice(&i16_val.to_le_bytes());
    }
    f.write_all(&pcm)?;
    Ok(())
}

/// Ensures the complete dark-fantasy `.wav` SFX & 3-layer adaptive music bank exists on disk.
/// Never overwrites existing files so sound designers can drop custom recordings directly.
pub fn ensure_dark_fantasy_audio_bank(audio_root: &Path) {
    let sfx_dir = audio_root.join("sfx");
    let music_dir = audio_root.join("music");
    let _ = std::fs::create_dir_all(&sfx_dir);
    let _ = std::fs::create_dir_all(&music_dir);

    let sr = 44_100u32;
    let sfx_list: [(&str, fn(u32) -> Vec<f32>); 15] = [
        ("card_hover.wav", synth_card_hover),
        ("card_drag.wav", synth_card_drag),
        ("card_place.wav", synth_card_place),
        ("card_draw.wav", synth_card_draw),
        ("combat_hit_light.wav", synth_hit_light),
        ("combat_hit_medium.wav", synth_hit_medium),
        ("combat_hit_heavy.wav", synth_hit_heavy),
        ("shield_break.wav", synth_shield_break),
        ("summon_legendary.wav", synth_summon_legendary),
        ("summon_legion.wav", synth_summon_legion),
        ("mana_gain.wav", synth_mana_gain),
        ("spell_cast.wav", synth_spell_cast),
        ("sovereign_power.wav", synth_sovereign_power),
        ("turn_end.wav", synth_turn_end),
        ("victory_fanfare.wav", synth_victory_fanfare),
    ];
    for (fname, gen) in sfx_list {
        let p = sfx_dir.join(fname);
        if !p.exists() {
            let samples = gen(sr);
            let _ = write_wav_pcm16(&p, sr, &samples);
        }
    }

    // 3 synchronized 8-second adaptive orchestral dark-fantasy stems (120 BPM, D minor)
    let music_sr = 22_050u32;
    let stems: [(&str, fn(u32) -> Vec<f32>); 3] = [
        ("eternum_stem_base.wav", synth_music_stem_base),
        ("eternum_stem_percussion.wav", synth_music_stem_percussion),
        ("eternum_stem_lead.wav", synth_music_stem_lead),
    ];
    for (fname, gen) in stems {
        let p = music_dir.join(fname);
        if !p.exists() {
            let samples = gen(music_sr);
            let _ = write_wav_pcm16(&p, music_sr, &samples);
        }
    }
}

struct Lcg(u32);
impl Lcg {
    fn next_noise(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 16) as f32 / 32768.0) - 1.0
    }
}

fn apply_simple_reverb(samples: &mut [f32], sr: u32, wet: f32) {
    let d1 = (sr as f32 * 0.037) as usize;
    let d2 = (sr as f32 * 0.061) as usize;
    let d3 = (sr as f32 * 0.089) as usize;
    let orig = samples.to_vec();
    for i in 0..samples.len() {
        let mut echo = 0.0;
        if i >= d1 {
            echo += orig[i - d1] * 0.45;
        }
        if i >= d2 {
            echo += orig[i - d2] * 0.32;
        }
        if i >= d3 {
            echo += orig[i - d3] * 0.22;
        }
        samples[i] = (samples[i] + echo * wet).clamp(-0.98, 0.98);
    }
}

fn soft_clip(x: f32) -> f32 {
    x.tanh()
}

/// Crisp parchment brush on card hover (75ms).
fn synth_card_hover(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.075) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0xA1B2_C3D4);
    let mut lp = 0.0f32;
    let mut prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let noise = rng.next_noise();
        lp += (noise - lp) * 0.26;
        let hp = lp - prev * 0.86;
        prev = lp;
        let env = (t * 8.0).min(1.0) * (1.0 - t).powf(2.0);
        out.push(hp * env * 0.45);
    }
    out
}

/// Airy parchment whoosh when lifting/dragging a card (160ms).
fn synth_card_drag(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.16) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x55AA_1234);
    let mut lp = 0.0f32;
    let mut prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let cutoff = 0.12 + 0.34 * (t * std::f32::consts::PI).sin();
        lp += (rng.next_noise() - lp) * cutoff;
        let bp = lp - prev * 0.78;
        prev = lp;
        let env = (t * 5.0).min(1.0) * (1.0 - t).powf(1.5);
        out.push(bp * env * 0.65);
    }
    out
}

/// Heavy stone & parchment slam when materializing onto an obsidian plinth (240ms).
fn synth_card_place(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.24) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x7711_8822);
    let mut phase = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let freq = 140.0 * (-t * 7.0).exp() + 46.0;
        phase += TAU * freq / sr as f32;
        let thud = phase.sin() * (1.0 - t).powf(2.4) * 0.75;
        lp += (rng.next_noise() - lp) * 0.18;
        let stone = lp * (-t * 18.0).exp() * 0.55;
        out.push(soft_clip(thud + stone) * 0.85);
    }
    apply_simple_reverb(&mut out, sr, 0.25);
    out
}

/// Crisp double-flick card draw from deck (140ms).
fn synth_card_draw(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.14) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x9933_4411);
    let mut lp = 0.0f32;
    let mut prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        lp += (rng.next_noise() - lp) * 0.35;
        let crisp = lp - prev * 0.82;
        prev = lp;
        let env = ((t * 10.0).min(1.0) * (1.0 - t).powf(1.8)) * (0.65 + 0.35 * (t * 28.0).sin().abs());
        out.push(crisp * env * 0.58);
    }
    out
}

/// Light steel slash & swift hit (170ms).
fn synth_hit_light(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.17) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x1122_3344);
    let mut p1 = 0.0f32;
    let mut p2 = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        p1 += TAU * (260.0 * (-t * 6.0).exp() + 90.0) / sr as f32;
        p2 += TAU * (1480.0 - 420.0 * t) / sr as f32;
        let impact = p1.sin() * (1.0 - t).powf(2.2) * 0.55;
        let steel = p2.sin() * (-t * 14.0).exp() * 0.22;
        let air = rng.next_noise() * (-t * 16.0).exp() * 0.32;
        out.push(soft_clip(impact + steel + air) * 0.82);
    }
    out
}

/// Medium metallic clash + solid body impact (240ms).
fn synth_hit_medium(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.24) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x2233_4455);
    let mut p1 = 0.0f32;
    let mut p2 = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        p1 += TAU * (175.0 * (-t * 8.0).exp() + 58.0) / sr as f32;
        p2 += TAU * (890.0 * (-t * 3.0).exp() + 410.0) / sr as f32;
        lp += (rng.next_noise() - lp) * 0.28;
        let punch = p1.sin() * (1.0 - t).powf(2.0) * 0.72;
        let clang = (p2.sin() + (p2 * 1.63).sin() * 0.5) * (-t * 11.0).exp() * 0.24;
        let crunch = lp * (-t * 15.0).exp() * 0.50;
        out.push(soft_clip(punch + clang + crunch) * 0.88);
    }
    apply_simple_reverb(&mut out, sr, 0.28);
    out
}

/// Massive heavy impact with deep sub-bass drop + armor shatter crunch (420ms).
fn synth_hit_heavy(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.42) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x3344_5566);
    let mut p_sub = 0.0f32;
    let mut p_metal = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let sub_f = 120.0 * (-t * 9.0).exp() + 34.0;
        p_sub += TAU * sub_f / sr as f32;
        p_metal += TAU * (520.0 * (-t * 2.5).exp() + 210.0) / sr as f32;
        lp += (rng.next_noise() - lp) * 0.22;
        let sub = p_sub.sin() * (1.0 - t).powf(1.6) * 0.95;
        let crash = lp * (-t * 9.0).exp() * 0.70;
        let ring = (p_metal.sin() + (p_metal * 1.47).sin() * 0.55) * (-t * 8.0).exp() * 0.28;
        out.push(soft_clip((sub + crash + ring) * 1.15) * 0.92);
    }
    apply_simple_reverb(&mut out, sr, 0.36);
    out
}

/// Crystalline hexagonal Shield shatter (420ms): inharmonic glass chimes + sparkle scatter.
fn synth_shield_break(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.42) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x4455_6677);
    let freqs = [1840.0f32, 2390.0, 3110.0, 4180.0, 5240.0];
    let mut phases = [0.0f32; 5];
    let mut prev = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let mut chime = 0.0f32;
        for (k, &f) in freqs.iter().enumerate() {
            let onset = k as f32 * 0.035;
            if t >= onset {
                let lt = t - onset;
                phases[k] += TAU * f / sr as f32;
                chime += phases[k].sin() * (-lt * (10.0 + k as f32 * 2.5)).exp() * 0.22;
            }
        }
        let n_raw = rng.next_noise();
        let hp = n_raw - prev * 0.92;
        prev = n_raw;
        let glass_burst = hp * (-t * 12.0).exp() * 0.42;
        out.push(soft_clip(chime + glass_burst) * 0.85);
    }
    apply_simple_reverb(&mut out, sr, 0.42);
    out
}

/// Cathedral bell + radiant celestial choir swell for Legendary summons (950ms).
fn synth_summon_legendary(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.95) as usize;
    let mut out = Vec::with_capacity(n);
    // D4, F#4, A4, D5 cathedral harmonic bell + warm choir pad
    let bell_partials = [(293.66, 0.36), (587.33, 0.28), (880.0, 0.18), (1174.66, 0.14), (1760.0, 0.08)];
    let choir = [293.66f32, 369.99, 440.0, 587.33];
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let norm_t = i as f32 / n as f32;
        let mut bell = 0.0f32;
        for &(f, amp) in &bell_partials {
            bell += (TAU * f * t).sin() * amp * (-t * 3.2).exp();
        }
        let choir_env = (norm_t * 4.5).min(1.0) * (1.0 - norm_t).powf(1.2);
        let mut pad = 0.0f32;
        for (idx, &f) in choir.iter().enumerate() {
            let vib = 1.0 + 0.004 * (TAU * (4.5 + idx as f32 * 0.4) * t).sin();
            pad += (TAU * f * vib * t).sin() * 0.14;
        }
        out.push(soft_clip((bell * 0.78 + pad * choir_env * 0.9) * 0.95));
    }
    apply_simple_reverb(&mut out, sr, 0.55);
    out
}

/// Dark crackling embers + infernal sub-rumble for Legion summons (680ms).
fn synth_summon_legion(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.68) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0x6611_2299);
    let mut p = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let f = 92.0 * (-t * 3.5).exp() + 42.0;
        p += TAU * f / sr as f32;
        let raw = rng.next_noise();
        lp += (raw - lp) * 0.14;
        let crackle = if raw.abs() > 0.92 { raw * 0.55 } else { 0.0 };
        let growl = (p.sin() * 0.65 + (p * 1.5).sin() * 0.35) * (1.0 - t).powf(1.3);
        let env = (t * 8.0).min(1.0) * (1.0 - t).powf(1.2);
        out.push(soft_clip((growl * 0.65 + lp * 0.65 + crackle * 0.45) * env));
    }
    apply_simple_reverb(&mut out, sr, 0.45);
    out
}

/// Sparkling faceted crystal chime when gaining Energy / Mana (320ms).
fn synth_mana_gain(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.32) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let u = i as f32 / n as f32;
        let f1 = 880.0;
        let f2 = 1318.51;
        let f3 = 1760.0;
        let a = (TAU * f1 * t).sin() * (-t * 10.0).exp() * 0.32;
        let b = if u > 0.16 {
            (TAU * f2 * t).sin() * (-(t - 0.05) * 9.0).exp() * 0.30
        } else {
            0.0
        };
        let c = if u > 0.32 {
            (TAU * f3 * t).sin() * (-(t - 0.10) * 8.0).exp() * 0.24
        } else {
            0.0
        };
        out.push((a + b + c) * 0.85);
    }
    apply_simple_reverb(&mut out, sr, 0.35);
    out
}

/// Resonant arcane whoosh + harmonic sweep for Spells & Reactions (440ms).
fn synth_spell_cast(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.44) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0xAABB_CCDD);
    let mut p = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        let f = 260.0 + 620.0 * (t * std::f32::consts::PI).sin();
        p += TAU * f / sr as f32;
        lp += (rng.next_noise() - lp) * (0.08 + 0.28 * t);
        let env = (t * 6.0).min(1.0) * (1.0 - t).powf(1.5);
        out.push(soft_clip((p.sin() * 0.42 + (p * 2.0).sin() * 0.18 + lp * 0.55) * env));
    }
    apply_simple_reverb(&mut out, sr, 0.45);
    out
}

/// Sovereign Power golden/crimson sigil activation (460ms).
fn synth_sovereign_power(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.46) as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let u = i as f32 / n as f32;
        let env = (u * 12.0).min(1.0) * (1.0 - u).powf(1.4);
        let s = (TAU * 220.0 * t).sin() * 0.35
            + (TAU * 329.63 * t).sin() * 0.25
            + (TAU * 659.25 * t).sin() * 0.20 * (-t * 6.0).exp();
        out.push(soft_clip(s * env * 1.1));
    }
    apply_simple_reverb(&mut out, sr, 0.45);
    out
}

/// Tactile carved stone latch click when pressing END TURN (150ms).
fn synth_turn_end(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 0.15) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0xFACE_B00C);
    let mut p = 0.0f32;
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / n as f32;
        p += TAU * (210.0 - 110.0 * t) / sr as f32;
        lp += (rng.next_noise() - lp) * 0.24;
        let click1 = p.sin() * (-t * 22.0).exp() * 0.65;
        let click2 = if t > 0.38 {
            let lt = t - 0.38;
            (TAU * 380.0 * lt).sin() * (-lt * 26.0).exp() * 0.42
        } else {
            0.0
        };
        out.push(soft_clip(click1 + click2 + lp * (-t * 25.0).exp() * 0.38) * 0.85);
    }
    out
}

/// Orchestral brass & bell victory chord (1.2s).
fn synth_victory_fanfare(sr: u32) -> Vec<f32> {
    let n = (sr as f32 * 1.2) as usize;
    let mut out = Vec::with_capacity(n);
    let notes = [(293.66f32, 0.0f32), (369.99, 0.18), (440.0, 0.36), (587.33, 0.54)];
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let mut s = 0.0f32;
        for &(f, start) in &notes {
            if t >= start {
                let lt = t - start;
                let env = (lt * 14.0).min(1.0) * (-lt * 1.9).exp();
                s += ((TAU * f * lt).sin() * 0.32 + (TAU * f * 2.0 * lt).sin() * 0.12) * env;
            }
        }
        out.push(soft_clip(s * 0.9));
    }
    apply_simple_reverb(&mut out, sr, 0.52);
    out
}

/// Adaptive Music Layer 1: Dark cathedral cello drone & ethereal choir pad (8s loop, D minor).
fn synth_music_stem_base(sr: u32) -> Vec<f32> {
    let dur = 8.0f32;
    let n = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    // 4 bars (2s each): Dm -> Bb -> F -> A
    let chords = [
        [73.42f32, 146.83, 220.00, 261.63], // Dm7
        [58.27, 116.54, 174.61, 233.08],    // Bb
        [87.31, 174.61, 220.00, 261.63],    // F
        [55.00, 110.00, 164.81, 220.00],    // A
    ];
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let bar = ((t / 2.0) as usize).min(3);
        let lt = (t % 2.0) / 2.0;
        let swell = (lt * 6.0).min(1.0) * ((1.0 - lt) * 6.0).min(1.0);
        let c = chords[bar];
        let mut s = (TAU * c[0] * t).sin() * 0.22
            + (TAU * c[1] * t).sin() * 0.15
            + (TAU * c[2] * t).sin() * 0.10
            + (TAU * c[3] * t).sin() * 0.07;
        // Subtle cathedral shimmer overtone
        s += (TAU * (c[2] * 2.0) * t).sin() * 0.03 * (0.5 + 0.5 * (TAU * 0.5 * t).sin());
        let loop_env = (t * 8.0).min(1.0) * ((dur - t) * 8.0).min(1.0);
        out.push(s * (0.65 + 0.35 * swell) * loop_env);
    }
    apply_simple_reverb(&mut out, sr, 0.45);
    out
}

/// Adaptive Music Layer 2: Taiko war drums & metallic battlefield pulse (8s loop, 120 BPM).
fn synth_music_stem_percussion(sr: u32) -> Vec<f32> {
    let dur = 8.0f32;
    let n = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = Lcg(0xDEAD_BEEF);
    let beat_len = 0.5f32; // 120 BPM
    let mut lp = 0.0f32;
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let beat_idx = (t / beat_len) as usize;
        let bt = t % beat_len;
        let strong = beat_idx % 4 == 0 || beat_idx % 4 == 2;
        let accent = beat_idx % 4 == 3;
        let drum_f = if strong { 96.0 * (-bt * 12.0).exp() + 42.0 } else { 130.0 * (-bt * 16.0).exp() + 65.0 };
        let drum_amp = if strong { 0.48 } else if accent { 0.30 } else { 0.18 };
        let drum = (TAU * drum_f * bt).sin() * (-bt * 11.0).exp() * drum_amp;
        lp += (rng.next_noise() - lp) * 0.22;
        let rim = lp * (-bt * 24.0).exp() * if strong { 0.20 } else { 0.09 };
        let loop_env = (t * 8.0).min(1.0) * ((dur - t) * 8.0).min(1.0);
        out.push(soft_clip((drum + rim) * loop_env) * 0.78);
    }
    apply_simple_reverb(&mut out, sr, 0.32);
    out
}

/// Adaptive Music Layer 3: Climax orchestral brass/bell heroic melody (8s loop, D minor).
fn synth_music_stem_lead(sr: u32) -> Vec<f32> {
    let dur = 8.0f32;
    let n = (sr as f32 * dur) as usize;
    let mut out = Vec::with_capacity(n);
    // 8 dramatic 1-second dark-fantasy horn/bell phrases in D minor
    let melody = [
        293.66f32, 349.23, 440.00, 392.00, // D4 F4 A4 G4
        349.23, 329.63, 293.66, 440.00,    // F4 E4 D4 A4
    ];
    for i in 0..n {
        let t = i as f32 / sr as f32;
        let idx = (t as usize).min(melody.len() - 1);
        let lt = t.fract();
        let f = melody[idx];
        let env = (lt * 8.0).min(1.0) * (1.0 - lt * 0.72).max(0.0);
        let vib = 1.0 + 0.004 * (TAU * 5.2 * t).sin();
        let horn = (TAU * f * vib * t).sin() * 0.24
            + (TAU * f * 2.0 * vib * t).sin() * 0.10
            + (TAU * f * 3.0 * vib * t).sin() * 0.04;
        let loop_env = (t * 8.0).min(1.0) * ((dur - t) * 8.0).min(1.0);
        out.push(soft_clip(horn * env * loop_env) * 0.85);
    }
    apply_simple_reverb(&mut out, sr, 0.50);
    out
}
