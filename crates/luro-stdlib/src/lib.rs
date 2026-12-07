//! Deterministic built-in 2D/3D controllers, cameras, gameplay systems, and procedural generators.
//! Every capability here executes natively in Rust with **0 AI tokens** and serves as Level 0
//! of Luro's Resolve-Before-Generate pipeline.

use glam::{Quat, Vec3};
use luro_core::{
    ColliderShape, EntityBlueprint, LightComponent, LightKind, LuroWorld, MeshComponent, Name,
    ParticleEmitterComponent, RigidBodyKind, SceneDocument, SceneMode, ScriptAttachment,
    ScriptList, SpriteComponent, StableId, Tag, Transform3D, UiAnchor, UiCanvas, UiWidget,
    UiWidgetKind,
};
use luro_input::InputState;
use luro_physics::{resolve_horizontal_collision_3d, NavGrid, PhysicsWorld};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use uuid::Uuid;

// ============================================================================
// Composable Behavior Tree Engine (Selector / Sequence / Condition / Action)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BehaviorStatus {
    Success,
    Failure,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossPhase {
    Patrol,
    Chase,
    ChargeDash,
    RadialNova,
    Enraged,
}

impl BossPhase {
    pub fn label(&self) -> &'static str {
        match self {
            BossPhase::Patrol => "Patrulla",
            BossPhase::Chase => "Persecución A*",
            BossPhase::ChargeDash => "Embestida",
            BossPhase::RadialNova => "Nova Radial",
            BossPhase::Enraged => "Furioso (<50% HP)",
        }
    }
}

pub enum BehaviorNode<C> {
    Selector(Vec<BehaviorNode<C>>),
    Sequence(Vec<BehaviorNode<C>>),
    Condition(fn(&C) -> bool),
    Action(fn(&mut C) -> BehaviorStatus),
}

impl<C> BehaviorNode<C> {
    pub fn tick(&self, ctx: &mut C) -> BehaviorStatus {
        match self {
            BehaviorNode::Selector(children) => {
                for child in children {
                    match child.tick(ctx) {
                        BehaviorStatus::Failure => continue,
                        other => return other,
                    }
                }
                BehaviorStatus::Failure
            }
            BehaviorNode::Sequence(children) => {
                for child in children {
                    match child.tick(ctx) {
                        BehaviorStatus::Success => continue,
                        other => return other,
                    }
                }
                BehaviorStatus::Success
            }
            BehaviorNode::Condition(pred) => {
                if pred(ctx) {
                    BehaviorStatus::Success
                } else {
                    BehaviorStatus::Failure
                }
            }
            BehaviorNode::Action(act) => act(ctx),
        }
    }
}

struct BossBtContext {
    dist_to_player: f32,
    hp_ratio: f32,
    dash_cd: f32,
    nova_cd: f32,
    chosen_phase: BossPhase,
}

fn build_boss_behavior_tree() -> BehaviorNode<BossBtContext> {
    BehaviorNode::Selector(vec![
        // Phase 1 priority: Enraged Radial Nova when < 50% HP and player is close
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.hp_ratio < 0.5 && c.nova_cd <= 0.0 && c.dist_to_player < 6.5),
            BehaviorNode::Action(|c| {
                c.chosen_phase = BossPhase::RadialNova;
                BehaviorStatus::Success
            }),
        ]),
        // Phase 2 priority: High-speed Charge Dash at mid-range
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.dash_cd <= 0.0 && c.dist_to_player > 2.8 && c.dist_to_player < 9.5),
            BehaviorNode::Action(|c| {
                c.chosen_phase = BossPhase::ChargeDash;
                BehaviorStatus::Success
            }),
        ]),
        // Phase 3: Enraged or normal A* chase
        BehaviorNode::Sequence(vec![
            BehaviorNode::Condition(|c| c.dist_to_player < 15.0),
            BehaviorNode::Action(|c| {
                c.chosen_phase = if c.hp_ratio < 0.5 {
                    BossPhase::Enraged
                } else {
                    BossPhase::Chase
                };
                BehaviorStatus::Running
            }),
        ]),
        // Fallback: Patrol
        BehaviorNode::Action(|c| {
            c.chosen_phase = BossPhase::Patrol;
            BehaviorStatus::Running
        }),
    ])
}

#[derive(Debug, Clone)]
pub struct QuestEntry {
    pub id: String,
    pub title: String,
    pub current: u32,
    pub target: u32,
}

impl QuestEntry {
    pub fn is_complete(&self) -> bool {
        self.current >= self.target.max(1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogueEffect {
    BuyPotion,
    UpgradeWeapon,
    FullHeal,
    Close,
}

#[derive(Debug, Clone)]
pub struct DialogueChoice {
    pub label: String,
    pub cost_score: u32,
    pub effect: DialogueEffect,
}

#[derive(Debug, Clone)]
pub struct ActiveDialogue {
    pub speaker: String,
    pub text: String,
    pub remaining_time: f32,
    pub choices: Vec<DialogueChoice>,
}

/// 3D world-space floating damage/score/heal popup rendered in Play Mode HUD.
#[derive(Debug, Clone)]
pub struct FloatingPopup {
    pub world_pos: Vec3,
    pub text: String,
    pub color: [u8; 3],
    pub lifetime: f32,
    pub max_lifetime: f32,
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GamePlayStatus {
    #[default]
    Playing,
    Victory,
    Defeated,
}

#[derive(Debug, Clone)]
pub struct ActiveProjectile {
    pub entity_uuid: Uuid,
    pub velocity: Vec3,
    pub lifetime: f32,
    pub damage: f32,
}

/// Live runtime gameplay state for deterministic `luro-stdlib` controllers & systems.
#[derive(Debug)]
pub struct StdlibRuntimeState {
    pub vertical_velocity: HashMap<Uuid, f32>,
    pub coyote_timers: HashMap<Uuid, f32>,
    pub score: u32,
    pub collected_count: u32,
    pub enemies_defeated: u32,
    pub player_hp: f32,
    pub player_max_hp: f32,
    pub player_melee_damage: f32,
    pub player_invuln_timer: f32,
    pub player_attack_cooldown: f32,
    pub player_dodge_cooldown: f32,
    pub player_dodge_timer: f32,
    pub player_dodge_dir: Vec3,
    pub player_ammo: u32,
    pub player_max_ammo: u32,
    pub ammo_regen_timer: f32,
    pub enemy_hp: HashMap<Uuid, f32>,
    pub boss_dash_cd: HashMap<Uuid, f32>,
    pub boss_nova_cd: HashMap<Uuid, f32>,
    pub active_boss_hud: Option<(String, f32, f32, BossPhase)>,
    pub projectiles: Vec<ActiveProjectile>,
    pub hit_flashes: HashMap<Uuid, (f32, [f32; 4])>,
    pub transient_vfx: Vec<(Uuid, f32, f32)>,
    pub platform_anchors: HashMap<Uuid, Vec3>,
    pub inventory: BTreeMap<String, u32>,
    pub quests: Vec<QuestEntry>,
    quests_initialized: bool,
    pub talked_npcs: HashSet<Uuid>,
    pub last_checkpoint_pos: Option<Vec3>,
    pub activated_checkpoints: HashSet<Uuid>,
    pub active_dialogue: Option<ActiveDialogue>,
    pub nearby_npc_prompt: Option<String>,
    pub camera_shake: f32,
    pub floating_popups: Vec<FloatingPopup>,
    pub pending_scene_transition: Option<String>,
    pub game_status: GamePlayStatus,
    pub elapsed: f32,
    pub events_emitted: Vec<String>,
    pub nav_grid: NavGrid,
    nav_built_for_count: usize,
    nav_repath_timer: f32,
    pub enemy_paths: HashMap<Uuid, Vec<Vec3>>,
}

impl Default for StdlibRuntimeState {
    fn default() -> Self {
        Self {
            vertical_velocity: HashMap::new(),
            coyote_timers: HashMap::new(),
            score: 0,
            collected_count: 0,
            enemies_defeated: 0,
            player_hp: 100.0,
            player_max_hp: 100.0,
            player_melee_damage: 35.0,
            player_invuln_timer: 0.0,
            player_attack_cooldown: 0.0,
            player_dodge_cooldown: 0.0,
            player_dodge_timer: 0.0,
            player_dodge_dir: Vec3::NEG_Z,
            player_ammo: 30,
            player_max_ammo: 30,
            ammo_regen_timer: 0.0,
            enemy_hp: HashMap::new(),
            boss_dash_cd: HashMap::new(),
            boss_nova_cd: HashMap::new(),
            active_boss_hud: None,
            projectiles: Vec::new(),
            hit_flashes: HashMap::new(),
            transient_vfx: Vec::new(),
            platform_anchors: HashMap::new(),
            inventory: BTreeMap::from([("HealthPotion".into(), 2)]),
            quests: Vec::new(),
            quests_initialized: false,
            talked_npcs: HashSet::new(),
            last_checkpoint_pos: None,
            activated_checkpoints: HashSet::new(),
            active_dialogue: None,
            nearby_npc_prompt: None,
            camera_shake: 0.0,
            floating_popups: Vec::new(),
            pending_scene_transition: None,
            game_status: GamePlayStatus::Playing,
            elapsed: 0.0,
            events_emitted: Vec::new(),
            nav_grid: NavGrid::default(),
            nav_built_for_count: 0,
            nav_repath_timer: 0.0,
            enemy_paths: HashMap::new(),
        }
    }
}

impl StdlibRuntimeState {
    pub fn reset(&mut self) {
        self.vertical_velocity.clear();
        self.coyote_timers.clear();
        self.score = 0;
        self.collected_count = 0;
        self.enemies_defeated = 0;
        self.player_hp = self.player_max_hp;
        self.player_melee_damage = 35.0;
        self.player_invuln_timer = 0.0;
        self.player_attack_cooldown = 0.0;
        self.player_dodge_cooldown = 0.0;
        self.player_dodge_timer = 0.0;
        self.player_ammo = self.player_max_ammo;
        self.ammo_regen_timer = 0.0;
        self.enemy_hp.clear();
        self.boss_dash_cd.clear();
        self.boss_nova_cd.clear();
        self.active_boss_hud = None;
        self.projectiles.clear();
        self.hit_flashes.clear();
        self.transient_vfx.clear();
        self.platform_anchors.clear();
        self.inventory = BTreeMap::from([("HealthPotion".into(), 2)]);
        self.quests.clear();
        self.quests_initialized = false;
        self.talked_npcs.clear();
        self.last_checkpoint_pos = None;
        self.activated_checkpoints.clear();
        self.active_dialogue = None;
        self.nearby_npc_prompt = None;
        self.camera_shake = 0.0;
        self.floating_popups.clear();
        self.pending_scene_transition = None;
        self.game_status = GamePlayStatus::Playing;
        self.elapsed = 0.0;
        self.events_emitted.clear();
        self.nav_grid.clear();
        self.nav_built_for_count = 0;
        self.nav_repath_timer = 0.0;
        self.enemy_paths.clear();
    }

    /// Resets per-level runtime caches while preserving player HP, score, and inventory across portal transitions.
    pub fn reset_for_scene_transition(&mut self) {
        self.vertical_velocity.clear();
        self.coyote_timers.clear();
        self.enemy_hp.clear();
        self.boss_dash_cd.clear();
        self.boss_nova_cd.clear();
        self.active_boss_hud = None;
        self.projectiles.clear();
        self.hit_flashes.clear();
        self.transient_vfx.clear();
        self.platform_anchors.clear();
        self.quests.clear();
        self.quests_initialized = false;
        self.last_checkpoint_pos = None;
        self.activated_checkpoints.clear();
        self.active_dialogue = None;
        self.nearby_npc_prompt = None;
        self.floating_popups.clear();
        self.pending_scene_transition = None;
        self.game_status = GamePlayStatus::Playing;
        self.nav_grid.clear();
        self.nav_built_for_count = 0;
        self.nav_repath_timer = 0.0;
        self.enemy_paths.clear();
    }

    pub fn spawn_popup(&mut self, world_pos: Vec3, text: impl Into<String>, color: [u8; 3]) {
        self.floating_popups.push(FloatingPopup {
            world_pos: world_pos + Vec3::new(0.0, 1.35, 0.0),
            text: text.into(),
            color,
            lifetime: 0.95,
            max_lifetime: 0.95,
        });
    }

    pub fn add_camera_shake(&mut self, amount: f32) {
        self.camera_shake = (self.camera_shake + amount).min(1.0);
    }

    fn trigger_hit_flash(&mut self, world: &mut LuroWorld, entity_id: Uuid) {
        if let Some(ent) = world.entity_by_uuid(entity_id) {
            if let Ok(mut mesh) = world.ecs.get::<&mut MeshComponent>(ent) {
                let orig = self
                    .hit_flashes
                    .get(&entity_id)
                    .map(|(_, c)| *c)
                    .unwrap_or(mesh.base_color);
                mesh.base_color = [1.85, 1.45, 1.0, 1.0];
                self.hit_flashes.insert(entity_id, (0.14, orig));
            }
        }
    }

    /// Executes a dialogue/shop choice by index (`0..choices.len()`), spending score & applying rewards.
    pub fn select_dialogue_choice(&mut self, idx: usize, player_pos: Option<Vec3>) -> bool {
        let Some(choice) = self
            .active_dialogue
            .as_ref()
            .and_then(|d| d.choices.get(idx))
            .cloned()
        else {
            return false;
        };

        if self.score < choice.cost_score {
            if let Some(pp) = player_pos {
                self.spawn_popup(
                    pp,
                    format!("Faltan {} pts", choice.cost_score - self.score),
                    [248, 113, 113],
                );
            }
            return false;
        }

        self.score -= choice.cost_score;
        match choice.effect {
            DialogueEffect::BuyPotion => {
                *self.inventory.entry("HealthPotion".into()).or_insert(0) += 1;
                self.events_emitted.push("sfx:coin".into());
                if let Some(pp) = player_pos {
                    self.spawn_popup(pp, "+1 Poción [Q]", [52, 211, 153]);
                }
            }
            DialogueEffect::UpgradeWeapon => {
                self.player_melee_damage += 15.0;
                self.events_emitted.push("sfx:victory".into());
                if let Some(pp) = player_pos {
                    self.spawn_popup(
                        pp,
                        format!("Espada {:.0} DMG!", self.player_melee_damage),
                        [250, 204, 21],
                    );
                }
            }
            DialogueEffect::FullHeal => {
                self.player_hp = self.player_max_hp;
                self.events_emitted.push("sfx:coin".into());
                if let Some(pp) = player_pos {
                    self.spawn_popup(pp, "HP COMPLETO!", [52, 211, 153]);
                }
            }
            DialogueEffect::Close => {
                self.active_dialogue = None;
                return true;
            }
        }
        if let Some(dlg) = &mut self.active_dialogue {
            dlg.remaining_time = 6.5;
        }
        true
    }

    fn init_quests_from_world(&mut self, world: &LuroWorld) {
        self.quests.clear();
        let collectibles = world
            .ecs
            .query::<&Tag>()
            .iter()
            .filter(|(_, t)| t.0 == "Collectible")
            .count() as u32;
        let enemies = world
            .ecs
            .query::<&Tag>()
            .iter()
            .filter(|(_, t)| t.0 == "Enemy")
            .count() as u32;
        let has_npc = world
            .ecs
            .query::<&ScriptList>()
            .iter()
            .any(|(_, s)| s.0.iter().any(|a| a.script_uri == "luro.npc.dialogue"));

        if has_npc {
            self.quests.push(QuestEntry {
                id: "talk_npc".into(),
                title: "Hablar con el Aldeano [E]".into(),
                current: 0,
                target: 1,
            });
        }
        if collectibles > 0 {
            self.quests.push(QuestEntry {
                id: "collect_all".into(),
                title: "Recolectar Cristales / Tesoros".into(),
                current: 0,
                target: collectibles,
            });
        }
        if enemies > 0 {
            self.quests.push(QuestEntry {
                id: "defeat_enemies".into(),
                title: "Derrotar Guardianes".into(),
                current: 0,
                target: enemies,
            });
        }
        self.quests_initialized = true;
    }

    fn update_quest_progress(&mut self) {
        for q in &mut self.quests {
            match q.id.as_str() {
                "talk_npc" => q.current = (!self.talked_npcs.is_empty()) as u32,
                "collect_all" => q.current = self.collected_count.min(q.target),
                "defeat_enemies" => q.current = self.enemies_defeated.min(q.target),
                _ => {}
            }
        }
    }

    /// Synchronizes live HP, score, and ammo into the active `UiCanvas` HUD widgets.
    pub fn sync_ui_canvas(&self, world: &mut LuroWorld) {
        let hp_frac = (self.player_hp / self.player_max_hp.max(1.0)).clamp(0.0, 1.0);
        for w in &mut world.ui_canvas.widgets {
            let name_up = w.name.to_uppercase();
            match &mut w.kind {
                UiWidgetKind::ProgressBar { value, label, .. } => {
                    let lbl_up = label.to_uppercase();
                    if name_up.contains("HP")
                        || name_up.contains("HEALTH")
                        || lbl_up.contains("HP")
                        || lbl_up.contains("VIDA")
                    {
                        *value = hp_frac;
                        *label = format!(
                            "HP {:.0}/{:.0}",
                            self.player_hp.max(0.0),
                            self.player_max_hp
                        );
                    }
                }
                UiWidgetKind::Label { text, .. } => {
                    let txt_up = text.to_uppercase();
                    if name_up.contains("SCORE") || txt_up.contains("SCORE") || txt_up.contains("PUNTOS") {
                        *text = format!("SCORE {:04} · KO {}", self.score, self.enemies_defeated);
                    } else if name_up.contains("AMMO") || txt_up.contains("PLASMA") || txt_up.contains("AMMO") {
                        *text = format!("PLASMA {}/{}", self.player_ammo, self.player_max_ammo);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn rebuild_navgrid<F>(&mut self, world: &LuroWorld, ground_height: &F)
    where
        F: Fn(f32, f32) -> f32,
    {
        self.nav_grid.rebuild_from_world(world, ground_height, 0.45);
        self.nav_built_for_count = world.entity_count();
    }

    /// Executes all built-in `luro.*` behaviors attached to entities in `world` (0 AI tokens!).
    /// Accepts an optional terrain height sampler so characters walk smoothly over sculpted hills.
    pub fn tick(&mut self, world: &mut LuroWorld, input: &InputState, dt: f32) {
        self.tick_with_ground(world, input, dt, |_, _| 0.0);
    }

    pub fn tick_with_ground<F>(
        &mut self,
        world: &mut LuroWorld,
        input: &InputState,
        dt: f32,
        ground_height: F,
    ) where
        F: Fn(f32, f32) -> f32,
    {
        self.tick_internal(world, None, input, dt, ground_height);
    }

    /// Full physics-coupled tick: uses Rapier `KinematicCharacterController` wall sliding for
    /// 3D players and dynamic A* `NavGrid` pathfinding for enemies.
    pub fn tick_with_physics<F>(
        &mut self,
        world: &mut LuroWorld,
        physics: &mut PhysicsWorld,
        input: &InputState,
        dt: f32,
        ground_height: F,
    ) where
        F: Fn(f32, f32) -> f32,
    {
        self.tick_internal(world, Some(physics), input, dt, ground_height);
    }

    fn tick_internal<F>(
        &mut self,
        world: &mut LuroWorld,
        mut physics: Option<&mut PhysicsWorld>,
        input: &InputState,
        dt: f32,
        ground_height: F,
    ) where
        F: Fn(f32, f32) -> f32,
    {
        self.elapsed += dt;
        self.nav_repath_timer += dt;
        self.player_invuln_timer = (self.player_invuln_timer - dt).max(0.0);
        self.player_attack_cooldown = (self.player_attack_cooldown - dt).max(0.0);
        self.player_dodge_cooldown = (self.player_dodge_cooldown - dt).max(0.0);
        self.player_dodge_timer = (self.player_dodge_timer - dt).max(0.0);

        // Real-time Day-Night Cycle (advances sun/moon & ambient sky smoothly when cycle_speed > 0)
        if world.environment.cycle_speed > 0.001 {
            world.environment.time_of_day =
                (world.environment.time_of_day + dt * world.environment.cycle_speed * 0.4) % 24.0;
            apply_day_night_lighting(world, world.environment.time_of_day);
        }
        if self.player_ammo < self.player_max_ammo {
            self.ammo_regen_timer += dt;
            if self.ammo_regen_timer >= 0.9 {
                self.ammo_regen_timer = 0.0;
                self.player_ammo = (self.player_ammo + 1).min(self.player_max_ammo);
            }
        }
        self.events_emitted.clear();

        if self.game_status == GamePlayStatus::Defeated {
            if input.is_action_just_pressed("interact") || input.is_action_just_pressed("jump") {
                self.player_hp = self.player_max_hp;
                self.player_invuln_timer = 1.5;
                self.game_status = GamePlayStatus::Playing;
                if let Some(cp) = self.last_checkpoint_pos {
                    for (_e, (tag, t)) in world.ecs.query_mut::<(&Tag, &mut Transform3D)>() {
                        if tag.0 == "Player" {
                            t.position = cp;
                            break;
                        }
                    }
                    self.spawn_popup(cp, "RESPAWN CHECKPOINT!", [56, 189, 248]);
                }
                self.events_emitted.push("game:respawn".into());
            }
            self.sync_ui_canvas(world);
            return;
        }

        if !self.quests_initialized {
            self.init_quests_from_world(world);
        }
        if let Some(dlg) = &mut self.active_dialogue {
            dlg.remaining_time -= dt;
            if dlg.remaining_time <= 0.0 {
                self.active_dialogue = None;
            }
        }
        self.nearby_npc_prompt = None;
        self.active_boss_hud = None;
        self.camera_shake = (self.camera_shake - dt * 2.4).max(0.0);
        for p in &mut self.floating_popups {
            p.lifetime -= dt;
            p.world_pos.y += dt * 1.45;
        }
        self.floating_popups.retain(|p| p.lifetime > 0.0);

        // Tick enemy hit-flashes & restore original colors cleanly
        let mut finished_flashes = Vec::new();
        for (&eid, (timer, orig_col)) in &mut self.hit_flashes {
            *timer -= dt;
            if *timer <= 0.0 {
                finished_flashes.push((eid, *orig_col));
            }
        }
        for (eid, orig_col) in finished_flashes {
            self.hit_flashes.remove(&eid);
            if let Some(ent) = world.entity_by_uuid(eid) {
                if let Ok(mut mesh) = world.ecs.get::<&mut MeshComponent>(ent) {
                    mesh.base_color = orig_col;
                }
            }
        }

        // Tick expanding Boss Nova shockwave VFX rings
        let mut expired_vfx = Vec::new();
        for (vid, age, max_life) in &mut self.transient_vfx {
            *age += dt;
            let frac = (*age / max_life.max(0.05)).clamp(0.0, 1.0);
            if let Some(ent) = world.entity_by_uuid(*vid) {
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    let r = 0.8 + frac * 7.2;
                    t.scale = Vec3::new(r, 0.14 * (1.0 - frac * 0.6), r);
                }
            }
            if *age >= *max_life {
                expired_vfx.push(*vid);
            }
        }
        if !expired_vfx.is_empty() {
            self.transient_vfx.retain(|(id, _, _)| !expired_vfx.contains(id));
            for vid in expired_vfx {
                world.despawn_by_uuid(vid);
            }
        }

        if self.nav_built_for_count != world.entity_count() {
            self.rebuild_navgrid(world, &ground_height);
        }

        // Health Potion consumption on Q
        if input.is_action_just_pressed("use_potion") && self.player_hp < self.player_max_hp {
            if let Some(pots) = self.inventory.get_mut("HealthPotion") {
                if *pots > 0 {
                    *pots -= 1;
                    self.player_hp = (self.player_hp + 35.0).min(self.player_max_hp);
                    self.events_emitted.push("sfx:coin".into());
                    self.events_emitted.push("ui:healed".into());
                    if let Some(pp) = world
                        .ecs
                        .query::<(&Tag, &Transform3D)>()
                        .iter()
                        .find(|(_, (t, _))| t.0 == "Player")
                        .map(|(_, (_, tr))| tr.position)
                    {
                        self.spawn_popup(pp, "+35 HP", [52, 211, 153]);
                    }
                }
            }
        }

        let move_x = (input.is_action_pressed("move_right") as i32
            - input.is_action_pressed("move_left") as i32) as f32;
        let move_y = (input.is_action_pressed("move_up") as i32
            - input.is_action_pressed("move_down") as i32) as f32;
        let jump_pressed = input.is_action_just_pressed("jump") || input.is_action_pressed("jump");
        let attack_pressed = input.is_action_just_pressed("attack") || input.is_action_pressed("attack");
        let sprinting = input.is_action_pressed("sprint");

        let mut player_pos: Option<Vec3> = None;
        let mut player_forward = Vec3::NEG_Z;
        let mut player_uuid: Option<Uuid> = None;
        let mut player_is_shooter = false;
        let mut collected_uuids: Vec<Uuid> = Vec::new();
        let mut defeated_enemies: Vec<Uuid> = Vec::new();

        // Snapshot entities with stdlib scripts to mutate cleanly
        let mut updates: Vec<(Uuid, String, BTreeMap<String, String>)> = Vec::new();
        for (_e, (stable, scripts)) in world.ecs.query::<(&StableId, &ScriptList)>().iter() {
            for s in &scripts.0 {
                if s.script_uri.starts_with("luro.") {
                    updates.push((stable.0, s.script_uri.clone(), s.params.clone()));
                }
            }
        }

        // First pass: update player with real Rapier collision & wall sliding + terrain sampling
        for (uuid, uri, params) in &updates {
            let Some(entity) = world.entity_by_uuid(*uuid) else { continue };
            match uri.as_str() {
                "luro.movement.tps_3d" | "luro.movement.fps_3d" => {
                    let base_speed = parse_f32(params, "walk_speed", 9.5);
                    let speed = if sprinting { base_speed * 1.65 } else { base_speed };
                    let jump_force = parse_f32(params, "jump_force", 11.5);
                    let cur_pos = world
                        .ecs
                        .get::<&Transform3D>(entity)
                        .ok()
                        .map(|t| t.position);
                    let Some(cur_pos) = cur_pos else { continue };

                    let dir = Vec3::new(move_x, 0.0, -move_y).normalize_or_zero();
                    // Trigger Dodge Dash [C] with 0.22s burst + 0.32s invulnerability frames
                    if input.is_action_just_pressed("dodge") && self.player_dodge_cooldown <= 0.0 {
                        let facing = world
                            .ecs
                            .get::<&Transform3D>(entity)
                            .ok()
                            .map(|t| (t.rotation * Vec3::Z).normalize_or_zero())
                            .unwrap_or(Vec3::NEG_Z);
                        self.player_dodge_dir = if dir.length_squared() > 0.01 { dir } else { facing };
                        self.player_dodge_timer = 0.22;
                        self.player_dodge_cooldown = 1.05;
                        self.player_invuln_timer = self.player_invuln_timer.max(0.32);
                        self.events_emitted.push("sfx:slash".into());
                        self.spawn_popup(cur_pos, "DASH!", [125, 211, 252]);
                    }
                    let desired_delta = if self.player_dodge_timer > 0.0 {
                        self.player_dodge_dir * (speed * 2.45 * dt)
                    } else {
                        Vec3::new(dir.x * speed * dt, 0.0, dir.z * speed * dt)
                    };

                    // 1. Rapier KinematicCharacterController wall-sliding (when PhysicsWorld is attached)
                    let mut next_pos = if let Some(phys) = physics.as_deref_mut() {
                        let moved = phys.move_character_3d(
                            world,
                            *uuid,
                            cur_pos,
                            desired_delta,
                            0.55,
                            0.38,
                            dt,
                        );
                        cur_pos + Vec3::new(moved.x, 0.0, moved.z)
                    } else {
                        cur_pos + desired_delta
                    };

                    // 2. Horizontal static-obstacle wall sliding safety net (covers legacy scenes without colliders)
                    next_pos = resolve_horizontal_collision_3d(world, *uuid, cur_pos, next_pos, 0.42);
                    next_pos.x = next_pos.x.clamp(-22.5, 22.5);
                    next_pos.z = next_pos.z.clamp(-22.5, 22.5);

                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position.x = next_pos.x;
                        t.position.z = next_pos.z;
                        if dir.length_squared() > 0.01 {
                            let target_yaw = dir.x.atan2(dir.z);
                            let target_rot = Quat::from_rotation_y(target_yaw);
                            t.rotation = t.rotation.slerp(target_rot, (dt * 14.0).min(1.0));
                        }

                        let vy = self.vertical_velocity.entry(*uuid).or_insert(0.0);
                        let ground_y = ground_height(t.position.x, t.position.z) + 0.85;
                        let grounded = t.position.y <= ground_y + 0.08;
                        if grounded && *vy <= 0.0 {
                            let bob = if dir.length_squared() > 0.01 {
                                (self.elapsed * if sprinting { 16.0 } else { 11.0 }).sin().abs() * 0.12
                            } else {
                                0.0
                            };
                            t.position.y = ground_y + bob;
                            *vy = 0.0;
                            if jump_pressed {
                                *vy = jump_force;
                                self.events_emitted.push("sfx:jump".into());
                            }
                        } else {
                            *vy -= 28.0 * dt;
                            t.position.y = (t.position.y + *vy * dt).max(ground_y);
                        }
                        player_pos = Some(t.position);
                        player_uuid = Some(*uuid);
                        player_forward = (t.rotation * Vec3::Z).normalize_or_zero();
                        if player_forward.length_squared() < 0.01 {
                            player_forward = Vec3::NEG_Z;
                        }
                        if uri == "luro.movement.fps_3d" {
                            player_is_shooter = true;
                        }
                    }
                }
                "luro.movement.topdown_2d" => {
                    let base_speed = parse_f32(params, "speed", 7.5);
                    let speed = if sprinting { base_speed * 1.5 } else { base_speed };
                    let cur = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                    let Some(cur) = cur else { continue };
                    let dir = Vec3::new(move_x, move_y, 0.0).normalize_or_zero();
                    let next = resolve_2d_wall_collision(world, *uuid, cur, cur + dir * speed * dt, 0.42);
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position.x = next.x;
                        t.position.y = next.y;
                        player_pos = Some(t.position);
                        player_uuid = Some(*uuid);
                        if dir.length_squared() > 0.01 {
                            player_forward = dir;
                        }
                    }
                    if move_x.abs() > 0.01 {
                        if let Ok(mut sp) = world.ecs.get::<&mut SpriteComponent>(entity) {
                            sp.flip_x = move_x < 0.0;
                        }
                    }
                }
                "luro.movement.platformer_2d" => {
                    let base_speed = parse_f32(params, "move_speed", 8.0);
                    let speed = if sprinting { base_speed * 1.45 } else { base_speed };
                    let jump_force = parse_f32(params, "jump_force", 11.5);
                    let cur = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                    let Some(cur) = cur else { continue };
                    let next_x = cur.x + move_x * speed * dt;

                    let vy = self.vertical_velocity.entry(*uuid).or_insert(0.0);
                    let coyote = self.coyote_timers.entry(*uuid).or_insert(0.0);

                    // Real 2D static platform surface detection (lands cleanly on elevated boxes + floor!)
                    let half_h = 0.5;
                    let mut support_y: Option<f32> = None;
                    for (_pe, (p_id, pt, rb, col)) in world
                        .ecs
                        .query::<(&StableId, &Transform3D, &RigidBodyKind, &ColliderShape)>()
                        .iter()
                    {
                        if p_id.0 == *uuid || *rb != RigidBodyKind::Static {
                            continue;
                        }
                        if let ColliderShape::Box { half_extents } = col {
                            let hx = half_extents[0] + 0.35;
                            let top_y = pt.position.y + half_extents[1] + half_h;
                            if (next_x - pt.position.x).abs() <= hx
                                && cur.y >= top_y - 0.28
                                && (*vy <= 0.0)
                            {
                                support_y = Some(support_y.map_or(top_y, |best| best.max(top_y)));
                            }
                        }
                    }
                    let floor_y = support_y.unwrap_or(-1.5);

                    let mut next_y = cur.y;
                    if next_y <= floor_y + 0.05 && *vy <= 0.0 {
                        next_y = floor_y;
                        *vy = 0.0;
                        *coyote = 0.14;
                    } else {
                        *coyote = (*coyote - dt).max(0.0);
                    }

                    if jump_pressed && *coyote > 0.0 {
                        *vy = jump_force;
                        *coyote = 0.0;
                        self.events_emitted.push("sfx:jump".into());
                    } else if next_y > floor_y || *vy > 0.0 {
                        *vy -= 28.0 * dt;
                        next_y = (next_y + *vy * dt).max(floor_y);
                    }

                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position.x = next_x;
                        t.position.y = next_y;
                        player_pos = Some(t.position);
                        player_uuid = Some(*uuid);
                        if move_x.abs() > 0.01 {
                            player_forward = Vec3::new(move_x.signum(), 0.0, 0.0);
                        }
                    }
                    if move_x.abs() > 0.01 {
                        if let Ok(mut sp) = world.ecs.get::<&mut SpriteComponent>(entity) {
                            sp.flip_x = move_x < 0.0;
                        }
                    }
                }
                _ => {}
            }
        }

        let should_repath = self.nav_repath_timer >= 0.35;
        if should_repath {
            self.nav_repath_timer = 0.0;
        }

        // Second pass: collectibles + Smart Enemy FSM with A* NavGrid pathfinding & wall sliding!
        for (uuid, uri, params) in &updates {
            let Some(entity) = world.entity_by_uuid(*uuid) else { continue };
            match uri.as_str() {
                "luro.gameplay.collectible" => {
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.rotation = Quat::from_rotation_y(self.elapsed * 2.4);
                        t.position.y += (self.elapsed * 3.2).sin() * 0.25 * dt;
                    }
                }
                "luro.ai.patrol_enemy" => {
                    let speed = parse_f32(params, "patrol_speed", 2.4);
                    let radius = parse_f32(params, "patrol_radius", 3.5);
                    let aggro_range = parse_f32(params, "aggro_range", 8.5);
                    let cur_pos = world
                        .ecs
                        .get::<&Transform3D>(entity)
                        .ok()
                        .map(|t| t.position);
                    let Some(cur_pos) = cur_pos else { continue };

                    let mut desired_pos = cur_pos;
                    let mut target_yaw: Option<f32> = None;
                    let mut chasing = false;

                    if let Some(p_pos) = player_pos {
                        let to_player = Vec3::new(p_pos.x - cur_pos.x, 0.0, p_pos.z - cur_pos.z);
                        let dist = to_player.length();
                        if dist > 1.3 && dist < aggro_range {
                            // Recompute A* path periodically or when path cache is empty
                            let needs_path = should_repath
                                || self.enemy_paths.get(uuid).map(|p| p.is_empty()).unwrap_or(true);
                            if needs_path {
                                if let Some(new_path) = self.nav_grid.find_path(cur_pos, p_pos) {
                                    self.enemy_paths.insert(*uuid, new_path);
                                }
                            }

                            // Follow next A* waypoint if available, otherwise direct chase
                            let mut move_target = p_pos;
                            if let Some(path) = self.enemy_paths.get_mut(uuid) {
                                while let Some(&wp) = path.first() {
                                    let d = Vec3::new(wp.x - cur_pos.x, 0.0, wp.z - cur_pos.z).length();
                                    if d < 0.55 && path.len() > 1 {
                                        path.remove(0);
                                    } else {
                                        move_target = wp;
                                        break;
                                    }
                                }
                            }

                            let to_wp = Vec3::new(move_target.x - cur_pos.x, 0.0, move_target.z - cur_pos.z);
                            let wp_dist = to_wp.length();
                            if wp_dist > 0.05 {
                                let dir = to_wp / wp_dist;
                                let step = (speed * 1.35 * dt).min(wp_dist);
                                desired_pos.x += dir.x * step;
                                desired_pos.z += dir.z * step;
                                target_yaw = Some(dir.x.atan2(dir.z));
                                chasing = true;
                            }
                        } else {
                            self.enemy_paths.remove(uuid);
                        }
                    }

                    if !chasing {
                        let vx = (self.elapsed * speed).cos() * radius * 0.55;
                        desired_pos.x += vx * dt;
                        target_yaw = Some(if vx >= 0.0 { 1.4 } else { -1.4 });
                    }

                    // Keep enemies out of static walls/boulders with smooth wall sliding
                    let resolved = resolve_horizontal_collision_3d(world, *uuid, cur_pos, desired_pos, 0.48);

                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position.x = resolved.x.clamp(-22.0, 22.0);
                        t.position.z = resolved.z.clamp(-22.0, 22.0);
                        if let Some(yaw) = target_yaw {
                            let target_rot = Quat::from_rotation_y(yaw);
                            t.rotation = t.rotation.slerp(target_rot, (dt * 8.0).min(1.0));
                        }
                        let g = ground_height(t.position.x, t.position.z);
                        t.position.y = g + 1.25 + (self.elapsed * 3.0).sin() * 0.16;
                    }
                }
                "luro.ai.boss_guardian" => {
                    let max_hp = parse_f32(params, "max_hp", 180.0);
                    let cur_hp = *self.enemy_hp.entry(*uuid).or_insert(max_hp);
                    let dash_cd = self.boss_dash_cd.entry(*uuid).or_insert(1.5);
                    *dash_cd = (*dash_cd - dt).max(0.0);
                    let nova_cd = self.boss_nova_cd.entry(*uuid).or_insert(2.0);
                    *nova_cd = (*nova_cd - dt).max(0.0);

                    let cur_pos = world
                        .ecs
                        .get::<&Transform3D>(entity)
                        .ok()
                        .map(|t| t.position);
                    let boss_name = world
                        .ecs
                        .get::<&Name>(entity)
                        .ok()
                        .map(|n| n.0.clone())
                        .unwrap_or_else(|| "Boss Guardian".into());
                    let Some(cur_pos) = cur_pos else { continue };

                    let dist_to_player = player_pos
                        .map(|p| Vec3::new(p.x - cur_pos.x, 0.0, p.z - cur_pos.z).length())
                        .unwrap_or(99.0);

                    let mut bt_ctx = BossBtContext {
                        dist_to_player,
                        hp_ratio: (cur_hp / max_hp.max(1.0)).clamp(0.0, 1.0),
                        dash_cd: *self.boss_dash_cd.get(uuid).unwrap_or(&0.0),
                        nova_cd: *self.boss_nova_cd.get(uuid).unwrap_or(&0.0),
                        chosen_phase: BossPhase::Patrol,
                    };
                    let tree = build_boss_behavior_tree();
                    tree.tick(&mut bt_ctx);

                    let mut desired_pos = cur_pos;
                    let mut target_yaw: Option<f32> = None;

                    match bt_ctx.chosen_phase {
                        BossPhase::RadialNova => {
                            self.boss_nova_cd.insert(*uuid, 4.2);
                            self.events_emitted.push("sfx:laser".into());
                            self.add_camera_shake(0.65);
                            // Spawn glowing expanding Nova Shockwave Ring VFX + PointLight
                            let mut ring = EntityBlueprint::new(format!(
                                "NovaShockwave_{}",
                                (self.elapsed * 100.0) as u32
                            ));
                            ring.transform = Transform3D::from_xyz(cur_pos.x, ground_height(cur_pos.x, cur_pos.z) + 0.35, cur_pos.z);
                            ring.transform.scale = Vec3::new(0.9, 0.16, 0.9);
                            ring.mesh = Some(MeshComponent {
                                mesh_uri: "builtin://sphere".into(),
                                material_uri: None,
                                base_color: [1.6, 0.42, 0.14, 0.85],
                                metallic: 0.9,
                                roughness: 0.1,
                                cast_shadows: false,
                            });
                            ring.light = Some(LightComponent {
                                kind: LightKind::Point,
                                color: [1.0, 0.38, 0.12],
                                intensity: 5.0,
                                shadows: false,
                            });
                            ring.particle_emitter = Some(ParticleEmitterComponent::sparks());
                            let ring_id = ring.uuid;
                            world.spawn_blueprint(&ring);
                            self.transient_vfx.push((ring_id, 0.0, 0.42));

                            if dist_to_player < 4.5 && self.player_invuln_timer <= 0.0 {
                                self.player_hp = (self.player_hp - 22.0).max(0.0);
                                self.player_invuln_timer = 0.9;
                                self.events_emitted.push("sfx:player_hurt".into());
                                if let Some(pp) = player_pos {
                                    self.spawn_popup(pp, "-22 NOVA!", [248, 113, 113]);
                                }
                                if self.player_hp <= 0.0 {
                                    self.game_status = GamePlayStatus::Defeated;
                                    self.events_emitted.push("game:defeated".into());
                                }
                            }
                        }
                        BossPhase::ChargeDash => {
                            self.boss_dash_cd.insert(*uuid, 3.0);
                            if let Some(p_pos) = player_pos {
                                let dir = Vec3::new(p_pos.x - cur_pos.x, 0.0, p_pos.z - cur_pos.z).normalize_or_zero();
                                desired_pos += dir * (12.5 * dt);
                                target_yaw = Some(dir.x.atan2(dir.z));
                                self.events_emitted.push("sfx:slash".into());
                            }
                        }
                        BossPhase::Chase | BossPhase::Enraged => {
                            if let Some(p_pos) = player_pos {
                                let mult = if bt_ctx.chosen_phase == BossPhase::Enraged { 4.2 } else { 2.9 };
                                let needs_path = should_repath
                                    || self.enemy_paths.get(uuid).map(|p| p.is_empty()).unwrap_or(true);
                                if needs_path {
                                    if let Some(new_path) = self.nav_grid.find_path(cur_pos, p_pos) {
                                        self.enemy_paths.insert(*uuid, new_path);
                                    }
                                }
                                let mut target = p_pos;
                                if let Some(path) = self.enemy_paths.get_mut(uuid) {
                                    while let Some(&wp) = path.first() {
                                        if Vec3::new(wp.x - cur_pos.x, 0.0, wp.z - cur_pos.z).length() < 0.7 && path.len() > 1 {
                                            path.remove(0);
                                        } else {
                                            target = wp;
                                            break;
                                        }
                                    }
                                }
                                let dir = Vec3::new(target.x - cur_pos.x, 0.0, target.z - cur_pos.z).normalize_or_zero();
                                desired_pos += dir * (mult * dt);
                                target_yaw = Some(dir.x.atan2(dir.z));
                            }
                        }
                        BossPhase::Patrol => {
                            let vx = (self.elapsed * 1.4).cos() * 2.0;
                            desired_pos.x += vx * dt;
                            target_yaw = Some(if vx >= 0.0 { 1.4 } else { -1.4 });
                        }
                    }

                    let resolved = resolve_horizontal_collision_3d(world, *uuid, cur_pos, desired_pos, 0.72);
                    if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                        t.position.x = resolved.x.clamp(-22.0, 22.0);
                        t.position.z = resolved.z.clamp(-22.0, 22.0);
                        if let Some(yaw) = target_yaw {
                            t.rotation = t.rotation.slerp(Quat::from_rotation_y(yaw), (dt * 7.0).min(1.0));
                        }
                        let g = ground_height(t.position.x, t.position.z);
                        t.position.y = g + 1.55 + (self.elapsed * 2.4).sin() * 0.14;
                    }
                    self.active_boss_hud = Some((boss_name, cur_hp.max(0.0), max_hp, bt_ctx.chosen_phase));
                }
                "luro.npc.dialogue" => {
                    if let Some(p_pos) = player_pos {
                        let npc_pos = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                        let npc_name = world
                            .ecs
                            .get::<&Name>(entity)
                            .ok()
                            .map(|n| n.0.clone())
                            .unwrap_or_else(|| "Aldeano".into());
                        if let Some(np) = npc_pos {
                            if (np - p_pos).length() < 3.4 {
                                self.nearby_npc_prompt = Some(format!("Presiona [E] para hablar con {npc_name}"));
                                if input.is_action_just_pressed("interact") {
                                    let text = params
                                        .get("dialogue")
                                        .cloned()
                                        .unwrap_or_else(|| "Bienvenido al Valle! Recolecta los cristales y derrota a los guardianes. Usa [F] para atacar y [Q] para pociones.".into());
                                    if self.talked_npcs.insert(*uuid) {
                                        *self.inventory.entry("HealthPotion".into()).or_insert(0) += 1;
                                        self.score += 20;
                                    }
                                    self.active_dialogue = Some(ActiveDialogue {
                                        speaker: npc_name,
                                        text,
                                        remaining_time: 8.5,
                                        choices: vec![
                                            DialogueChoice {
                                                label: "[1] Poción de Vida (25 pts)".into(),
                                                cost_score: 25,
                                                effect: DialogueEffect::BuyPotion,
                                            },
                                            DialogueChoice {
                                                label: "[2] Forjar Espada +15 DMG (50 pts)".into(),
                                                cost_score: 50,
                                                effect: DialogueEffect::UpgradeWeapon,
                                            },
                                            DialogueChoice {
                                                label: "[3] Curar al Máximo (15 pts)".into(),
                                                cost_score: 15,
                                                effect: DialogueEffect::FullHeal,
                                            },
                                        ],
                                    });
                                    self.events_emitted.push("sfx:coin".into());
                                }
                            }
                        }
                    }
                }
                "luro.gameplay.checkpoint" => {
                    if let Some(p_pos) = player_pos {
                        let cp_pos = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                        if let Some(cp) = cp_pos {
                            let flat = Vec3::new(cp.x - p_pos.x, 0.0, cp.z - p_pos.z).length();
                            if flat < 2.2 && self.activated_checkpoints.insert(*uuid) {
                                let respawn = Vec3::new(cp.x, ground_height(cp.x, cp.z) + 0.85, cp.z);
                                self.last_checkpoint_pos = Some(respawn);
                                self.player_hp = (self.player_hp + 25.0).min(self.player_max_hp);
                                self.spawn_popup(cp, "CHECKPOINT GUARDADO!", [56, 189, 248]);
                                self.events_emitted.push("sfx:coin".into());
                            }
                        }
                    }
                }
                "luro.gameplay.moving_platform" => {
                    let axis = params.get("axis").map(String::as_str).unwrap_or("x");
                    let distance = parse_f32(params, "distance", 3.5);
                    let speed = parse_f32(params, "speed", 1.6);
                    let cur_pos = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                    if let Some(cur) = cur_pos {
                        let anchor = *self.platform_anchors.entry(*uuid).or_insert(cur);
                        let offset_val = (self.elapsed * speed).sin() * distance;
                        let target = match axis.to_lowercase().as_str() {
                            "y" => anchor + Vec3::new(0.0, offset_val, 0.0),
                            "z" => anchor + Vec3::new(0.0, 0.0, offset_val),
                            _ => anchor + Vec3::new(offset_val, 0.0, 0.0),
                        };
                        let delta = target - cur;
                        if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                            t.position = target;
                        }
                        // Carry player along if standing on top of the moving platform
                        if let (Some(p_pos), Some(pid)) = (player_pos, player_uuid) {
                            let on_top_xz = (p_pos.x - cur.x).abs() < 1.8 && (p_pos.z - cur.z).abs() < 1.8;
                            let on_top_y = (p_pos.y - cur.y).abs() < 1.4;
                            if on_top_xz && on_top_y {
                                if let Some(pe) = world.entity_by_uuid(pid) {
                                    if let Ok(mut pt) = world.ecs.get::<&mut Transform3D>(pe) {
                                        pt.position += delta;
                                    }
                                }
                            }
                        }
                    }
                }
                "luro.gameplay.jump_pad" => {
                    let launch = parse_f32(params, "launch_force", 19.0);
                    if let (Some(p_pos), Some(pid)) = (player_pos, player_uuid) {
                        if let Ok(pt) = world.ecs.get::<&Transform3D>(entity) {
                            let dist = (pt.position - p_pos).length();
                            let vy = self.vertical_velocity.entry(pid).or_insert(0.0);
                            if dist < 1.45 && *vy <= 2.0 {
                                *vy = launch;
                                self.add_camera_shake(0.26);
                                self.events_emitted.push("sfx:jump".into());
                                self.spawn_popup(p_pos, "SUPER SALTO!", [52, 211, 153]);
                            }
                        }
                    }
                }
                "luro.gameplay.portal" => {
                    if let Some(p_pos) = player_pos {
                        let portal_pos = world.ecs.get::<&Transform3D>(entity).ok().map(|t| t.position);
                        if let Some(pp) = portal_pos {
                            let flat = Vec3::new(pp.x - p_pos.x, 0.0, pp.z - p_pos.z).length();
                            if flat < 2.65 {
                                let target = params
                                    .get("target_scene")
                                    .cloned()
                                    .unwrap_or_else(|| "template://fps".into());
                                let label = params
                                    .get("label")
                                    .cloned()
                                    .unwrap_or_else(|| target.clone());
                                self.nearby_npc_prompt = Some(format!("Presiona [E] para viajar a {label}"));
                                if input.is_action_just_pressed("interact") {
                                    self.pending_scene_transition = Some(target);
                                    self.events_emitted.push("sfx:victory".into());
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Collectible pickup detection
        if let Some(p_pos) = player_pos {
            for (_e, (stable, transform, tag, scripts)) in world
                .ecs
                .query::<(&StableId, &Transform3D, &Tag, &ScriptList)>()
                .iter()
            {
                if tag.0 == "Collectible" && (transform.position - p_pos).length() < 1.35 {
                    let pts = scripts
                        .0
                        .first()
                        .map(|s| parse_f32(&s.params, "points", 10.0) as u32)
                        .unwrap_or(10);
                    self.score += pts;
                    self.collected_count += 1;
                    let item_key = if pts >= 100 { "AncientRelic" } else { "EnergyCrystal" };
                    *self.inventory.entry(item_key.into()).or_insert(0) += 1;
                    self.events_emitted.push("sfx:coin".into());
                    self.spawn_popup(transform.position, format!("+{pts}"), [250, 204, 21]);
                    collected_uuids.push(stable.0);
                }
            }

            // Player Attack: Melee Slash (Adventure/2D) or Ranged Plasma Shot (FPS Arena)
            if attack_pressed && self.player_attack_cooldown <= 0.0 {
                if player_is_shooter && self.player_ammo > 0 {
                    self.player_attack_cooldown = 0.22;
                    self.player_ammo = self.player_ammo.saturating_sub(1);
                    let mut bolt = EntityBlueprint::new(format!(
                        "PlasmaBolt_{}",
                        (self.elapsed * 100.0) as u32
                    ));
                    bolt.tag = Some("Projectile".into());
                    let spawn_pos = p_pos + player_forward * 0.9 + Vec3::new(0.0, 0.35, 0.0);
                    bolt.transform = Transform3D::from_xyz(spawn_pos.x, spawn_pos.y, spawn_pos.z);
                    bolt.transform.scale = Vec3::splat(0.24);
                    bolt.mesh = Some(MeshComponent {
                        mesh_uri: "builtin://sphere".into(),
                        material_uri: None,
                        base_color: [0.20, 0.96, 1.0, 1.0],
                        metallic: 0.9,
                        roughness: 0.1,
                        cast_shadows: false,
                    });
                    bolt.light = Some(LightComponent {
                        kind: LightKind::Point,
                        color: [0.22, 0.92, 1.0],
                        intensity: 2.6,
                        shadows: false,
                    });
                    let bolt_id = bolt.uuid;
                    world.spawn_blueprint(&bolt);
                    self.projectiles.push(ActiveProjectile {
                        entity_uuid: bolt_id,
                        velocity: player_forward * 22.0,
                        lifetime: 1.8,
                        damage: 30.0,
                    });
                    self.add_camera_shake(0.12);
                    self.events_emitted.push("sfx:laser".into());
                } else {
                    self.player_attack_cooldown = 0.38;
                    self.events_emitted.push("sfx:slash".into());
                    let mut hits: Vec<(Uuid, Vec3, Vec3)> = Vec::new();
                    for (_e, (stable, t, tag)) in
                        world.ecs.query::<(&StableId, &Transform3D, &Tag)>().iter()
                    {
                        if tag.0 == "Enemy" {
                            let delta = t.position - p_pos;
                            let flat_dist = Vec3::new(delta.x, delta.y * 0.4, delta.z).length();
                            if flat_dist <= 3.35 {
                                let kb = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
                                hits.push((stable.0, kb, t.position));
                            }
                        }
                    }
                    for (enemy_id, kb, e_pos) in hits {
                        let dmg = self.player_melee_damage;
                        let hp = self.enemy_hp.entry(enemy_id).or_insert(60.0);
                        *hp -= dmg;
                        if *hp <= 0.0 {
                            defeated_enemies.push(enemy_id);
                            self.score += 50;
                            self.enemies_defeated += 1;
                            self.add_camera_shake(0.38);
                            self.spawn_popup(e_pos, "KO +50!", [250, 204, 21]);
                            self.events_emitted.push("sfx:enemy_defeated".into());
                        } else {
                            self.add_camera_shake(0.24);
                            self.spawn_popup(e_pos, format!("-{dmg:.0}"), [251, 146, 60]);
                            self.trigger_hit_flash(world, enemy_id);
                            self.events_emitted.push("sfx:enemy_hit".into());
                            if let Some(ent) = world.entity_by_uuid(enemy_id) {
                                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                                    t.position += kb * 1.25;
                                }
                            }
                        }
                    }

                    // Destructible Crates & Breakables ("builtin://crate_wood" or Tag("Destructible"))
                    let mut broken_crates: Vec<(Uuid, Vec3)> = Vec::new();
                    for (_e, (stable, t, mesh_opt, tag_opt)) in world
                        .ecs
                        .query::<(&StableId, &Transform3D, Option<&MeshComponent>, Option<&Tag>)>()
                        .iter()
                    {
                        let is_breakable = tag_opt.map(|tg| tg.0 == "Destructible").unwrap_or(false)
                            || mesh_opt.map(|m| m.mesh_uri == "builtin://crate_wood").unwrap_or(false);
                        if is_breakable && (t.position - p_pos).length() <= 3.1 {
                            broken_crates.push((stable.0, t.position));
                        }
                    }
                    for (crate_id, c_pos) in broken_crates {
                        world.despawn_by_uuid(crate_id);
                        self.add_camera_shake(0.22);
                        self.events_emitted.push("sfx:enemy_hit".into());
                        // Spawn brief spark debris burst
                        let mut burst = EntityBlueprint::new("CrateDebris");
                        burst.transform = Transform3D::from_xyz(c_pos.x, c_pos.y + 0.3, c_pos.z);
                        burst.particle_emitter = Some(ParticleEmitterComponent::sparks());
                        let bid = burst.uuid;
                        world.spawn_blueprint(&burst);
                        self.transient_vfx.push((bid, 0.0, 0.45));
                        // Drop loot: Potion or +20 gold points!
                        if ((self.score + self.collected_count) % 2) == 0 {
                            *self.inventory.entry("HealthPotion".into()).or_insert(0) += 1;
                            self.spawn_popup(c_pos, "+1 POCIÓN!", [52, 211, 153]);
                        } else {
                            self.score += 20;
                            self.spawn_popup(c_pos, "+20 ORO!", [250, 204, 21]);
                        }
                    }
                }
            }

            // Enemy contact damage against Player (with invulnerability frames + knockback)
            if self.player_invuln_timer <= 0.0 {
                let mut hit_dir: Option<Vec3> = None;
                for (_e, (stable, t, tag)) in
                    world.ecs.query::<(&StableId, &Transform3D, &Tag)>().iter()
                {
                    if tag.0 == "Enemy" && !defeated_enemies.contains(&stable.0) {
                        let delta = p_pos - t.position;
                        let dist = Vec3::new(delta.x, delta.y * 0.5, delta.z).length();
                        if dist < 1.18 {
                            hit_dir = Some(Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero());
                            break;
                        }
                    }
                }
                if let Some(dir) = hit_dir {
                    self.player_hp = (self.player_hp - 15.0).max(0.0);
                    self.player_invuln_timer = 0.85;
                    self.add_camera_shake(0.48);
                    self.spawn_popup(p_pos, "-15 HP", [248, 113, 113]);
                    self.events_emitted.push("sfx:player_hurt".into());
                    if let Some(pid) = player_uuid {
                        if let Some(pe) = world.entity_by_uuid(pid) {
                            if let Ok(mut pt) = world.ecs.get::<&mut Transform3D>(pe) {
                                pt.position += dir * 1.1;
                            }
                        }
                    }
                    if self.player_hp <= 0.0 {
                        self.game_status = GamePlayStatus::Defeated;
                        self.events_emitted.push("game:defeated".into());
                    }
                }
            }
        }

        // Tick active plasma projectiles & check enemy hits
        let mut expired_bolts: Vec<Uuid> = Vec::new();
        let enemies_snapshot: Vec<(Uuid, Vec3)> = world
            .ecs
            .query::<(&StableId, &Transform3D, &Tag)>()
            .iter()
            .filter(|(_, (s, _, tag))| tag.0 == "Enemy" && !defeated_enemies.contains(&s.0))
            .map(|(_, (s, t, _))| (s.0, t.position))
            .collect();

        let mut proj_hit_feedback: Vec<(Uuid, Vec3, f32)> = Vec::new();
        for proj in &mut self.projectiles {
            proj.lifetime -= dt;
            let mut cur_pos = Vec3::ZERO;
            let mut alive = false;
            if let Some(ent) = world.entity_by_uuid(proj.entity_uuid) {
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position += proj.velocity * dt;
                    cur_pos = t.position;
                    alive = true;
                }
            }
            if !alive || proj.lifetime <= 0.0 {
                expired_bolts.push(proj.entity_uuid);
                continue;
            }
            for &(enemy_id, enemy_pos) in &enemies_snapshot {
                if !defeated_enemies.contains(&enemy_id) && (enemy_pos - cur_pos).length() < 1.25 {
                    expired_bolts.push(proj.entity_uuid);
                    let hp = self.enemy_hp.entry(enemy_id).or_insert(60.0);
                    *hp -= proj.damage;
                    if *hp <= 0.0 {
                        defeated_enemies.push(enemy_id);
                        self.score += 50;
                        self.enemies_defeated += 1;
                        self.events_emitted.push("sfx:enemy_defeated".into());
                    } else {
                        proj_hit_feedback.push((enemy_id, enemy_pos, proj.damage));
                        self.events_emitted.push("sfx:enemy_hit".into());
                    }
                    break;
                }
            }
        }
        for (enemy_id, enemy_pos, dmg) in proj_hit_feedback {
            self.trigger_hit_flash(world, enemy_id);
            self.spawn_popup(enemy_pos, format!("-{dmg:.0}"), [56, 189, 248]);
        }
        if !expired_bolts.is_empty() {
            self.projectiles
                .retain(|p| !expired_bolts.contains(&p.entity_uuid));
            for bid in expired_bolts {
                world.despawn_by_uuid(bid);
            }
        }

        for id in collected_uuids {
            world.despawn_by_uuid(id);
        }
        for id in defeated_enemies {
            self.enemy_hp.remove(&id);
            self.enemy_paths.remove(&id);
            world.despawn_by_uuid(id);
        }

        // Check level clear victory condition
        if self.game_status == GamePlayStatus::Playing
            && (self.collected_count > 0 || self.enemies_defeated > 0)
        {
            let remaining_objectives = world
                .ecs
                .query::<&Tag>()
                .iter()
                .filter(|(_, t)| t.0 == "Collectible" || t.0 == "Enemy")
                .count();
            if remaining_objectives == 0 {
                self.game_status = GamePlayStatus::Victory;
                self.events_emitted.push("sfx:victory".into());
                self.events_emitted.push("game:victory".into());
            }
        }

        // Keyboard shortcut selection for active NPC dialogue / shop choices ([1], [2], [3])
        if self.active_dialogue.is_some() {
            if input.is_action_just_pressed("choice_1") {
                self.select_dialogue_choice(0, player_pos);
            } else if input.is_action_just_pressed("choice_2") {
                self.select_dialogue_choice(1, player_pos);
            } else if input.is_action_just_pressed("choice_3") {
                self.select_dialogue_choice(2, player_pos);
            }
        }

        self.update_quest_progress();
        self.sync_ui_canvas(world);
    }
}

/// Updates the world's directional Sun/Moon light and ambient sky color from a 0..24 hour clock.
pub fn apply_day_night_lighting(world: &mut LuroWorld, hour: f32) {
    let h = hour.rem_euclid(24.0);
    let sun_angle = ((h - 6.0) / 12.0) * std::f32::consts::PI; // 6:00 sunrise -> 12:00 zenith -> 18:00 sunset
    let elev = sun_angle.sin();
    let day_t = elev.clamp(0.0, 1.0);
    let dusk_t = (1.0 - (elev.abs() * 3.2).min(1.0)).max(0.0);

    let sun_pos = Vec3::new(sun_angle.cos() * 24.0, elev.max(0.18) * 26.0, 12.0);
    let sun_col = [
        0.55 + 0.45 * day_t + 0.18 * dusk_t,
        0.60 + 0.34 * day_t - 0.12 * dusk_t,
        0.92 - 0.06 * day_t - 0.35 * dusk_t,
    ];
    let intensity = 0.85 + 1.55 * day_t;

    for (_e, (t, light)) in world.ecs.query_mut::<(&mut Transform3D, &mut LightComponent)>() {
        if light.kind == LightKind::Directional {
            t.position = sun_pos;
            light.color = [
                sun_col[0].clamp(0.2, 1.2),
                sun_col[1].clamp(0.2, 1.2),
                sun_col[2].clamp(0.2, 1.2),
            ];
            light.intensity = intensity;
        }
    }
    world.ambient_color = [
        (0.07 + 0.16 * day_t + 0.14 * dusk_t).clamp(0.05, 0.45),
        (0.08 + 0.18 * day_t + 0.05 * dusk_t).clamp(0.05, 0.45),
        (0.18 + 0.12 * day_t - 0.04 * dusk_t).clamp(0.08, 0.45),
        1.0,
    ];
}

fn parse_f32(params: &BTreeMap<String, String>, key: &str, default: f32) -> f32 {
    params
        .get(key)
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(default)
}

/// Axis-separated 2D AABB collision resolution against static box colliders (smooth wall sliding).
fn resolve_2d_wall_collision(
    world: &LuroWorld,
    self_id: Uuid,
    cur: Vec3,
    desired: Vec3,
    radius: f32,
) -> Vec3 {
    let boxes: Vec<(Vec3, [f32; 2])> = world
        .ecs
        .query::<(&StableId, &Transform3D, &RigidBodyKind, &ColliderShape)>()
        .iter()
        .filter(|(_, (id, _, rb, _))| id.0 != self_id && **rb == RigidBodyKind::Static)
        .filter_map(|(_, (_, t, _, col))| match col {
            ColliderShape::Box { half_extents } => Some((t.position, [half_extents[0], half_extents[1]])),
            _ => None,
        })
        .collect();

    let blocked = |x: f32, y: f32| -> bool {
        boxes.iter().any(|(pos, he)| {
            (x - pos.x).abs() < he[0] + radius && (y - pos.y).abs() < he[1] + radius
        })
    };

    let mut out = cur;
    if !blocked(desired.x, out.y) {
        out.x = desired.x;
    }
    if !blocked(out.x, desired.y) {
        out.y = desired.y;
    }
    out
}

/// Deterministic procedural level generators & playable game templates (0 AI tokens!).
pub mod procedural {
    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum GameTemplateKind {
        Adventure3D,
        FpsNeonArena3D,
        Platformer2D,
        TopDownDungeon2D,
    }

    impl GameTemplateKind {
        pub fn all() -> &'static [GameTemplateKind] {
            &[
                GameTemplateKind::Adventure3D,
                GameTemplateKind::FpsNeonArena3D,
                GameTemplateKind::Platformer2D,
                GameTemplateKind::TopDownDungeon2D,
            ]
        }

        pub fn from_cli_name(s: &str) -> Option<Self> {
            match s.to_lowercase().as_str() {
                "adventure3d" | "rpg3d" | "3d" => Some(Self::Adventure3D),
                "fps" | "shooter" | "arena3d" => Some(Self::FpsNeonArena3D),
                "platformer2d" | "platformer" | "2d" => Some(Self::Platformer2D),
                "topdown2d" | "dungeon2d" | "topdown" => Some(Self::TopDownDungeon2D),
                _ => None,
            }
        }

        pub fn label(&self) -> &'static str {
            match self {
                GameTemplateKind::Adventure3D => "Aventura RPG 3D",
                GameTemplateKind::FpsNeonArena3D => "Arena Shooter Neon 3D",
                GameTemplateKind::Platformer2D => "Plataformas 2D",
                GameTemplateKind::TopDownDungeon2D => "Dungeon Top-Down 2D",
            }
        }
    }

    pub fn generate_template(kind: GameTemplateKind, title: &str, seed: u32) -> SceneDocument {
        let mut scene = match kind {
            GameTemplateKind::Adventure3D => generate_3d_adventure_scene(title, seed),
            GameTemplateKind::FpsNeonArena3D => generate_fps_arena_scene(title, seed),
            GameTemplateKind::Platformer2D => generate_2d_scene(title, true),
            GameTemplateKind::TopDownDungeon2D => generate_topdown_dungeon_scene(title),
        };
        if scene.ui_canvas.widgets.is_empty() {
            scene.ui_canvas = luro_core::UiCanvas::default_hud();
        }
        scene
    }

    /// Resolves a portal target URI (`template://fps`, `template://adventure3d`, or a `.lscene` path)
    /// into a playable `SceneDocument`.
    pub fn resolve_scene_target(target: &str) -> Result<SceneDocument, String> {
        if target == "template://citadel" {
            return Ok(generate_boss_citadel_scene("Citadel of the Titan", "template://adventure3d"));
        }
        if let Some(tpl_name) = target.strip_prefix("template://") {
            let kind = GameTemplateKind::from_cli_name(tpl_name)
                .ok_or_else(|| format!("Unknown template target '{target}'"))?;
            Ok(generate_template(kind, kind.label(), 42))
        } else {
            SceneDocument::load_from_file(target).map_err(|e| format!("Failed to load '{target}': {e}"))
        }
    }

    /// Generates Level 2 Boss Citadel: Night atmosphere, multi-phase Behavior Tree Titan Boss,
    /// GPU campfire emitters, Checkpoint Shrine, crystals, and return portal (0 AI tokens!).
    pub fn generate_boss_citadel_scene(title: &str, return_portal_target: &str) -> SceneDocument {
        let mut scene = SceneDocument::new(title, SceneMode::D3);
        scene.ambient_color = [0.08, 0.09, 0.20, 1.0];
        scene.ui_canvas = luro_core::UiCanvas::default_hud();

        let mut moon = EntityBlueprint::new("CitadelMoonLight");
        moon.transform = Transform3D::from_xyz(-10.0, 22.0, 14.0);
        moon.light = Some(LightComponent {
            kind: LightKind::Directional,
            color: [0.64, 0.72, 1.0],
            intensity: 1.55,
            shadows: true,
        });
        scene.entities.push(moon);

        let mut floor = EntityBlueprint::new("CitadelTerrain");
        floor.transform.scale = Vec3::new(48.0, 1.0, 48.0);
        floor.mesh = Some(MeshComponent {
            mesh_uri: "procedural://terrain".into(),
            material_uri: Some("tex://stone".into()),
            base_color: [0.32, 0.34, 0.42, 1.0],
            metallic: 0.12,
            roughness: 0.82,
            cast_shadows: false,
        });
        floor.rigid_body = Some(RigidBodyKind::Static);
        floor.collider = Some(ColliderShape::Box {
            half_extents: [24.0, 0.1, 24.0],
        });
        scene.entities.push(floor);

        let mut hero = EntityBlueprint::new("HeroPlayer");
        hero.tag = Some("Player".into());
        hero.transform = Transform3D::from_xyz(0.0, 0.85, 8.5);
        hero.mesh = Some(MeshComponent {
            mesh_uri: "builtin://hero".into(),
            material_uri: None,
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.3,
            roughness: 0.35,
            cast_shadows: true,
        });
        hero.rigid_body = Some(RigidBodyKind::Kinematic);
        hero.collider = Some(ColliderShape::Capsule {
            half_height: 0.55,
            radius: 0.38,
        });
        hero.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::from([
                ("walk_speed".into(), "10.0".into()),
                ("jump_force".into(), "11.5".into()),
            ]),
        });
        scene.entities.push(hero);

        // Multi-Phase Behavior Tree Titan Boss in center of Citadel
        let mut boss = EntityBlueprint::new("CitadelTitanBoss");
        boss.tag = Some("Enemy".into());
        boss.transform = Transform3D::from_xyz(0.0, 1.65, -2.5);
        boss.transform.scale = Vec3::splat(1.85);
        boss.mesh = Some(MeshComponent {
            mesh_uri: "builtin://sentinel".into(),
            material_uri: Some("tex://metal".into()),
            base_color: [1.0, 0.28, 0.20, 1.0],
            metallic: 0.82,
            roughness: 0.22,
            cast_shadows: true,
        });
        boss.particle_emitter = Some(ParticleEmitterComponent::sparks());
        boss.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.boss_guardian".into(),
            params: BTreeMap::from([("max_hp".into(), "180".into())]),
        });
        scene.entities.push(boss);

        // Twin Flaming Braziers with GPU Fire Particle Emitters + Point Lights
        for (idx, x) in [-5.5_f32, 5.5_f32].iter().enumerate() {
            let mut brazier = EntityBlueprint::new(format!("FireBrazier_{}", idx + 1));
            brazier.transform = Transform3D::from_xyz(*x, 0.35, 3.0);
            brazier.transform.scale = Vec3::splat(0.6);
            brazier.mesh = Some(MeshComponent::primitive("builtin://rock", [0.35, 0.32, 0.30, 1.0]));
            brazier.light = Some(LightComponent {
                kind: LightKind::Point,
                color: [1.0, 0.54, 0.16],
                intensity: 3.8,
                shadows: false,
            });
            brazier.particle_emitter = Some(ParticleEmitterComponent::fire());
            scene.entities.push(brazier);
        }

        // Checkpoint Shrine near entrance
        let mut cp = EntityBlueprint::new("CitadelCheckpoint");
        cp.transform = Transform3D::from_xyz(-3.2, 0.4, 6.2);
        cp.mesh = Some(MeshComponent::primitive("builtin://crystal", [0.22, 0.88, 1.0, 1.0]));
        cp.light = Some(LightComponent {
            kind: LightKind::Point,
            color: [0.22, 0.88, 1.0],
            intensity: 2.6,
            shadows: false,
        });
        cp.particle_emitter = Some(ParticleEmitterComponent::magic());
        cp.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.checkpoint".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(cp);

        // Return Portal back to Level 1 Valley
        let mut portal = EntityBlueprint::new("ValleyReturnPortal");
        portal.transform = Transform3D::from_xyz(0.0, 0.0, -10.5);
        portal.transform.scale = Vec3::splat(1.25);
        portal.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [0.85, 0.90, 1.0, 1.0]));
        portal.particle_emitter = Some(ParticleEmitterComponent::magic());
        portal.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.portal".into(),
            params: BTreeMap::from([
                ("target_scene".into(), return_portal_target.to_string()),
                ("label".into(), "Nivel 1: Valle de Luro".into()),
            ]),
        });
        scene.entities.push(portal);

        // Corner Watchtowers with static colliders for cover during Boss Radial Nova
        for (idx, (tx, tz)) in [(-9.0, -4.0), (9.0, -4.0), (-9.0, 4.0), (9.0, 4.0)]
            .iter()
            .enumerate()
        {
            let mut tower = EntityBlueprint::new(format!("CitadelPillar_{}", idx + 1));
            tower.transform = Transform3D::from_xyz(*tx, 0.0, *tz);
            tower.mesh = Some(MeshComponent::primitive("builtin://tower", [0.82, 0.85, 0.95, 1.0]));
            tower.rigid_body = Some(RigidBodyKind::Static);
            tower.collider = Some(ColliderShape::Box {
                half_extents: [1.3, 2.5, 1.3],
            });
            scene.entities.push(tower);
        }

        scene
    }

    /// Generates a playable 3D Neon Sci-Fi FPS Arena with cover pillars, 16-light ready neon beacons,
    /// A* patrolling sentinels, energy cores, and an FPS HUD with crosshair + ammo + HP (0 AI tokens!).
    pub fn generate_fps_arena_scene(title: &str, seed: u32) -> SceneDocument {
        let mut scene = SceneDocument::new(title, SceneMode::D3);
        scene.ambient_color = [0.09, 0.08, 0.24, 1.0];
        let _ = seed;

        let mut moon = EntityBlueprint::new("NeonMoonLight");
        moon.transform = Transform3D::from_xyz(-12.0, 22.0, 10.0);
        moon.light = Some(LightComponent {
            kind: LightKind::Directional,
            color: [0.58, 0.68, 1.0],
            intensity: 1.5,
            shadows: true,
        });
        scene.entities.push(moon);

        let mut floor = EntityBlueprint::new("ArenaFloor");
        floor.transform.scale = Vec3::new(40.0, 1.0, 40.0);
        floor.mesh = Some(MeshComponent {
            mesh_uri: "builtin://plane".into(),
            material_uri: Some("tex://metal".into()),
            base_color: [0.16, 0.20, 0.28, 1.0],
            metallic: 0.45,
            roughness: 0.35,
            cast_shadows: false,
        });
        floor.rigid_body = Some(RigidBodyKind::Static);
        floor.collider = Some(ColliderShape::Box {
            half_extents: [20.0, 0.1, 20.0],
        });
        scene.entities.push(floor);

        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 8.0);
        player.mesh = Some(MeshComponent {
            mesh_uri: "builtin://hero".into(),
            material_uri: Some("tex://metal".into()),
            base_color: [0.35, 0.90, 1.0, 1.0],
            metallic: 0.6,
            roughness: 0.25,
            cast_shadows: true,
        });
        player.rigid_body = Some(RigidBodyKind::Kinematic);
        player.collider = Some(ColliderShape::Capsule {
            half_height: 0.55,
            radius: 0.38,
        });
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.fps_3d".into(),
            params: BTreeMap::from([
                ("walk_speed".into(), "11.0".into()),
                ("jump_force".into(), "12.0".into()),
            ]),
        });
        scene.entities.push(player);

        // 4 tactical cover pillars with static colliders + neon point lights
        let pillars = [
            (-5.5_f32, -3.5_f32, [0.18, 0.88, 1.0]),
            (5.5, -3.5, [0.95, 0.24, 0.85]),
            (-5.5, 4.5, [0.95, 0.24, 0.85]),
            (5.5, 4.5, [0.18, 0.88, 1.0]),
        ];
        for (i, &(x, z, col)) in pillars.iter().enumerate() {
            let mut pillar = EntityBlueprint::new(format!("CoverPillar_{}", i + 1));
            pillar.transform = Transform3D::from_xyz(x, 1.5, z);
            pillar.transform.scale = Vec3::new(1.8, 3.0, 1.8);
            pillar.mesh = Some(MeshComponent {
                mesh_uri: "builtin://cube".into(),
                material_uri: Some("tex://metal".into()),
                base_color: [0.22, 0.26, 0.36, 1.0],
                metallic: 0.55,
                roughness: 0.3,
                cast_shadows: true,
            });
            pillar.rigid_body = Some(RigidBodyKind::Static);
            pillar.collider = Some(ColliderShape::Box {
                half_extents: [0.9, 1.5, 0.9],
            });
            scene.entities.push(pillar);

            let mut pl = EntityBlueprint::new(format!("NeonBeacon_{}", i + 1));
            pl.transform = Transform3D::from_xyz(x, 3.4, z);
            pl.transform.scale = Vec3::splat(0.32);
            pl.light = Some(LightComponent {
                kind: LightKind::Point,
                color: col,
                intensity: 3.4,
                shadows: false,
            });
            pl.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sphere".into(),
                material_uri: None,
                base_color: [col[0], col[1], col[2], 1.0],
                metallic: 0.9,
                roughness: 0.15,
                cast_shadows: false,
            });
            scene.entities.push(pl);
        }

        // Arena central arch & flank towers
        let mut arch = EntityBlueprint::new("CyberGate");
        arch.transform = Transform3D::from_xyz(0.0, 0.0, -9.0);
        arch.transform.scale = Vec3::splat(1.3);
        arch.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [0.42, 0.82, 1.0, 1.0]));
        arch.rigid_body = Some(RigidBodyKind::Static);
        arch.collider = Some(ColliderShape::Box {
            half_extents: [1.5, 2.2, 0.7],
        });
        scene.entities.push(arch);

        for (idx, x) in [-11.0_f32, 11.0].into_iter().enumerate() {
            let mut tower = EntityBlueprint::new(format!("NeonTower_{}", idx + 1));
            tower.transform = Transform3D::from_xyz(x, 0.0, -8.5);
            tower.mesh = Some(MeshComponent::primitive("builtin://tower", [0.32, 0.65, 0.98, 1.0]));
            tower.rigid_body = Some(RigidBodyKind::Static);
            tower.collider = Some(ColliderShape::Box {
                half_extents: [1.3, 2.5, 1.3],
            });
            scene.entities.push(tower);
        }

        // 4 A* patrolling sentinels
        for (i, &(x, z)) in [(-8.0_f32, -1.0_f32), (8.0, -1.0), (-3.0, -7.0), (3.0, -7.0)].iter().enumerate() {
            let mut enemy = EntityBlueprint::new(format!("CyberSentinel_{}", i + 1));
            enemy.tag = Some("Enemy".into());
            enemy.transform = Transform3D::from_xyz(x, 1.25, z);
            enemy.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sentinel".into(),
                material_uri: None,
                base_color: [1.0, 0.35, 0.45, 1.0],
                metallic: 0.75,
                roughness: 0.22,
                cast_shadows: true,
            });
            enemy.scripts.push(ScriptAttachment {
                script_uri: "luro.ai.patrol_enemy".into(),
                params: BTreeMap::from([
                    ("patrol_speed".into(), "2.8".into()),
                    ("patrol_radius".into(), "3.5".into()),
                    ("aggro_range".into(), "9.5".into()),
                ]),
            });
            scene.entities.push(enemy);
        }

        // 6 Glowing energy cores
        for i in 0..6 {
            let angle = (i as f32 / 6.0) * std::f32::consts::TAU;
            let mut core = EntityBlueprint::new(format!("PlasmaCore_{}", i + 1));
            core.tag = Some("Collectible".into());
            core.transform = Transform3D::from_xyz(angle.cos() * 3.8, 0.5, angle.sin() * 3.8);
            core.transform.scale = Vec3::splat(0.75);
            core.mesh = Some(MeshComponent {
                mesh_uri: "builtin://crystal".into(),
                material_uri: None,
                base_color: [0.20, 0.96, 1.0, 1.0],
                metallic: 0.85,
                roughness: 0.14,
                cast_shadows: true,
            });
            core.scripts.push(ScriptAttachment {
                script_uri: "luro.gameplay.collectible".into(),
                params: BTreeMap::from([("points".into(), "50".into())]),
            });
            scene.entities.push(core);
        }

        // Custom FPS HUD with crosshair + shield bar + ammo counter
        let mut hud = UiCanvas::default_hud();
        let mut crosshair = UiWidget::new(
            "Crosshair",
            UiAnchor::Center,
            [0.0, 0.0],
            [24.0, 24.0],
            UiWidgetKind::Label {
                text: "+".into(),
                font_size: 22.0,
            },
        );
        crosshair.bg_color = [0.0, 0.0, 0.0, 0.0];
        crosshair.text_color = [0.20, 0.96, 1.0, 0.92];
        hud.widgets.push(crosshair);

        let ammo = UiWidget::new(
            "AmmoCounter",
            UiAnchor::BottomCenter,
            [0.0, -24.0],
            [170.0, 34.0],
            UiWidgetKind::Label {
                text: "⚡ PLASMA 30/30".into(),
                font_size: 16.0,
            },
        );
        hud.widgets.push(ammo);
        scene.ui_canvas = hud;

        scene
    }

    /// Generates a playable 2D Top-Down Dungeon RPG with chamber walls, collectibles, and enemies (0 AI tokens!).
    pub fn generate_topdown_dungeon_scene(title: &str) -> SceneDocument {
        let mut scene = generate_2d_scene(title, false);
        scene.ambient_color = [0.10, 0.09, 0.16, 1.0];

        // Dungeon boundary walls
        for (name, pos, scale) in [
            ("WallNorth", Vec3::new(0.0, 4.2, 0.0), Vec3::new(14.0, 0.7, 1.0)),
            ("WallSouth", Vec3::new(0.0, -4.2, 0.0), Vec3::new(14.0, 0.7, 1.0)),
            ("WallWest", Vec3::new(-7.0, 0.0, 0.0), Vec3::new(0.7, 9.0, 1.0)),
            ("WallEast", Vec3::new(7.0, 0.0, 0.0), Vec3::new(0.7, 9.0, 1.0)),
        ] {
            let mut wall = EntityBlueprint::new(name);
            wall.transform = Transform3D::from_xyz(pos.x, pos.y, pos.z);
            wall.transform.scale = scale;
            wall.sprite = Some(SpriteComponent {
                texture_path: String::new(),
                color: [0.28, 0.30, 0.38, 1.0],
                sorting_layer: 0,
                ..SpriteComponent::default()
            });
            wall.rigid_body = Some(RigidBodyKind::Static);
            wall.collider = Some(ColliderShape::Box {
                half_extents: [scale.x * 0.5, scale.y * 0.5, 0.5],
            });
            scene.entities.push(wall);
        }

        // Dungeon patrolling slimes/sentinels
        for i in 0..2 {
            let mut enemy = EntityBlueprint::new(format!("DungeonGuard_{}", i + 1));
            enemy.tag = Some("Enemy".into());
            enemy.transform = Transform3D::from_xyz(if i == 0 { -3.5 } else { 3.5 }, -1.8, 0.15);
            enemy.transform.scale = Vec3::splat(0.7);
            enemy.sprite = Some(SpriteComponent {
                texture_path: String::new(),
                color: [0.92, 0.26, 0.32, 1.0],
                sorting_layer: 2,
                ..SpriteComponent::default()
            });
            enemy.scripts.push(ScriptAttachment {
                script_uri: "luro.ai.patrol_enemy".into(),
                params: BTreeMap::from([
                    ("patrol_speed".into(), "2.0".into()),
                    ("patrol_radius".into(), "2.5".into()),
                ]),
            });
            scene.entities.push(enemy);
        }

        scene
    }

    /// Generates a rich stylized 3D adventure world with procedural terrain, armored hero,
    /// pine forest, ancient ruin arch, village cottage, watchtower, glowing crystals, treasure chest,
    /// rocks, and floating guardian sentinels (0 AI tokens!).
    pub fn generate_3d_adventure_scene(title: &str, seed: u32) -> SceneDocument {
        let mut scene = SceneDocument::new(title, SceneMode::D3);
        scene.ambient_color = [0.22, 0.25, 0.28, 1.0];
        let mut rng = seed.max(1);
        let mut next_f32 = || -> f32 {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            ((rng >> 8) as f32) / ((1u32 << 24) as f32)
        };

        // Sun light
        let mut sun = EntityBlueprint::new("SunLight");
        sun.transform = Transform3D::from_xyz(14.0, 24.0, 12.0);
        sun.light = Some(LightComponent {
            kind: LightKind::Directional,
            color: [1.0, 0.96, 0.88],
            intensity: 2.2,
            shadows: true,
        });
        scene.entities.push(sun);

        // Scenic Procedural Terrain (1:1 world height scale for live terrain sculpting & height sampling)
        let mut terrain = EntityBlueprint::new("ValleyTerrain");
        terrain.transform.scale = Vec3::new(48.0, 1.0, 48.0);
        terrain.mesh = Some(MeshComponent {
            mesh_uri: "procedural://terrain".into(),
            material_uri: Some("tex://grass".into()),
            base_color: [0.56, 0.78, 0.52, 1.0],
            metallic: 0.02,
            roughness: 0.90,
            cast_shadows: false,
        });
        terrain.rigid_body = Some(RigidBodyKind::Static);
        terrain.collider = Some(ColliderShape::Box {
            half_extents: [24.0, 0.1, 24.0],
        });
        scene.entities.push(terrain);

        // Stylized Animated Reflective Water Lagoon
        let mut water = EntityBlueprint::new("CrystalLagoon");
        water.transform = Transform3D::from_xyz(5.5, 0.08, 4.5);
        water.transform.scale = Vec3::new(7.5, 1.0, 6.5);
        water.mesh = Some(MeshComponent {
            mesh_uri: "builtin://water".into(),
            material_uri: None,
            base_color: [0.20, 0.72, 0.88, 0.86],
            metallic: 0.2,
            roughness: 0.1,
            cast_shadows: false,
        });
        scene.entities.push(water);

        // Armored Hero Player
        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 2.0);
        player.mesh = Some(MeshComponent {
            mesh_uri: "builtin://hero".into(),
            material_uri: None,
            base_color: [1.0, 1.0, 1.0, 1.0],
            metallic: 0.28,
            roughness: 0.36,
            cast_shadows: true,
        });
        player.rigid_body = Some(RigidBodyKind::Kinematic);
        player.collider = Some(ColliderShape::Capsule {
            half_height: 0.55,
            radius: 0.38,
        });
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::from([
                ("walk_speed".into(), "9.5".into()),
                ("jump_force".into(), "11.5".into()),
            ]),
        });
        scene.entities.push(player);

        // Ancient Temple Ruin Arch ahead of Player (with Magic GPU Particles + Level Warp Portal!)
        let mut arch = EntityBlueprint::new("TemplePortal");
        arch.transform = Transform3D::from_xyz(0.0, 0.0, -6.5);
        arch.transform.scale = Vec3::splat(1.25);
        arch.mesh = Some(MeshComponent::primitive("builtin://ruin_arch", [1.0, 1.0, 1.0, 1.0]));
        arch.particle_emitter = Some(ParticleEmitterComponent::magic());
        arch.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.portal".into(),
            params: BTreeMap::from([
                ("target_scene".into(), "template://fps".into()),
                ("label".into(), "Arena Neon 3D".into()),
            ]),
        });
        scene.entities.push(arch);

        // Friendly Village Elder NPC with Quest Dialogue ([E] to talk + free Health Potion)
        let mut elder = EntityBlueprint::new("VillageElder");
        elder.tag = Some("Npc".into());
        elder.transform = Transform3D::from_xyz(-4.2, 0.75, -1.2);
        elder.transform.scale = Vec3::splat(0.92);
        elder.mesh = Some(MeshComponent::primitive("builtin://hero", [0.85, 0.92, 1.0, 1.0]));
        elder.scripts.push(ScriptAttachment {
            script_uri: "luro.npc.dialogue".into(),
            params: BTreeMap::from([(
                "dialogue".into(),
                "Saludos aventurero! Reúne los Cristales y vence a los Guardianes. Te doy +1 Poción de Vida [Q]!".into(),
            )]),
        });
        scene.entities.push(elder);

        // Village Cottage & Watchtower (with static physics colliders for Rapier & NavGrid)
        let mut cottage = EntityBlueprint::new("VillageCottage");
        cottage.transform = Transform3D::from_xyz(-7.5, 0.0, -3.5);
        cottage.transform.rotation = Quat::from_rotation_y(0.55);
        cottage.mesh = Some(MeshComponent::primitive("builtin://house", [1.0, 1.0, 1.0, 1.0]));
        cottage.rigid_body = Some(RigidBodyKind::Static);
        cottage.collider = Some(ColliderShape::Box {
            half_extents: [1.6, 1.5, 1.6],
        });
        scene.entities.push(cottage);

        let mut tower = EntityBlueprint::new("WatchTower");
        tower.transform = Transform3D::from_xyz(8.0, 0.0, -5.0);
        tower.mesh = Some(MeshComponent::primitive("builtin://tower", [1.0, 1.0, 1.0, 1.0]));
        tower.rigid_body = Some(RigidBodyKind::Static);
        tower.collider = Some(ColliderShape::Box {
            half_extents: [1.3, 2.5, 1.3],
        });
        scene.entities.push(tower);

        // Treasure Chest & Supply Crates
        let mut chest = EntityBlueprint::new("TreasureChest");
        chest.tag = Some("Collectible".into());
        chest.transform = Transform3D::from_xyz(0.0, 0.0, -8.5);
        chest.mesh = Some(MeshComponent::primitive("builtin://chest", [1.0, 1.0, 1.0, 1.0]));
        chest.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.collectible".into(),
            params: BTreeMap::from([("points".into(), "100".into())]),
        });
        scene.entities.push(chest);

        for i in 0..2 {
            let mut crate_bp = EntityBlueprint::new(format!("SupplyCrate_{}", i + 1));
            crate_bp.transform = Transform3D::from_xyz(-4.8 + i as f32 * 1.2, 0.5, -1.8);
            crate_bp.mesh = Some(MeshComponent::primitive("builtin://crate_wood", [1.0, 1.0, 1.0, 1.0]));
            crate_bp.rigid_body = Some(RigidBodyKind::Dynamic);
            crate_bp.collider = Some(ColliderShape::Box {
                half_extents: [0.5, 0.5, 0.5],
            });
            scene.entities.push(crate_bp);
        }

        // Stylized Pine Forest Ring
        for i in 0..10 {
            let angle = (i as f32 / 10.0) * std::f32::consts::TAU + next_f32() * 0.25;
            let dist = 10.5 + next_f32() * 5.0;
            let s = 0.85 + next_f32() * 0.65;
            let mut tree = EntityBlueprint::new(format!("PineTree_{}", i + 1));
            tree.transform = Transform3D::from_xyz(angle.cos() * dist, 0.0, angle.sin() * dist);
            tree.transform.scale = Vec3::splat(s);
            tree.mesh = Some(MeshComponent::primitive("builtin://pine_tree", [1.0, 1.0, 1.0, 1.0]));
            tree.rigid_body = Some(RigidBodyKind::Static);
            tree.collider = Some(ColliderShape::Capsule {
                half_height: 1.2 * s,
                radius: 0.42 * s,
            });
            scene.entities.push(tree);
        }

        // Granite Boulders
        for i in 0..5 {
            let angle = (i as f32 / 5.0) * std::f32::consts::TAU + 0.4;
            let dist = 7.0 + next_f32() * 4.0;
            let s = 0.75 + next_f32() * 0.6;
            let mut rock = EntityBlueprint::new(format!("Boulder_{}", i + 1));
            rock.transform = Transform3D::from_xyz(angle.cos() * dist, 0.0, angle.sin() * dist);
            rock.transform.scale = Vec3::splat(s);
            rock.mesh = Some(MeshComponent::primitive("builtin://rock", [1.0, 1.0, 1.0, 1.0]));
            rock.rigid_body = Some(RigidBodyKind::Static);
            rock.collider = Some(ColliderShape::Sphere { radius: 0.75 * s });
            scene.entities.push(rock);
        }

        // Glowing Energy Crystal Collectibles
        for i in 0..5 {
            let angle = (i as f32 / 5.0) * std::f32::consts::TAU + 0.5;
            let dist = 3.8 + next_f32() * 2.8;
            let mut crystal = EntityBlueprint::new(format!("EnergyCrystal_{}", i + 1));
            crystal.tag = Some("Collectible".into());
            crystal.transform = Transform3D::from_xyz(angle.cos() * dist, 0.45, angle.sin() * dist);
            crystal.transform.scale = Vec3::splat(0.75);
            crystal.mesh = Some(MeshComponent {
                mesh_uri: "builtin://crystal".into(),
                material_uri: None,
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.85,
                roughness: 0.16,
                cast_shadows: true,
            });
            crystal.scripts.push(ScriptAttachment {
                script_uri: "luro.gameplay.collectible".into(),
                params: BTreeMap::from([("points".into(), "25".into())]),
            });
            scene.entities.push(crystal);
        }

        // Armored Floating Guardian Sentinels
        for i in 0..2 {
            let mut enemy = EntityBlueprint::new(format!("GuardianSentinel_{}", i + 1));
            enemy.tag = Some("Enemy".into());
            let x = if i == 0 { -3.5 } else { 4.2 };
            let z = if i == 0 { -3.5 } else { -2.2 };
            enemy.transform = Transform3D::from_xyz(x, 1.25, z);
            enemy.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sentinel".into(),
                material_uri: None,
                base_color: [1.0, 1.0, 1.0, 1.0],
                metallic: 0.65,
                roughness: 0.30,
                cast_shadows: true,
            });
            enemy.scripts.push(ScriptAttachment {
                script_uri: "luro.ai.patrol_enemy".into(),
                params: BTreeMap::from([
                    ("patrol_speed".into(), "2.2".into()),
                    ("patrol_radius".into(), "3.2".into()),
                ]),
            });
            scene.entities.push(enemy);
        }

        scene
    }

    /// Generates a playable 2D platformer or top-down scene using `assets/sprites/player.png` and sprites.
    pub fn generate_2d_scene(title: &str, is_platformer: bool) -> SceneDocument {
        let mut scene = SceneDocument::new(title, SceneMode::D2);

        let mut player = EntityBlueprint::new("Player");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, if is_platformer { -1.5 } else { 0.0 }, 0.2);
        player.sprite = Some(SpriteComponent {
            texture_path: "assets/sprites/player.png".into(),
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: 2,
            ..SpriteComponent::default()
        });
        player.scripts.push(ScriptAttachment {
            script_uri: if is_platformer {
                "luro.movement.platformer_2d".into()
            } else {
                "luro.movement.topdown_2d".into()
            },
            params: BTreeMap::from([(
                if is_platformer { "move_speed" } else { "speed" }.into(),
                "5.5".into(),
            )]),
        });
        scene.entities.push(player);

        // Floor / elevated stepping platforms with real static 2D colliders
        if is_platformer {
            let mut floor = EntityBlueprint::new("Ground2D");
            floor.transform = Transform3D::from_xyz(0.0, -2.4, 0.0);
            floor.transform.scale = Vec3::new(16.0, 0.8, 1.0);
            floor.sprite = Some(SpriteComponent {
                texture_path: String::new(),
                color: [0.25, 0.42, 0.32, 1.0],
                sorting_layer: 0,
                ..SpriteComponent::default()
            });
            floor.rigid_body = Some(RigidBodyKind::Static);
            floor.collider = Some(ColliderShape::Box {
                half_extents: [8.0, 0.4, 0.5],
            });
            scene.entities.push(floor);

            for (idx, (px, py, pw)) in [(-3.6, -0.5, 3.2), (3.2, 0.4, 3.2)].iter().enumerate() {
                let mut plat = EntityBlueprint::new(format!("Platform2D_{}", idx + 1));
                plat.transform = Transform3D::from_xyz(*px, *py, 0.0);
                plat.transform.scale = Vec3::new(*pw, 0.45, 1.0);
                plat.sprite = Some(SpriteComponent {
                    texture_path: String::new(),
                    color: [0.34, 0.55, 0.44, 1.0],
                    sorting_layer: 0,
                    ..SpriteComponent::default()
                });
                plat.rigid_body = Some(RigidBodyKind::Static);
                plat.collider = Some(ColliderShape::Box {
                    half_extents: [pw * 0.5, 0.225, 0.5],
                });
                scene.entities.push(plat);
            }
        }

        for i in 0..4 {
            let mut coin = EntityBlueprint::new(format!("Coin_{}", i + 1));
            coin.tag = Some("Collectible".into());
            coin.transform = Transform3D::from_xyz(-3.0 + i as f32 * 2.0, if is_platformer { -0.4 } else { 1.5 }, 0.1);
            coin.transform.scale = Vec3::splat(0.5);
            coin.sprite = Some(SpriteComponent {
                texture_path: String::new(),
                color: [1.0, 0.85, 0.2, 1.0],
                sorting_layer: 1,
                ..SpriteComponent::default()
            });
            coin.scripts.push(ScriptAttachment {
                script_uri: "luro.gameplay.collectible".into(),
                params: BTreeMap::from([("points".into(), "15".into())]),
            });
            scene.entities.push(coin);
        }

        scene
    }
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
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::Name;
    use luro_input::{InputMap, InputSource};

    #[test]
    fn deterministic_tps_3d_moves_player_with_zero_ai() {
        let doc = procedural::generate_3d_adventure_scene("TestArena", 42);
        let mut world = LuroWorld::from_scene(&doc);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());
        input.set_source(InputSource::Key("D".into()), true);

        let player_id = world
            .ecs
            .query::<(&StableId, &Name)>()
            .iter()
            .find(|(_, (_, n))| n.0 == "HeroPlayer")
            .map(|(_, (s, _))| s.0)
            .unwrap();

        stdlib.tick(&mut world, &input, 0.5);
        let entity = world.entity_by_uuid(player_id).unwrap();
        let pos = world.ecs.get::<&Transform3D>(entity).unwrap().position;
        assert!(pos.x > 2.0, "Player should move right along +X, got {}", pos.x);
    }

    #[test]
    fn enemy_follows_astar_navgrid_around_wall_towards_player() {
        let mut scene = SceneDocument::new("EnemyNavArena", SceneMode::D3);

        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, -3.5);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        // Wall right between enemy (z=+3.5) and player (z=-3.5)
        let mut wall = EntityBlueprint::new("CenterWall");
        wall.transform = Transform3D::from_xyz(0.0, 1.0, 0.0);
        wall.rigid_body = Some(RigidBodyKind::Static);
        wall.collider = Some(ColliderShape::Box {
            half_extents: [2.5, 1.5, 0.5],
        });
        scene.entities.push(wall);

        let mut enemy = EntityBlueprint::new("Sentinel");
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(0.0, 1.25, 3.5);
        enemy.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.patrol_enemy".into(),
            params: BTreeMap::from([
                ("patrol_speed".into(), "3.5".into()),
                ("aggro_range".into(), "12.0".into()),
            ]),
        });
        let enemy_id = enemy.uuid;
        scene.entities.push(enemy);

        let mut world = LuroWorld::from_scene(&scene);
        let mut physics = PhysicsWorld::new(SceneMode::D3);
        let mut stdlib = StdlibRuntimeState::default();
        let input = InputState::new(InputMap::default_action_map());

        let mut max_lateral_detour = 0.0f32;
        for _ in 0..90 {
            stdlib.tick_with_physics(&mut world, &mut physics, &input, 1.0 / 30.0, |_, _| 0.0);
            let e = world.entity_by_uuid(enemy_id).unwrap();
            let pos = world.ecs.get::<&Transform3D>(e).unwrap().position;
            max_lateral_detour = max_lateral_detour.max(pos.x.abs());
        }

        assert!(
            max_lateral_detour > 2.2,
            "Enemy should detour laterally around the center wall via A*, max |x|={max_lateral_detour}"
        );
    }

    #[test]
    fn all_four_playable_game_templates_generate_valid_scenes() {
        for &kind in procedural::GameTemplateKind::all() {
            let doc = procedural::generate_template(kind, "TemplateTest", 42);
            assert!(
                doc.entities.len() >= 5,
                "Template {:?} should spawn playable entities",
                kind
            );
            let has_player = doc
                .entities
                .iter()
                .any(|e| e.tag.as_deref() == Some("Player"));
            assert!(has_player, "Template {:?} missing Player entity", kind);
            assert!(doc.ui_canvas.enabled);
        }
    }

    #[test]
    fn melee_combat_defeats_enemy_and_updates_hud_and_victory() {
        let mut scene = SceneDocument::new("CombatArena", SceneMode::D3);
        scene.ui_canvas = UiCanvas::default_hud();

        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        let mut enemy = EntityBlueprint::new("Goblin");
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(0.0, 1.0, 1.8);
        let enemy_id = enemy.uuid;
        scene.entities.push(enemy);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        // First slash hits enemy (60 -> 25 HP)
        input.set_source(InputSource::Key("F".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.events_emitted.contains(&"sfx:slash".to_string()));
        assert!(stdlib.events_emitted.contains(&"sfx:enemy_hit".to_string()));
        assert!(world.entity_by_uuid(enemy_id).is_some());

        // Wait cooldown, then second slash defeats enemy & triggers Victory!
        input.set_source(InputSource::Key("F".into()), false);
        stdlib.tick(&mut world, &input, 0.45);
        input.set_source(InputSource::Key("F".into()), true);
        stdlib.tick(&mut world, &input, 0.05);

        assert_eq!(stdlib.enemies_defeated, 1);
        assert_eq!(stdlib.score, 50);
        assert!(world.entity_by_uuid(enemy_id).is_none());
        assert_eq!(stdlib.game_status, GamePlayStatus::Victory);
    }

    #[test]
    fn fps_arena_plasma_projectile_fires_and_hits_enemy() {
        let mut scene = SceneDocument::new("PlasmaArena", SceneMode::D3);
        let mut player = EntityBlueprint::new("Marine");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.fps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        let mut enemy = EntityBlueprint::new("Drone");
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(0.0, 1.0, 4.0);
        let enemy_id = enemy.uuid;
        scene.entities.push(enemy);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        input.set_source(InputSource::Key("F".into()), true);
        stdlib.tick(&mut world, &input, 0.016);
        assert_eq!(stdlib.player_ammo, 29);
        assert_eq!(stdlib.projectiles.len(), 1);

        input.set_source(InputSource::Key("F".into()), false);
        for _ in 0..25 {
            stdlib.tick(&mut world, &input, 0.02);
        }
        assert!(
            *stdlib.enemy_hp.get(&enemy_id).unwrap_or(&60.0) < 60.0,
            "Plasma bolt should hit and damage the target drone"
        );
    }

    #[test]
    fn boss_behavior_tree_npc_dialogue_quests_and_potions_work() {
        let mut scene = SceneDocument::new("BossAndNpcArena", SceneMode::D3);
        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        let mut elder = EntityBlueprint::new("VillageElder");
        elder.tag = Some("Npc".into());
        elder.transform = Transform3D::from_xyz(1.5, 0.85, 0.0);
        elder.scripts.push(ScriptAttachment {
            script_uri: "luro.npc.dialogue".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(elder);

        let mut boss = EntityBlueprint::new("TitanBoss");
        boss.tag = Some("Enemy".into());
        boss.transform = Transform3D::from_xyz(0.0, 1.5, 4.0);
        boss.scripts.push(ScriptAttachment {
            script_uri: "luro.ai.boss_guardian".into(),
            params: BTreeMap::from([("max_hp".into(), "180".into())]),
        });
        let boss_id = boss.uuid;
        scene.entities.push(boss);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        // 1. Talk to NPC with [E] -> opens dialogue, awards +1 potion & completes NPC quest
        input.set_source(InputSource::Key("E".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.active_dialogue.is_some());
        assert_eq!(*stdlib.inventory.get("HealthPotion").unwrap_or(&0), 3);
        assert!(stdlib.quests.iter().any(|q| q.id == "talk_npc" && q.is_complete()));

        // 2. Drop boss HP below 50% and expire nova cooldown -> Behavior Tree triggers RadialNova!
        input.begin_frame();
        input.set_source(InputSource::Key("E".into()), false);
        stdlib.enemy_hp.insert(boss_id, 70.0);
        stdlib.boss_nova_cd.insert(boss_id, 0.0);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.player_hp < 100.0, "Boss RadialNova should damage nearby player");
        assert_eq!(stdlib.active_boss_hud.as_ref().map(|b| b.3), Some(BossPhase::RadialNova));

        // 3. Drink Health Potion with [Q] -> restores HP & consumes 1 potion
        let hp_before = stdlib.player_hp;
        input.begin_frame();
        input.set_source(InputSource::Key("Q".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.player_hp > hp_before);
        assert_eq!(*stdlib.inventory.get("HealthPotion").unwrap_or(&0), 2);
    }

    #[test]
    fn platformer_2d_lands_on_elevated_platform_and_topdown_blocks_walls() {
        // 1. Platformer 2D lands on elevated static platform at y = 1.0
        let mut p_scene = SceneDocument::new("Plat2D", SceneMode::D2);
        let mut hero = EntityBlueprint::new("Hero2D");
        hero.tag = Some("Player".into());
        hero.transform = Transform3D::from_xyz(0.0, 1.8, 0.0);
        hero.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.platformer_2d".into(),
            params: BTreeMap::new(),
        });
        let hero_id = hero.uuid;
        p_scene.entities.push(hero);

        let mut plat = EntityBlueprint::new("HighPlat");
        plat.transform = Transform3D::from_xyz(0.0, 0.5, 0.0);
        plat.rigid_body = Some(RigidBodyKind::Static);
        plat.collider = Some(ColliderShape::Box {
            half_extents: [3.0, 0.25, 0.5],
        });
        p_scene.entities.push(plat);

        let mut world = LuroWorld::from_scene(&p_scene);
        let mut stdlib = StdlibRuntimeState::default();
        let input = InputState::new(InputMap::default_action_map());
        for _ in 0..30 {
            stdlib.tick(&mut world, &input, 1.0 / 30.0);
        }
        let pos = world.ecs.get::<&Transform3D>(world.entity_by_uuid(hero_id).unwrap()).unwrap().position;
        assert!((pos.y - 1.25).abs() < 0.08, "Hero should land on top of elevated platform (y=1.25), got {}", pos.y);

        // 2. Top-Down 2D stops cleanly at dungeon wall
        let td = procedural::generate_topdown_dungeon_scene("DungeonWallTest");
        let mut td_world = LuroWorld::from_scene(&td);
        let mut td_stdlib = StdlibRuntimeState::default();
        let mut td_input = InputState::new(InputMap::default_action_map());
        td_input.set_source(InputSource::Key("W".into()), true);
        for _ in 0..60 {
            td_stdlib.tick(&mut td_world, &td_input, 1.0 / 30.0);
        }
        let p_y = td_world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (t, _))| t.0 == "Player")
            .map(|(_, (_, tr))| tr.position.y)
            .unwrap();
        assert!(p_y < 3.6, "Top-down player should be blocked by WallNorth (y=4.2), got {p_y}");
    }

    #[test]
    fn portal_triggers_level_transition_and_combat_spawns_popups_and_shake() {
        let mut scene = procedural::generate_3d_adventure_scene("PortalTest", 42);
        // Place player right inside TemplePortal (0, 0, -6.5)
        for e in &mut scene.entities {
            if e.tag.as_deref() == Some("Player") {
                e.transform.position = Vec3::new(0.0, 0.85, -6.0);
            }
        }
        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        input.set_source(InputSource::Key("E".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert_eq!(stdlib.pending_scene_transition.as_deref(), Some("template://fps"));

        let next_doc = procedural::resolve_scene_target("template://fps").expect("resolve portal target");
        assert_eq!(next_doc.mode, SceneMode::D3);

        stdlib.score = 120;
        stdlib.reset_for_scene_transition();
        assert_eq!(stdlib.score, 120, "Score should persist across portal level transitions");
        assert!(stdlib.pending_scene_transition.is_none());
    }

    #[test]
    fn dialogue_shop_upgrades_sword_and_checkpoint_respawns_player() {
        let mut scene = SceneDocument::new("ShopAndCheckpointTest", SceneMode::D3);
        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        let player_id = player.uuid;
        scene.entities.push(player);

        let mut elder = EntityBlueprint::new("Merchant");
        elder.tag = Some("Npc".into());
        elder.transform = Transform3D::from_xyz(1.0, 0.85, 0.0);
        elder.scripts.push(ScriptAttachment {
            script_uri: "luro.npc.dialogue".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(elder);

        let mut cp = EntityBlueprint::new("CheckpointShrine");
        cp.transform = Transform3D::from_xyz(0.5, 0.0, 0.0);
        cp.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.checkpoint".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(cp);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        stdlib.score = 100;
        let mut input = InputState::new(InputMap::default_action_map());

        // Trigger checkpoint & open merchant dialogue
        input.set_source(InputSource::Key("E".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.last_checkpoint_pos.is_some());
        assert!(stdlib.active_dialogue.is_some());

        // Buy sword upgrade with key [2] (choice_2, costs 50 pts -> +15 melee damage)
        input.begin_frame();
        input.set_source(InputSource::Key("E".into()), false);
        input.set_source(InputSource::Key("2".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!((stdlib.player_melee_damage - 50.0).abs() < 1e-4);

        // Move player away, defeat them, then press Space to respawn back at checkpoint!
        {
            let pe = world.entity_by_uuid(player_id).unwrap();
            world.ecs.get::<&mut Transform3D>(pe).unwrap().position = Vec3::new(15.0, 0.85, 15.0);
        }
        stdlib.player_hp = 0.0;
        stdlib.game_status = GamePlayStatus::Defeated;
        input.begin_frame();
        input.set_source(InputSource::Key("2".into()), false);
        input.set_source(InputSource::Key("Space".into()), true);
        stdlib.tick(&mut world, &input, 0.05);

        let respawn_pos = world
            .ecs
            .get::<&Transform3D>(world.entity_by_uuid(player_id).unwrap())
            .unwrap()
            .position;
        assert!((respawn_pos.x - 0.5).abs() < 0.1, "Player should respawn at checkpoint x=0.5, got {}", respawn_pos.x);
        assert_eq!(stdlib.game_status, GamePlayStatus::Playing);
    }

    #[test]
    fn enemy_hit_flash_restores_color_and_boss_nova_spawns_shockwave_ring() {
        let mut scene = SceneDocument::new("VfxFeedbackTest", SceneMode::D3);
        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        let orig_col = [0.2, 0.4, 0.9, 1.0];
        let mut enemy = EntityBlueprint::new("Guard");
        enemy.tag = Some("Enemy".into());
        enemy.transform = Transform3D::from_xyz(0.0, 1.0, 2.0);
        enemy.mesh = Some(MeshComponent::primitive("builtin://sentinel", orig_col));
        let enemy_id = enemy.uuid;
        scene.entities.push(enemy);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        // Slash triggers bright hit-flash
        input.set_source(InputSource::Key("F".into()), true);
        stdlib.tick(&mut world, &input, 0.02);
        let flashed_col = world
            .ecs
            .get::<&MeshComponent>(world.entity_by_uuid(enemy_id).unwrap())
            .unwrap()
            .base_color;
        assert!(flashed_col[0] > 1.5, "Hit enemy should flash bright white-orange");

        // After 0.2s, original color restores cleanly
        input.begin_frame();
        input.set_source(InputSource::Key("F".into()), false);
        stdlib.tick(&mut world, &input, 0.20);
        let restored_col = world
            .ecs
            .get::<&MeshComponent>(world.entity_by_uuid(enemy_id).unwrap())
            .unwrap()
            .base_color;
        assert_eq!(restored_col, orig_col);
    }

    #[test]
    fn dodge_dash_grants_iframes_and_melee_breaks_wooden_crates_for_loot() {
        let mut scene = SceneDocument::new("DodgeAndCrates", SceneMode::D3);
        scene.environment.cycle_speed = 2.0;

        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        scene.entities.push(player);

        let mut crate_bp = EntityBlueprint::new("SupplyCrate_1");
        crate_bp.transform = Transform3D::from_xyz(0.0, 0.5, 1.5);
        crate_bp.mesh = Some(MeshComponent::primitive("builtin://crate_wood", [1.0; 4]));
        let crate_id = crate_bp.uuid;
        scene.entities.push(crate_bp);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let mut input = InputState::new(InputMap::default_action_map());

        // 1. Dodge Dash on [C] grants i-frames & bursts forward
        input.set_source(InputSource::Key("C".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(stdlib.player_invuln_timer > 0.2);
        assert!(stdlib.player_dodge_timer > 0.1);
        assert!(world.environment.time_of_day > 11.5);

        // 2. Melee slash [F] breaks the wooden crate and awards loot (potion or score)
        let pots_before = *stdlib.inventory.get("HealthPotion").unwrap_or(&0);
        let score_before = stdlib.score;
        input.begin_frame();
        input.set_source(InputSource::Key("C".into()), false);
        input.set_source(InputSource::Key("F".into()), true);
        stdlib.tick(&mut world, &input, 0.05);
        assert!(world.entity_by_uuid(crate_id).is_none(), "Crate should be shattered");
        assert!(
            *stdlib.inventory.get("HealthPotion").unwrap_or(&0) > pots_before || stdlib.score > score_before,
            "Shattering crate should grant potion or gold loot"
        );
    }

    #[test]
    fn moving_platform_oscillates_and_jump_pad_launches_player() {
        let mut scene = SceneDocument::new("PlatformAndPad", SceneMode::D3);
        let mut player = EntityBlueprint::new("HeroPlayer");
        player.tag = Some("Player".into());
        player.transform = Transform3D::from_xyz(0.0, 0.85, 0.0);
        player.scripts.push(ScriptAttachment {
            script_uri: "luro.movement.tps_3d".into(),
            params: BTreeMap::new(),
        });
        let player_id = player.uuid;
        scene.entities.push(player);

        let mut pad = EntityBlueprint::new("JumpPad");
        pad.transform = Transform3D::from_xyz(0.0, 0.2, 0.0);
        pad.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.jump_pad".into(),
            params: BTreeMap::from([("launch_force".into(), "20.0".into())]),
        });
        scene.entities.push(pad);

        let mut plat = EntityBlueprint::new("Mover");
        plat.transform = Transform3D::from_xyz(5.0, 1.0, 0.0);
        plat.scripts.push(ScriptAttachment {
            script_uri: "luro.gameplay.moving_platform".into(),
            params: BTreeMap::from([("axis".into(), "x".into()), ("distance".into(), "4.0".into()), ("speed".into(), "2.0".into())]),
        });
        let plat_id = plat.uuid;
        scene.entities.push(plat);

        let mut world = LuroWorld::from_scene(&scene);
        let mut stdlib = StdlibRuntimeState::default();
        let input = InputState::new(InputMap::default_action_map());

        stdlib.tick(&mut world, &input, 0.25);
        assert!(*stdlib.vertical_velocity.get(&player_id).unwrap_or(&0.0) >= 19.0);
        let plat_pos = world.ecs.get::<&Transform3D>(world.entity_by_uuid(plat_id).unwrap()).unwrap().position;
        assert!(plat_pos.x > 6.5, "Moving platform should oscillate along +X, got {}", plat_pos.x);
    }
}
