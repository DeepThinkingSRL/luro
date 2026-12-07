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
        Self { actions }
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
