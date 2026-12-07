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
        actions.insert(
            "block".to_string(),
            vec![
                InputSource::Key("V".into()),
                InputSource::MouseButton("Right".into()),
                InputSource::GamepadButton("LeftShoulder".into()),
                InputSource::TouchVirtualButton("Block".into()),
            ],
        );
        actions.insert(
            "lock_on".to_string(),
            vec![
                InputSource::Key("Tab".into()),
                InputSource::GamepadButton("RightThumb".into()),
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
            ("block", "Escudo / Parry Perfecto"),
            ("lock_on", "Fijar Objetivo (Lock-On)"),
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

#[derive(Debug)]
pub struct InputState {
    pub map: InputMap,
    pressed: HashSet<InputSource>,
    prev_pressed: HashSet<InputSource>,
    /// Named analog axes in `[-1.0, 1.0]` (e.g. `"move_x"`, `"move_y"`, `"look_x"`, `"look_y"`, `"trigger_left"`, `"trigger_right"`).
    pub axes: HashMap<String, f32>,
    /// Radial/linear deadzone threshold applied by [`Self::axis`] and [`Self::move_vector`] (default `0.15`).
    pub deadzone: f32,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new(InputMap::default())
    }
}

impl InputState {
    pub fn new(map: InputMap) -> Self {
        Self {
            map,
            pressed: HashSet::new(),
            prev_pressed: HashSet::new(),
            axes: HashMap::new(),
            deadzone: 0.15,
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

    /// Sets an analog axis value (clamped to `-1.0..=1.0`), e.g. from a Gamepad thumbstick or trigger.
    pub fn set_axis(&mut self, name: impl Into<String>, value: f32) {
        let clamped = if value.is_finite() {
            value.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self.axes.insert(name.into(), clamped);
    }

    /// Reads an analog axis with smooth deadzone rescaling so values inside `[-deadzone, deadzone]` return `0.0`.
    pub fn axis(&self, name: &str) -> f32 {
        let raw = self.axes.get(name).copied().unwrap_or(0.0);
        let dz = self.deadzone.clamp(0.0, 0.95);
        let mag = raw.abs();
        if mag <= dz {
            0.0
        } else {
            raw.signum() * ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0)
        }
    }

    /// Combines digital directional actions (`move_left`/`move_right`/`move_up`/`move_down`)
    /// with analog thumbstick axes (`move_x`/`move_y`), applying radial deadzone and clamping magnitude to `<= 1.0`.
    pub fn move_vector(&self) -> (f32, f32) {
        let mut dx = 0.0_f32;
        let mut dy = 0.0_f32;
        if self.is_action_pressed("move_right") {
            dx += 1.0;
        }
        if self.is_action_pressed("move_left") {
            dx -= 1.0;
        }
        if self.is_action_pressed("move_up") {
            dy += 1.0;
        }
        if self.is_action_pressed("move_down") {
            dy -= 1.0;
        }

        // Radial deadzone on analog stick pair (move_x, move_y)
        let raw_ax = self.axes.get("move_x").copied().unwrap_or(0.0);
        let raw_ay = self.axes.get("move_y").copied().unwrap_or(0.0);
        let dz = self.deadzone.clamp(0.0, 0.95);
        let len = (raw_ax * raw_ax + raw_ay * raw_ay).sqrt();
        if len > dz {
            let scaled = ((len - dz) / (1.0 - dz)).clamp(0.0, 1.0);
            dx += (raw_ax / len) * scaled;
            dy += (raw_ay / len) * scaled;
        }

        let total_len = (dx * dx + dy * dy).sqrt();
        if total_len > 1.0 {
            (dx / total_len, dy / total_len)
        } else {
            (dx, dy)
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

    #[test]
    fn analog_gamepad_axes_deadzone_and_move_vector_work() {
        let mut state = InputState::new(InputMap::default_action_map());
        // Within default 0.15 deadzone -> filtered to 0
        state.set_axis("move_x", 0.10);
        state.set_axis("move_y", -0.05);
        assert_eq!(state.axis("move_x"), 0.0);
        assert_eq!(state.move_vector(), (0.0, 0.0));

        // Beyond deadzone -> smoothly rescaled
        state.set_axis("move_x", 0.575); // midpoint of [0.15, 1.0] -> 0.5
        state.set_axis("move_y", 0.0);
        assert!((state.axis("move_x") - 0.5).abs() < 1e-4);
        let (mx, my) = state.move_vector();
        assert!((mx - 0.5).abs() < 1e-4);
        assert!(my.abs() < 1e-4);

        // Diagonal digital + analog clamped to unit circle
        state.set_source(InputSource::Key("W".into()), true);
        state.set_source(InputSource::Key("D".into()), true);
        let (cx, cy) = state.move_vector();
        let mag = (cx * cx + cy * cy).sqrt();
        assert!((mag - 1.0).abs() < 1e-4);
    }
}
