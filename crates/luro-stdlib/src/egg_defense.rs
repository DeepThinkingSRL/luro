//! Native 2D Arcade Cannon & Egg Defense System (`luro.arcade.cannon_defense_2d`).
//!
//! Reusable zero-token gameplay controller for Flintstones-style 2D vehicle defense games:
//! - Rotating front cannon (aimed via `move_up`/`move_down` within `[8°..85°]`, cannot shoot backwards past vertical!)
//! - Ballistic gravity-arc bombs fired with `attack` / `jump` (`Space` / `F` / `LMB`)
//! - Infinite escalating waves of flying birds moving right -> left with sinusoidal bobbing & wing flap
//! - Once a bird crosses the vertical line (`x <= vertical_cutoff_x`), the cannon can no longer reach it:
//!   the bird swoops down to the cart's rear nest, grabs one of the 5 big eggs, and flies off-screen carrying it!
//! - Loss condition triggers ONLY once all 5 eggs have been stolen AND all egg-carrying birds have exited the screen.
//! - Otherwise, players rack up infinite points while surviving!

use crate::{GamePlayStatus, StdlibRuntimeState};
use glam::{Quat, Vec3};
use luro_core::{
    EntityBlueprint, LuroWorld, Name, ParticleEmitterComponent, ScriptList, SpriteComponent,
    StableId, Tag, Transform3D, UiWidgetKind,
};
use luro_input::InputState;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BirdStealPhase {
    /// Flying right -> left across the shooting zone (can be shot down by cannon bombs).
    FlyingApproach,
    /// Passed the cannon's vertical cutoff: swooping down toward a targeted egg on the cart's rear.
    SwoopingToEgg { target_egg: Uuid },
    /// Grabbed the egg and flying up & off the left edge of the screen carrying it!
    CarryingEggOffscreen { stolen_egg: Uuid },
    /// No free eggs left to claim; gliding off the left edge.
    PassingThrough,
}

#[derive(Debug, Clone)]
pub struct EggDefenseBird {
    pub uuid: Uuid,
    pub speed: f32,
    pub base_y: f32,
    pub phase_offset: f32,
    pub state: BirdStealPhase,
}

#[derive(Debug, Clone)]
pub struct EggDefenseBomb {
    pub uuid: Uuid,
    pub velocity: Vec3,
    pub lifetime: f32,
}

#[derive(Debug, Clone)]
pub struct EggDefenseState {
    pub initialized: bool,
    pub cannon_angle_deg: f32,
    pub fire_cooldown: f32,
    pub spawn_timer: f32,
    pub wave: u32,
    pub birds_shot: u32,
    pub eggs_total: u32,
    pub eggs_lost: u32,
    /// Egg UUID -> true if still resting in the cart (available to be claimed by a swooping bird).
    pub nest_eggs: Vec<(Uuid, bool)>,
    /// Original (position, scale, sorting_layer) of each nest egg so instant replay restores exact alignment.
    pub initial_egg_slots: Vec<(Vec3, Vec3, i32)>,
    pub birds: Vec<EggDefenseBird>,
    pub bombs: Vec<EggDefenseBomb>,
    pub seed: u64,
    pub sprite_dir: String,
    pub cannon_pivot: Vec3,
    pub vertical_cutoff_x: f32,
}

impl Default for EggDefenseState {
    fn default() -> Self {
        Self {
            initialized: false,
            cannon_angle_deg: 38.0,
            fire_cooldown: 0.0,
            spawn_timer: 1.2,
            wave: 1,
            birds_shot: 0,
            eggs_total: 5,
            eggs_lost: 0,
            nest_eggs: Vec::new(),
            initial_egg_slots: Vec::new(),
            birds: Vec::new(),
            bombs: Vec::new(),
            seed: 2026_1207,
            sprite_dir: String::new(),
            cannon_pivot: Vec3::new(-2.78, -1.58, 0.5),
            vertical_cutoff_x: -2.78,
        }
    }
}

impl EggDefenseState {
    fn next_rand_01(&mut self) -> f32 {
        self.seed = self
            .seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.seed >> 33) as f32) / (u32::MAX as f32)
    }

    pub fn eggs_remaining(&self) -> u32 {
        self.eggs_total.saturating_sub(self.eggs_lost)
    }
}

/// Returns `true` when a 2D scene uses a fixed-screen arcade camera (e.g. `luro.arcade.cannon_defense_2d`
/// or an entity tagged `"FixedCamera"`), so Play Mode keeps the viewport centered at `(0, 0)` instead of
/// panning to follow the player entity.
pub fn is_fixed_camera_2d(world: &LuroWorld) -> bool {
    if world.mode != luro_core::SceneMode::D2 {
        return false;
    }
    for (_e, scripts) in world.ecs.query::<&ScriptList>().iter() {
        if scripts
            .0
            .iter()
            .any(|s| s.script_uri == "luro.arcade.cannon_defense_2d")
        {
            return true;
        }
    }
    for (_e, tag) in world.ecs.query::<&Tag>().iter() {
        if tag.0 == "FixedCamera" {
            return true;
        }
    }
    false
}

/// Checks if the world contains a `luro.arcade.cannon_defense_2d` controller and advances it.
/// Returns `true` if handled (so standard platformer/3D combat logic does not interfere).
pub fn tick_cannon_defense_2d(
    state: &mut StdlibRuntimeState,
    world: &mut LuroWorld,
    input: &InputState,
    dt: f32,
) -> bool {
    // Detect controller entity with script `luro.arcade.cannon_defense_2d`
    let mut controller_params = None;
    for (_e, scripts) in world.ecs.query::<&ScriptList>().iter() {
        for s in &scripts.0 {
            if s.script_uri == "luro.arcade.cannon_defense_2d" {
                controller_params = Some(s.params.clone());
                break;
            }
        }
        if controller_params.is_some() {
            break;
        }
    }
    let Some(params) = controller_params else {
        return false;
    };

    state.elapsed += dt;
    state.events_emitted.clear();
    state.camera_shake = (state.camera_shake - dt * 2.8).max(0.0);

    // Tick floating popups
    for p in &mut state.floating_popups {
        p.lifetime -= dt;
        p.world_pos.y += dt * 1.4;
    }
    state.floating_popups.retain(|p| p.lifetime > 0.0);

    // Tick transient explosion VFX
    let mut expired_vfx = Vec::new();
    for (vid, age, max_life) in &mut state.transient_vfx {
        *age += dt;
        if *age >= *max_life {
            expired_vfx.push(*vid);
        }
    }
    if !expired_vfx.is_empty() {
        state.transient_vfx.retain(|(id, _, _)| !expired_vfx.contains(id));
        for vid in expired_vfx {
            world.despawn_by_uuid(vid);
        }
    }

    // Defeated state -> instant replay on E or Space
    if state.game_status == GamePlayStatus::Defeated {
        if input.is_action_just_pressed("interact") || input.is_action_just_pressed("jump") {
            reset_arcade_game(state, world);
        }
        sync_defense_hud(state, world);
        return true;
    }

    // One-time initialization: discover the 5 nest eggs, cannon pivot, initial birds & sprite base directory
    if !state.egg_defense.initialized {
        let mut eggs: Vec<(Uuid, Vec3, Vec3, i32)> = world
            .ecs
            .query::<(&StableId, &Tag, &Transform3D, Option<&SpriteComponent>)>()
            .iter()
            .filter(|(_, (_, tag, _, _))| tag.0 == "Egg")
            .map(|(_, (sid, _, t, sp))| {
                (
                    sid.0,
                    t.position,
                    t.scale,
                    sp.map(|s| s.sorting_layer).unwrap_or(3),
                )
            })
            .collect();
        // Sort right-to-left so birds pick the nearest exposed egg first
        eggs.sort_by(|a, b| b.1.x.partial_cmp(&a.1.x).unwrap_or(std::cmp::Ordering::Equal));

        state.egg_defense.nest_eggs = eggs.iter().map(|(id, _, _, _)| (*id, true)).collect();
        state.egg_defense.initial_egg_slots =
            eggs.iter().map(|(_, pos, sc, layer)| (*pos, *sc, *layer)).collect();
        state.egg_defense.eggs_total = eggs.len().max(1) as u32;
        state.egg_defense.eggs_lost = 0;

        // Adopt any pre-placed Enemy birds in the scene so they start flying seamlessly right away
        let preplaced_birds: Vec<(Uuid, Vec3)> = world
            .ecs
            .query::<(&StableId, &Tag, &Transform3D)>()
            .iter()
            .filter(|(_, (_, tag, _))| tag.0 == "Enemy")
            .map(|(_, (sid, _, t))| (sid.0, t.position))
            .collect();
        for (i, (bid, pos)) in preplaced_birds.into_iter().enumerate() {
            state.egg_defense.birds.push(EggDefenseBird {
                uuid: bid,
                speed: 1.75 + (i as f32) * 0.28,
                base_y: pos.y,
                phase_offset: (i as f32) * 1.4,
                state: BirdStealPhase::FlyingApproach,
            });
        }

        if let Some(dir) = params.get("sprite_dir") {
            state.egg_defense.sprite_dir = dir.clone();
        }
        // Locate cannon pivot from CannonBarrel entity
        for (_e, (name, t)) in world.ecs.query::<(&Name, &Transform3D)>().iter() {
            if name.0 == "CannonBarrel" {
                state.egg_defense.cannon_pivot = t.position;
                state.egg_defense.vertical_cutoff_x = t.position.x;
                break;
            }
        }
        if let Some(cut) = params.get("vertical_cutoff_x").and_then(|v| v.parse::<f32>().ok()) {
            state.egg_defense.vertical_cutoff_x = cut;
        }
        state.player_max_hp = (state.egg_defense.eggs_total as f32) * 20.0;
        state.player_hp = state.player_max_hp;
        state.egg_defense.initialized = true;
    }

    let aim_speed = params
        .get("aim_speed_deg")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(78.0);
    let bomb_speed = params
        .get("bomb_speed")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(11.5);
    let gravity = params
        .get("bomb_gravity")
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(8.2);

    // 1. Aim Cannon Barrel smoothly within strictly forward-to-vertical arc [8°..85°]
    // (Once a bird passes vertical_cutoff_x, the cannon literally cannot tilt past vertical to shoot behind it!)
    let (_, move_y) = input.move_vector();
    let aim_delta = if input.is_action_pressed("move_up") || move_y > 0.15 {
        aim_speed * dt
    } else if input.is_action_pressed("move_down") || move_y < -0.15 {
        -aim_speed * dt
    } else {
        0.0
    };
    state.egg_defense.cannon_angle_deg =
        (state.egg_defense.cannon_angle_deg + aim_delta).clamp(8.0, 85.0);

    let angle_rad = state.egg_defense.cannon_angle_deg.to_radians();
    let pivot = state.egg_defense.cannon_pivot;

    // Animate Flintstones vehicle: spinning stone wheels + cannon angle + gentle road bobbing!
    let bob = (state.elapsed * 7.5).sin() * 0.04;
    for (_e, (name, t)) in world.ecs.query_mut::<(&Name, &mut Transform3D)>() {
        if name.0 == "CannonBarrel" {
            t.rotation = Quat::from_rotation_z(angle_rad);
            t.position.y = pivot.y + bob;
        } else if name.0.starts_with("StoneWheel") {
            t.rotation = Quat::from_rotation_z(-state.elapsed * 3.8);
        } else if name.0.starts_with("Cloud") {
            t.position.x -= 0.32 * dt;
            if t.position.x < -8.6 {
                t.position.x = 8.6;
            }
        }
    }

    // 2. Fire ballistic bomb on Space / F / LMB!
    state.egg_defense.fire_cooldown = (state.egg_defense.fire_cooldown - dt).max(0.0);
    let want_fire = input.is_action_just_pressed("attack")
        || input.is_action_just_pressed("jump")
        || (input.is_action_pressed("attack") && state.egg_defense.fire_cooldown <= 0.0);
    if want_fire && state.egg_defense.fire_cooldown <= 0.0 {
        state.egg_defense.fire_cooldown = 0.34;
        let dir = Vec3::new(angle_rad.cos(), angle_rad.sin(), 0.0);
        let muzzle = pivot + dir * 0.95 + Vec3::new(0.0, 0.0, 0.12);
        let mut bomb_bp = EntityBlueprint::new(format!("Bomb_{}", (state.elapsed * 100.0) as u32));
        bomb_bp.tag = Some("Bomb".into());
        bomb_bp.transform = Transform3D::from_xyz(muzzle.x, muzzle.y, 0.55);
        bomb_bp.transform.scale = Vec3::new(0.54, 0.54, 1.0);
        let bomb_tex = sprite_path(&state.egg_defense.sprite_dir, "bomb.png");
        bomb_bp.sprite = Some(SpriteComponent {
            texture_path: bomb_tex,
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: 6,
            ..SpriteComponent::default()
        });
        let bid = bomb_bp.uuid;
        world.spawn_blueprint(&bomb_bp);
        state.egg_defense.bombs.push(EggDefenseBomb {
            uuid: bid,
            velocity: dir * bomb_speed,
            lifetime: 3.4,
        });
        state.add_camera_shake(0.14);
        state.events_emitted.push("sfx:laser".into());
    }

    // 3. Spawn infinite escalating waves of prehistoric birds flying right -> left
    state.egg_defense.wave = 1 + (state.egg_defense.birds_shot / 6);
    let wave = state.egg_defense.wave;
    state.egg_defense.spawn_timer -= dt;
    if state.egg_defense.spawn_timer <= 0.0 && state.egg_defense.birds.len() < 12 {
        let interval = (2.15 - (wave as f32 - 1.0) * 0.14).clamp(0.72, 2.15);
        let jitter = state.egg_defense.next_rand_01() * 0.45;
        state.egg_defense.spawn_timer = interval + jitter;

        let spawn_y = 0.25 + state.egg_defense.next_rand_01() * 2.75;
        let speed = 1.85 + (wave as f32 - 1.0) * 0.22 + state.egg_defense.next_rand_01() * 0.65;
        let phase_offset = state.egg_defense.next_rand_01() * std::f32::consts::TAU;

        let mut bird_bp = EntityBlueprint::new(format!("Bird_{}", (state.elapsed * 100.0) as u32));
        bird_bp.tag = Some("Enemy".into());
        bird_bp.transform = Transform3D::from_xyz(8.0, spawn_y, 0.6);
        bird_bp.transform.scale = Vec3::new(1.28, 0.95, 1.0);
        let bird_tex = sprite_path(&state.egg_defense.sprite_dir, "bird_sheet.png");
        bird_bp.sprite = Some(SpriteComponent {
            texture_path: bird_tex,
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: 7,
            sheet_cols: 2,
            sheet_rows: 1,
            frame_index: 0,
            anim_fps: 7.0,
            ..SpriteComponent::default()
        });
        let bid = bird_bp.uuid;
        world.spawn_blueprint(&bird_bp);
        state.egg_defense.birds.push(EggDefenseBird {
            uuid: bid,
            speed,
            base_y: spawn_y,
            phase_offset,
            state: BirdStealPhase::FlyingApproach,
        });
    }

    // 4. Advance ballistic bombs & check impacts against birds
    let mut expired_bombs: Vec<Uuid> = Vec::new();
    let mut shot_birds: Vec<(Uuid, Vec3, Option<Uuid>)> = Vec::new();
    let bird_positions: HashMap<Uuid, Vec3> = state
        .egg_defense
        .birds
        .iter()
        .filter_map(|b| {
            let ent = world.entity_by_uuid(b.uuid)?;
            let pos = world.ecs.get::<&Transform3D>(ent).ok()?.position;
            Some((b.uuid, pos))
        })
        .collect();

    for bomb in &mut state.egg_defense.bombs {
        bomb.lifetime -= dt;
        bomb.velocity.y -= gravity * dt;
        let mut cur_pos = Vec3::ZERO;
        let mut alive = false;
        if let Some(ent) = world.entity_by_uuid(bomb.uuid) {
            if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                t.position += bomb.velocity * dt;
                t.rotation = Quat::from_rotation_z(state.elapsed * 8.0);
                cur_pos = t.position;
                alive = true;
            }
        }
        if !alive || bomb.lifetime <= 0.0 || cur_pos.y < -4.4 || cur_pos.x > 8.6 || cur_pos.x < -8.6 {
            expired_bombs.push(bomb.uuid);
            continue;
        }

        // Check collision with any approach/flying bird (only birds still in shootable zone)
        for bird in &state.egg_defense.birds {
            if shot_birds.iter().any(|(id, _, _)| *id == bird.uuid) {
                continue;
            }
            if let Some(&bpos) = bird_positions.get(&bird.uuid) {
                let d2 = (bpos.x - cur_pos.x).powi(2) + (bpos.y - cur_pos.y).powi(2);
                if d2 <= 0.85_f32.powi(2) && matches!(bird.state, BirdStealPhase::FlyingApproach) {
                    expired_bombs.push(bomb.uuid);
                    shot_birds.push((bird.uuid, bpos, None));
                    break;
                }
            }
        }
    }

    if !expired_bombs.is_empty() {
        state.egg_defense.bombs.retain(|b| !expired_bombs.contains(&b.uuid));
        for bid in expired_bombs {
            world.despawn_by_uuid(bid);
        }
    }

    for (bird_id, bpos, _) in &shot_birds {
        state.egg_defense.birds.retain(|b| b.uuid != *bird_id);
        world.despawn_by_uuid(*bird_id);
        state.egg_defense.birds_shot += 1;
        state.enemies_defeated += 1;
        state.score += 100;
        state.add_camera_shake(0.24);
        state.events_emitted.push("sfx:enemy_hit".into());
        state.spawn_popup(*bpos, "+100!", [250, 204, 21]);

        let mut puff = EntityBlueprint::new("BombPop");
        puff.transform = Transform3D::from_xyz(bpos.x, bpos.y, 0.7);
        puff.particle_emitter = Some(ParticleEmitterComponent::sparks());
        let pid = puff.uuid;
        world.spawn_blueprint(&puff);
        state.transient_vfx.push((pid, 0.0, 0.35));
    }

    // 5. Advance birds: FlyingApproach -> SwoopingToEgg -> CarryingEggOffscreen -> Exited!
    let cutoff_x = state.egg_defense.vertical_cutoff_x;
    let mut exited_birds: Vec<(Uuid, Option<Uuid>)> = Vec::new();
    let mut egg_stolen_popups: Vec<Vec3> = Vec::new();
    let mut any_egg_stolen_sfx = false;

    for bird in &mut state.egg_defense.birds {
        let Some(ent) = world.entity_by_uuid(bird.uuid) else {
            exited_birds.push((bird.uuid, None));
            continue;
        };
        let Ok(cur_pos) = world.ecs.get::<&Transform3D>(ent).map(|t| t.position) else {
            continue;
        };

        match bird.state {
            BirdStealPhase::FlyingApproach => {
                let nx = cur_pos.x - bird.speed * dt;
                let ny = bird.base_y + (state.elapsed * 4.5 + bird.phase_offset).sin() * 0.26;
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position.x = nx;
                    t.position.y = ny;
                }
                // Crossed the cannon's vertical line -> cannon can no longer shoot it! Swoop down for an egg!
                if nx <= cutoff_x {
                    if let Some((egg_id, avail)) = state.egg_defense.nest_eggs.iter_mut().find(|(_, a)| *a) {
                        *avail = false;
                        bird.state = BirdStealPhase::SwoopingToEgg { target_egg: *egg_id };
                    } else {
                        bird.state = BirdStealPhase::PassingThrough;
                    }
                }
            }
            BirdStealPhase::SwoopingToEgg { target_egg } => {
                let target_pos = world
                    .entity_by_uuid(target_egg)
                    .and_then(|ee| world.ecs.get::<&Transform3D>(ee).ok().map(|t| t.position))
                    .unwrap_or(Vec3::new(cutoff_x - 2.4, -2.5, 0.5));
                let goal = Vec3::new(target_pos.x, target_pos.y + 0.38, 0.65);
                let delta = goal - cur_pos;
                let dist = delta.length();
                let swoop_speed = (bird.speed * 1.9).max(4.2);
                let next_pos = if dist <= swoop_speed * dt + 0.18 {
                    goal
                } else {
                    cur_pos + (delta / dist) * swoop_speed * dt
                };
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position = next_pos;
                    t.rotation = Quat::from_rotation_z(0.28); // Tilted dive posture!
                }
                if dist <= 0.30 {
                    // Grabbed the egg! Now fly up & off-screen left carrying it!
                    bird.state = BirdStealPhase::CarryingEggOffscreen { stolen_egg: target_egg };
                    state.egg_defense.eggs_lost += 1;
                    let rem = state.egg_defense.eggs_total.saturating_sub(state.egg_defense.eggs_lost);
                    state.player_hp = (rem as f32) * 20.0;
                    any_egg_stolen_sfx = true;
                    egg_stolen_popups.push(target_pos);
                }
            }
            BirdStealPhase::CarryingEggOffscreen { stolen_egg } => {
                let escape_x = cur_pos.x - (bird.speed * 1.25).max(2.8) * dt;
                let escape_y = (cur_pos.y + 1.85 * dt).min(3.3);
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position.x = escape_x;
                    t.position.y = escape_y;
                    t.rotation = Quat::from_rotation_z(-0.18); // Climbing away with egg!
                }
                // Egg hangs visibly right beneath the bird's talons!
                if let Some(ee) = world.entity_by_uuid(stolen_egg) {
                    if let Ok(mut et) = world.ecs.get::<&mut Transform3D>(ee) {
                        et.position.x = escape_x;
                        et.position.y = escape_y - 0.48;
                        et.position.z = 0.62;
                    }
                }
                if escape_x < -8.2 {
                    exited_birds.push((bird.uuid, Some(stolen_egg)));
                }
            }
            BirdStealPhase::PassingThrough => {
                let nx = cur_pos.x - bird.speed * dt;
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position.x = nx;
                }
                if nx < -8.2 {
                    exited_birds.push((bird.uuid, None));
                }
            }
        }
    }

    if any_egg_stolen_sfx {
        state.add_camera_shake(0.38);
        state.events_emitted.push("sfx:player_hurt".into());
        for pos in egg_stolen_popups {
            state.spawn_popup(pos, "-1 HUEVO!", [248, 113, 113]);
        }
    }

    for (bird_id, carried_egg) in exited_birds {
        state.egg_defense.birds.retain(|b| b.uuid != bird_id);
        world.despawn_by_uuid(bird_id);
        if let Some(egg_id) = carried_egg {
            world.despawn_by_uuid(egg_id);
        }
    }

    // 6. Exact Loss Condition requested by user:
    // Defeated ONLY once ALL eggs have been taken AND all egg-carrying birds have left the screen!
    let any_egg_still_in_flight = state
        .egg_defense
        .birds
        .iter()
        .any(|b| matches!(b.state, BirdStealPhase::CarryingEggOffscreen { .. } | BirdStealPhase::SwoopingToEgg { .. }));

    if state.egg_defense.eggs_remaining() == 0 && !any_egg_still_in_flight {
        state.game_status = GamePlayStatus::Defeated;
        state.events_emitted.push("game:defeated".into());
    }

    sync_defense_hud(state, world);
    true
}

fn reset_arcade_game(state: &mut StdlibRuntimeState, world: &mut LuroWorld) {
    // Despawn all active birds & bombs
    for b in state.egg_defense.birds.drain(..) {
        world.despawn_by_uuid(b.uuid);
    }
    for bm in state.egg_defense.bombs.drain(..) {
        world.despawn_by_uuid(bm.uuid);
    }
    for (eid, _) in state.egg_defense.nest_eggs.drain(..) {
        world.despawn_by_uuid(eid);
    }
    // Re-spawn fresh eggs on the cart's rear nest using the exact initial slots if recorded
    let egg_tex = sprite_path(&state.egg_defense.sprite_dir, "dino_egg.png");
    let slots: Vec<(Vec3, Vec3, i32)> = if !state.egg_defense.initial_egg_slots.is_empty() {
        state.egg_defense.initial_egg_slots.clone()
    } else {
        let pivot = state.egg_defense.cannon_pivot;
        vec![
            (Vec3::new(pivot.x - 1.55, pivot.y - 0.15, 0.35), Vec3::new(0.88, 1.08, 1.0), 3),
            (Vec3::new(pivot.x - 2.15, pivot.y - 0.12, 0.36), Vec3::new(0.88, 1.08, 1.0), 3),
            (Vec3::new(pivot.x - 2.75, pivot.y - 0.15, 0.37), Vec3::new(0.88, 1.08, 1.0), 3),
            (Vec3::new(pivot.x - 1.85, pivot.y + 0.55, 0.38), Vec3::new(0.88, 1.08, 1.0), 4),
            (Vec3::new(pivot.x - 2.45, pivot.y + 0.55, 0.39), Vec3::new(0.88, 1.08, 1.0), 4),
        ]
    };
    let egg_count = slots.len().max(1) as u32;
    for (i, (pos, scale, layer)) in slots.into_iter().enumerate() {
        let mut egg = EntityBlueprint::new(format!("DinoEgg_{}", i + 1));
        egg.tag = Some("Egg".into());
        egg.transform = Transform3D::from_xyz(pos.x, pos.y, pos.z);
        egg.transform.scale = scale;
        egg.sprite = Some(SpriteComponent {
            texture_path: egg_tex.clone(),
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: layer,
            ..SpriteComponent::default()
        });
        let id = egg.uuid;
        world.spawn_blueprint(&egg);
        state.egg_defense.nest_eggs.push((id, true));
    }

    state.score = 0;
    state.enemies_defeated = 0;
    state.egg_defense.wave = 1;
    state.egg_defense.birds_shot = 0;
    state.egg_defense.eggs_total = egg_count;
    state.egg_defense.eggs_lost = 0;
    state.egg_defense.spawn_timer = 1.0;
    state.player_hp = (egg_count as f32) * 20.0;
    state.player_max_hp = (egg_count as f32) * 20.0;
    state.game_status = GamePlayStatus::Playing;
    state.events_emitted.push("game:respawn".into());
}

fn sync_defense_hud(state: &StdlibRuntimeState, world: &mut LuroWorld) {
    let rem = state.egg_defense.eggs_remaining();
    let tot = state.egg_defense.eggs_total;
    for w in &mut world.ui_canvas.widgets {
        match (&w.name[..], &mut w.kind) {
            ("EggsBar" | "HealthBar", UiWidgetKind::ProgressBar { value, max_value, label, .. }) => {
                *value = rem as f32;
                *max_value = tot as f32;
                *label = "HUEVOS".to_string();
            }
            ("ScoreLabel", UiWidgetKind::Label { text, .. }) => {
                *text = format!(
                    "PUNTOS: {}  |  OLEADA: {}  |  CAÑÓN: {:.0}°",
                    state.score, state.egg_defense.wave, state.egg_defense.cannon_angle_deg
                );
            }
            _ => {}
        }
    }
}

fn sprite_path(dir: &str, filename: &str) -> String {
    if dir.is_empty() {
        String::new()
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), filename)
    }
}
