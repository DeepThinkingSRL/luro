//! Timeline sound cues use the same synthesizer in previews, gameplay and offline capture.
use luro_audio::ProceduralSfxPreset as Sfx;
use luro_core::{CinematicTrack, FxKind};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn preset(kind: FxKind) -> Sfx {
    match kind {
        FxKind::Slash => Sfx::SwordSlash,
        FxKind::Shield => Sfx::ShieldParry,
        FxKind::Impact => Sfx::EnemyHit,
        FxKind::Nova => Sfx::Nova,
        FxKind::Lightning => Sfx::Lightning,
        FxKind::Dash => Sfx::Dash,
        FxKind::Charge => Sfx::Charge,
    }
}

use crate::soundstage::{Mix, RATE};
fn mix(track: &CinematicTrack, mut out: impl Write) -> io::Result<()> {
    for sample in Mix::new(track, 0.).map_err(io::Error::other)? {
        out.write_all(&((sample * 32767.) as i16).to_le_bytes())?;
    }
    Ok(())
}
pub fn wav(track: &CinematicTrack, path: &Path) -> Result<(), String> {
    if path.extension().and_then(|s| s.to_str()) != Some("wav") {
        return Err("Expected new .wav file".into());
    }
    track.check_takes()?;
    let mut file = io::BufWriter::new(std::fs::File::create_new(path).map_err(|e| e.to_string())?);
    let bytes = 4 * (track.duration() * RATE as f32).round() as u32;
    let mut write = || -> io::Result<()> {
        file.write_all(b"RIFF")?;
        file.write_all(&(bytes + 36).to_le_bytes())?;
        file.write_all(b"WAVEfmt ")?;
        file.write_all(&16u32.to_le_bytes())?;
        file.write_all(&[1, 0, 2, 0])?;
        file.write_all(&(RATE as u32).to_le_bytes())?;
        file.write_all(&(4 * RATE as u32).to_le_bytes())?;
        file.write_all(&[4, 0, 16, 0])?;
        file.write_all(b"data")?;
        file.write_all(&bytes.to_le_bytes())?;
        mix(track, &mut file)?;
        file.flush()
    };
    let result = write();
    drop(file);
    if result.is_err() {
        let _ = std::fs::remove_file(path);
    }
    result.map_err(|e| e.to_string())
}

pub(crate) struct TemporaryAudio(pub PathBuf);
impl TemporaryAudio {
    pub fn new(track: &CinematicTrack, video: &Path) -> io::Result<Self> {
        let path = video.with_extension("pcm");
        let file = std::fs::File::create_new(&path)?;
        let guard = Self(path);
        let mut buf = io::BufWriter::new(file);
        mix(track, &mut buf)?;
        buf.flush()?;
        Ok(guard)
    }
}
impl Drop for TemporaryAudio {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mix_places_overlapping_sounds_at_their_exact_sample() {
        let mut track = CinematicTrack::preset_boss_reveal();
        let fx = luro_core::EffectCue {
            time: 0.5,
            duration: 0.3,
            kind: FxKind::Nova,
            origin: [0.; 3],
            target: None,
            radius: 1.,
            color: [1.; 3],
        };
        track.effects = vec![fx, fx];
        let mut pcm = vec![];
        mix(&track, &mut pcm).unwrap();
        assert_eq!(
            pcm.len(),
            4 * (track.duration() * RATE as f32).round() as usize
        );
        assert!(pcm[..2 * RATE].iter().all(|x| *x == 0));
        assert!(pcm[2 * RATE..2 * RATE + 200].iter().any(|x| *x != 0));
    }
}
