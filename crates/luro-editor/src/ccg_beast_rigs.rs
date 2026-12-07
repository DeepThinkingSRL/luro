//! Reusable Articulated 3D Creature Rig & Automatic `.glb` GPU-Skinning Loader (`luro_editor::ccg_beast_rigs`).
//!
//! Resolves a rigged `SkinnedAsset` for any entity/card using a non-destructive 3-tier fallback:
//! 1. `assets/models/<card_id>.glb` (custom artist/Mixamo/Blender/Meshy `.glb`, rigged or static)
//! 2. `assets/models/<archetype>.glb` (archetype-wide `.glb`: `seraph`, `paladin`, `reaper`, `behemoth`, `stalker`)
//! 3. Built-in 7-bone articulated dark-fantasy rig (`SkinnedAsset::procedural_rigged_beast`) with
//!    6 independent GPU-skinned animation clips (`Idle`, `Summon`, `Windup`, `Strike`, `Hit`, `Death`).

use luro_render::{load_gltf_asset, BeastAnimState, SkinnedAsset};
use luro_rules::CardDefinition;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct BeastRigLibrary {
    project_dir: PathBuf,
    cache: HashMap<String, Arc<SkinnedAsset>>,
}

impl BeastRigLibrary {
    pub fn new(project_dir: PathBuf) -> Self {
        Self {
            project_dir,
            cache: HashMap::new(),
        }
    }

    /// Maps a card definition to one of the 5 canonical 3D beast archetypes.
    pub fn archetype_for_card(def: &CardDefinition) -> &'static str {
        let id = def.id.to_lowercase();
        if id.contains("seraph")
            || id.contains("valkyrie")
            || id.contains("winged")
            || id.contains("solaris")
            || id.contains("aurelius")
            || id.contains("archon")
            || id.contains("priest")
            || id.contains("light")
        {
            "seraph"
        } else if id.contains("reaper")
            || id.contains("vaelgor")
            || id.contains("wraith")
            || id.contains("necro")
            || id.contains("undying")
            || id.contains("shade")
        {
            "reaper"
        } else if id.contains("colossus")
            || id.contains("behemoth")
            || id.contains("overlord")
            || id.contains("dreadnought")
            || id.contains("morgath")
            || id.contains("titan")
            || def.cost >= 6
        {
            "behemoth"
        } else if id.contains("stalker")
            || id.contains("ghoul")
            || id.contains("hound")
            || id.contains("viper")
            || id.contains("spider")
            || id.contains("plague")
        {
            "stalker"
        } else {
            "paladin"
        }
    }

    /// Resolves and caches a GPU-skinned rig for `(card_id, archetype)`, automatically loading
    /// `assets/models/<card_id>.glb` or `assets/models/<archetype>.glb` when present on disk.
    pub fn resolve_rig(&mut self, card_id: &str, archetype: &str) -> Arc<SkinnedAsset> {
        let models_dir = self.project_dir.join("assets/models");
        let card_glb = models_dir.join(format!("{card_id}.glb"));
        if card_glb.is_file() {
            let key = format!("glb_card:{card_id}");
            if let Some(cached) = self.cache.get(&key) {
                return cached.clone();
            }
            if let Some(asset) = load_glb_as_skinned(&card_glb, card_id) {
                let arc = Arc::new(asset);
                self.cache.insert(key, arc.clone());
                return arc;
            }
        }

        let arch_glb = models_dir.join(format!("{archetype}.glb"));
        if arch_glb.is_file() {
            let key = format!("glb_arch:{archetype}");
            if let Some(cached) = self.cache.get(&key) {
                return cached.clone();
            }
            if let Some(asset) = load_glb_as_skinned(&arch_glb, archetype) {
                let arc = Arc::new(asset);
                self.cache.insert(key, arc.clone());
                return arc;
            }
        }

        let proc_key = format!("proc:{archetype}");
        if let Some(cached) = self.cache.get(&proc_key) {
            return cached.clone();
        }
        let arc = Arc::new(SkinnedAsset::procedural_rigged_beast(archetype));
        self.cache.insert(proc_key, arc.clone());
        arc
    }

    /// Matches a `BeastAnimState` to the closest clip index on either a procedural or artist `.glb` rig.
    pub fn match_clip_index(rig: &SkinnedAsset, state: BeastAnimState) -> usize {
        if rig.clips.is_empty() {
            return 0;
        }
        let wanted: &[&str] = match state {
            BeastAnimState::Idle => &["idle", "stand", "breathe"],
            BeastAnimState::Summon => &["summon", "spawn", "appear", "roar", "taunt"],
            BeastAnimState::Windup => &["windup", "charge", "prep", "attack"],
            BeastAnimState::Strike => &["strike", "attack", "slash", "cast", "bite"],
            BeastAnimState::Hit => &["hit", "hurt", "damage", "flinch", "impact"],
            BeastAnimState::Death => &["death", "die", "fall", "ko"],
        };
        for needle in wanted {
            if let Some(idx) = rig
                .clips
                .iter()
                .position(|c| c.name.to_lowercase().contains(needle))
            {
                return idx;
            }
        }
        state.clip_index().min(rig.clips.len() - 1)
    }
}

fn load_glb_as_skinned(path: &Path, label: &str) -> Option<SkinnedAsset> {
    if let Ok(rig) = SkinnedAsset::load_gltf(path) {
        if !rig.bones.is_empty() && !rig.vertices.is_empty() {
            return Some(rig);
        }
    }
    if let Ok(static_asset) = load_gltf_asset(path) {
        if !static_asset.mesh.vertices.is_empty() {
            return Some(SkinnedAsset::from_static_mesh(label, static_asset.mesh));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beast_rig_library_resolves_articulated_rigs_and_clip_mapping() {
        let mut lib = BeastRigLibrary::new(std::env::temp_dir().join("luro_nonexistent_models"));
        for arch in ["seraph", "paladin", "reaper", "behemoth", "stalker"] {
            let rig = lib.resolve_rig("test_card_id", arch);
            assert_eq!(rig.bones.len(), 7);
            assert_eq!(rig.clips.len(), 6);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Idle), 0);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Summon), 1);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Windup), 2);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Strike), 3);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Hit), 4);
            assert_eq!(BeastRigLibrary::match_clip_index(&rig, BeastAnimState::Death), 5);
        }
    }
}
