//! 2D/3D spatial audio mixer and procedural SFX descriptors (Phase 3 integrates `kira`).

use glam::Vec3;
use serde::{Deserialize, Serialize};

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

#[derive(Debug, Default)]
pub struct AudioEngine {
    pub muted: bool,
    pub played_count: u64,
}

impl AudioEngine {
    pub fn play(&mut self, _request: PlaySoundRequest) {
        if !self.muted {
            self.played_count += 1;
        }
    }
}
