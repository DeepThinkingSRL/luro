//! Sandboxed Lua / Luau scripting runtime built on `piccolo` (100% pure Rust VM with fuel budgets).
//!
//! Supports Luau `--!strict` validation, sandbox enforcement, and live execution of
//! `on_update(dt)` gameplay scripts reading `InputState` and mutating `LuroWorld` entities.

use glam::Vec3;
use luro_core::{LuroWorld, ScriptList, StableId, Transform3D};
use luro_input::InputState;
use piccolo::{Closure, Executor, Fuel, Lua};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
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
}

pub struct ScriptHost {
    pub policy: SandboxPolicy,
    pub script_sources: HashMap<String, String>,
    pub last_logs: Vec<String>,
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
        }
    }

    pub fn register_script(&mut self, uri: impl Into<String>, source: impl Into<String>) -> Result<(), ScriptError> {
        let src = source.into();
        self.validate_luau_source(&src)?;
        self.script_sources.insert(uri.into(), src);
        Ok(())
    }

    pub fn load_script_file(&mut self, uri: &str) -> Option<String> {
        if let Some(src) = self.script_sources.get(uri) {
            return Some(src.clone());
        }
        if Path::new(uri).exists() {
            if let Ok(src) = std::fs::read_to_string(uri) {
                self.script_sources.insert(uri.to_string(), src.clone());
                return Some(src);
            }
        }
        None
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
        };

        let mut work_items: Vec<(Uuid, Transform3D, Vec<(String, String)>)> = Vec::new();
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
                    custom_sources.push((s.script_uri.clone(), src));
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

        for (uuid, transform, sources) in work_items {
            let mut delta = Vec3::ZERO;
            for (uri, src) in sources {
                let runnable = strip_luau_type_hints(&src);
                match execute_entity_script(
                    &runnable,
                    dt as f64,
                    transform.position,
                    move_x,
                    move_y,
                    jump_pressed,
                    self.policy.max_fuel_per_frame,
                ) {
                    Ok((d, maybe_log)) => {
                        delta += d;
                        if let Some(msg) = maybe_log {
                            report.logs.push(format!("[{uri}] {msg}"));
                        }
                    }
                    Err(err) => {
                        report.errors.push(format!("[{uri}] {err}"));
                    }
                }
            }

            if delta.length_squared() > 0.0 {
                if let Some(entity) = world.entity_by_uuid(uuid) {
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position += delta;
                    }
                }
            }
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

fn execute_entity_script(
    source: &str,
    dt: f64,
    pos: Vec3,
    move_x: f64,
    move_y: f64,
    jump_pressed: bool,
    max_fuel: i32,
) -> Result<(Vec3, Option<String>), String> {
    let mut lua = Lua::core();
    let wrapped = format!(
        "dx = 0; dy = 0; dz = 0; log_msg = ''\n\
         dt = {dt}\n\
         pos_x = {px}; pos_y = {py}; pos_z = {pz}\n\
         input_x = {move_x}; input_y = {move_y}; input_jump = {jump_pressed}\n\
         function move(x, y, z) dx = dx + (x or 0); dy = dy + (y or 0); dz = dz + (z or 0) end\n\
         function log(m) log_msg = tostring(m) end\n\
         {source}\n\
         if type(on_update) == 'function' then on_update(dt) end\n\
         return dx, dy, dz, log_msg\n",
        px = pos.x,
        py = pos.y,
        pz = pos.z,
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
        let (dx, dy, dz, msg): (f64, f64, f64, String) = exec.take_result(ctx)??;
        let log_out = if msg.is_empty() { None } else { Some(msg) };
        Ok((Vec3::new(dx as f32, dy as f32, dz as f32), log_out))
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
        assert!(report.errors.is_empty());
        assert_eq!(report.logs.len(), 1);

        let entity = world.entity_by_uuid(id).unwrap();
        let pos = world.ecs.get::<&Transform3D>(entity).unwrap().position;
        assert!((pos.x - 1.0).abs() < 1e-4);
    }
}
