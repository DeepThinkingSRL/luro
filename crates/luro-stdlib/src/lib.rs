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


mod skills;
pub mod behavior_tree;
pub mod capabilities;
pub mod egg_defense;
pub mod procedural;
pub mod tabletop;

pub use behavior_tree::{BehaviorNode, BehaviorStatus, BossPhase};
pub use capabilities::builtin_capabilities;
pub use egg_defense::{is_fixed_camera_2d, BirdStealPhase, EggDefenseState};
pub use tabletop::{
    AnimationSpeedMode, CardSlotPose, Easing, QuadraticBezier, Tabletop25DLayout, TweenTrack,
    VisualCue, VisualEventQueue,
};
use behavior_tree::{build_boss_behavior_tree, BossBtContext};

/// Opt-in so that existing third-person shooter projects keep their camera.
pub fn first_person_view(t: &Transform3D, scripts: &ScriptList) -> Option<(Vec3, Vec3)> {
    let enabled = scripts.0.iter().any(|s| s.script_uri == "luro.movement.fps_3d"
        && s.params.get("first_person").is_some_and(|v| v == "true"));
    let eye = t.position + Vec3::Y * 0.35;
    enabled.then(|| (eye, eye + t.rotation * Vec3::Z))
}

/// Returns (eye, target) for the world-aligned third-person rig used by Play and MCP.
pub fn third_person_view(t: &Transform3D, scripts: Option<&ScriptList>) -> (Vec3, Vec3) {
    let controller = scripts.and_then(|list| list.0.iter().find(|s| s.script_uri == "luro.movement.tps_3d"));
    let read = |key: &str, default: f32, min: f32, max: f32| {
        controller.and_then(|s| s.params.get(key))
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(default).clamp(min, max)
    };
    let offset = Vec3::new(
        read("camera_shoulder", 0.0, -5.0, 5.0),
        read("camera_height", 5.4, 0.2, 25.0),
        read("camera_distance", 9.6, 1.0, 40.0),
    );
    let focus = Vec3::new(0.0, read("camera_focus", 1.0, -2.0, 8.0), -read("camera_lead", 0.0, 0.0, 25.0));
    (t.position + offset, t.position + focus)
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

#[derive(Debug, Clone)]
pub struct DebrisFragment {
    pub entity_uuid: Uuid,
    pub velocity: Vec3,
    pub angular_vel: Vec3,
    pub lifetime: f32,
    pub max_lifetime: f32,
    pub base_scale: Vec3,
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
    pub melee_combo_step: u8,
    pub melee_combo_window: f32,
    pub player_blocking: bool,
    pub parry_window_timer: f32,
    pub locked_target_uuid: Option<Uuid>,
    pub enemy_stun_timers: HashMap<Uuid, f32>,
    pub debris_fragments: Vec<DebrisFragment>,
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
    pub egg_defense: EggDefenseState,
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
            melee_combo_step: 0,
            melee_combo_window: 0.0,
            player_blocking: false,
            parry_window_timer: 0.0,
            locked_target_uuid: None,
            enemy_stun_timers: HashMap::new(),
            debris_fragments: Vec::new(),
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
            egg_defense: EggDefenseState::default(),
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
        self.melee_combo_step = 0;
        self.melee_combo_window = 0.0;
        self.player_blocking = false;
        self.parry_window_timer = 0.0;
        self.locked_target_uuid = None;
        self.enemy_stun_timers.clear();
        self.debris_fragments.clear();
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
        self.debris_fragments.clear();
        self.enemy_stun_timers.clear();
        self.locked_target_uuid = None;
        self.melee_combo_step = 0;
        self.melee_combo_window = 0.0;
        self.player_blocking = false;
        self.parry_window_timer = 0.0;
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
        self.egg_defense = EggDefenseState::default();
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
        self.debris_fragments.clear();
        self.enemy_stun_timers.clear();
        self.locked_target_uuid = None;
        self.melee_combo_step = 0;
        self.melee_combo_window = 0.0;
        self.player_blocking = false;
        self.parry_window_timer = 0.0;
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
        self.egg_defense = EggDefenseState::default();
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
        if egg_defense::tick_cannon_defense_2d(self, world, input, dt) {
            return;
        }
        let hp_before = self.player_hp;
        skills::tick(world,dt);
        self.elapsed += dt;
        self.nav_repath_timer += dt;
        self.player_invuln_timer = (self.player_invuln_timer - dt).max(0.0);
        self.player_attack_cooldown = (self.player_attack_cooldown - dt).max(0.0);
        self.melee_combo_window = (self.melee_combo_window - dt).max(0.0);
        if self.melee_combo_window <= 0.0 {
            self.melee_combo_step = 0;
        }
        self.parry_window_timer = (self.parry_window_timer - dt).max(0.0);
        if input.is_action_just_pressed("block") {
            self.parry_window_timer = 0.28;
        }
        self.player_blocking = input.is_action_pressed("block") && self.player_dodge_timer <= 0.0;
        self.enemy_stun_timers.retain(|_, t| {
            *t -= dt;
            *t > 0.0
        });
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
            world.player_motion.advance(luro_core::Action::Death, dt, 1.0);
            if input.is_action_just_pressed("interact") || input.is_action_just_pressed("jump") {
                self.player_hp = self.player_max_hp;
                world.player_motion = Default::default();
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

        // Tick ballistic wood/stone destruction debris fragments (gravity + terrain bounce + auto-cleanup)
        let mut expired_debris = Vec::new();
        for frag in &mut self.debris_fragments {
            frag.lifetime -= dt;
            if frag.lifetime <= 0.0 {
                expired_debris.push(frag.entity_uuid);
                continue;
            }
            frag.velocity.y -= 18.0 * dt;
            if let Some(ent) = world.entity_by_uuid(frag.entity_uuid) {
                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                    t.position += frag.velocity * dt;
                    let floor_y = ground_height(t.position.x, t.position.z) + 0.10;
                    if t.position.y < floor_y {
                        t.position.y = floor_y;
                        if frag.velocity.y < -0.5 {
                            frag.velocity.y = -frag.velocity.y * 0.42;
                            frag.velocity.x *= 0.72;
                            frag.velocity.z *= 0.72;
                        } else {
                            frag.velocity.y = 0.0;
                            frag.velocity.x *= 0.85;
                            frag.velocity.z *= 0.85;
                        }
                    }
                    let spin = Quat::from_euler(
                        glam::EulerRot::XYZ,
                        frag.angular_vel.x * dt,
                        frag.angular_vel.y * dt,
                        frag.angular_vel.z * dt,
                    );
                    t.rotation = (t.rotation * spin).normalize();
                    let fade = (frag.lifetime / 0.35).clamp(0.0, 1.0);
                    t.scale = frag.base_scale * fade.max(0.05);
                }
            }
        }
        if !expired_debris.is_empty() {
            self.debris_fragments
                .retain(|f| !expired_debris.contains(&f.entity_uuid));
            for did in expired_debris {
                world.despawn_by_uuid(did);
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

        let (move_x, move_y) = input.move_vector();
        let jump_pressed = input.is_action_just_pressed("jump") || input.is_action_pressed("jump");
        let attack_pressed = input.is_action_just_pressed("attack") || input.is_action_pressed("attack");
        let sprinting = input.is_action_pressed("sprint");

        let mut locomotion = None;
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

                    let first_person = uri == "luro.movement.fps_3d"
                        && params.get("first_person").is_some_and(|v| v == "true");
                    let mut heading = Quat::IDENTITY;
                    let dir = if first_person {
                        let turn = (move_x + input.axis("look_x")).clamp(-1.0, 1.0);
                        heading = (Quat::from_rotation_y(-turn * dt * 2.5)
                            * world.ecs.get::<&Transform3D>(entity).unwrap().rotation).normalize();
                        heading * Vec3::Z * move_y
                    } else {
                        Vec3::new(move_x, 0.0, -move_y).normalize_or_zero()
                    };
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
                        self.events_emitted.push("sfx:dash".into());
                        skills::emit(world,luro_core::FxKind::Dash,cur_pos,Some(cur_pos+self.player_dodge_dir*speed*0.54),0.32,1.,[0.06,0.58,0.98]);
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
                        if first_person {
                            t.rotation = heading;
                        } else if dir.length_squared() > 0.01 {
                            let target_yaw = dir.x.atan2(dir.z);
                            let target_rot = Quat::from_rotation_y(target_yaw);
                            t.rotation = t.rotation.slerp(target_rot, (dt * 14.0).min(1.0));
                        }

                        let vy = self.vertical_velocity.entry(*uuid).or_insert(0.0);
                        let ground_y = ground_height(t.position.x, t.position.z) + 0.85;
                        let grounded = t.position.y <= ground_y + 0.08;
                        if grounded && *vy <= 0.0 {
                            // The rig supplies the bounce. Keep the collider and camera on the floor.
                            t.position.y = ground_y;
                            *vy = 0.0;
                            if jump_pressed {
                                *vy = jump_force;
                                self.events_emitted.push("sfx:jump".into());
                            }
                        } else {
                            *vy -= 28.0 * dt;
                            t.position.y = (t.position.y + *vy * dt).max(ground_y);
                        }
                        let in_air = *vy > 0.0 || t.position.y > ground_y + 0.02;
                        let speed = (next_pos - cur_pos).length() / dt.max(0.0001);
                        locomotion = Some((speed, in_air));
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
                    if self.enemy_stun_timers.contains_key(uuid) {
                        if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                            t.rotation = Quat::from_rotation_z((self.elapsed * 22.0).sin() * 0.22);
                        }
                        continue;
                    }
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
                    if self.enemy_stun_timers.contains_key(uuid) {
                        self.active_boss_hud = Some((boss_name, cur_hp.max(0.0), max_hp, BossPhase::Patrol));
                        if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(entity) {
                            t.rotation = Quat::from_rotation_z((self.elapsed * 18.0).sin() * 0.16);
                        }
                        continue;
                    }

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
                                if self.parry_window_timer > 0.0 {
                                    self.player_invuln_timer = 0.75;
                                    self.parry_window_timer = 0.0;
                                    self.enemy_stun_timers.insert(*uuid, 2.2);
                                    self.add_camera_shake(0.45);
                                    self.events_emitted.push("sfx:parry".into());
                                    if let Some(pp) = player_pos {
                                        self.spawn_popup(pp, "PARRY NOVA!", [250, 204, 21]);
                                    }
                                } else {
                                    let nova_dmg = if self.player_blocking { 7.0 } else { 22.0 };
                                    self.player_hp = (self.player_hp - nova_dmg).max(0.0);
                                    self.player_invuln_timer = 0.9;
                                    self.events_emitted.push(if self.player_blocking { "sfx:parry" } else { "sfx:player_hurt" }.into());
                                    if let Some(pp) = player_pos {
                                        let label = if self.player_blocking {
                                            format!("BLOQ -{nova_dmg:.0}")
                                        } else {
                                            "-22 NOVA!".into()
                                        };
                                        let col = if self.player_blocking { [56, 189, 248] } else { [248, 113, 113] };
                                        self.spawn_popup(pp, label, col);
                                    }
                                    if self.player_hp <= 0.0 {
                                        self.game_status = GamePlayStatus::Defeated;
                                        self.events_emitted.push("game:defeated".into());
                                    }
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

            // Target Lock-On toggle (`Tab` / Right Stick) & auto-validation
            if input.is_action_just_pressed("lock_on") {
                if self.locked_target_uuid.is_some() {
                    self.locked_target_uuid = None;
                } else {
                    let mut best: Option<(Uuid, f32)> = None;
                    for (_e, (stable, t, tag)) in
                        world.ecs.query::<(&StableId, &Transform3D, &Tag)>().iter()
                    {
                        if tag.0 == "Enemy" {
                            let d = (t.position - p_pos).length();
                            if d <= 22.0 && best.map(|(_, bd)| d < bd).unwrap_or(true) {
                                best = Some((stable.0, d));
                            }
                        }
                    }
                    self.locked_target_uuid = best.map(|(id, _)| id);
                }
            }
            if let Some(lid) = self.locked_target_uuid {
                let valid = world
                    .entity_by_uuid(lid)
                    .and_then(|e| world.ecs.get::<&Transform3D>(e).ok().map(|t| t.position))
                    .map(|tp| (tp - p_pos).length() <= 28.0)
                    .unwrap_or(false);
                if !valid {
                    self.locked_target_uuid = None;
                } else if self.player_blocking || attack_pressed {
                    if let Some((tp, _)) = self.locked_target_world_pos(world) {
                        let to_t = Vec3::new(tp.x - p_pos.x, 0.0, tp.z - p_pos.z);
                        if to_t.length_squared() > 0.01 {
                            let yaw = to_t.x.atan2(to_t.z);
                            if let Some(pid) = player_uuid {
                                if let Some(pe) = world.entity_by_uuid(pid) {
                                    if let Ok(mut pt) = world.ecs.get::<&mut Transform3D>(pe) {
                                        pt.rotation = Quat::from_rotation_y(yaw);
                                        if player_is_shooter { player_forward = pt.rotation * Vec3::Z; }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if locomotion.is_some() && !player_is_shooter {
                self.cast(world,input,p_pos,player_forward,&mut defeated_enemies);
            }

            // Player Attack: Melee 3-Hit Combo (Adventure/2D) or Ranged Plasma Shot (FPS Arena)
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
                    // 3-Hit Melee Combo progression: 1.0x -> 1.25x -> 1.75x Finisher!
                    self.melee_combo_step = if self.melee_combo_window > 0.0 {
                        (self.melee_combo_step % 3) + 1
                    } else {
                        1
                    };
                    self.melee_combo_window = 1.15;
                    let (combo_mult, cd, kb_force) = match self.melee_combo_step {
                        1 => (1.00_f32, 0.30_f32, 1.25_f32),
                        2 => (1.25_f32, 0.30_f32, 1.45_f32),
                        _ => (1.75_f32, 0.44_f32, 2.25_f32),
                    };
                    self.player_attack_cooldown = cd;
                    if locomotion.is_some() {
                        let origin=p_pos+Vec3::Y*0.08;
                        skills::emit(world,luro_core::FxKind::Slash,origin,Some(origin+player_forward),cd,1.42,
                            if self.melee_combo_step==2 {[0.22,0.76,1.]}else{[1.,0.42,0.09]});
                    }
                    self.events_emitted.push("sfx:slash".into());
                    let mut hits: Vec<(Uuid, Vec3, Vec3)> = Vec::new();
                    for (_e, (stable, t, tag)) in
                        world.ecs.query::<(&StableId, &Transform3D, &Tag)>().iter()
                    {
                        if tag.0 == "Enemy" {
                            let delta = t.position - p_pos;
                            let flat_dist = Vec3::new(delta.x, delta.y * 0.4, delta.z).length();
                            if flat_dist <= 3.45 {
                                let kb = Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero();
                                hits.push((stable.0, kb, t.position));
                            }
                        }
                    }
                    for (enemy_id, kb, e_pos) in hits {
                        if locomotion.is_some(){
                            skills::emit(world,luro_core::FxKind::Impact,e_pos,None,0.38,0.82,[1.,0.58,0.12]);
                        }
                        let dmg = (self.player_melee_damage * combo_mult).round();
                        let hp = self.enemy_hp.entry(enemy_id).or_insert(60.0);
                        *hp -= dmg;
                        if *hp <= 0.0 {
                            defeated_enemies.push(enemy_id);
                            self.score += 50;
                            self.enemies_defeated += 1;
                            self.add_camera_shake(0.42);
                            self.spawn_popup(e_pos, "KO +50!", [250, 204, 21]);
                            self.events_emitted.push("sfx:enemy_defeated".into());
                        } else {
                            let is_finisher = self.melee_combo_step == 3;
                            self.add_camera_shake(if is_finisher { 0.42 } else { 0.24 });
                            let popup_txt = if is_finisher {
                                format!("COMBO x3! -{dmg:.0}")
                            } else if self.melee_combo_step == 2 {
                                format!("x2 -{dmg:.0}")
                            } else {
                                format!("-{dmg:.0}")
                            };
                            let popup_col = if is_finisher { [250, 204, 21] } else { [251, 146, 60] };
                            self.spawn_popup(e_pos, popup_txt, popup_col);
                            self.trigger_hit_flash(world, enemy_id);
                            self.events_emitted.push("sfx:enemy_hit".into());
                            if let Some(ent) = world.entity_by_uuid(enemy_id) {
                                if let Ok(mut t) = world.ecs.get::<&mut Transform3D>(ent) {
                                    t.position += kb * kb_force;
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
                        self.add_camera_shake(0.26);
                        self.events_emitted.push("sfx:crate_break".into());
                        // Spawn brief spark debris burst
                        let mut burst = EntityBlueprint::new("CrateDebris");
                        burst.transform = Transform3D::from_xyz(c_pos.x, c_pos.y + 0.3, c_pos.z);
                        burst.particle_emitter = Some(ParticleEmitterComponent::sparks());
                        let bid = burst.uuid;
                        world.spawn_blueprint(&burst);
                        self.transient_vfx.push((bid, 0.0, 0.45));

                        // Spawn 5 physical ballistic wood splinter fragments!
                        for fi in 0..5usize {
                            let angle = (fi as f32 / 5.0) * std::f32::consts::TAU + self.elapsed * 1.7;
                            let spd = 2.6 + (fi % 3) as f32 * 0.9;
                            let mut shard = EntityBlueprint::new(format!("WoodSplinter_{fi}"));
                            shard.transform = Transform3D::from_xyz(
                                c_pos.x + angle.cos() * 0.25,
                                c_pos.y + 0.42,
                                c_pos.z + angle.sin() * 0.25,
                            );
                            let base_scale = Vec3::new(0.28, 0.12, 0.18);
                            shard.transform.scale = base_scale;
                            shard.mesh = Some(MeshComponent {
                                mesh_uri: "builtin://cube".into(),
                                material_uri: Some("tex://wood".into()),
                                base_color: [0.72, 0.50, 0.28, 1.0],
                                metallic: 0.05,
                                roughness: 0.78,
                                cast_shadows: false,
                            });
                            let sid = shard.uuid;
                            world.spawn_blueprint(&shard);
                            self.debris_fragments.push(DebrisFragment {
                                entity_uuid: sid,
                                velocity: Vec3::new(angle.cos() * spd, 4.4 + (fi % 2) as f32 * 1.4, angle.sin() * spd),
                                angular_vel: Vec3::new(6.0 + fi as f32, 8.5, -5.0),
                                lifetime: 1.35,
                                max_lifetime: 1.35,
                                base_scale,
                            });
                        }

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

            // Enemy contact damage against Player (with Perfect Parry Stun, Shield Block 70%, or i-frames + knockback)
            if self.player_invuln_timer <= 0.0 {
                let mut hit_info: Option<(Uuid, Vec3, Vec3)> = None;
                for (_e, (stable, t, tag)) in
                    world.ecs.query::<(&StableId, &Transform3D, &Tag)>().iter()
                {
                    if tag.0 == "Enemy"
                        && !defeated_enemies.contains(&stable.0)
                        && !self.enemy_stun_timers.contains_key(&stable.0)
                    {
                        let delta = p_pos - t.position;
                        let dist = Vec3::new(delta.x, delta.y * 0.5, delta.z).length();
                        if dist < 1.18 {
                            hit_info = Some((
                                stable.0,
                                Vec3::new(delta.x, 0.0, delta.z).normalize_or_zero(),
                                t.position,
                            ));
                            break;
                        }
                    }
                }
                if let Some((attacker_id, dir, attacker_pos)) = hit_info {
                    if self.parry_window_timer > 0.0 {
                        // PERFECT PARRY: 0 damage, golden flash, enemy stunned 2.2s & knocked back!
                        self.player_invuln_timer = 0.65;
                        self.parry_window_timer = 0.0;
                        self.enemy_stun_timers.insert(attacker_id, 2.2);
                        self.add_camera_shake(0.42);
                        self.trigger_hit_flash(world, attacker_id);
                        self.spawn_popup(p_pos, "PARRY PERFECTO!", [250, 204, 21]);
                        self.spawn_popup(attacker_pos, "ATURDIDO!", [250, 204, 21]);
                        self.events_emitted.push("sfx:parry".into());
                        if let Some(ae) = world.entity_by_uuid(attacker_id) {
                            if let Ok(mut at) = world.ecs.get::<&mut Transform3D>(ae) {
                                at.position -= dir * 1.65;
                            }
                        }
                    } else if self.player_blocking {
                        // SHIELD BLOCK: 70% damage mitigation
                        let reduced = 4.5_f32;
                        self.player_hp = (self.player_hp - reduced).max(0.0);
                        self.player_invuln_timer = 0.65;
                        self.add_camera_shake(0.22);
                        self.spawn_popup(p_pos, "BLOQUEADO -5", [56, 189, 248]);
                        self.events_emitted.push("sfx:parry".into());
                        if let Some(pid) = player_uuid {
                            if let Some(pe) = world.entity_by_uuid(pid) {
                                if let Ok(mut pt) = world.ecs.get::<&mut Transform3D>(pe) {
                                    pt.position += dir * 0.45;
                                }
                            }
                        }
                        if self.player_hp <= 0.0 {
                            self.game_status = GamePlayStatus::Defeated;
                            self.events_emitted.push("game:defeated".into());
                        }
                    } else {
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
            self.enemy_stun_timers.remove(&id);
            if self.locked_target_uuid == Some(id) {
                self.locked_target_uuid = None;
            }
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

        if let Some((speed, in_air)) = locomotion {
            use luro_core::Action;
            let motion = &mut world.player_motion;
            let action = if self.player_hp <= 0.0 {
                Action::Death
            } else if self.player_dodge_timer > 0.0 {
                Action::Dodge
            } else if self.player_hp < hp_before || (motion.action == Action::Hit && motion.seconds < 0.24) {
                Action::Hit
            } else if self.player_attack_cooldown > 0.0 {
                match self.melee_combo_step {
                    2 => Action::Backslash,
                    3 => Action::Finisher,
                    _ => Action::Slash,
                }
            } else if in_air {
                Action::Jump
            } else if motion.airborne || (motion.action == Action::Land && motion.seconds < 0.17) {
                Action::Land
            } else if self.player_blocking {
                Action::Guard
            } else if speed < 0.08 {
                Action::Idle
            } else if sprinting || speed > 4.0 {
                Action::Run
            } else {
                Action::Walk
            };
            let rate = match action {
                Action::Walk => (speed / 1.65).clamp(0.55, 1.6),
                Action::Run => (speed / 4.6).clamp(0.78, 1.55),
                _ => 1.0,
            };
            motion.airborne = in_air;
            motion.advance(action, dt, rate);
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

    /// Returns the world position and display name of the currently locked-on Enemy/Boss, if any.
    pub fn locked_target_world_pos(&self, world: &LuroWorld) -> Option<(Vec3, String)> {
        let lid = self.locked_target_uuid?;
        let ent = world.entity_by_uuid(lid)?;
        let pos = world.ecs.get::<&Transform3D>(ent).ok()?.position;
        let name = world
            .ecs
            .get::<&Name>(ent)
            .ok()
            .map(|n| n.0.clone())
            .unwrap_or_else(|| "Target".into());
        Some((pos, name))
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

#[cfg(test)]
mod tests;
