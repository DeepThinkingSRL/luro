//! Deterministic built-in 2D/3D controllers, cameras, gameplay systems, and procedural generators.
//! Every capability here executes with **0 AI tokens** and serves as Level 0 of Resolve-Before-Generate.

use luro_core::SceneMode;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityMode {
    D2,
    D3,
    Both,
}

impl CapabilityMode {
    pub fn matches_scene(&self, mode: SceneMode) -> bool {
        match (self, mode) {
            (CapabilityMode::Both, _) => true,
            (CapabilityMode::D2, SceneMode::D2) => true,
            (CapabilityMode::D3, SceneMode::D3) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParameterSpec {
    pub param_type: String,
    pub default_value: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StdlibCapability {
    pub id: String,
    pub version: String,
    pub mode: CapabilityMode,
    pub summary: String,
    pub capabilities: Vec<String>,
    pub tags: Vec<String>,
    pub parameters: BTreeMap<String, ParameterSpec>,
}

/// Returns the deterministic built-in library embedded into every Luro Engine binary.
pub fn builtin_capabilities() -> Vec<StdlibCapability> {
    vec![
        StdlibCapability {
            id: "luro.movement.tps_3d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D3,
            summary: "Controlador 3D en tercera persona con movimiento WASD/gamepad/touch, salto, rampas y cámara orbital.".into(),
            capabilities: vec![
                "movement_3d".into(),
                "third_person".into(),
                "character_controller".into(),
                "jump".into(),
                "slope_handling".into(),
            ],
            tags: vec![
                "3d".into(),
                "tps".into(),
                "mover".into(),
                "movimiento".into(),
                "mundo".into(),
                "personaje".into(),
                "character".into(),
                "controller".into(),
                "walk".into(),
                "run".into(),
            ],
            parameters: BTreeMap::from([
                (
                    "walk_speed".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "5.0".into(),
                        description: "Base walking speed in m/s".into(),
                    },
                ),
                (
                    "jump_force".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "8.5".into(),
                        description: "Vertical jump impulse".into(),
                    },
                ),
            ]),
        },
        StdlibCapability {
            id: "luro.movement.fps_3d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D3,
            summary: "Controlador 3D en primera persona (FPS) con mouse look, strafe, sprint y salto.".into(),
            capabilities: vec![
                "movement_3d".into(),
                "first_person".into(),
                "mouse_look".into(),
                "jump".into(),
            ],
            tags: vec![
                "3d".into(),
                "fps".into(),
                "primera".into(),
                "persona".into(),
                "shooter".into(),
                "movimiento".into(),
            ],
            parameters: BTreeMap::from([(
                "sensitivity".into(),
                ParameterSpec {
                    param_type: "f32".into(),
                    default_value: "0.15".into(),
                    description: "Look sensitivity".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.movement.platformer_2d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D2,
            summary: "Controlador 2D de plataformas con coyote time, jump buffer y wall slide.".into(),
            capabilities: vec![
                "movement_2d".into(),
                "platformer".into(),
                "coyote_time".into(),
                "jump_buffer".into(),
            ],
            tags: vec![
                "2d".into(),
                "platformer".into(),
                "plataformas".into(),
                "saltar".into(),
                "jump".into(),
                "movimiento".into(),
            ],
            parameters: BTreeMap::from([(
                "move_speed".into(),
                ParameterSpec {
                    param_type: "f32".into(),
                    default_value: "6.0".into(),
                    description: "Horizontal speed".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.movement.topdown_2d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D2,
            summary: "Controlador 2D top-down de 8 direcciones ideal para RPG, roguelike y acción.".into(),
            capabilities: vec!["movement_2d".into(), "top_down".into(), "eight_way".into()],
            tags: vec![
                "2d".into(),
                "topdown".into(),
                "rpg".into(),
                "roguelike".into(),
                "movimiento".into(),
                "mover".into(),
            ],
            parameters: BTreeMap::from([(
                "speed".into(),
                ParameterSpec {
                    param_type: "f32".into(),
                    default_value: "5.0".into(),
                    description: "Movement speed".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.gameplay.health_damage".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::Both,
            summary: "Sistema de vida, daño, invulnerabilidad temporal y eventos de muerte.".into(),
            capabilities: vec!["health".into(), "damage".into(), "death_event".into()],
            tags: vec![
                "vida".into(),
                "salud".into(),
                "hp".into(),
                "health".into(),
                "damage".into(),
                "combate".into(),
            ],
            parameters: BTreeMap::from([(
                "max_hp".into(),
                ParameterSpec {
                    param_type: "f32".into(),
                    default_value: "100.0".into(),
                    description: "Maximum health points".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.gameplay.inventory_slots".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::Both,
            summary: "Sistema de inventario por slots apilables con serialización para guardado.".into(),
            capabilities: vec!["inventory".into(), "items".into(), "stacking".into()],
            tags: vec![
                "inventario".into(),
                "inventory".into(),
                "items".into(),
                "mochila".into(),
                "rpg".into(),
            ],
            parameters: BTreeMap::from([(
                "slot_count".into(),
                ParameterSpec {
                    param_type: "u32".into(),
                    default_value: "24".into(),
                    description: "Total inventory slots".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.ui.touch_controls".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::Both,
            summary: "Controles táctiles móviles automáticos (joystick virtual + botones de acción).".into(),
            capabilities: vec!["mobile_touch".into(), "virtual_joystick".into(), "hud".into()],
            tags: vec![
                "mobile".into(),
                "movil".into(),
                "android".into(),
                "ios".into(),
                "touch".into(),
                "joystick".into(),
            ],
            parameters: BTreeMap::new(),
        },
    ]
}
