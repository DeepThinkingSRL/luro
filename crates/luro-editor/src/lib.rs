//! Luro Visual Editor session state, gizmo modes, and transactional Undo/Redo stack.

use glam::Vec3;
use luro_core::{LuroWorld, SceneDocument, Transform3D};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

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

/// Core editor session state supporting Unity-style Play/Stop scene snapshots.
pub struct EditorSession {
    pub play_state: EditorPlayState,
    pub gizmo_mode: GizmoMode,
    pub selected_entity: Option<Uuid>,
    pub undo_stack: UndoStack,
    edit_snapshot: Option<SceneDocument>,
}

impl Default for EditorSession {
    fn default() -> Self {
        Self {
            play_state: EditorPlayState::Editing,
            gizmo_mode: GizmoMode::Translate,
            selected_entity: None,
            undo_stack: UndoStack::default(),
            edit_snapshot: None,
        }
    }
}

impl EditorSession {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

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
}
