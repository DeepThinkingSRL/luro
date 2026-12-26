//! Luro Visual Editor session state, gizmo modes, transactional Undo/Redo stack, and reusable CCG VFX.

pub mod ccg_beast_rigs;
pub mod ccg_runtime;
pub mod ccg_ui_assets;
pub mod ccg_vfx;
pub mod cinema_edit;
pub mod cinema_i18n;

use glam::Vec3;
use luro_core::{LuroWorld, PrefabDocument, PrefabOverride, SceneDocument, Transform3D};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiPreviewDevice {
    #[default]
    Pc16x9,
    SteamDeck16x10,
    AndroidPortrait,
    AndroidLandscape,
    IosPortrait,
    IosLandscape,
}

impl UiPreviewDevice {
    pub fn all() -> &'static [UiPreviewDevice] {
        &[
            UiPreviewDevice::Pc16x9,
            UiPreviewDevice::SteamDeck16x10,
            UiPreviewDevice::AndroidPortrait,
            UiPreviewDevice::AndroidLandscape,
            UiPreviewDevice::IosPortrait,
            UiPreviewDevice::IosLandscape,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            UiPreviewDevice::Pc16x9 => "PC 16:9 (1280x720)",
            UiPreviewDevice::SteamDeck16x10 => "Steam Deck 16:10 (1280x800)",
            UiPreviewDevice::AndroidPortrait => "Android Vertical (1080x1920)",
            UiPreviewDevice::AndroidLandscape => "Android Horizontal (1920x1080)",
            UiPreviewDevice::IosPortrait => "iOS Vertical (1170x2532)",
            UiPreviewDevice::IosLandscape => "iOS Horizontal (2532x1170)",
        }
    }

    pub fn resolution(&self) -> [f32; 2] {
        match self {
            UiPreviewDevice::Pc16x9 => [1280.0, 720.0],
            UiPreviewDevice::SteamDeck16x10 => [1280.0, 800.0],
            UiPreviewDevice::AndroidPortrait => [1080.0, 1920.0],
            UiPreviewDevice::AndroidLandscape => [1920.0, 1080.0],
            UiPreviewDevice::IosPortrait => [1170.0, 2532.0],
            UiPreviewDevice::IosLandscape => [2532.0, 1170.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditorPlayState {
    Editing,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditorCommand {
    SetTransform {
        entity_uuid: Uuid,
        before: Transform3D,
        after: Transform3D,
    },
    SceneSnapshot {
        label: String,
        before: SceneDocument,
        after: SceneDocument,
    },
}

/// Command-pattern Undo/Redo stack supporting both single-entity edits and atomic AI Copilot turns.
#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<EditorCommand>,
    redo: Vec<EditorCommand>,
}

impl UndoStack {
    pub fn push(&mut self, cmd: EditorCommand) {
        self.undo.push(cmd);
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn undo(&mut self, world: &mut LuroWorld) -> bool {
        let Some(cmd) = self.undo.pop() else {
            return false;
        };
        apply_command(world, &cmd, true);
        self.redo.push(cmd);
        true
    }

    pub fn redo(&mut self, world: &mut LuroWorld) -> bool {
        let Some(cmd) = self.redo.pop() else {
            return false;
        };
        apply_command(world, &cmd, false);
        self.undo.push(cmd);
        true
    }
}

fn apply_command(world: &mut LuroWorld, cmd: &EditorCommand, reverse: bool) {
    match cmd {
        EditorCommand::SetTransform {
            entity_uuid,
            before,
            after,
        } => {
            if let Some(entity) = world.entity_by_uuid(*entity_uuid) {
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                    *t = if reverse { *before } else { *after };
                }
                world.propagate_transforms();
            }
        }
        EditorCommand::SceneSnapshot { before, after, .. } => {
            let doc = if reverse { before } else { after };
            *world = LuroWorld::from_scene(doc);
        }
    }
}

/// Core editor session state supporting Unity-style Play/Stop scene snapshots & Multi-Selection.
pub struct EditorSession {
    pub play_state: EditorPlayState,
    pub gizmo_mode: GizmoMode,
    pub selected_entity: Option<Uuid>,
    pub selected_entities: Vec<Uuid>,
    pub undo_stack: UndoStack,
    edit_snapshot: Option<SceneDocument>,
}

impl Default for EditorSession {
    fn default() -> Self {
        Self {
            play_state: EditorPlayState::Editing,
            gizmo_mode: GizmoMode::Translate,
            selected_entity: None,
            selected_entities: Vec::new(),
            undo_stack: UndoStack::default(),
            edit_snapshot: None,
        }
    }
}

impl EditorSession {
    /// Called only for a reload of the same file. Never undo across project paths.
    pub fn record_live_reload(&mut self, before: SceneDocument, world: &LuroWorld, label: String) {
        self.selected_entities.retain(|id| world.entity_by_uuid(*id).is_some());
        self.selected_entity = self.selected_entity
            .filter(|id| world.entity_by_uuid(*id).is_some())
            .or_else(|| self.selected_entities.last().copied());
        let after = world.to_scene_document();
        if before != after {
            self.undo_stack.push(EditorCommand::SceneSnapshot { label, before, after });
        }
    }

    pub fn select_single(&mut self, id: Option<Uuid>) {
        self.selected_entity = id;
        self.selected_entities.clear();
        if let Some(u) = id {
            self.selected_entities.push(u);
        }
    }

    pub fn toggle_select(&mut self, id: Uuid) {
        if let Some(pos) = self.selected_entities.iter().position(|&u| u == id) {
            self.selected_entities.remove(pos);
            if self.selected_entity == Some(id) {
                self.selected_entity = self.selected_entities.last().copied();
            }
        } else {
            self.selected_entities.push(id);
            self.selected_entity = Some(id);
        }
    }

    pub fn set_multi_selection(&mut self, ids: Vec<Uuid>) {
        self.selected_entities = ids;
        self.selected_entity = self.selected_entities.first().copied();
    }

    pub fn is_selected(&self, id: Uuid) -> bool {
        self.selected_entity == Some(id) || self.selected_entities.contains(&id)
    }

    pub fn all_selected(&self) -> Vec<Uuid> {
        let mut out = self.selected_entities.clone();
        if let Some(primary) = self.selected_entity {
            if !out.contains(&primary) {
                out.push(primary);
            }
        }
        out
    }
    pub fn enter_play_mode(&mut self, world: &LuroWorld) {
        if self.play_state == EditorPlayState::Editing {
            self.edit_snapshot = Some(world.to_scene_document());
            self.play_state = EditorPlayState::Playing;
        }
    }

    pub fn stop_play_mode(&mut self) -> Option<LuroWorld> {
        self.play_state = EditorPlayState::Editing;
        self.edit_snapshot
            .take()
            .map(|doc| LuroWorld::from_scene(&doc))
    }

    pub fn translate_entity(
        &mut self,
        world: &mut LuroWorld,
        entity_uuid: Uuid,
        delta: Vec3,
    ) -> bool {
        let Some(entity) = world.entity_by_uuid(entity_uuid) else {
            return false;
        };
        let (before, after) = {
            let Ok(mut transform) = world.ecs.get::<&mut Transform3D>(entity) else {
                return false;
            };
            let before = *transform;
            transform.position += delta;
            (before, *transform)
        };
        world.propagate_transforms();
        self.undo_stack.push(EditorCommand::SetTransform {
            entity_uuid,
            before,
            after,
        });
        true
    }

    /// Instantiates a `.lprefab` into `world` as a single undoable editor transaction.
    pub fn instantiate_prefab_with_undo(
        &mut self,
        world: &mut LuroWorld,
        prefab: &PrefabDocument,
        source_uri: Option<&str>,
        overrides: &PrefabOverride,
    ) -> Vec<Uuid> {
        let before = world.to_scene_document();
        let spawned = world.instantiate_prefab(prefab, source_uri, overrides);
        let after = world.to_scene_document();
        self.undo_stack.push(EditorCommand::SceneSnapshot {
            label: format!("Instantiate Prefab '{}'", prefab.name),
            before,
            after,
        });
        if let Some(&root_id) = spawned.first() {
            self.select_single(Some(root_id));
        }
        spawned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

    #[test]
    fn live_reload_keeps_prior_edits_and_only_surviving_selections() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let mut world = LuroWorld::from_scene(&doc);
        let mut session = EditorSession::default();
        let id = doc.entities[0].uuid;
        session.select_single(Some(id));
        session.translate_entity(&mut world, id, Vec3::X);
        let before = world.to_scene_document();
        world.post_process.exposure = 0.8;
        session.record_live_reload(before.clone(), &world, "Look".into());
        assert_eq!(session.selected_entity, Some(id));
        let graded = world.to_scene_document();
        let mut deleted = graded.clone();
        deleted.entities.retain(|e| e.uuid != id);
        world = LuroWorld::from_scene(&deleted);
        session.record_live_reload(graded.clone(), &world, "Delete".into());
        assert!(session.selected_entity.is_none() && session.selected_entities.is_empty());
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), graded);
        assert!(session.undo_stack.undo(&mut world));
        assert_eq!(world.to_scene_document(), before);
        assert!(session.undo_stack.undo(&mut world));
    }

    #[test]
    fn undo_redo_and_play_snapshot_restore_scene_cleanly() {
        let starter = SceneDocument::default_starter(SceneMode::D3);
        let player_uuid = starter
            .entities
            .iter()
            .find(|e| e.name == "Player")
            .unwrap()
            .uuid;

        let mut world = LuroWorld::from_scene(&starter);
        let mut editor = EditorSession::default();

        assert!(editor.translate_entity(&mut world, player_uuid, Vec3::new(3.0, 0.0, 0.0)));
        assert!(editor.undo_stack.undo(&mut world));

        let entity = world.entity_by_uuid(player_uuid).unwrap();
        let pos = world.ecs.get::<&Transform3D>(entity).unwrap().position;
        assert!((pos.x - 0.0).abs() < 1e-4);

        editor.enter_play_mode(&world);
        editor.translate_entity(&mut world, player_uuid, Vec3::new(99.0, 0.0, 0.0));
        let restored = editor.stop_play_mode().expect("restored world");
        let restored_entity = restored.entity_by_uuid(player_uuid).unwrap();
        let restored_pos = restored
            .ecs
            .get::<&Transform3D>(restored_entity)
            .unwrap()
            .position;
        assert!((restored_pos.x - 0.0).abs() < 1e-4);
    }

    #[test]
    fn instantiate_prefab_with_undo_supports_ctrl_z_and_device_preview_resolutions() {
        let starter = SceneDocument::default_starter(SceneMode::D3);
        let mut world = LuroWorld::from_scene(&starter);
        let initial_count = world.entity_count();

        let crate_id = starter
            .entities
            .iter()
            .find(|e| e.name == "Crate")
            .unwrap()
            .uuid;
        let prefab = world.extract_prefab(crate_id, "CratePrefab").unwrap();

        let mut editor = EditorSession::default();
        let spawned = editor.instantiate_prefab_with_undo(
            &mut world,
            &prefab,
            Some("assets/prefabs/CratePrefab.lprefab"),
            &PrefabOverride {
                position: Some(Vec3::new(5.0, 1.0, -3.0)),
                ..Default::default()
            },
        );
        assert_eq!(spawned.len(), 1);
        assert_eq!(world.entity_count(), initial_count + 1);
        assert_eq!(editor.selected_entity, Some(spawned[0]));

        assert!(editor.undo_stack.undo(&mut world));
        assert_eq!(world.entity_count(), initial_count);

        assert_eq!(UiPreviewDevice::SteamDeck16x10.resolution(), [1280.0, 800.0]);
        assert_eq!(UiPreviewDevice::IosPortrait.resolution(), [1170.0, 2532.0]);
    }

    #[test]
    fn multi_selection_shift_toggle_and_marquee_batch() {
        let mut editor = EditorSession::default();
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();

        editor.select_single(Some(a));
        assert!(editor.is_selected(a));
        assert_eq!(editor.all_selected().len(), 1);

        editor.toggle_select(b);
        assert!(editor.is_selected(a) && editor.is_selected(b));
        assert_eq!(editor.all_selected().len(), 2);

        editor.toggle_select(a);
        assert!(!editor.is_selected(a) && editor.is_selected(b));
        assert_eq!(editor.selected_entity, Some(b));

        editor.set_multi_selection(vec![a, b, c]);
        assert_eq!(editor.all_selected().len(), 3);
        assert_eq!(editor.selected_entity, Some(a));
    }
}
