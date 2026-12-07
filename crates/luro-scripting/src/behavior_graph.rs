//! Visual Behavior Graph ("Blueprints") → deterministic `--!strict` Luau compiler (0 AI tokens!).
//!
//! Allows game creators to build gameplay logic visually by wiring Event, Condition, and Action
//! nodes, then compile directly into sandboxed `--!strict` Luau scripts executed by `ScriptHost`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BehaviorNodeKind {
    // Event entry nodes
    OnUpdate,
    OnKeyJump,
    OnKeyAttack,
    OnInterval { seconds: f32 },
    // Condition nodes
    IfMoving,
    // Action nodes
    MoveOffset { dx: f32, dy: f32, dz: f32 },
    OrbitMotion { radius: f32, speed: f32 },
    RotateSpin { rx: f32, ry: f32, rz: f32 },
    PulseScale { base: f32, amp: f32, speed: f32 },
    RainbowColor { speed: f32 },
    PlaySfx { preset: String },
    SpawnEntity { name: String, mesh_uri: String, offset_y: f32 },
    LogMessage { text: String },
}

impl BehaviorNodeKind {
    pub fn title(&self) -> &'static str {
        match self {
            BehaviorNodeKind::OnUpdate => "Evento: OnUpdate (Frame)",
            BehaviorNodeKind::OnKeyJump => "Evento: Al Saltar [Espacio]",
            BehaviorNodeKind::OnKeyAttack => "Evento: Al Atacar [F]",
            BehaviorNodeKind::OnInterval { .. } => "Evento: Cada N Segundos",
            BehaviorNodeKind::IfMoving => "Condición: Si Se Mueve",
            BehaviorNodeKind::MoveOffset { .. } => "Acción: Mover (X, Y, Z)",
            BehaviorNodeKind::OrbitMotion { .. } => "Acción: Patrulla Orbital",
            BehaviorNodeKind::RotateSpin { .. } => "Acción: Rotar Continuo",
            BehaviorNodeKind::PulseScale { .. } => "Acción: Pulsar Escala",
            BehaviorNodeKind::RainbowColor { .. } => "Acción: Color Arcoíris",
            BehaviorNodeKind::PlaySfx { .. } => "Acción: Reproducir SFX",
            BehaviorNodeKind::SpawnEntity { .. } => "Acción: Spawnear Entidad",
            BehaviorNodeKind::LogMessage { .. } => "Acción: Log Consola",
        }
    }

    pub fn is_event(&self) -> bool {
        matches!(
            self,
            BehaviorNodeKind::OnUpdate
                | BehaviorNodeKind::OnKeyJump
                | BehaviorNodeKind::OnKeyAttack
                | BehaviorNodeKind::OnInterval { .. }
        )
    }

    pub fn category_color(&self) -> [u8; 3] {
        match self {
            BehaviorNodeKind::OnUpdate
            | BehaviorNodeKind::OnKeyJump
            | BehaviorNodeKind::OnKeyAttack
            | BehaviorNodeKind::OnInterval { .. } => [22, 163, 74], // Green events
            BehaviorNodeKind::IfMoving => [217, 119, 6], // Amber conditions
            _ => [37, 99, 235], // Blue actions
        }
    }

    pub fn summary(&self) -> String {
        match self {
            BehaviorNodeKind::OnUpdate => "Ejecuta cada frame (dt)".into(),
            BehaviorNodeKind::OnKeyJump => "Dispara con input_jump".into(),
            BehaviorNodeKind::OnKeyAttack => "Dispara con input_attack".into(),
            BehaviorNodeKind::OnInterval { seconds } => format!("Cada {:.1}s", seconds),
            BehaviorNodeKind::IfMoving => "input_x ~= 0 o input_y ~= 0".into(),
            BehaviorNodeKind::MoveOffset { dx, dy, dz } => {
                format!("({:.1}, {:.1}, {:.1}) * dt", dx, dy, dz)
            }
            BehaviorNodeKind::OrbitMotion { radius, speed } => {
                format!("Radio {:.1} · Vel {:.1}", radius, speed)
            }
            BehaviorNodeKind::RotateSpin { rx, ry, rz } => {
                format!("Rot ({:.1}, {:.1}, {:.1})", rx, ry, rz)
            }
            BehaviorNodeKind::PulseScale { base, amp, speed } => {
                format!("{:.2} ± {:.2} ({:.1}x)", base, amp, speed)
            }
            BehaviorNodeKind::RainbowColor { speed } => format!("Ciclo RGB ({:.1}x)", speed),
            BehaviorNodeKind::PlaySfx { preset } => format!("SFX: {preset}"),
            BehaviorNodeKind::SpawnEntity { name, offset_y, .. } => {
                format!("{name} (+{:.1}Y)", offset_y)
            }
            BehaviorNodeKind::LogMessage { text } => format!("\"{text}\""),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BehaviorNodeUi {
    pub id: u32,
    pub kind: BehaviorNodeKind,
    pub pos: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BehaviorEdge {
    pub from_node: u32,
    pub to_node: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BehaviorGraph {
    pub name: String,
    pub nodes: Vec<BehaviorNodeUi>,
    pub edges: Vec<BehaviorEdge>,
}

impl Default for BehaviorGraph {
    fn default() -> Self {
        Self::preset_orbital_patrol()
    }
}

impl BehaviorGraph {
    pub fn preset_orbital_patrol() -> Self {
        Self {
            name: "BP_PatrullaOrbital".into(),
            nodes: vec![
                BehaviorNodeUi {
                    id: 1,
                    kind: BehaviorNodeKind::OnUpdate,
                    pos: [28.0, 90.0],
                },
                BehaviorNodeUi {
                    id: 2,
                    kind: BehaviorNodeKind::OrbitMotion {
                        radius: 2.2,
                        speed: 1.6,
                    },
                    pos: [240.0, 50.0],
                },
                BehaviorNodeUi {
                    id: 3,
                    kind: BehaviorNodeKind::RotateSpin {
                        rx: 0.0,
                        ry: 2.0,
                        rz: 0.0,
                    },
                    pos: [455.0, 50.0],
                },
                BehaviorNodeUi {
                    id: 4,
                    kind: BehaviorNodeKind::PulseScale {
                        base: 1.0,
                        amp: 0.14,
                        speed: 2.4,
                    },
                    pos: [240.0, 165.0],
                },
            ],
            edges: vec![
                BehaviorEdge { from_node: 1, to_node: 2 },
                BehaviorEdge { from_node: 2, to_node: 3 },
                BehaviorEdge { from_node: 1, to_node: 4 },
            ],
        }
    }

    pub fn preset_jump_booster() -> Self {
        Self {
            name: "BP_ImpulsoSalto".into(),
            nodes: vec![
                BehaviorNodeUi {
                    id: 1,
                    kind: BehaviorNodeKind::OnKeyJump,
                    pos: [28.0, 95.0],
                },
                BehaviorNodeUi {
                    id: 2,
                    kind: BehaviorNodeKind::MoveOffset {
                        dx: 0.0,
                        dy: 4.5,
                        dz: 0.0,
                    },
                    pos: [245.0, 60.0],
                },
                BehaviorNodeUi {
                    id: 3,
                    kind: BehaviorNodeKind::PlaySfx {
                        preset: "jump".into(),
                    },
                    pos: [465.0, 60.0],
                },
                BehaviorNodeUi {
                    id: 4,
                    kind: BehaviorNodeKind::LogMessage {
                        text: "Boost activado!".into(),
                    },
                    pos: [465.0, 165.0],
                },
            ],
            edges: vec![
                BehaviorEdge { from_node: 1, to_node: 2 },
                BehaviorEdge { from_node: 2, to_node: 3 },
                BehaviorEdge { from_node: 2, to_node: 4 },
            ],
        }
    }

    pub fn preset_turret_spawner() -> Self {
        Self {
            name: "BP_TorretaSpawner".into(),
            nodes: vec![
                BehaviorNodeUi {
                    id: 1,
                    kind: BehaviorNodeKind::OnInterval { seconds: 1.5 },
                    pos: [28.0, 90.0],
                },
                BehaviorNodeUi {
                    id: 2,
                    kind: BehaviorNodeKind::SpawnEntity {
                        name: "PlasmaOrb".into(),
                        mesh_uri: "builtin://sphere".into(),
                        offset_y: 1.2,
                    },
                    pos: [250.0, 65.0],
                },
                BehaviorNodeUi {
                    id: 3,
                    kind: BehaviorNodeKind::PlaySfx {
                        preset: "laser".into(),
                    },
                    pos: [470.0, 65.0],
                },
            ],
            edges: vec![
                BehaviorEdge { from_node: 1, to_node: 2 },
                BehaviorEdge { from_node: 2, to_node: 3 },
            ],
        }
    }

    pub fn preset_rainbow_crystal() -> Self {
        Self {
            name: "BP_CristalArcoiris".into(),
            nodes: vec![
                BehaviorNodeUi {
                    id: 1,
                    kind: BehaviorNodeKind::OnUpdate,
                    pos: [28.0, 90.0],
                },
                BehaviorNodeUi {
                    id: 2,
                    kind: BehaviorNodeKind::RotateSpin {
                        rx: 0.0,
                        ry: 2.5,
                        rz: 0.0,
                    },
                    pos: [240.0, 45.0],
                },
                BehaviorNodeUi {
                    id: 3,
                    kind: BehaviorNodeKind::RainbowColor { speed: 1.8 },
                    pos: [455.0, 45.0],
                },
                BehaviorNodeUi {
                    id: 4,
                    kind: BehaviorNodeKind::PulseScale {
                        base: 1.0,
                        amp: 0.18,
                        speed: 3.0,
                    },
                    pos: [240.0, 160.0],
                },
            ],
            edges: vec![
                BehaviorEdge { from_node: 1, to_node: 2 },
                BehaviorEdge { from_node: 2, to_node: 3 },
                BehaviorEdge { from_node: 1, to_node: 4 },
            ],
        }
    }

    pub fn add_node_chained(&mut self, kind: BehaviorNodeKind) -> u32 {
        let next_id = self.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
        let last_id = self.nodes.last().map(|n| n.id);
        let col = (self.nodes.len() % 3) as f32;
        let row = (self.nodes.len() / 3) as f32;
        self.nodes.push(BehaviorNodeUi {
            id: next_id,
            kind: kind.clone(),
            pos: [36.0 + col * 215.0, 48.0 + row * 115.0],
        });
        if !kind.is_event() {
            if let Some(prev) = last_id {
                self.edges.push(BehaviorEdge {
                    from_node: prev,
                    to_node: next_id,
                });
            }
        }
        next_id
    }

    /// Connects two distinct nodes without duplicates or self-loops.
    pub fn connect(&mut self, from_node: u32, to_node: u32) -> bool {
        if from_node == to_node {
            return false;
        }
        let has_from = self.nodes.iter().any(|n| n.id == from_node);
        let has_to = self.nodes.iter().any(|n| n.id == to_node && !n.kind.is_event());
        if !has_from || !has_to {
            return false;
        }
        if self
            .edges
            .iter()
            .any(|e| e.from_node == from_node && e.to_node == to_node)
        {
            return false;
        }
        self.edges.push(BehaviorEdge { from_node, to_node });
        true
    }

    pub fn disconnect(&mut self, from_node: u32, to_node: u32) {
        self.edges
            .retain(|e| !(e.from_node == from_node && e.to_node == to_node));
    }

    pub fn remove_node(&mut self, node_id: u32) {
        self.nodes.retain(|n| n.id != node_id);
        self.edges
            .retain(|e| e.from_node != node_id && e.to_node != node_id);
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

    /// Deterministically compiles this visual Blueprint graph into validated `--!strict` Luau
    /// compatible with `ScriptHost` (zero external Lua libraries, 0 AI tokens).
    pub fn compile_to_luau(&self) -> String {
        let mut out = String::new();
        out.push_str("--!strict\n");
        out.push_str(&format!("-- Auto-compiled from Luro Blueprint: {}\n", self.name));
        out.push_str("local function _wave(x)\n");
        out.push_str("    local t = ((x % 6.283185) / 3.1415926) - 1.0\n");
        out.push_str("    local a = t < 0 and -t or t\n");
        out.push_str("    return 4.0 * t * (1.0 - a)\n");
        out.push_str("end\n");
        out.push_str("local function _cwave(x) return _wave(x + 1.570796) end\n\n");
        out.push_str("function on_update(dt: number)\n");

        let mut emitted_any = false;
        for node in &self.nodes {
            if !node.kind.is_event() {
                continue;
            }
            emitted_any = true;
            let mut visited = HashSet::new();
            visited.insert(node.id);
            match &node.kind {
                BehaviorNodeKind::OnUpdate => {
                    self.emit_children(node.id, 1, &mut visited, &mut out);
                }
                BehaviorNodeKind::OnKeyJump => {
                    out.push_str("    if input_jump then\n");
                    self.emit_children(node.id, 2, &mut visited, &mut out);
                    out.push_str("    end\n");
                }
                BehaviorNodeKind::OnKeyAttack => {
                    out.push_str("    if input_attack then\n");
                    self.emit_children(node.id, 2, &mut visited, &mut out);
                    out.push_str("    end\n");
                }
                BehaviorNodeKind::OnInterval { seconds } => {
                    let s = seconds.max(0.1);
                    let key = format!("bp_cd_{}", node.id);
                    out.push_str(&format!("    local _t{id} = get_state(\"{key}\", 0) + dt\n", id = node.id));
                    out.push_str(&format!("    if _t{id} >= {s:.2} then\n", id = node.id));
                    out.push_str(&format!("        set_state(\"{key}\", 0)\n"));
                    self.emit_children(node.id, 2, &mut visited, &mut out);
                    out.push_str("    else\n");
                    out.push_str(&format!("        set_state(\"{key}\", _t{id})\n", id = node.id));
                    out.push_str("    end\n");
                }
                _ => {}
            }
        }

        if !emitted_any {
            out.push_str("    -- Add an Event node (OnUpdate / OnKeyJump / OnInterval) to run actions\n");
        }
        out.push_str("end\n");
        out
    }

    fn emit_children(
        &self,
        parent_id: u32,
        indent: usize,
        visited: &mut HashSet<u32>,
        out: &mut String,
    ) {
        let pad = "    ".repeat(indent);
        for edge in &self.edges {
            if edge.from_node != parent_id || !visited.insert(edge.to_node) {
                continue;
            }
            let Some(child) = self.nodes.iter().find(|n| n.id == edge.to_node) else {
                continue;
            };
            match &child.kind {
                BehaviorNodeKind::IfMoving => {
                    out.push_str(&format!("{pad}if input_x ~= 0 or input_y ~= 0 then\n"));
                    self.emit_children(child.id, indent + 1, visited, out);
                    out.push_str(&format!("{pad}end\n"));
                }
                BehaviorNodeKind::MoveOffset { dx, dy, dz } => {
                    out.push_str(&format!(
                        "{pad}move({dx:.3} * dt, {dy:.3} * dt, {dz:.3} * dt)\n"
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::OrbitMotion { radius, speed } => {
                    out.push_str(&format!(
                        "{pad}move(_cwave(elapsed * {speed:.3}) * {radius:.3} * dt, 0, _wave(elapsed * {speed:.3}) * {radius:.3} * dt)\n"
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::RotateSpin { rx, ry, rz } => {
                    out.push_str(&format!(
                        "{pad}rotate({rx:.3} * dt, {ry:.3} * dt, {rz:.3} * dt)\n"
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::PulseScale { base, amp, speed } => {
                    out.push_str(&format!(
                        "{pad}local _ps{id} = {base:.3} + _wave(elapsed * {speed:.3}) * {amp:.3}\n",
                        id = child.id
                    ));
                    out.push_str(&format!(
                        "{pad}set_scale(_ps{id}, _ps{id}, _ps{id})\n",
                        id = child.id
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::RainbowColor { speed } => {
                    out.push_str(&format!(
                        "{pad}set_color(0.55 + 0.45 * _wave(elapsed * {speed:.3}), 0.55 + 0.45 * _wave(elapsed * {speed:.3} + 2.09), 0.55 + 0.45 * _wave(elapsed * {speed:.3} + 4.18))\n"
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::PlaySfx { preset } => {
                    let safe = preset.replace('"', "");
                    out.push_str(&format!("{pad}play_sfx(\"{safe}\")\n"));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::SpawnEntity {
                    name,
                    mesh_uri,
                    offset_y,
                } => {
                    let sname = name.replace('"', "");
                    let smesh = mesh_uri.replace('"', "");
                    out.push_str(&format!(
                        "{pad}spawn_entity(\"{sname}\", \"{smesh}\", pos_x, pos_y + {offset_y:.2}, pos_z)\n"
                    ));
                    self.emit_children(child.id, indent, visited, out);
                }
                BehaviorNodeKind::LogMessage { text } => {
                    let safe = text.replace('"', "'");
                    out.push_str(&format!("{pad}log(\"{safe}\")\n"));
                    self.emit_children(child.id, indent, visited, out);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ScriptHost;
    use luro_core::{EntityBlueprint, LuroWorld, SceneDocument, SceneMode, ScriptAttachment};
    use luro_input::{InputMap, InputSource, InputState};
    use std::collections::BTreeMap;

    #[test]
    fn all_behavior_graph_presets_compile_validate_and_execute_cleanly() {
        let presets = [
            BehaviorGraph::preset_orbital_patrol(),
            BehaviorGraph::preset_jump_booster(),
            BehaviorGraph::preset_turret_spawner(),
            BehaviorGraph::preset_rainbow_crystal(),
        ];

        for bp_graph in presets {
            let luau = bp_graph.compile_to_luau();
            assert!(luau.starts_with("--!strict"));
            let mut host = ScriptHost::default();
            let uri = format!("blueprints/{}.luau", bp_graph.name);
            host.register_script(&uri, &luau)
                .unwrap_or_else(|e| panic!("Preset {} failed validation: {e}\n{luau}", bp_graph.name));

            let mut doc = SceneDocument::new("BpTest", SceneMode::D3);
            let mut e = EntityBlueprint::new("Actor");
            e.scripts.push(ScriptAttachment {
                script_uri: uri,
                params: BTreeMap::new(),
            });
            doc.entities.push(e);
            let mut world = LuroWorld::from_scene(&doc);
            let mut input = InputState::new(InputMap::default_action_map());
            input.set_source(InputSource::Key("Space".into()), true);

            let rep = host.tick_custom_scripts(&mut world, &input, 1.6);
            assert!(
                rep.errors.is_empty(),
                "Preset {} runtime error: {:?}\n{}",
                bp_graph.name,
                rep.errors,
                luau
            );
        }
    }

    #[test]
    fn blueprint_connect_disconnect_remove_and_file_roundtrip_work() {
        let mut g = BehaviorGraph::preset_orbital_patrol();
        let added = g.add_node_chained(BehaviorNodeKind::PlaySfx { preset: "coin".into() });
        assert!(g.connect(1, added));
        assert!(!g.connect(1, added)); // duplicate rejected
        assert!(!g.connect(added, added)); // self-loop rejected

        let tmp = std::env::temp_dir().join(format!("luro_bp_test_{}.lblueprint", std::process::id()));
        g.save_to_file(&tmp).expect("save .lblueprint");
        let loaded = BehaviorGraph::load_from_file(&tmp).expect("load .lblueprint");
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(loaded, g);

        g.remove_node(added);
        assert!(!g.nodes.iter().any(|n| n.id == added));
        assert!(!g.edges.iter().any(|e| e.to_node == added || e.from_node == added));
    }
}
