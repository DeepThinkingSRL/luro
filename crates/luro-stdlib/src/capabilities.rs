//! Built-in deterministic capability catalog indexed by Luro Vault (0 AI tokens).

use crate::{CapabilityMode, ParameterSpec, StdlibCapability};
use std::collections::BTreeMap;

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
                        default_value: "5.5".into(),
                        description: "Base walking speed in m/s".into(),
                    },
                ),
                (
                    "jump_force".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "7.5".into(),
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
                "walk_speed".into(),
                ParameterSpec {
                    param_type: "f32".into(),
                    default_value: "6.0".into(),
                    description: "FPS walk speed".into(),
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
            parameters: BTreeMap::from([
                (
                    "move_speed".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "6.0".into(),
                        description: "Horizontal speed".into(),
                    },
                ),
                (
                    "jump_force".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "9.5".into(),
                        description: "Jump impulse".into(),
                    },
                ),
            ]),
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
            id: "luro.gameplay.collectible".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::Both,
            summary: "Objeto coleccionable animado (rotación + flotación) con detección de recogida y puntuación.".into(),
            capabilities: vec!["collectible".into(), "score".into(), "pickup".into()],
            tags: vec![
                "moneda".into(),
                "coin".into(),
                "collectible".into(),
                "coleccionable".into(),
                "item".into(),
                "puntos".into(),
            ],
            parameters: BTreeMap::from([(
                "points".into(),
                ParameterSpec {
                    param_type: "u32".into(),
                    default_value: "10".into(),
                    description: "Points awarded on pickup".into(),
                },
            )]),
        },
        StdlibCapability {
            id: "luro.ai.patrol_enemy".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::Both,
            summary: "Enemigo determinista con patrulla cíclica configurable para 2D y 3D.".into(),
            capabilities: vec!["enemy_ai".into(), "patrol".into(), "fsm".into()],
            tags: vec![
                "enemigo".into(),
                "enemy".into(),
                "patrulla".into(),
                "patrol".into(),
                "ia".into(),
                "npc".into(),
            ],
            parameters: BTreeMap::from([
                (
                    "patrol_speed".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "1.8".into(),
                        description: "Patrol oscillation speed".into(),
                    },
                ),
                (
                    "patrol_radius".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "2.5".into(),
                        description: "Patrol travel radius".into(),
                    },
                ),
            ]),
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
        StdlibCapability {
            id: "luro.arcade.cannon_defense_2d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D2,
            summary: "Arcade 2D de defensa de huevos con cañón balístico rotatorio (arco 8°-85°), oleadas infinitas de pájaros voladores, robo de huevos en picada al cruzar la vertical y puntuación infinita.".into(),
            capabilities: vec!["cannon_2d".into(), "ballistic_bombs".into(), "egg_defense".into(), "infinite_waves".into()],
            tags: vec![
                "2d".into(),
                "arcade".into(),
                "cannon".into(),
                "cañon".into(),
                "bombas".into(),
                "huevos".into(),
                "pajaros".into(),
                "picapiedras".into(),
            ],
            parameters: BTreeMap::from([
                (
                    "sprite_dir".into(),
                    ParameterSpec {
                        param_type: "string".into(),
                        default_value: "assets/sprites".into(),
                        description: "Directory containing 2D PNG sprites (bomb.png, bird_sheet.png, dino_egg.png)".into(),
                    },
                ),
                (
                    "bomb_speed".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "17.5".into(),
                        description: "Initial launch velocity of cannon bombs".into(),
                    },
                ),
                (
                    "bomb_gravity".into(),
                    ParameterSpec {
                        param_type: "f32".into(),
                        default_value: "11.5".into(),
                        description: "Gravity pulling bombs along a parabolic arc".into(),
                    },
                ),
            ]),
        },
        StdlibCapability {
            id: "luro.cards.tabletop_25d".into(),
            version: "1.0.0".into(),
            mode: CapabilityMode::D2,
            summary: "Sistema 2.5D/3D de tablero de cartas con abanico de mano, 7 slots compactables, flecha curva Bézier, TweenTrack y VisualEventQueue desacoplada (Full/Fast/ReducedMotion/Competitive).".into(),
            capabilities: vec!["card_fan".into(), "bezier_targeting".into(), "tween_engine".into(), "visual_event_queue".into()],
            tags: vec!["cards".into(), "ccg".into(), "tabletop".into(), "tween".into(), "bezier".into(), "cartas".into()],
            parameters: BTreeMap::from([
                (
                    "speed_mode".into(),
                    ParameterSpec {
                        param_type: "string".into(),
                        default_value: "Full".into(),
                        description: "Animation speed preset: Full | Fast | ReducedMotion | Competitive".into(),
                    },
                ),
                (
                    "max_board_slots".into(),
                    ParameterSpec {
                        param_type: "u32".into(),
                        default_value: "7".into(),
                        description: "Number of ordered compactable creature slots per side".into(),
                    },
                ),
            ]),
        },
    ]
}
