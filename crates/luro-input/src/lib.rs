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
        for (action,key) in [("nova","R"),("lightning","Z"),("shield","X")] {
            actions.insert(action.into(),vec![InputSource::Key(key.into())]);
        }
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
            ("nova","Nova"), ("lightning","Rayo"), ("shield","Escudo"),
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
        let mut saved:Self=serde_json::from_str(&text).map_err(|e| format!("Parse error: {e}"))?;
        for (action,sources) in Self::default_action_map().actions {
            if matches!(action.as_str(),"nova"|"lightning"|"shield") {
                saved.actions.entry(action).or_insert(sources);
            }
        }
        Ok(saved)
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

// ============================================================================
// Native Hardware Gamepad Polling (Zero-Dependency Win32 XInput + Cross-Platform)
// ============================================================================

/// Live telemetry snapshot returned by `HardwareGamepadPoller::poll_into`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GamepadTelemetry {
    pub connected_count: u8,
    pub active_slot: Option<u32>,
    pub left_stick: [f32; 2],
    pub right_stick: [f32; 2],
    pub triggers: [f32; 2],
}

/// Raw XInput gamepad layout (`XINPUT_GAMEPAD`), also used by cross-platform unit tests.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawXInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// Decodes a raw XInput controller packet into `InputState` analog axes and action buttons.
pub fn apply_raw_xinput_gamepad(raw: &RawXInputGamepad, input: &mut InputState) -> GamepadTelemetry {
    let norm_i16 = |v: i16| -> f32 {
        if v < 0 {
            (v as f32 / 32768.0).clamp(-1.0, 1.0)
        } else {
            (v as f32 / 32767.0).clamp(-1.0, 1.0)
        }
    };
    let mut lx = norm_i16(raw.thumb_lx);
    let mut ly = norm_i16(raw.thumb_ly);
    let rx = norm_i16(raw.thumb_rx);
    let ry = norm_i16(raw.thumb_ry);
    let lt = (raw.left_trigger as f32 / 255.0).clamp(0.0, 1.0);
    let rt = (raw.right_trigger as f32 / 255.0).clamp(0.0, 1.0);

    // D-Pad digital fallback into analog movement axes
    if (raw.buttons & 0x0001) != 0 {
        ly = 1.0;
    }
    if (raw.buttons & 0x0002) != 0 {
        ly = -1.0;
    }
    if (raw.buttons & 0x0004) != 0 {
        lx = -1.0;
    }
    if (raw.buttons & 0x0008) != 0 {
        lx = 1.0;
    }

    input.set_axis("move_x", lx);
    input.set_axis("move_y", ly);
    input.set_axis("look_x", rx);
    input.set_axis("look_y", ry);
    input.set_axis("left_trigger", lt);
    input.set_axis("right_trigger", rt);

    // Standard XInput button bitmask mapping (Xbox / Steam Deck / DS4-DS5 via Steam Input)
    input.set_source(InputSource::GamepadButton("South".into()), (raw.buttons & 0x1000) != 0); // A
    input.set_source(InputSource::GamepadButton("East".into()), (raw.buttons & 0x2000) != 0); // B
    input.set_source(InputSource::GamepadButton("West".into()), (raw.buttons & 0x4000) != 0); // X
    input.set_source(InputSource::GamepadButton("North".into()), (raw.buttons & 0x8000) != 0); // Y
    input.set_source(
        InputSource::GamepadButton("LeftShoulder".into()),
        (raw.buttons & 0x0100) != 0 || lt > 0.35,
    );
    input.set_source(
        InputSource::GamepadButton("RightShoulder".into()),
        (raw.buttons & 0x0200) != 0 || rt > 0.35,
    );
    input.set_source(InputSource::GamepadButton("LeftThumb".into()), (raw.buttons & 0x0040) != 0);
    input.set_source(InputSource::GamepadButton("RightThumb".into()), (raw.buttons & 0x0080) != 0);

    GamepadTelemetry {
        connected_count: 1,
        active_slot: Some(0),
        left_stick: [lx, ly],
        right_stick: [rx, ry],
        triggers: [lt, rt],
    }
}

#[cfg(target_os = "windows")]
mod win_xinput {
    use super::RawXInputGamepad;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    pub struct XInputState {
        pub packet_number: u32,
        pub gamepad: RawXInputGamepad,
    }

    pub type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *mut c_void;
    }

    pub fn load_xinput_get_state() -> Option<XInputGetStateFn> {
        for dll in [
            b"xinput1_4.dll\0".as_slice(),
            b"xinput1_3.dll\0".as_slice(),
            b"xinput9_1_0.dll\0".as_slice(),
        ] {
            unsafe {
                let handle = LoadLibraryA(dll.as_ptr());
                if !handle.is_null() {
                    let proc = GetProcAddress(handle, b"XInputGetState\0".as_ptr());
                    if !proc.is_null() {
                        return Some(std::mem::transmute::<*mut c_void, XInputGetStateFn>(proc));
                    }
                }
            }
        }
        None
    }
}

/// Zero-dependency hardware Gamepad poller (native XInput DLL on Windows, clean fallback elsewhere).
pub struct HardwareGamepadPoller {
    #[cfg(target_os = "windows")]
    get_state_fn: Option<win_xinput::XInputGetStateFn>,
    pub last_telemetry: GamepadTelemetry,
}

impl Default for HardwareGamepadPoller {
    fn default() -> Self {
        Self::new()
    }
}

impl HardwareGamepadPoller {
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "windows")]
            get_state_fn: win_xinput::load_xinput_get_state(),
            last_telemetry: GamepadTelemetry::default(),
        }
    }

    /// Polls physical USB/Bluetooth controllers (slots 0..4) and injects sticks + buttons into `InputState`.
    pub fn poll_into(&mut self, input: &mut InputState) -> GamepadTelemetry {
        #[cfg(target_os = "windows")]
        {
            if let Some(get_state) = self.get_state_fn {
                let mut connected = 0u8;
                let mut first_active: Option<(u32, RawXInputGamepad)> = None;
                for slot in 0..4u32 {
                    let mut st = win_xinput::XInputState::default();
                    let res = unsafe { get_state(slot, &mut st) };
                    if res == 0 {
                        connected += 1;
                        if first_active.is_none() {
                            first_active = Some((slot, st.gamepad));
                        }
                    }
                }
                if let Some((slot, raw)) = first_active {
                    let mut tel = apply_raw_xinput_gamepad(&raw, input);
                    tel.connected_count = connected;
                    tel.active_slot = Some(slot);
                    self.last_telemetry = tel;
                    return tel;
                }
            }
        }
        let _ = input;
        self.last_telemetry = GamepadTelemetry::default();
        self.last_telemetry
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

    #[test]
    fn xinput_raw_gamepad_decodes_sticks_and_combat_buttons() {
        let mut state = InputState::new(InputMap::default_action_map());
        let raw = RawXInputGamepad {
            buttons: 0x1000 | 0x4000 | 0x0100 | 0x0080, // A (jump) + X (attack) + LB (block) + R3 (lock_on)
            left_trigger: 0,
            right_trigger: 200, // RT -> dodge
            thumb_lx: 32767,
            thumb_ly: 0,
            thumb_rx: -16384,
            thumb_ry: 0,
        };
        let tel = apply_raw_xinput_gamepad(&raw, &mut state);
        assert_eq!(tel.connected_count, 1);
        assert!((tel.left_stick[0] - 1.0).abs() < 1e-3);
        assert!(state.is_action_pressed("jump"));
        assert!(state.is_action_pressed("attack"));
        assert!(state.is_action_pressed("block"));
        assert!(state.is_action_pressed("lock_on"));
        assert!(state.is_action_pressed("dodge"));
    }
}
