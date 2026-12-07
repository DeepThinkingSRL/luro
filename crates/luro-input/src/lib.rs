//! Action-based cross-platform input system (Keyboard, Mouse, Gamepad, Touch Virtual Controls).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputSource {
    Key(String),
    MouseButton(String),
    GamepadButton(String),
    TouchVirtualButton(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct InputMap {
    pub actions: HashMap<String, Vec<InputSource>>,
}

impl InputMap {
    pub fn default_action_map() -> Self {
        let mut actions = HashMap::new();
        actions.insert(
            "move_up".to_string(),
            vec![InputSource::Key("W".into()), InputSource::Key("ArrowUp".into())],
        );
        actions.insert(
            "move_down".to_string(),
            vec![
                InputSource::Key("S".into()),
                InputSource::Key("ArrowDown".into()),
            ],
        );
        actions.insert(
            "move_left".to_string(),
            vec![
                InputSource::Key("A".into()),
                InputSource::Key("ArrowLeft".into()),
            ],
        );
        actions.insert(
            "move_right".to_string(),
            vec![
                InputSource::Key("D".into()),
                InputSource::Key("ArrowRight".into()),
            ],
        );
        actions.insert(
            "jump".to_string(),
            vec![
                InputSource::Key("Space".into()),
                InputSource::GamepadButton("South".into()),
                InputSource::TouchVirtualButton("Jump".into()),
            ],
        );
        actions.insert(
            "sprint".to_string(),
            vec![
                InputSource::Key("Shift".into()),
                InputSource::GamepadButton("LeftThumb".into()),
                InputSource::TouchVirtualButton("Sprint".into()),
            ],
        );
        actions.insert(
            "attack".to_string(),
            vec![
                InputSource::Key("F".into()),
                InputSource::MouseButton("Left".into()),
                InputSource::GamepadButton("West".into()),
                InputSource::TouchVirtualButton("Attack".into()),
            ],
        );
        actions.insert(
            "interact".to_string(),
            vec![
                InputSource::Key("E".into()),
                InputSource::GamepadButton("North".into()),
                InputSource::TouchVirtualButton("Interact".into()),
            ],
        );
        actions.insert(
            "use_potion".to_string(),
            vec![
                InputSource::Key("Q".into()),
                InputSource::GamepadButton("East".into()),
                InputSource::TouchVirtualButton("Potion".into()),
            ],
        );
        actions.insert(
            "dodge".to_string(),
            vec![
                InputSource::Key("C".into()),
                InputSource::GamepadButton("RightShoulder".into()),
                InputSource::TouchVirtualButton("Dodge".into()),
            ],
        );
        actions.insert("choice_1".to_string(), vec![InputSource::Key("1".into())]);
        actions.insert("choice_2".to_string(), vec![InputSource::Key("2".into())]);
        actions.insert("choice_3".to_string(), vec![InputSource::Key("3".into())]);
        Self { actions }
    }

    pub fn rebindable_actions() -> &'static [(&'static str, &'static str)] {
        &[
            ("move_up", "Mover Arriba / Adelante"),
            ("move_down", "Mover Abajo / Atrás"),
            ("move_left", "Mover Izquierda"),
            ("move_right", "Mover Derecha"),
            ("jump", "Saltar"),
            ("sprint", "Correr (Sprint)"),
            ("attack", "Atacar / Disparar"),
            ("interact", "Interactuar / Hablar / Portal"),
            ("use_potion", "Usar Poción de Vida"),
            ("dodge", "Esquivar / Dash (i-frames)"),
        ]
    }

    /// Replaces the primary keyboard binding for `action` while preserving gamepad/touch bindings.
    pub fn rebind_primary_key(&mut self, action: &str, key_name: impl Into<String>) {
        let new_key = InputSource::Key(key_name.into());
        let entry = self.actions.entry(action.to_string()).or_default();
        if let Some(pos) = entry.iter().position(|s| matches!(s, InputSource::Key(_))) {
            entry[pos] = new_key;
        } else {
            entry.insert(0, new_key);
        }
    }

    /// Returns the human-readable primary keyboard binding for `action`.
    pub fn primary_key_label(&self, action: &str) -> String {
        self.actions
            .get(action)
            .and_then(|list| {
                list.iter().find_map(|s| match s {
                    InputSource::Key(k) => Some(k.clone()),
                    _ => None,
                })
            })
            .unwrap_or_else(|| "Unbound".into())
    }

    pub fn save_to_file(&self, path: impl AsRef<std::path::Path>) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("Serialize error: {e}"))?;
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        std::fs::write(path, json).map_err(|e| format!("I/O error: {e}"))
    }

    pub fn load_from_file(path: impl AsRef<std::path::Path>) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("I/O error: {e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("Parse error: {e}"))
    }
}

#[derive(Debug, Default)]
pub struct InputState {
    pub map: InputMap,
    pressed: HashSet<InputSource>,
    prev_pressed: HashSet<InputSource>,
}

impl InputState {
    pub fn new(map: InputMap) -> Self {
        Self {
            map,
            pressed: HashSet::new(),
            prev_pressed: HashSet::new(),
        }
    }

    pub fn begin_frame(&mut self) {
        self.prev_pressed = self.pressed.clone();
    }

    pub fn set_source(&mut self, source: InputSource, is_down: bool) {
        if is_down {
            self.pressed.insert(source);
        } else {
            self.pressed.remove(&source);
        }
    }

    pub fn is_action_pressed(&self, action: &str) -> bool {
        self.map
            .actions
            .get(action)
            .map(|sources| sources.iter().any(|s| self.pressed.contains(s)))
            .unwrap_or(false)
    }

    pub fn is_action_just_pressed(&self, action: &str) -> bool {
        let now = self.is_action_pressed(action);
        let before = self
            .map
            .actions
            .get(action)
            .map(|sources| sources.iter().any(|s| self.prev_pressed.contains(s)))
            .unwrap_or(false);
        now && !before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_map_rebind_and_file_roundtrip_work() {
        let mut map = InputMap::default_action_map();
        assert_eq!(map.primary_key_label("attack"), "F");
        map.rebind_primary_key("attack", "J");
        assert_eq!(map.primary_key_label("attack"), "J");

        let tmp = std::env::temp_dir().join(format!("luro_controls_{}.json", std::process::id()));
        map.save_to_file(&tmp).expect("save controls");
        let loaded = InputMap::load_from_file(&tmp).expect("load controls");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded.primary_key_label("attack"), "J");

        let mut state = InputState::new(loaded);
        state.set_source(InputSource::Key("J".into()), true);
        assert!(state.is_action_just_pressed("attack"));
        state.begin_frame();
        assert!(!state.is_action_just_pressed("attack"));
        assert!(state.is_action_pressed("attack"));
    }
}
