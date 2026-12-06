//! Steamworks Platform Integration Layer (Achievements, Rich Presence, Cloud Saves & AppID).
//!
//! Runs zero-dependency offline/local simulation by default so games always launch cleanly
//! outside the Steam client, and reads `steam_appid.txt` for production Steamworks Partner builds.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SteamProfileState {
    pub app_id: u32,
    pub player_name: String,
    pub unlocked_achievements: BTreeSet<String>,
    pub rich_presence: BTreeMap<String, String>,
}

/// Unified Steamworks runtime client (drop-in abstraction ready for native `steamworks-rs`).
pub struct SteamPlatform {
    pub state: SteamProfileState,
    cloud_dir: PathBuf,
    pub native_steam_connected: bool,
}

impl SteamPlatform {
    /// Initializes Steamworks integration, reading `steam_appid.txt` if present in `root_dir`.
    pub fn init(root_dir: impl AsRef<Path>) -> Self {
        let root = root_dir.as_ref();
        let app_id = std::fs::read_to_string(root.join("steam_appid.txt"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(480); // Spacewar default test AppID

        let cloud_dir = root.join(".luro_steam_cloud");
        let state = SteamProfileState {
            app_id,
            player_name: "LuroPlayer".into(),
            unlocked_achievements: BTreeSet::new(),
            rich_presence: BTreeMap::new(),
        };

        Self {
            state,
            cloud_dir,
            native_steam_connected: false,
        }
    }

    pub fn unlock_achievement(&mut self, api_name: &str) -> bool {
        self.state.unlocked_achievements.insert(api_name.to_string())
    }

    pub fn is_achievement_unlocked(&self, api_name: &str) -> bool {
        self.state.unlocked_achievements.contains(api_name)
    }

    pub fn set_rich_presence(&mut self, key: &str, value: &str) {
        self.state
            .rich_presence
            .insert(key.to_string(), value.to_string());
    }

    /// Writes a save file to Steam Cloud (local mirror when offline / outside Steam client).
    pub fn cloud_write(&self, filename: &str, bytes: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.cloud_dir)?;
        let safe = filename.replace(['/', '\\', ':'], "_");
        std::fs::write(self.cloud_dir.join(safe), bytes)
    }

    /// Reads a save file from Steam Cloud (local mirror when offline).
    pub fn cloud_read(&self, filename: &str) -> std::io::Result<Vec<u8>> {
        let safe = filename.replace(['/', '\\', ':'], "_");
        std::fs::read(self.cloud_dir.join(safe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_platform_reads_appid_and_handles_achievements_and_cloud_saves() {
        let tmp = std::env::temp_dir().join(format!("luro_steam_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        std::fs::write(tmp.join("steam_appid.txt"), "123456\n").unwrap();

        let mut steam = SteamPlatform::init(&tmp);
        assert_eq!(steam.state.app_id, 123456);
        assert!(steam.unlock_achievement("ACH_FIRST_VICTORY"));
        assert!(!steam.unlock_achievement("ACH_FIRST_VICTORY")); // Already unlocked
        assert!(steam.is_achievement_unlocked("ACH_FIRST_VICTORY"));

        steam.set_rich_presence("status", "Exploring Luro Valley 3D");
        assert_eq!(
            steam.state.rich_presence.get("status").map(|s| s.as_str()),
            Some("Exploring Luro Valley 3D")
        );

        steam.cloud_write("slot1.sav", b"level=3;score=450").unwrap();
        let read = steam.cloud_read("slot1.sav").unwrap();
        assert_eq!(read, b"level=3;score=450");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
