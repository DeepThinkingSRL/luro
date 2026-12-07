//! Sandboxed Lua / Luau scripting runtime built on `piccolo` (100% pure Rust VM with fuel budgets).
//!
//! Supports Luau `--!strict` validation, sandbox enforcement, Visual Behavior Graphs ("Blueprints"),
//! and live execution of `on_update(dt)` gameplay scripts reading `InputState` and mutating `LuroWorld`.

pub mod behavior_graph;
pub use behavior_graph::{BehaviorEdge, BehaviorGraph, BehaviorNodeKind, BehaviorNodeUi};

use glam::{EulerRot, Quat, Vec3};
use luro_core::{
    EntityBlueprint, LuroWorld, MeshComponent, ScriptList, SpriteComponent, StableId, Transform3D,
};
use luro_input::InputState;
use piccolo::{Closure, Executor, Fuel, Lua};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::SystemTime;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum ScriptError {
    #[error("Script validation failed: {0}")]
    Validation(String),
    #[error("Script runtime error: {0}")]
    Runtime(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SandboxPolicy {
    pub max_fuel_per_frame: i32,
    pub allow_filesystem: bool,
    pub allow_network: bool,
    pub require_strict_types: bool,
}

impl Default for SandboxPolicy {
    fn default() -> Self {
        Self {
            max_fuel_per_frame: 20_000,
            allow_filesystem: false,
            allow_network: false,
            require_strict_types: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScriptExecutionReport {
    pub logs: Vec<String>,
    pub errors: Vec<String>,
    pub sfx_events: Vec<String>,
}

pub struct ScriptHost {
    pub policy: SandboxPolicy,
    pub script_sources: HashMap<String, String>,
    pub last_logs: Vec<String>,
    pub entity_state: HashMap<(Uuid, String), BTreeMap<String, String>>,
    pub elapsed: f32,
    file_mtimes: HashMap<String, SystemTime>,
}

impl Default for ScriptHost {
    fn default() -> Self {
        Self::new(SandboxPolicy::default())
    }
}

impl ScriptHost {
    pub fn new(policy: SandboxPolicy) -> Self {
        Self {
            policy,
            script_sources: HashMap::new(),
            last_logs: Vec::new(),
            entity_state: HashMap::new(),
            elapsed: 0.0,
            file_mtimes: HashMap::new(),
        }
    }

    pub fn reset_runtime_state(&mut self) {
        self.entity_state.clear();
        self.elapsed = 0.0;
    }

    /// Returns all live persistent `get_state`/`set_state` script variable maps for `entity_uuid` (Live Debugger).
    pub fn entity_state_entries(&self, entity_uuid: Uuid) -> Vec<(String, BTreeMap<String, String>)> {
        let mut out: Vec<(String, BTreeMap<String, String>)> = self
            .entity_state
            .iter()
            .filter(|((eid, _), _)| *eid == entity_uuid)
            .map(|((_, uri), vars)| (uri.clone(), vars.clone()))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Injects or mutates a persistent Luau/Blueprint state variable live during Play Mode.
    pub fn set_entity_state_var(
        &mut self,
        entity_uuid: Uuid,
        script_uri: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.entity_state
            .entry((entity_uuid, script_uri.into()))
            .or_default()
            .insert(key.into(), value.into());
    }

    /// Removes a persistent Luau/Blueprint state variable live during Play Mode.
    pub fn remove_entity_state_var(&mut self, entity_uuid: Uuid, script_uri: &str, key: &str) {
        if let Some(vars) = self.entity_state.get_mut(&(entity_uuid, script_uri.to_string())) {
            vars.remove(key);
        }
    }

    /// Counts total live script state variables currently tracked across all entities.
    pub fn total_live_state_vars(&self) -> usize {
        self.entity_state.values().map(|m| m.len()).sum()
    }

    pub fn register_script(&mut self, uri: impl Into<String>, source: impl Into<String>) -> Result<(), ScriptError> {
        let src = source.into();
        self.validate_luau_source(&src)?;
        self.script_sources.insert(uri.into(), src);
        Ok(())
    }

    pub fn has_script(&self, uri: &str) -> bool {
        self.script_sources.contains_key(uri)
    }

    /// Loads a script from memory or disk, automatically hot-reloading when the file on disk changes.
    pub fn load_script_file(&mut self, uri: &str) -> Option<String> {
        let path = Path::new(uri);
        if path.exists() {
            let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
            let needs_reload = match (mtime, self.file_mtimes.get(uri)) {
                (Some(now), Some(&prev)) => now > prev,
                (Some(_), None) => !self.script_sources.contains_key(uri),
                _ => !self.script_sources.contains_key(uri),
            };
            if needs_reload {
                if let Ok(src) = std::fs::read_to_string(path) {
                    if let Some(t) = mtime {
                        self.file_mtimes.insert(uri.to_string(), t);
                    }
                    self.script_sources.insert(uri.to_string(), src.clone());
                    return Some(src);
                }
            }
        }
        self.script_sources.get(uri).cloned()
    }

    /// Quality gate run before executing or promoting any script to the Luro Vault.
    pub fn validate_luau_source(&self, source: &str) -> Result<(), ScriptError> {
        if source.trim().is_empty() {
            return Err(ScriptError::Validation("script source is empty".into()));
        }
        if self.policy.require_strict_types && !source.contains("--!strict") {
            return Err(ScriptError::Validation(
                "script must declare `--!strict` for Luro Vault quality gate".into(),
            ));
        }
        if !self.policy.allow_filesystem
            && (source.contains("io.open") || source.contains("os.execute"))
        {
            return Err(ScriptError::Validation(
                "forbidden sandbox API detected (`io.open` / `os.execute`)".into(),
            ));
        }
        // Compile-check inside sandboxed piccolo VM
        let runnable = strip_luau_type_hints(source);
        let mut lua = Lua::empty();
        lua.try_enter(|ctx| {
            Closure::load(ctx, Some("validate"), runnable.as_bytes())?;
            Ok(())
        })
        .map_err(|e| ScriptError::Validation(format!("Lua syntax error: {e}")))?;
        Ok(())
    }

    /// Executes custom `.luau`/`.lua` scripts attached to entities in a fuel-bounded sandbox.
    /// Built-in `luro.*` scripts are handled natively by `luro-stdlib` at native Rust speed.
    pub fn tick_custom_scripts(
        &mut self,
        world: &mut LuroWorld,
        input: &InputState,
        dt: f32,
    ) -> ScriptExecutionReport {
        let mut report = ScriptExecutionReport {
            logs: Vec::new(),
            errors: Vec::new(),
            sfx_events: Vec::new(),
        };
        self.elapsed += dt;

        let mut work_items: Vec<(Uuid, Transform3D, Vec<(String, String, BTreeMap<String, String>)>)> =
            Vec::new();
        for (_e, (stable, transform, scripts)) in world
            .ecs
            .query::<(&StableId, &Transform3D, &ScriptList)>()
            .iter()
        {
            let mut custom_sources = Vec::new();
            for s in &scripts.0 {
                if s.script_uri.starts_with("luro.") || s.script_uri.starts_with("stdlib://") {
                    continue;
                }
                if let Some(src) = self.load_script_file(&s.script_uri) {
                    custom_sources.push((s.script_uri.clone(), src, s.params.clone()));
                }
            }
            if !custom_sources.is_empty() {
                work_items.push((stable.0, *transform, custom_sources));
            }
        }

        let move_x = (input.is_action_pressed("move_right") as i32
            - input.is_action_pressed("move_left") as i32) as f64;
        let move_y = (input.is_action_pressed("move_up") as i32
            - input.is_action_pressed("move_down") as i32) as f64;
        let jump_pressed = input.is_action_pressed("jump");
        let attack_pressed = input.is_action_pressed("attack");
        let interact_pressed = input.is_action_pressed("interact");

        let mut to_spawn: Vec<EntityBlueprint> = Vec::new();
        let mut to_destroy: Vec<Uuid> = Vec::new();

        for (uuid, transform, sources) in work_items {
            let mut delta = Vec3::ZERO;
            let mut abs_pos: Option<Vec3> = None;
            let mut rot_delta = Vec3::ZERO;
            let mut new_scale: Option<Vec3> = None;
            let mut new_color: Option<[f32; 4]> = None;
            let mut destroy = false;

            for (uri, src, params) in sources {
                let runnable = strip_luau_type_hints(&src);
                let state_key = (uuid, uri.clone());
                let prev_state = self.entity_state.get(&state_key).cloned().unwrap_or_default();
                match execute_entity_script(
                    &runnable,
                    dt as f64,
                    self.elapsed as f64,
                    transform,
                    move_x,
                    move_y,
                    jump_pressed,
                    attack_pressed,
                    interact_pressed,
                    &params,
                    &prev_state,
                    self.policy.max_fuel_per_frame,
                ) {
                    Ok(out) => {
                        delta += out.pos_delta;
                        if let Some(p) = out.abs_pos {
                            abs_pos = Some(p);
                        }
                        rot_delta += out.rot_delta;
                        if let Some(s) = out.scale {
                            new_scale = Some(s);
                        }
                        if let Some(c) = out.color {
                            new_color = Some(c);
                        }
                        if out.destroy_self {
                            destroy = true;
                        }
                        if let Some(msg) = out.log {
                            report.logs.push(format!("[{uri}] {msg}"));
                        }
                        for sfx in out.sfx_events {
                            report.sfx_events.push(sfx);
                        }
                        to_spawn.extend(out.spawns);
                        if !out.state.is_empty() {
                            self.entity_state.insert(state_key, out.state);
                        }
                    }
                    Err(err) => {
                        report.errors.push(format!("[{uri}] {err}"));
                    }
                }
            }

            if destroy {
                to_destroy.push(uuid);
                continue;
            }

            if let Some(entity) = world.entity_by_uuid(uuid) {
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                    if let Some(p) = abs_pos {
                        t.position = p;
                    }
                    if delta.length_squared() > 0.0 {
                        t.position += delta;
                    }
                    if rot_delta.length_squared() > 0.0 {
                        t.rotation = t.rotation
                            * Quat::from_euler(EulerRot::YXZ, rot_delta.y, rot_delta.x, rot_delta.z);
                    }
                    if let Some(s) = new_scale {
                        t.scale = s;
                    }
                }
                if let Some(col) = new_color {
                    if let Ok(mut m) = world.ecs.get::<&mut MeshComponent>(entity) {
                        m.base_color = col;
                    }
                    if let Ok(mut sp) = world.ecs.get::<&mut SpriteComponent>(entity) {
                        sp.color = col;
                    }
                }
            }
        }

        for bp in to_spawn {
            world.spawn_blueprint(&bp);
        }
        for id in to_destroy {
            self.entity_state.retain(|(u, _), _| *u != id);
            world.despawn_by_uuid(id);
        }

        self.last_logs = report.logs.clone();
        report
    }

    pub fn tick_scripts(&mut self, world: &mut LuroWorld, dt: f32) -> Result<(), ScriptError> {
        let input = InputState::default();
        let report = self.tick_custom_scripts(world, &input, dt);
        if let Some(first_err) = report.errors.first() {
            return Err(ScriptError::Runtime(first_err.clone()));
        }
        Ok(())
    }
}

/// Strips simple Luau parameter/local type annotations so `--!strict` scripts execute cleanly in piccolo.
fn strip_luau_type_hints(source: &str) -> String {
    source
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            if trimmed.starts_with("export type ") || trimmed.starts_with("type ") {
                format!("-- {line}")
            } else {
                line.replace(": number", "")
                    .replace(": string", "")
                    .replace(": boolean", "")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

struct ScriptTickOutput {
    pos_delta: Vec3,
    abs_pos: Option<Vec3>,
    rot_delta: Vec3,
    scale: Option<Vec3>,
    color: Option<[f32; 4]>,
    destroy_self: bool,
    log: Option<String>,
    sfx_events: Vec<String>,
    spawns: Vec<EntityBlueprint>,
    state: BTreeMap<String, String>,
}

fn escape_lua_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "")
}

#[allow(clippy::too_many_arguments)]
fn execute_entity_script(
    source: &str,
    dt: f64,
    elapsed: f64,
    transform: Transform3D,
    move_x: f64,
    move_y: f64,
    jump_pressed: bool,
    attack_pressed: bool,
    interact_pressed: bool,
    params: &BTreeMap<String, String>,
    prev_state: &BTreeMap<String, String>,
    max_fuel: i32,
) -> Result<ScriptTickOutput, String> {
    let mut lua = Lua::core();
    let format_lua_val = |v: &str| -> String {
        if v.parse::<f64>().is_ok() || v == "true" || v == "false" {
            v.to_string()
        } else {
            format!("\"{}\"", escape_lua_string(v))
        }
    };
    let mut params_init = String::from("_params = {}\n");
    for (k, v) in params {
        params_init.push_str(&format!(
            "_params[\"{}\"] = {}\n",
            escape_lua_string(k),
            format_lua_val(v)
        ));
    }
    let mut state_init = String::from("_state = {}\n");
    for (k, v) in prev_state {
        state_init.push_str(&format!(
            "_state[\"{}\"] = {}\n",
            escape_lua_string(k),
            format_lua_val(v)
        ));
    }

    let wrapped = format!(
        "dx = 0; dy = 0; dz = 0; drx = 0; dry = 0; drz = 0\n\
         _has_abs = 0; _abs_x = 0; _abs_y = 0; _abs_z = 0\n\
         _has_scale = 0; _sx = 1; _sy = 1; _sz = 1\n\
         _has_color = 0; _cr = 1; _cg = 1; _cb = 1\n\
         _destroy = 0; log_msg = ''; _sfx = ''; _spawns = ''\n\
         dt = {dt}; elapsed = {elapsed}\n\
         pos_x = {px}; pos_y = {py}; pos_z = {pz}\n\
         scale_x = {sx}; scale_y = {sy}; scale_z = {sz}\n\
         input_x = {move_x}; input_y = {move_y}; input_jump = {jump_pressed}\n\
         input_attack = {attack_pressed}; input_interact = {interact_pressed}\n\
         {params_init}\
         {state_init}\
         function move(x, y, z) dx = dx + (x or 0); dy = dy + (y or 0); dz = dz + (z or 0) end\n\
         function set_position(x, y, z) _has_abs = 1; _abs_x = x or 0; _abs_y = y or 0; _abs_z = z or 0 end\n\
         function rotate(rx, ry, rz) drx = drx + (rx or 0); dry = dry + (ry or 0); drz = drz + (rz or 0) end\n\
         function set_scale(x, y, z) _has_scale = 1; _sx = x or 1; _sy = y or 1; _sz = z or 1 end\n\
         function set_color(r, g, b) _has_color = 1; _cr = r or 1; _cg = g or 1; _cb = b or 1 end\n\
         function destroy_self() _destroy = 1 end\n\
         function log(m) log_msg = tostring(m) end\n\
         function play_sfx(name) _sfx = _sfx .. tostring(name) .. ';' end\n\
         function spawn_entity(name, mesh, x, y, z) _spawns = _spawns .. tostring(name) .. '|' .. tostring(mesh or 'builtin://cube') .. '|' .. tostring(x or 0) .. '|' .. tostring(y or 0) .. '|' .. tostring(z or 0) .. ';' end\n\
         function get_param(k, def) local v = _params[k]; if v == nil then return def end; return v end\n\
         function get_state(k, def) local v = _state[k]; if v == nil then return def end; return v end\n\
         function set_state(k, v) _state[tostring(k)] = v end\n\
         {source}\n\
         if type(on_update) == 'function' then on_update(dt) end\n\
         local _state_out = ''\n\
         for k, v in pairs(_state) do _state_out = _state_out .. tostring(k) .. '=' .. tostring(v) .. '\\n' end\n\
         local _meta = tostring(_has_abs) .. ',' .. tostring(_abs_x) .. ',' .. tostring(_abs_y) .. ',' .. tostring(_abs_z) .. '|' .. tostring(_has_scale) .. ',' .. tostring(_sx) .. ',' .. tostring(_sy) .. ',' .. tostring(_sz) .. '|' .. tostring(_has_color) .. ',' .. tostring(_cr) .. ',' .. tostring(_cg) .. ',' .. tostring(_cb) .. '|' .. tostring(_destroy) .. ',' .. tostring(drx) .. ',' .. tostring(dry) .. ',' .. tostring(drz)\n\
         return dx, dy, dz, log_msg, _meta, _sfx, _spawns, _state_out\n",
        px = transform.position.x,
        py = transform.position.y,
        pz = transform.position.z,
        sx = transform.scale.x,
        sy = transform.scale.y,
        sz = transform.scale.z,
    );

    let executor = lua
        .try_enter(|ctx| {
            let closure = Closure::load(ctx, Some("luro_script"), wrapped.as_bytes())?;
            Ok(ctx.stash(Executor::start(ctx, closure.into(), ())))
        })
        .map_err(|e| format!("{e}"))?;

    let mut fuel = Fuel::with(max_fuel);
    let finished = lua.enter(|ctx| ctx.fetch(&executor).step(ctx, &mut fuel));
    if !finished {
        return Err("script exceeded sandbox fuel budget (possible infinite loop)".into());
    }

    lua.try_enter(|ctx| {
        let exec = ctx.fetch(&executor);
        let (dx, dy, dz, msg, meta, sfx_raw, spawns_raw, state_raw): (
            f64,
            f64,
            f64,
            String,
            String,
            String,
            String,
            String,
        ) = exec.take_result(ctx)??;
        let log_out = if msg.is_empty() { None } else { Some(msg) };

        let mut abs_pos = None;
        let mut scale = None;
        let mut color = None;
        let mut destroy_self = false;
        let mut rot_delta = Vec3::ZERO;

        let groups: Vec<&str> = meta.split('|').collect();
        if groups.len() == 4 {
            let parse_4 = |g: &str| -> (i32, f32, f32, f32) {
                let p: Vec<&str> = g.split(',').collect();
                (
                    p.first().and_then(|s| s.parse().ok()).unwrap_or(0),
                    p.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.0),
                    p.get(2).and_then(|s| s.parse().ok()).unwrap_or(0.0),
                    p.get(3).and_then(|s| s.parse().ok()).unwrap_or(0.0),
                )
            };
            let (ha, ax, ay, az) = parse_4(groups[0]);
            if ha != 0 {
                abs_pos = Some(Vec3::new(ax, ay, az));
            }
            let (hs, sx, sy, sz) = parse_4(groups[1]);
            if hs != 0 {
                scale = Some(Vec3::new(sx.max(0.05), sy.max(0.05), sz.max(0.05)));
            }
            let (hc, cr, cg, cb) = parse_4(groups[2]);
            if hc != 0 {
                color = Some([cr.clamp(0.0, 2.0), cg.clamp(0.0, 2.0), cb.clamp(0.0, 2.0), 1.0]);
            }
            let (dest, rx, ry, rz) = parse_4(groups[3]);
            destroy_self = dest != 0;
            rot_delta = Vec3::new(rx, ry, rz);
        }

        let sfx_events = sfx_raw
            .split(';')
            .filter(|s| !s.is_empty())
            .map(|s| format!("sfx:{}", s.trim()))
            .collect();

        let mut spawns = Vec::new();
        for entry in spawns_raw.split(';').filter(|s| !s.is_empty()) {
            let parts: Vec<&str> = entry.split('|').collect();
            if parts.len() == 5 {
                let mut bp = EntityBlueprint::new(parts[0]);
                let x = parts[2].parse::<f32>().unwrap_or(0.0);
                let y = parts[3].parse::<f32>().unwrap_or(0.5);
                let z = parts[4].parse::<f32>().unwrap_or(0.0);
                bp.transform = Transform3D::from_xyz(x, y, z);
                bp.mesh = Some(MeshComponent::primitive(parts[1], [0.9, 0.9, 0.95, 1.0]));
                spawns.push(bp);
            }
        }

        let mut state = BTreeMap::new();
        for line in state_raw.lines() {
            if let Some((k, v)) = line.split_once('=') {
                state.insert(k.to_string(), v.to_string());
            }
        }

        Ok(ScriptTickOutput {
            pos_delta: Vec3::new(dx as f32, dy as f32, dz as f32),
            abs_pos,
            rot_delta,
            scale,
            color,
            destroy_self,
            log: log_out,
            sfx_events,
            spawns,
            state,
        })
    })
    .map_err(|e| format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::{EntityBlueprint, SceneDocument, SceneMode, ScriptAttachment};
    use std::collections::BTreeMap;

    #[test]
    fn sandbox_blocks_forbidden_apis_and_runs_valid_luau_script() {
        let mut host = ScriptHost::default();
        assert!(host
            .validate_luau_source("--!strict\nos.execute('rm -rf /')")
            .is_err());

        let valid_script = r#"
--!strict
function on_update(dt: number)
    move(2.0 * dt, 0.0, 0.0)
    log("moved")
end
"#;
        host.register_script("scripts/mover.luau", valid_script)
            .expect("valid script registers");

        let mut doc = SceneDocument::new("ScriptTest", SceneMode::D3);
        let mut bp = EntityBlueprint::new("Mover");
        let id = bp.uuid;
        bp.scripts.push(ScriptAttachment {
            script_uri: "scripts/mover.luau".into(),
            params: BTreeMap::new(),
        });
        doc.entities.push(bp);

        let mut world = LuroWorld::from_scene(&doc);
        let input = InputState::default();
        let report = host.tick_custom_scripts(&mut world, &input, 0.5);
        assert!(report.errors.is_empty(), "errors: {:?}", report.errors);
        assert_eq!(report.logs.len(), 1);

        let entity = world.entity_by_uuid(id).unwrap();
        let pos = world.ecs.get::<&Transform3D>(entity).unwrap().position;
        assert!((pos.x - 1.0).abs() < 1e-4);
    }

    #[test]
    fn luau_persistent_state_params_rotate_spawn_and_sfx_work() {
        let mut host = ScriptHost::default();
        let script = r#"
--!strict
function on_update(dt: number)
    local count = get_state("ticks", 0) + 1
    set_state("ticks", count)
    local spd = get_param("speed", 4.0)
    move(spd * dt, 0, 0)
    rotate(0, 1.0 * dt, 0)
    if count == 2 then
        play_sfx("coin")
        spawn_entity("LuauOrb", "builtin://sphere", 3.0, 1.0, 0.0)
    end
end
"#;
        host.register_script("scripts/advanced.luau", script).unwrap();

        let mut doc = SceneDocument::new("AdvScriptTest", SceneMode::D3);
        let mut bp = EntityBlueprint::new("Orbiter");
        let id = bp.uuid;
        bp.scripts.push(ScriptAttachment {
            script_uri: "scripts/advanced.luau".into(),
            params: BTreeMap::from([("speed".into(), "6.0".into())]),
        });
        doc.entities.push(bp);

        let mut world = LuroWorld::from_scene(&doc);
        let input = InputState::default();

        let r1 = host.tick_custom_scripts(&mut world, &input, 0.5);
        assert!(r1.errors.is_empty(), "r1 errors: {:?}", r1.errors);
        assert_eq!(world.entity_count(), 1);

        let r2 = host.tick_custom_scripts(&mut world, &input, 0.5);
        assert!(r2.errors.is_empty(), "r2 errors: {:?}", r2.errors);
        assert!(r2.sfx_events.contains(&"sfx:coin".to_string()));
        assert_eq!(world.entity_count(), 2);

        let entity = world.entity_by_uuid(id).unwrap();
        let t = world.ecs.get::<&Transform3D>(entity).unwrap();
        assert!((t.position.x - 6.0).abs() < 1e-3);
        assert!(t.rotation != Quat::IDENTITY);
    }

    #[test]
    fn live_debugger_inspects_and_mutates_entity_script_state() {
        let mut host = ScriptHost::new(SandboxPolicy::default());
        let src = r#"
--!strict
function on_update(dt: number)
    local count = get_state("hits", 0) + 1
    set_state("hits", count)
end
"#;
        host.register_script("scripts/counter.luau", src).unwrap();

        let mut doc = SceneDocument::new("DebuggerTest", SceneMode::D3);
        let mut bp = EntityBlueprint::new("CounterObj");
        let id = bp.uuid;
        bp.scripts.push(ScriptAttachment {
            script_uri: "scripts/counter.luau".into(),
            params: BTreeMap::new(),
        });
        doc.entities.push(bp);

        let mut world = LuroWorld::from_scene(&doc);
        let input = InputState::default();

        host.tick_custom_scripts(&mut world, &input, 0.016);
        let entries = host.entity_state_entries(id);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].1.get("hits").map(String::as_str), Some("1"));

        // Live Debugger overrides "hits" to "41" mid-Play Mode -> next tick advances to "42"
        host.set_entity_state_var(id, "scripts/counter.luau", "hits", "41");
        host.tick_custom_scripts(&mut world, &input, 0.016);
        let updated = host.entity_state_entries(id);
        assert_eq!(updated[0].1.get("hits").map(String::as_str), Some("42"));
        assert!(host.total_live_state_vars() >= 1);
    }
}
