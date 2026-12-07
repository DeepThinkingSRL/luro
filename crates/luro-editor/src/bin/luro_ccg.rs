//! Luro Engine Interactive 1v1 CCG Tabletop Client (`luro-ccg`).
//!
//! 100% generic, data-driven interactive card game runner powered by:
//! - `luro-rules` (deterministic 6-phase engine, 26 atomic ops, tactical reactions, 6-tier `RuleBot`, replays)
//! - `luro-ui` (Dark Fantasy Obsidian theme, rich text keyword tooltips, accessibility, turn clock, i18n)
//! - `luro-stdlib::tabletop` (hand fan arcs, 7-slot board layout, Quadratic Bézier targeting arrow, easing)
//! - `luro-audio` (procedural combat SFX + `AdaptiveAudioDirector` intensity stems + ambient soundtrack)
//!
//! Usage:
//!   cargo run --bin luro-ccg
//!   cargo run --bin luro-ccg -- examples/eternum_vertical_slice

use eframe::egui;
use glam::Vec3;
use luro_audio::{
    AdaptiveAudioDirector, AmbientMusicMood, AudioBus, AudioEngine, ProceduralSfxPreset,
};
use luro_rules::{
    BotDifficulty, CardCatalog, CardDefinition, CardInstance, CardType, DeckList,
    DeterministicRng, EntityInstanceId, Keyword, MatchOutcome, MatchStatus, PlayerId, PlayerView,
    Rarity, RuleBot, RuleCommand, RuleCommandEnvelope, RuleEngine, RuleEvent, RuleEventKind,
    RuleOp, RulesetConfig, TargetFilter, TargetRef, TriggerKind,
};
use luro_stdlib::tabletop::{AnimationSpeedMode, Easing, QuadraticBezier, Tabletop25DLayout};
use luro_ui::{
    render_rich_text, render_turn_clock, rgba8_to_egui, AccessibilitySettings, GameUiTheme,
    I18nCatalog, TurnClockState,
};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const HUMAN_PLAYER: PlayerId = 0;
const BOT_PLAYER: PlayerId = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    Setup,
    Match,
}

#[derive(Debug, Clone)]
enum TargetingMode {
    PlayCard {
        instance_id: EntityInstanceId,
        def_id: String,
        filter: TargetFilter,
        source_pos: egui::Pos2,
    },
    Attack {
        attacker: TargetRef,
        creatures_only: bool,
        source_pos: egui::Pos2,
    },
    ReorganizeHand,
}

#[derive(Debug, Clone)]
struct FloatingPopup {
    text: String,
    color: egui::Color32,
    anchor: egui::Pos2,
    elapsed: f32,
    duration: f32,
}

struct LuroCcgApp {
    project_dir: PathBuf,
    ruleset: RulesetConfig,
    catalog: CardCatalog,
    decks: Vec<DeckList>,
    i18n: I18nCatalog,
    theme: GameUiTheme,
    accessibility: AccessibilitySettings,

    // Setup selections
    screen: AppScreen,
    selected_player_deck: usize,
    selected_bot_deck: usize,
    bot_difficulty: BotDifficulty,
    anim_speed: AnimationSpeedMode,
    sound_enabled: bool,
    music_started: bool,

    // Active match state
    engine: Option<RuleEngine>,
    bot: RuleBot,
    bot_rng: DeterministicRng,
    bot_think_timer: f32,
    cmd_counter: u64,
    mulligan_marks: BTreeSet<EntityInstanceId>,
    targeting: Option<TargetingMode>,
    hovered_card: Option<CardDefinition>,
    hovered_instance_stats: Option<(i32, i32, i32)>,
    turn_clock: TurnClockState,
    combat_log: VecDeque<String>,
    popups: Vec<FloatingPopup>,
    entity_rects: HashMap<EntityInstanceId, egui::Rect>,
    sovereign_rects: [Option<egui::Rect>; 2],
    screen_shake: f32,
    banner_msg: Option<(String, egui::Color32, f32)>,
    last_replay_saved: Option<String>,

    // Audio & frame timing
    audio: AudioEngine,
    audio_director: AdaptiveAudioDirector,
    last_frame: Instant,
}

impl LuroCcgApp {
    fn new(cc: &eframe::CreationContext<'_>, project_dir: PathBuf) -> Self {
        install_clean_os_fonts(&cc.egui_ctx);

        let ruleset: RulesetConfig = fs::read_to_string(project_dir.join("rules/ruleset.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let catalog = fs::read_to_string(project_dir.join("rules/catalog.json"))
            .ok()
            .and_then(|s| CardCatalog::from_json(&s).ok())
            .unwrap_or_else(|| CardCatalog::new(1));

        let decks = load_project_decks(&project_dir);

        let i18n = fs::read_to_string(project_dir.join("ui/i18n.json"))
            .ok()
            .and_then(|s| I18nCatalog::from_json(&s).ok())
            .unwrap_or_else(I18nCatalog::with_default_ccg_keywords);

        let mut audio = AudioEngine::new_with_hardware();
        audio.set_bus_volume(AudioBus::Music, 0.35);
        audio.set_bus_volume(AudioBus::Sfx, 0.72);

        let selected_bot_deck = if decks.len() > 1 { 1 } else { 0 };
        let seed = current_seed();

        Self {
            project_dir,
            ruleset,
            catalog,
            decks,
            i18n,
            theme: GameUiTheme::dark_fantasy_obsidian(),
            accessibility: AccessibilitySettings::default(),
            screen: AppScreen::Setup,
            selected_player_deck: 0,
            selected_bot_deck,
            bot_difficulty: BotDifficulty::Normal,
            anim_speed: AnimationSpeedMode::Full,
            sound_enabled: true,
            music_started: false,
            engine: None,
            bot: RuleBot::new(BotDifficulty::Normal),
            bot_rng: DeterministicRng::from_seed(seed ^ 0xBEEF_1337),
            bot_think_timer: 0.0,
            cmd_counter: 0,
            mulligan_marks: BTreeSet::new(),
            targeting: None,
            hovered_card: None,
            hovered_instance_stats: None,
            turn_clock: TurnClockState {
                remaining_seconds: 60.0,
                total_seconds: 60.0,
                is_reaction_window: false,
                is_own_turn: true,
            },
            combat_log: VecDeque::new(),
            popups: Vec::new(),
            entity_rects: HashMap::new(),
            sovereign_rects: [None, None],
            screen_shake: 0.0,
            banner_msg: None,
            last_replay_saved: None,
            audio,
            audio_director: AdaptiveAudioDirector::default(),
            last_frame: Instant::now(),
        }
    }

    fn start_new_match(&mut self) {
        if self.decks.is_empty() {
            return;
        }
        let p_deck = self.decks[self.selected_player_deck.min(self.decks.len() - 1)].clone();
        let b_deck = self.decks[self.selected_bot_deck.min(self.decks.len() - 1)].clone();
        let seed = current_seed();

        match RuleEngine::new_match(
            format!("eternum_duel_{seed}"),
            self.ruleset.clone(),
            self.catalog.clone(),
            seed,
            p_deck.sovereign_id.clone(),
            p_deck.cards.clone(),
            b_deck.sovereign_id.clone(),
            b_deck.cards.clone(),
        ) {
            Ok(eng) => {
                self.engine = Some(eng);
                self.bot = RuleBot::new(self.bot_difficulty);
                self.bot_rng = DeterministicRng::from_seed(seed ^ 0xA5A5_5555);
                self.bot_think_timer = 0.45;
                self.cmd_counter = 0;
                self.mulligan_marks.clear();
                self.targeting = None;
                self.combat_log.clear();
                self.popups.clear();
                self.last_replay_saved = None;
                self.turn_clock = TurnClockState {
                    remaining_seconds: self.ruleset.turn_clock_seconds as f32,
                    total_seconds: self.ruleset.turn_clock_seconds as f32,
                    is_reaction_window: false,
                    is_own_turn: true,
                };
                self.push_log(format!(
                    "Duelo iniciado: {} vs {} (Bot {:?})",
                    p_deck.name, b_deck.name, self.bot_difficulty
                ));
                self.show_banner(
                    "FASE DE MULLIGAN — Elige cartas a reemplazar",
                    egui::Color32::from_rgb(245, 200, 82),
                    2.4,
                );
                self.play_sfx(ProceduralSfxPreset::UiClick);
                if self.sound_enabled && !self.music_started {
                    self.audio.start_ambient_music(AmbientMusicMood::Dungeon);
                    self.music_started = true;
                }
                self.screen = AppScreen::Match;
            }
            Err(e) => {
                self.show_banner(
                    &format!("Error al iniciar duelo: {e}"),
                    egui::Color32::from_rgb(248, 113, 113),
                    3.0,
                );
            }
        }
    }

    fn play_sfx(&mut self, preset: ProceduralSfxPreset) {
        if self.sound_enabled {
            self.audio.play_procedural(preset, 0.72);
        }
    }

    fn push_log(&mut self, line: impl Into<String>) {
        self.combat_log.push_front(line.into());
        while self.combat_log.len() > 60 {
            self.combat_log.pop_back();
        }
    }

    fn show_banner(&mut self, msg: &str, color: egui::Color32, secs: f32) {
        self.banner_msg = Some((msg.to_string(), color, secs));
    }

    fn spawn_popup_at_target(&mut self, target: TargetRef, text: String, color: egui::Color32) {
        let pos = match target {
            TargetRef::Sovereign(pid) => self
                .sovereign_rects
                .get(pid as usize)
                .and_then(|r| *r)
                .map(|r| r.center())
                .unwrap_or(egui::pos2(680.0, if pid == 0 { 620.0 } else { 110.0 })),
            TargetRef::Entity(eid) => self
                .entity_rects
                .get(&eid)
                .map(|r| r.center())
                .unwrap_or(egui::pos2(680.0, 360.0)),
        };
        let dur = match self.anim_speed {
            AnimationSpeedMode::Full => 1.35,
            AnimationSpeedMode::Fast => 0.85,
            AnimationSpeedMode::ReducedMotion | AnimationSpeedMode::Competitive => 0.65,
        };
        self.popups.push(FloatingPopup {
            text,
            color,
            anchor: pos,
            elapsed: 0.0,
            duration: dur,
        });
    }

    fn submit_command(&mut self, actor: PlayerId, command: RuleCommand) -> bool {
        let (match_id, state_version) = {
            let Some(eng) = &self.engine else {
                return false;
            };
            (eng.state.match_id.clone(), eng.state.state_version)
        };
        self.cmd_counter += 1;
        let env = RuleCommandEnvelope {
            command_id: format!("live_{}", self.cmd_counter),
            match_id,
            expected_state_version: Some(state_version),
            actor,
            command,
        };

        let result = self.engine.as_mut().unwrap().apply_command(env);
        match result {
            Ok(events) => {
                self.targeting = None;
                self.process_rule_events(&events);
                true
            }
            Err(err) => {
                if actor == HUMAN_PLAYER {
                    self.show_banner(
                        &format!("Acción ilegal: {err}"),
                        egui::Color32::from_rgb(248, 113, 113),
                        2.0,
                    );
                    self.play_sfx(ProceduralSfxPreset::UiClick);
                }
                false
            }
        }
    }

    fn process_rule_events(&mut self, events: &[RuleEvent]) {
        for ev in events {
            match &ev.kind {
                RuleEventKind::TurnStarted {
                    turn_number,
                    player,
                    current_energy,
                    ..
                } => {
                    let who = if *player == HUMAN_PLAYER {
                        "TU TURNO"
                    } else {
                        "TURNO RIVAL"
                    };
                    let col = if *player == HUMAN_PLAYER {
                        egui::Color32::from_rgb(245, 200, 82)
                    } else {
                        egui::Color32::from_rgb(248, 113, 113)
                    };
                    self.turn_clock = TurnClockState {
                        remaining_seconds: self.ruleset.turn_clock_seconds as f32,
                        total_seconds: self.ruleset.turn_clock_seconds as f32,
                        is_reaction_window: false,
                        is_own_turn: *player == HUMAN_PLAYER,
                    };
                    self.show_banner(
                        &format!("{who} — Turno {turn_number} ({current_energy} Energía)"),
                        col,
                        1.5,
                    );
                    self.push_log(format!("Turno {turn_number}: {who} ({current_energy} energía)"));
                    self.play_sfx(ProceduralSfxPreset::CoinPickup);
                }
                RuleEventKind::CardPlayed {
                    player,
                    def_id,
                    energy_spent,
                    ..
                } => {
                    let who = if *player == HUMAN_PLAYER { "Tú" } else { "Rival" };
                    let name = pretty_card_name(def_id);
                    self.push_log(format!("{who} jugó {name} ({energy_spent} energía)"));
                    self.play_sfx(ProceduralSfxPreset::Jump);
                }
                RuleEventKind::CreatureSummoned {
                    player,
                    instance_id,
                    def_id,
                    ..
                } => {
                    let name = pretty_card_name(def_id);
                    let col = if *player == HUMAN_PLAYER {
                        egui::Color32::from_rgb(250, 204, 21)
                    } else {
                        egui::Color32::from_rgb(248, 113, 113)
                    };
                    self.spawn_popup_at_target(TargetRef::Entity(*instance_id), name, col);
                }
                RuleEventKind::AttackDeclared { .. } => {
                    self.play_sfx(ProceduralSfxPreset::SwordSlash);
                }
                RuleEventKind::ReactionWindowOpened { responder, trigger } => {
                    if *responder == HUMAN_PLAYER {
                        self.turn_clock = TurnClockState {
                            remaining_seconds: self.ruleset.reaction_clock_seconds as f32,
                            total_seconds: self.ruleset.reaction_clock_seconds as f32,
                            is_reaction_window: true,
                            is_own_turn: true,
                        };
                        self.show_banner(
                            &format!("¡VENTANA DE REACCIÓN! ({trigger:?})"),
                            egui::Color32::from_rgb(56, 189, 248),
                            2.2,
                        );
                        self.play_sfx(ProceduralSfxPreset::ShieldParry);
                    }
                }
                RuleEventKind::ReactionPlayed {
                    responder, def_id, ..
                } => {
                    let who = if *responder == HUMAN_PLAYER {
                        "Tú"
                    } else {
                        "Rival"
                    };
                    let name = pretty_card_name(def_id);
                    self.push_log(format!("¡REACCIÓN! {who} activó {name}"));
                    self.show_banner(
                        &format!("¡REACCIÓN: {name}!"),
                        egui::Color32::from_rgb(168, 85, 247),
                        1.6,
                    );
                    self.play_sfx(ProceduralSfxPreset::ShieldParry);
                }
                RuleEventKind::DamagePrevented { target, amount, .. } => {
                    self.spawn_popup_at_target(
                        *target,
                        format!("ESCUDO -{amount}"),
                        egui::Color32::from_rgb(56, 189, 248),
                    );
                    self.play_sfx(ProceduralSfxPreset::ShieldParry);
                }
                RuleEventKind::DamageDealt {
                    target,
                    effective_amount,
                    ..
                } => {
                    if *effective_amount > 0 {
                        self.spawn_popup_at_target(
                            *target,
                            format!("-{effective_amount}"),
                            egui::Color32::from_rgb(248, 113, 113),
                        );
                        if !self.accessibility.reduced_motion
                            && self.anim_speed != AnimationSpeedMode::ReducedMotion
                        {
                            self.screen_shake =
                                (self.screen_shake + (*effective_amount as f32 * 1.4)).min(10.0);
                        }
                        if matches!(target, TargetRef::Sovereign(HUMAN_PLAYER)) {
                            self.play_sfx(ProceduralSfxPreset::PlayerHurt);
                        } else {
                            self.play_sfx(ProceduralSfxPreset::EnemyHit);
                        }
                    }
                }
                RuleEventKind::Healed { target, amount } => {
                    if *amount > 0 {
                        self.spawn_popup_at_target(
                            *target,
                            format!("+{amount} HP"),
                            egui::Color32::from_rgb(52, 211, 153),
                        );
                    }
                }
                RuleEventKind::DeathPrevented {
                    entity_id,
                    remaining_health,
                } => {
                    self.spawn_popup_at_target(
                        TargetRef::Entity(*entity_id),
                        format!("INMORTAL ({remaining_health} HP)"),
                        egui::Color32::from_rgb(250, 204, 21),
                    );
                    self.push_log("¡Muerte evitada! La unidad sobrevive.");
                }
                RuleEventKind::CreatureDied {
                    owner,
                    entity_id,
                    def_id,
                } => {
                    let who = if *owner == HUMAN_PLAYER {
                        "Aliado"
                    } else {
                        "Enemigo"
                    };
                    self.push_log(format!("{who} derrotado: {}", pretty_card_name(def_id)));
                    self.spawn_popup_at_target(
                        TargetRef::Entity(*entity_id),
                        "KO".into(),
                        egui::Color32::from_rgb(220, 38, 38),
                    );
                    self.play_sfx(ProceduralSfxPreset::CrateBreak);
                }
                RuleEventKind::SovereignPowerUsed {
                    player,
                    sovereign_id,
                } => {
                    let who = if *player == HUMAN_PLAYER { "Tú" } else { "Rival" };
                    self.push_log(format!("{who} activó Poder de Soberano ({sovereign_id})"));
                    self.play_sfx(ProceduralSfxPreset::LaserHit);
                }
                RuleEventKind::MatchEnded { outcome } => {
                    self.push_log(format!("Fin del duelo: {outcome:?}"));
                    self.play_sfx(ProceduralSfxPreset::VictoryFanfare);
                }
                _ => {}
            }
        }
    }

    fn tick_bot_and_timers(&mut self, dt: f32) {
        if self.screen_shake > 0.0 {
            self.screen_shake = (self.screen_shake - dt * 28.0).max(0.0);
        }
        if let Some((_, _, ref mut rem)) = self.banner_msg {
            *rem -= dt;
            if *rem <= 0.0 {
                self.banner_msg = None;
            }
        }
        for p in &mut self.popups {
            p.elapsed += dt;
        }
        self.popups.retain(|p| p.elapsed < p.duration);

        let Some(eng) = &self.engine else {
            return;
        };

        // Update Adaptive Audio intensity based on lowest Sovereign HP ratio & turn
        let min_hp_ratio = eng
            .state
            .players
            .iter()
            .map(|p| (p.health.max(0) as f32) / (p.max_health.max(1) as f32))
            .fold(1.0_f32, f32::min);
        self.audio_director
            .update_combat_state(min_hp_ratio, eng.state.turn_number, dt);

        if matches!(eng.state.status, MatchStatus::Finished(_)) {
            return;
        }

        // Advance visual turn clock (pause during Mulligan)
        if eng.state.status == MatchStatus::InProgress {
            self.turn_clock.remaining_seconds = (self.turn_clock.remaining_seconds - dt).max(0.0);
        }

        // Determine if Bot needs to act right now
        let bot_must_act = if eng.state.status == MatchStatus::Mulligan {
            eng.state.players[HUMAN_PLAYER as usize].mulligan_done
                && !eng.state.players[BOT_PLAYER as usize].mulligan_done
        } else if let Some(rw) = &eng.state.reaction_window {
            rw.responder == BOT_PLAYER
        } else {
            eng.state.active_player == BOT_PLAYER
        };

        if bot_must_act {
            let step_delay = match self.anim_speed {
                AnimationSpeedMode::Full => 0.58,
                AnimationSpeedMode::Fast => 0.28,
                AnimationSpeedMode::ReducedMotion | AnimationSpeedMode::Competitive => 0.16,
            };
            self.bot_think_timer -= dt;
            if self.bot_think_timer <= 0.0 {
                self.bot_think_timer = step_delay;
                let view = eng.state.project_for_player(BOT_PLAYER);
                let cmd = self.bot.choose_command(
                    &view,
                    &self.catalog,
                    &self.ruleset,
                    &mut self.bot_rng,
                );
                if !self.submit_command(BOT_PLAYER, cmd) {
                    // Clean fallback if bot selected an edge action
                    let fallback = {
                        let e = self.engine.as_ref().unwrap();
                        if e.state.reaction_window.is_some() {
                            RuleCommand::PassReaction
                        } else if e.state.status == MatchStatus::Mulligan {
                            RuleCommand::SubmitMulligan {
                                replace_instance_ids: vec![],
                            }
                        } else {
                            RuleCommand::EndTurn
                        }
                    };
                    let _ = self.submit_command(BOT_PLAYER, fallback);
                }
            }
        }
    }

    fn save_active_replay(&mut self) {
        let Some(eng) = &self.engine else {
            return;
        };
        let out_dir = self.project_dir.join("replays");
        let _ = fs::create_dir_all(&out_dir);
        let file = out_dir.join(format!("{}.json", eng.replay.match_id));
        match serde_json::to_string_pretty(&eng.replay) {
            Ok(text) => match fs::write(&file, text) {
                Ok(()) => {
                    let s = file.to_string_lossy().to_string();
                    self.last_replay_saved = Some(s.clone());
                    self.show_banner(
                        &format!("Replay guardado: {}", file.file_name().unwrap_or_default().to_string_lossy()),
                        egui::Color32::from_rgb(52, 211, 153),
                        2.5,
                    );
                }
                Err(e) => {
                    self.show_banner(&format!("Error al guardar replay: {e}"), egui::Color32::RED, 2.5);
                }
            },
            Err(e) => {
                self.show_banner(&format!("Error serializando replay: {e}"), egui::Color32::RED, 2.5);
            }
        }
    }
}

impl eframe::App for LuroCcgApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.001, 0.05);
        self.last_frame = now;

        self.tick_bot_and_timers(dt);

        // ESC or Right-Click cancels active targeting cleanly
        if self.targeting.is_some()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.secondary_clicked())
        {
            self.targeting = None;
        }

        let cb = self.accessibility.colorblind_mode;
        let bg = rgba8_to_egui(self.theme.bg_primary, cb);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(bg))
            .show(ctx, |ui| match self.screen {
                AppScreen::Setup => self.ui_setup_screen(ui),
                AppScreen::Match => self.ui_match_screen(ui, ctx),
            });

        ctx.request_repaint();
    }
}

impl LuroCcgApp {
    fn ui_setup_screen(&mut self, ui: &mut egui::Ui) {
        let cb = self.accessibility.colorblind_mode;
        let gold = rgba8_to_egui(self.theme.accent_primary, cb);
        let panel_bg = rgba8_to_egui(self.theme.bg_panel, cb);

        ui.vertical_centered(|ui| {
            ui.add_space(46.0);
            ui.label(
                egui::RichText::new("ETERNUM: THE WAR OF REALMS")
                    .size(34.0)
                    .strong()
                    .color(gold),
            );
            ui.label(
                egui::RichText::new(format!(
                    "Luro Engine CCG Player  |  {} cartas declarativas  |  {} Soberanos  |  {} mazos cargados",
                    self.catalog.cards.len(),
                    self.catalog.sovereigns.len(),
                    self.decks.len()
                ))
                .size(14.0)
                .color(egui::Color32::from_rgb(160, 180, 210)),
            );
            ui.add_space(28.0);

            egui::Frame::none()
                .fill(panel_bg)
                .rounding(14.0)
                .stroke(egui::Stroke::new(1.5_f32, gold))
                .inner_margin(egui::Margin::same(28.0))
                .show(ui, |ui| {
                    ui.set_width(580.0);
                    egui::Grid::new("setup_grid")
                        .num_columns(2)
                        .spacing([20.0, 14.0])
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new("Tu Mazo / Facción:").strong().size(15.0));
                            egui::ComboBox::from_id_salt("player_deck_combo")
                                .width(340.0)
                                .selected_text(
                                    self.decks
                                        .get(self.selected_player_deck)
                                        .map(|d| d.name.as_str())
                                        .unwrap_or("Sin mazos"),
                                )
                                .show_ui(ui, |ui| {
                                    for (idx, d) in self.decks.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.selected_player_deck,
                                            idx,
                                            format!("{} ({} cartas)", d.name, d.cards.len()),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new("Mazo del Bot Rival:").strong().size(15.0));
                            egui::ComboBox::from_id_salt("bot_deck_combo")
                                .width(340.0)
                                .selected_text(
                                    self.decks
                                        .get(self.selected_bot_deck)
                                        .map(|d| d.name.as_str())
                                        .unwrap_or("Sin mazos"),
                                )
                                .show_ui(ui, |ui| {
                                    for (idx, d) in self.decks.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.selected_bot_deck,
                                            idx,
                                            format!("{} ({} cartas)", d.name, d.cards.len()),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new("Dificultad del Bot IA:").strong().size(15.0));
                            egui::ComboBox::from_id_salt("bot_diff_setup")
                                .width(340.0)
                                .selected_text(format!("{:?}", self.bot_difficulty))
                                .show_ui(ui, |ui| {
                                    for diff in [
                                        BotDifficulty::Beginner,
                                        BotDifficulty::Easy,
                                        BotDifficulty::Normal,
                                        BotDifficulty::Hard,
                                        BotDifficulty::Expert,
                                        BotDifficulty::Legendary,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.bot_difficulty,
                                            diff,
                                            format!("{diff:?}"),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new("Velocidad Animaciones:").strong().size(15.0));
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.anim_speed,
                                    AnimationSpeedMode::Full,
                                    "Completa",
                                );
                                ui.selectable_value(
                                    &mut self.anim_speed,
                                    AnimationSpeedMode::Fast,
                                    "Rápida",
                                );
                                ui.selectable_value(
                                    &mut self.anim_speed,
                                    AnimationSpeedMode::ReducedMotion,
                                    "Mov. Reducido",
                                );
                            });
                            ui.end_row();

                            ui.label(egui::RichText::new("Audio y Música:").strong().size(15.0));
                            ui.checkbox(&mut self.sound_enabled, "SFX de combate + Música adaptativa");
                            ui.end_row();
                        });

                    ui.add_space(22.0);
                    ui.vertical_centered(|ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new("INICIAR DUELO 1v1")
                                .size(20.0)
                                .strong()
                                .color(egui::Color32::from_rgb(16, 18, 28)),
                        )
                        .fill(gold)
                        .min_size(egui::vec2(280.0, 48.0))
                        .rounding(10.0);
                        if ui.add(btn).clicked() {
                            self.start_new_match();
                        }
                    });
                });

            ui.add_space(18.0);
            ui.label(
                egui::RichText::new(
                    "Controles: Clic en carta de tu mano para jugar · Clic en criatura iluminada y luego en objetivo para atacar · Clic derecho o ESC cancela objetivo",
                )
                .size(13.0)
                .color(egui::Color32::from_rgb(148, 163, 184)),
            );
        });
    }

    fn ui_match_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(view) = self
            .engine
            .as_ref()
            .map(|e| e.state.project_for_player(HUMAN_PLAYER))
        else {
            self.screen = AppScreen::Setup;
            return;
        };

        self.hovered_card = None;
        self.hovered_instance_stats = None;

        // Right Side Panel: Card Inspector + Combat Log + Quick Controls
        egui::SidePanel::right("ccg_right_panel")
            .exact_width(285.0)
            .frame(
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(14, 17, 26))
                    .inner_margin(egui::Margin::same(12.0)),
            )
            .show_inside(ui, |ui| {
                self.ui_side_inspector_and_log(ui, &view);
            });

        // Main Tabletop Canvas
        let shake_offset = if self.screen_shake > 0.1 {
            let t = ctx.input(|i| i.time) as f32 * 55.0;
            egui::vec2(t.sin() * self.screen_shake, t.cos() * self.screen_shake * 0.6)
        } else {
            egui::Vec2::ZERO
        };

        let avail = ui.available_rect_before_wrap();
        let canvas_rect = avail.translate(shake_offset);
        self.paint_tabletop_background(ui, canvas_rect);

        // Top Bar: Enemy Sovereign + Enemy Hand Backs + Turn Clock
        let mut pending_cmd: Option<RuleCommand> = None;
        let mut new_targeting: Option<TargetingMode> = None;

        ui.vertical(|ui| {
            // 1. ENEMY SOVEREIGN & HAND AREA
            self.ui_enemy_zone(ui, &view, &mut pending_cmd);
            ui.add_space(6.0);

            // 2. DUAL 7-SLOT BATTLEFIELD
            let board_height = (ui.available_height() - 235.0).max(240.0);
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), board_height),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    self.ui_battlefield(ui, &view, &mut pending_cmd, &mut new_targeting);
                },
            );

            // 3. PLAYER SOVEREIGN CONTROLS + FANNED HAND
            self.ui_player_zone(ui, &view, &mut pending_cmd, &mut new_targeting);
        });

        if let Some(t) = new_targeting {
            self.targeting = Some(t);
        }
        if let Some(cmd) = pending_cmd {
            self.submit_command(HUMAN_PLAYER, cmd);
        }

        // 4. QUADRATIC BÉZIER TARGETING ARROW OVERLAY (`luro-stdlib::tabletop::QuadraticBezier`)
        if let Some(mode) = &self.targeting {
            let (src, hint) = match mode {
                TargetingMode::PlayCard {
                    def_id, source_pos, ..
                } => (
                    Some(*source_pos),
                    format!(
                        "Selecciona objetivo para {} (Clic derecho / ESC cancela)",
                        pretty_card_name(def_id)
                    ),
                ),
                TargetingMode::Attack { source_pos, .. } => (
                    Some(*source_pos),
                    "Selecciona objetivo enemigo para atacar (Clic derecho / ESC cancela)".into(),
                ),
                TargetingMode::ReorganizeHand => (
                    None,
                    "Haz clic en una carta de tu mano para devolverla al fondo del mazo y robar 1".into(),
                ),
            };
            let fg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("ccg_targeting_hint"),
            ));
            let pill = egui::Rect::from_center_size(
                egui::pos2(avail.center().x, avail.max.y - 22.0),
                egui::vec2(520.0, 26.0),
            );
            fg.rect_filled(pill, 6.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 230));
            fg.rect_stroke(pill, 6.0, egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(56, 189, 248)));
            fg.text(
                pill.center(),
                egui::Align2::CENTER_CENTER,
                hint,
                egui::FontId::proportional(12.5),
                egui::Color32::from_rgb(186, 230, 253),
            );
            if let (Some(src), Some(cursor)) = (src, ctx.pointer_hover_pos()) {
                let arrow_col = match mode {
                    TargetingMode::Attack { .. } => egui::Color32::from_rgb(248, 113, 113),
                    TargetingMode::PlayCard { .. } => egui::Color32::from_rgb(56, 189, 248),
                    TargetingMode::ReorganizeHand => egui::Color32::GOLD,
                };
                paint_bezier_targeting_arrow(ctx, src, cursor, arrow_col);
            }
        }

        // 5. FLOATING DAMAGE / HEAL / SHIELD POPUPS
        paint_floating_popups(ctx, &self.popups);

        // 6. CENTER BANNER NOTIFICATION
        if let Some((ref text, col, _)) = self.banner_msg {
            let fg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("ccg_banner"),
            ));
            let center = egui::pos2(avail.center().x, avail.min.y + 78.0);
            let box_r = egui::Rect::from_center_size(center, egui::vec2(480.0, 38.0));
            fg.rect_filled(
                box_r,
                10.0,
                egui::Color32::from_rgba_unmultiplied(12, 16, 28, 225),
            );
            fg.rect_stroke(box_r, 10.0, egui::Stroke::new(1.6_f32, col));
            fg.text(
                box_r.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(15.0),
                col,
            );
        }

        // 7. MULLIGAN MODAL OVERLAY
        if view.status == MatchStatus::Mulligan {
            let my_done = self
                .engine
                .as_ref()
                .map(|e| e.state.players[HUMAN_PLAYER as usize].mulligan_done)
                .unwrap_or(false);
            if !my_done {
                self.ui_mulligan_overlay(ctx, &view);
            }
        }

        // 8. VICTORY / DEFEAT OVERLAY
        if let MatchStatus::Finished(outcome) = &view.status {
            self.ui_match_finished_overlay(ctx, outcome);
        }
    }

    fn paint_tabletop_background(&self, ui: &egui::Ui, rect: egui::Rect) {
        let p = ui.painter_at(rect);
        // Deep Obsidian table surface
        p.rect_filled(rect, 0.0, egui::Color32::from_rgb(13, 15, 24));
        // Subtle Legion crimson tint (top half) & Celestial gold tint (bottom half)
        let top_half = egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.center().y));
        let bot_half = egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.center().y), rect.max);
        p.rect_filled(
            top_half,
            0.0,
            egui::Color32::from_rgba_unmultiplied(95, 16, 26, 26),
        );
        p.rect_filled(
            bot_half,
            0.0,
            egui::Color32::from_rgba_unmultiplied(110, 86, 24, 24),
        );
        // Glowing Arcane Rift Center Divider
        let mid_y = rect.center().y - 12.0;
        p.line_segment(
            [egui::pos2(rect.min.x + 28.0, mid_y), egui::pos2(rect.max.x - 28.0, mid_y)],
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 120)),
        );
        p.circle_filled(
            egui::pos2(rect.center().x, mid_y),
            7.0,
            egui::Color32::from_rgba_unmultiplied(56, 189, 248, 180),
        );
    }

    fn ui_enemy_zone(
        &mut self,
        ui: &mut egui::Ui,
        view: &PlayerView,
        pending_cmd: &mut Option<RuleCommand>,
    ) {
        let enemy = &view.players[BOT_PLAYER as usize];
        let is_legal_target = self.is_target_legal(view, TargetRef::Sovereign(BOT_PLAYER));

        ui.horizontal(|ui| {
            ui.add_space(12.0);
            // Enemy Sovereign Card/Plate (Clickable Target!)
            let plate_size = egui::vec2(330.0, 68.0);
            let (rect, resp) = ui.allocate_exact_size(plate_size, egui::Sense::click());
            self.sovereign_rects[BOT_PLAYER as usize] = Some(rect);
            let p = ui.painter_at(rect);

            let stroke_col = if is_legal_target {
                egui::Color32::from_rgb(248, 113, 113)
            } else {
                egui::Color32::from_rgb(130, 42, 54)
            };
            p.rect_filled(rect, 10.0, egui::Color32::from_rgb(30, 18, 26));
            p.rect_stroke(
                rect,
                10.0,
                egui::Stroke::new(if is_legal_target { 3.0_f32 } else { 1.5_f32 }, stroke_col),
            );
            p.text(
                rect.min + egui::vec2(14.0, 20.0),
                egui::Align2::LEFT_CENTER,
                format!("RIVAL: {}", pretty_sovereign_name(&enemy.sovereign_id)),
                egui::FontId::proportional(14.5),
                egui::Color32::from_rgb(248, 224, 224),
            );
            p.text(
                rect.min + egui::vec2(14.0, 46.0),
                egui::Align2::LEFT_CENTER,
                format!(
                    "Energía {}/{}  ·  Reserva {}  ·  Mazo {}  ·  Mano {}",
                    enemy.current_energy,
                    enemy.natural_energy,
                    enemy.reaction_reserve,
                    enemy.deck_count,
                    enemy.hand_count
                ),
                egui::FontId::proportional(12.0),
                egui::Color32::from_rgb(185, 195, 215),
            );
            // Enemy HP Orb
            let hp_c = egui::pos2(rect.max.x - 32.0, rect.center().y);
            p.circle_filled(hp_c, 22.0, egui::Color32::from_rgb(185, 28, 28));
            p.circle_stroke(hp_c, 22.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            p.text(
                hp_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", enemy.health),
                egui::FontId::proportional(18.0),
                egui::Color32::WHITE,
            );
            if enemy.armor > 0 {
                let arm_c = egui::pos2(rect.max.x - 68.0, rect.center().y);
                p.circle_filled(arm_c, 14.0, egui::Color32::from_rgb(100, 116, 139));
                p.text(
                    arm_c,
                    egui::Align2::CENTER_CENTER,
                    format!("{}", enemy.armor),
                    egui::FontId::proportional(12.0),
                    egui::Color32::WHITE,
                );
            }

            if resp.clicked() && is_legal_target {
                *pending_cmd = self.resolve_targeting_click(TargetRef::Sovereign(BOT_PLAYER));
            }

            ui.add_space(16.0);
            // Enemy card backs
            let backs = enemy.hand_count.min(10);
            for _ in 0..backs {
                let (r, _) = ui.allocate_exact_size(egui::vec2(30.0, 44.0), egui::Sense::hover());
                let bp = ui.painter_at(r);
                bp.rect_filled(r, 4.0, egui::Color32::from_rgb(55, 24, 38));
                bp.rect_stroke(
                    r,
                    4.0,
                    egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(180, 120, 60)),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                render_turn_clock(ui, &self.turn_clock, &self.theme, &self.accessibility);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!("Turno {}", view.turn_number))
                        .strong()
                        .color(egui::Color32::from_rgb(245, 200, 82)),
                );
            });
        });
    }

    fn ui_battlefield(
        &mut self,
        ui: &mut egui::Ui,
        view: &PlayerView,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let enemy_board = &view.players[BOT_PLAYER as usize].board;
        let my_board = &view.players[HUMAN_PLAYER as usize].board;

        // Tactical Reaction Window Banner (when Human can respond!)
        if let Some((trigger, ref legal_ids)) = view.reaction_prompt {
            ui.horizontal(|ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgb(24, 32, 62))
                    .rounding(8.0)
                    .stroke(egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)))
                    .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "¡REACCIÓN TÁCTICA ({trigger:?})! Haz clic en una carta púrpura de tu mano ({} disponibles)",
                                legal_ids.len()
                            ))
                            .strong()
                            .color(egui::Color32::from_rgb(125, 211, 252)),
                        );
                        if ui.button("PASAR REACCIÓN").clicked() {
                            *pending_cmd = Some(RuleCommand::PassReaction);
                        }
                    });
            });
            ui.add_space(4.0);
        }

        // ENEMY BOARD ROW (up to 7 slots, positioned using `Tabletop25DLayout::compute_board_slots`)
        let _enemy_slots = Tabletop25DLayout::compute_board_slots(enemy_board.len().max(1), 7, None, true);
        ui.horizontal_centered(|ui| {
            let card_w = 112.0;
            let gap = 10.0;
            let count = enemy_board.len();
            if count == 0 {
                ui.label(
                    egui::RichText::new("— Campo Rival Vacío (7 slots disponibles) —")
                        .color(egui::Color32::from_rgb(110, 95, 115)),
                );
            } else {
                let total_w = count as f32 * card_w + (count.saturating_sub(1) as f32) * gap;
                let pad = ((ui.available_width() - total_w) * 0.5).max(8.0);
                ui.add_space(pad);
                for inst in enemy_board {
                    let is_target = self.is_target_legal(view, TargetRef::Entity(inst.instance_id));
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(card_w, 146.0), egui::Sense::click());
                    self.entity_rects.insert(inst.instance_id, rect);
                    self.paint_board_creature(ui, rect, inst, false, false, is_target);
                    if resp.hovered() {
                        if let Ok(def) = self.catalog.get_card(&inst.def_id) {
                            self.hovered_card = Some(def.clone());
                            self.hovered_instance_stats =
                                Some((inst.attack, inst.health, inst.max_health));
                        }
                    }
                    if resp.clicked() && is_target {
                        *pending_cmd =
                            self.resolve_targeting_click(TargetRef::Entity(inst.instance_id));
                    }
                    ui.add_space(gap);
                }
            }
        });

        ui.add_space(18.0);

        // PLAYER BOARD ROW (up to 7 slots)
        let _my_slots = Tabletop25DLayout::compute_board_slots(my_board.len().max(1), 7, None, false);
        ui.horizontal_centered(|ui| {
            let card_w = 112.0;
            let gap = 10.0;
            let count = my_board.len();
            if count == 0 {
                ui.label(
                    egui::RichText::new("— Tu Campo de Batalla (juega criaturas desde tu mano) —")
                        .color(egui::Color32::from_rgb(135, 130, 115)),
                );
            } else {
                let total_w = count as f32 * card_w + (count.saturating_sub(1) as f32) * gap;
                let pad = ((ui.available_width() - total_w) * 0.5).max(8.0);
                ui.add_space(pad);
                for inst in my_board {
                    let can_atk = self.can_creature_attack(view, inst);
                    let is_target = self.is_target_legal(view, TargetRef::Entity(inst.instance_id));
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(card_w, 146.0), egui::Sense::click());
                    self.entity_rects.insert(inst.instance_id, rect);
                    self.paint_board_creature(ui, rect, inst, true, can_atk, is_target);

                    if resp.hovered() {
                        if let Ok(def) = self.catalog.get_card(&inst.def_id) {
                            self.hovered_card = Some(def.clone());
                            self.hovered_instance_stats =
                                Some((inst.attack, inst.health, inst.max_health));
                        }
                    }
                    if resp.clicked() {
                        if is_target {
                            *pending_cmd =
                                self.resolve_targeting_click(TargetRef::Entity(inst.instance_id));
                        } else if can_atk {
                            let creatures_only = inst.summoned_on_turn == view.turn_number
                                && inst.keywords.contains(&Keyword::Assault)
                                && !inst.keywords.contains(&Keyword::Charge);
                            *new_targeting = Some(TargetingMode::Attack {
                                attacker: TargetRef::Entity(inst.instance_id),
                                creatures_only,
                                source_pos: rect.center(),
                            });
                            self.play_sfx(ProceduralSfxPreset::UiClick);
                        }
                    }
                    ui.add_space(gap);
                }
            }
        });
    }

    fn ui_player_zone(
        &mut self,
        ui: &mut egui::Ui,
        view: &PlayerView,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let me = &view.players[HUMAN_PLAYER as usize];
        let my_turn = view.status == MatchStatus::InProgress
            && view.active_player == HUMAN_PLAYER
            && view.reaction_prompt.is_none();
        let is_self_target = self.is_target_legal(view, TargetRef::Sovereign(HUMAN_PLAYER));

        // Player Sovereign Controls Bar
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            // Own Sovereign Plate
            let plate_size = egui::vec2(320.0, 62.0);
            let (rect, resp) = ui.allocate_exact_size(plate_size, egui::Sense::click());
            self.sovereign_rects[HUMAN_PLAYER as usize] = Some(rect);
            let p = ui.painter_at(rect);

            let border = if is_self_target {
                egui::Color32::from_rgb(52, 211, 153)
            } else {
                egui::Color32::from_rgb(212, 168, 67)
            };
            p.rect_filled(rect, 10.0, egui::Color32::from_rgb(26, 26, 34));
            p.rect_stroke(
                rect,
                10.0,
                egui::Stroke::new(if is_self_target { 3.0_f32 } else { 1.6_f32 }, border),
            );
            p.text(
                rect.min + egui::vec2(14.0, 18.0),
                egui::Align2::LEFT_CENTER,
                format!("TÚ: {}", pretty_sovereign_name(&me.sovereign_id)),
                egui::FontId::proportional(14.0),
                egui::Color32::from_rgb(253, 230, 138),
            );
            let weapon_txt = me
                .weapon
                .as_ref()
                .map(|w| format!(" · Arma {}/{}", w.attack, w.durability))
                .unwrap_or_default();
            p.text(
                rect.min + egui::vec2(14.0, 42.0),
                egui::Align2::LEFT_CENTER,
                format!(
                    "Energía {}/{} · Reserva {} · Mazo {}{}",
                    me.current_energy,
                    me.natural_energy,
                    me.reaction_reserve,
                    me.deck_count,
                    weapon_txt
                ),
                egui::FontId::proportional(12.0),
                egui::Color32::from_rgb(203, 213, 225),
            );
            let hp_c = egui::pos2(rect.max.x - 30.0, rect.center().y);
            p.circle_filled(hp_c, 21.0, egui::Color32::from_rgb(22, 163, 74));
            p.circle_stroke(hp_c, 21.0, egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            p.text(
                hp_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", me.health),
                egui::FontId::proportional(17.0),
                egui::Color32::WHITE,
            );
            if me.armor > 0 {
                let arm_c = egui::pos2(rect.max.x - 65.0, rect.center().y);
                p.circle_filled(arm_c, 14.0, egui::Color32::from_rgb(148, 163, 184));
                p.text(
                    arm_c,
                    egui::Align2::CENTER_CENTER,
                    format!("{}", me.armor),
                    egui::FontId::proportional(12.0),
                    egui::Color32::BLACK,
                );
            }
            if resp.clicked() && is_self_target {
                *pending_cmd = self.resolve_targeting_click(TargetRef::Sovereign(HUMAN_PLAYER));
            } else if resp.clicked() && my_turn && me.weapon.is_some() {
                *new_targeting = Some(TargetingMode::Attack {
                    attacker: TargetRef::Sovereign(HUMAN_PLAYER),
                    creatures_only: false,
                    source_pos: rect.center(),
                });
            }

            ui.add_space(10.0);

            // Sovereign Special Power Button
            if let Some(sov) = self.catalog.get_sovereign(&me.sovereign_id).cloned() {
                let can_power = my_turn
                    && view.own_sovereign_power_available
                    && me.current_energy >= sov.power_cost;
                let power_label = format!(
                    "Poder ({}⚡): {}",
                    sov.power_cost,
                    describe_rule_op(&sov.power_op)
                );
                let btn = egui::Button::new(egui::RichText::new(power_label).size(12.5))
                    .fill(if can_power {
                        egui::Color32::from_rgb(161, 98, 7)
                    } else {
                        egui::Color32::from_rgb(38, 42, 54)
                    })
                    .min_size(egui::vec2(170.0, 38.0));
                if ui.add_enabled(can_power, btn).clicked() {
                    let auto_target = match sov.power_target {
                        TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(HUMAN_PLAYER)),
                        TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(BOT_PLAYER)),
                        _ => None,
                    };
                    *pending_cmd = Some(RuleCommand::UseSovereignPower {
                        target: auto_target,
                        choose_option: None,
                    });
                }
            }

            // Second-Player Initiative Token (+1 temp energy)
            if view.own_has_initiative_token && my_turn {
                if ui
                    .button(egui::RichText::new("+1⚡ Iniciativa").color(egui::Color32::GOLD))
                    .clicked()
                {
                    *pending_cmd = Some(RuleCommand::UseInitiativeToken);
                }
            }

            // Hand Reorganize (turns 2..=5, 1 energy, once per match)
            if view.own_can_reorganize && my_turn && me.current_energy >= self.ruleset.reorganize_energy_cost {
                let active = matches!(self.targeting, Some(TargetingMode::ReorganizeHand));
                if ui
                    .selectable_label(active, "Reorganizar (1⚡)")
                    .clicked()
                {
                    *new_targeting = Some(TargetingMode::ReorganizeHand);
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                let bank = me.current_energy.min(self.ruleset.max_reaction_reserve);
                let end_label = if my_turn {
                    format!("FIN DE TURNO\n(+{bank} Reserva)")
                } else if view.reaction_prompt.is_some() {
                    "ESPERANDO\nREACCIÓN".into()
                } else {
                    "TURNO RIVAL...".into()
                };
                let end_btn = egui::Button::new(
                    egui::RichText::new(end_label)
                        .strong()
                        .size(13.0)
                        .color(egui::Color32::WHITE),
                )
                .fill(if my_turn {
                    egui::Color32::from_rgb(180, 122, 24)
                } else {
                    egui::Color32::from_rgb(48, 52, 66)
                })
                .min_size(egui::vec2(138.0, 48.0))
                .rounding(8.0);
                if ui.add_enabled(my_turn, end_btn).clicked() {
                    *pending_cmd = Some(RuleCommand::EndTurn);
                }
            });
        });

        ui.add_space(6.0);

        // PLAYER FANNED HAND AREA (`Tabletop25DLayout::compute_hand_fan`)
        let hand = &view.own_hand;
        let _fan_poses = Tabletop25DLayout::compute_hand_fan(hand.len(), None, false, 8.5);
        ui.horizontal(|ui| {
            let card_w = 108.0;
            let overlap = if hand.len() > 7 { -14.0 } else { 6.0 };
            let total_w = if hand.is_empty() {
                0.0
            } else {
                hand.len() as f32 * card_w + (hand.len().saturating_sub(1) as f32) * overlap
            };
            let pad = ((ui.available_width() - total_w) * 0.5).max(10.0);
            ui.add_space(pad);

            for (idx, card) in hand.iter().enumerate() {
                let Ok(def) = self.catalog.get_card(&card.def_id).cloned() else {
                    continue;
                };
                let is_reaction_playable = view
                    .reaction_prompt
                    .as_ref()
                    .is_some_and(|(_, ids)| ids.contains(&card.instance_id));
                let is_normal_playable = my_turn
                    && def.card_type != CardType::Reaction
                    && me.current_energy >= card.cost
                    && (def.card_type != CardType::Creature
                        || me.board.len() < self.ruleset.max_board_slots);
                let is_reorg = matches!(self.targeting, Some(TargetingMode::ReorganizeHand));
                let playable = is_reaction_playable || is_normal_playable || is_reorg;

                // Subtle arch offset matching fan geometry
                let norm = if hand.len() <= 1 {
                    0.0
                } else {
                    (idx as f32 / (hand.len() - 1) as f32) * 2.0 - 1.0
                };
                let arch_drop = norm * norm * 10.0;

                let (base_rect, resp) =
                    ui.allocate_exact_size(egui::vec2(card_w, 148.0), egui::Sense::click());
                let lift = if resp.hovered() { -16.0 } else { arch_drop };
                let rect = base_rect.translate(egui::vec2(0.0, lift));

                self.paint_hand_card(ui, rect, card, &def, playable, is_reaction_playable);

                if resp.hovered() {
                    self.hovered_card = Some(def.clone());
                    self.hovered_instance_stats = Some((card.attack, card.health, card.max_health));
                }

                if resp.clicked() && playable {
                    if is_reorg {
                        *pending_cmd = Some(RuleCommand::ReorganizeHand {
                            card_instance_id: card.instance_id,
                        });
                    } else if is_reaction_playable {
                        *pending_cmd = Some(RuleCommand::RespondReaction {
                            card_instance_id: card.instance_id,
                        });
                    } else if needs_manual_target(def.play_target) {
                        *new_targeting = Some(TargetingMode::PlayCard {
                            instance_id: card.instance_id,
                            def_id: def.id.clone(),
                            filter: def.play_target,
                            source_pos: rect.center(),
                        });
                        self.play_sfx(ProceduralSfxPreset::UiClick);
                    } else {
                        let auto_target = match def.play_target {
                            TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(HUMAN_PLAYER)),
                            TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(BOT_PLAYER)),
                            _ => None,
                        };
                        *pending_cmd = Some(RuleCommand::PlayCard {
                            card_instance_id: card.instance_id,
                            board_position: None,
                            target: auto_target,
                            choose_option: None,
                        });
                    }
                }
                ui.add_space(overlap.max(2.0));
            }
        });
    }

    fn paint_board_creature(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        inst: &CardInstance,
        is_friendly: bool,
        can_attack: bool,
        is_legal_target: bool,
    ) {
        let p = ui.painter_at(rect);
        let fill = if inst.is_frozen() {
            egui::Color32::from_rgb(20, 48, 74)
        } else if is_friendly {
            egui::Color32::from_rgb(30, 28, 22)
        } else {
            egui::Color32::from_rgb(38, 18, 24)
        };

        let border = if is_legal_target {
            egui::Color32::from_rgb(248, 113, 113)
        } else if can_attack {
            egui::Color32::from_rgb(52, 211, 153)
        } else if inst.keywords.contains(&Keyword::Guard) {
            egui::Color32::from_rgb(250, 204, 21)
        } else {
            egui::Color32::from_rgb(100, 116, 139)
        };

        // Guard thick outer rim
        if inst.keywords.contains(&Keyword::Guard) {
            p.rect_stroke(
                rect.expand(3.0),
                12.0,
                egui::Stroke::new(2.2_f32, egui::Color32::from_rgb(245, 200, 82)),
            );
        }

        p.rect_filled(rect, 9.0, fill);
        p.rect_stroke(
            rect,
            9.0,
            egui::Stroke::new(if can_attack || is_legal_target { 2.8_f32 } else { 1.4_f32 }, border),
        );

        // Shield shimmering halo
        if inst.has_shield() {
            p.rect_stroke(
                rect.shrink(3.0),
                7.0,
                egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)),
            );
        }

        // Card name
        let name = pretty_card_name(&inst.def_id);
        p.text(
            egui::pos2(rect.center().x, rect.min.y + 22.0),
            egui::Align2::CENTER_CENTER,
            truncate_str(&name, 14),
            egui::FontId::proportional(11.5),
            egui::Color32::WHITE,
        );

        // Compact keyword badges in center
        let mut badges: Vec<&str> = Vec::new();
        if inst.keywords.contains(&Keyword::Guard) {
            badges.push("GUARDIA");
        }
        if inst.has_shield() {
            badges.push("ESCUDO");
        }
        if inst.is_stealthed() {
            badges.push("SIGILO");
        }
        if inst.keywords.contains(&Keyword::Poison) {
            badges.push("VENENO");
        }
        if inst.keywords.contains(&Keyword::Drain) {
            badges.push("DRENAJE");
        }
        if inst.keywords.contains(&Keyword::Reborn) && !inst.reborn_spent {
            badges.push("RENACER");
        }
        if inst.keywords.contains(&Keyword::DoubleAttack) {
            badges.push("DOBLE");
        }
        if inst.is_frozen() {
            badges.push("CONGELADO");
        }
        if inst.silenced {
            badges.push("SILENCIADO");
        }

        let badge_str = if badges.is_empty() {
            if can_attack { "LISTO" } else { "CRIATURA" }.to_string()
        } else {
            badges.into_iter().take(3).collect::<Vec<_>>().join("\n")
        };
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            badge_str,
            egui::FontId::proportional(10.5),
            if can_attack {
                egui::Color32::from_rgb(110, 231, 183)
            } else {
                egui::Color32::from_rgb(203, 213, 225)
            },
        );

        // Attack orb (bottom-left)
        let atk_c = egui::pos2(rect.min.x + 19.0, rect.max.y - 19.0);
        p.circle_filled(atk_c, 14.0, egui::Color32::from_rgb(217, 119, 6));
        p.text(
            atk_c,
            egui::Align2::CENTER_CENTER,
            format!("{}", inst.attack),
            egui::FontId::proportional(14.0),
            egui::Color32::WHITE,
        );

        // Health orb (bottom-right)
        let hp_c = egui::pos2(rect.max.x - 19.0, rect.max.y - 19.0);
        let hp_col = if inst.health < inst.max_health {
            egui::Color32::from_rgb(220, 38, 38)
        } else {
            egui::Color32::from_rgb(185, 28, 28)
        };
        p.circle_filled(hp_c, 14.0, hp_col);
        p.text(
            hp_c,
            egui::Align2::CENTER_CENTER,
            format!("{}", inst.health),
            egui::FontId::proportional(14.0),
            egui::Color32::WHITE,
        );
    }

    fn paint_hand_card(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        inst: &CardInstance,
        def: &CardDefinition,
        playable: bool,
        is_reaction_glow: bool,
    ) {
        let p = ui.painter_at(rect);
        let fill = if is_reaction_glow {
            egui::Color32::from_rgb(42, 22, 68)
        } else if playable {
            egui::Color32::from_rgb(26, 30, 44)
        } else {
            egui::Color32::from_rgb(18, 20, 28)
        };
        let border = if is_reaction_glow {
            egui::Color32::from_rgb(192, 132, 252)
        } else if playable {
            match def.rarity {
                Rarity::Legendary => egui::Color32::from_rgb(250, 204, 21),
                Rarity::Epic => egui::Color32::from_rgb(192, 132, 252),
                _ => egui::Color32::from_rgb(56, 189, 248),
            }
        } else {
            egui::Color32::from_rgb(64, 72, 88)
        };

        p.rect_filled(rect, 9.0, fill);
        p.rect_stroke(
            rect,
            9.0,
            egui::Stroke::new(if playable { 2.3_f32 } else { 1.1_f32 }, border),
        );

        // Energy cost gem (top-left)
        let orb = rect.min + egui::vec2(16.0, 16.0);
        p.circle_filled(orb, 12.5, egui::Color32::from_rgb(37, 99, 235));
        p.circle_stroke(orb, 12.5, egui::Stroke::new(1.2_f32, egui::Color32::WHITE));
        p.text(
            orb,
            egui::Align2::CENTER_CENTER,
            format!("{}", inst.cost),
            egui::FontId::proportional(13.0),
            egui::Color32::WHITE,
        );

        // Card type tag (top-right)
        let tag = match def.card_type {
            CardType::Creature => "CRIAT",
            CardType::Spell => "HECH",
            CardType::Reaction => "REAC",
            _ => "ESP",
        };
        p.text(
            egui::pos2(rect.max.x - 8.0, rect.min.y + 15.0),
            egui::Align2::RIGHT_CENTER,
            tag,
            egui::FontId::proportional(9.5),
            egui::Color32::from_rgb(148, 163, 184),
        );

        // Card name
        let name = pretty_card_name(&def.id);
        p.text(
            egui::pos2(rect.center().x, rect.min.y + 48.0),
            egui::Align2::CENTER_CENTER,
            truncate_str(&name, 13),
            egui::FontId::proportional(11.5),
            if playable {
                egui::Color32::WHITE
            } else {
                egui::Color32::from_rgb(155, 165, 180)
            },
        );

        // Short ability summary
        let short_desc = short_card_summary(def);
        p.text(
            egui::pos2(rect.center().x, rect.min.y + 84.0),
            egui::Align2::CENTER_CENTER,
            truncate_str(&short_desc, 16),
            egui::FontId::proportional(10.0),
            egui::Color32::from_rgb(185, 205, 230),
        );

        // Stats for creatures
        if def.card_type == CardType::Creature {
            let atk_c = egui::pos2(rect.min.x + 17.0, rect.max.y - 17.0);
            p.circle_filled(atk_c, 12.5, egui::Color32::from_rgb(217, 119, 6));
            p.text(
                atk_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", inst.attack),
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
            let hp_c = egui::pos2(rect.max.x - 17.0, rect.max.y - 17.0);
            p.circle_filled(hp_c, 12.5, egui::Color32::from_rgb(185, 28, 28));
            p.text(
                hp_c,
                egui::Align2::CENTER_CENTER,
                format!("{}", inst.health),
                egui::FontId::proportional(13.0),
                egui::Color32::WHITE,
            );
        }
    }

    fn ui_side_inspector_and_log(&mut self, ui: &mut egui::Ui, view: &PlayerView) {
        ui.horizontal(|ui| {
            ui.heading("Eternum");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Menú").clicked() {
                    self.screen = AppScreen::Setup;
                }
                if ui.small_button("Rendirse").clicked()
                    && !matches!(view.status, MatchStatus::Finished(_))
                {
                    self.submit_command(HUMAN_PLAYER, RuleCommand::Concede);
                }
            });
        });
        ui.separator();

        // Hovered Card Enlarged Inspector
        ui.label(
            egui::RichText::new("INSPECTOR DE CARTA")
                .small()
                .strong()
                .color(egui::Color32::from_rgb(245, 200, 82)),
        );
        if let Some(def) = &self.hovered_card {
            egui::Frame::none()
                .fill(egui::Color32::from_rgb(22, 26, 38))
                .rounding(10.0)
                .stroke(egui::Stroke::new(1.5_f32, rarity_color(def.rarity)))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.strong(pretty_card_name(&def.id));
                    ui.label(
                        egui::RichText::new(format!(
                            "Coste {}⚡ · {:?} · {:?} · {}",
                            def.cost, def.card_type, def.rarity, def.faction
                        ))
                        .small()
                        .color(egui::Color32::from_rgb(160, 185, 215)),
                    );
                    if let Some((atk, hp, max_hp)) = self.hovered_instance_stats {
                        if def.card_type == CardType::Creature {
                            ui.label(
                                egui::RichText::new(format!("Ataque: {atk}  |  Salud: {hp}/{max_hp}"))
                                    .strong()
                                    .color(egui::Color32::from_rgb(253, 224, 71)),
                            );
                        }
                    }
                    if !def.keywords.is_empty() {
                        let kw_rich = def
                            .keywords
                            .iter()
                            .map(|k| format!("<kw={k:?}>"))
                            .collect::<Vec<_>>()
                            .join(" · ");
                        render_rich_text(
                            ui,
                            &kw_rich,
                            &self.i18n,
                            &self.theme,
                            &self.accessibility,
                            12.5,
                        );
                    }
                    for eff in &def.effects {
                        ui.label(
                            egui::RichText::new(format!(
                                "• {}: {}",
                                describe_trigger(eff.trigger),
                                describe_rule_op(&eff.op)
                            ))
                            .small(),
                        );
                    }
                });
        } else {
            ui.label(
                egui::RichText::new("Pasa el cursor sobre cualquier carta de tu mano o del tablero para inspeccionar sus reglas y palabras clave.")
                    .small()
                    .color(egui::Color32::from_rgb(148, 163, 184)),
            );
        }

        ui.add_space(10.0);
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("HISTORIAL DE COMBATE")
                    .small()
                    .strong()
                    .color(egui::Color32::from_rgb(125, 211, 252)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Guardar Replay").clicked() {
                    self.save_active_replay();
                }
            });
        });
        egui::ScrollArea::vertical()
            .id_salt("ccg_combat_log")
            .show(ui, |ui| {
                for line in &self.combat_log {
                    ui.label(
                        egui::RichText::new(line)
                            .small()
                            .color(egui::Color32::from_rgb(203, 213, 225)),
                    );
                }
            });
    }

    fn ui_mulligan_overlay(&mut self, ctx: &egui::Context, view: &PlayerView) {
        egui::Area::new(egui::Id::new("mulligan_overlay"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 16, 28, 245))
                    .rounding(14.0)
                    .stroke(egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(245, 200, 82)))
                    .inner_margin(egui::Margin::same(24.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading(
                                egui::RichText::new("MULLIGAN INICIAL")
                                    .size(22.0)
                                    .color(egui::Color32::from_rgb(245, 200, 82)),
                            );
                            ui.label("Haz clic en las cartas que quieras devolver al mazo y robar nuevas:");
                            ui.add_space(12.0);

                            ui.horizontal(|ui| {
                                for card in &view.own_hand {
                                    let Ok(def) = self.catalog.get_card(&card.def_id).cloned() else {
                                        continue;
                                    };
                                    let marked = self.mulligan_marks.contains(&card.instance_id);
                                    ui.vertical(|ui| {
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(124.0, 164.0),
                                            egui::Sense::click(),
                                        );
                                        self.paint_hand_card(ui, rect, card, &def, !marked, marked);
                                        if marked {
                                            ui.painter_at(rect).text(
                                                rect.center(),
                                                egui::Align2::CENTER_CENTER,
                                                "REEMPLAZAR",
                                                egui::FontId::proportional(13.0),
                                                egui::Color32::from_rgb(248, 113, 113),
                                            );
                                        }
                                        if resp.clicked() {
                                            if marked {
                                                self.mulligan_marks.remove(&card.instance_id);
                                            } else {
                                                self.mulligan_marks.insert(card.instance_id);
                                            }
                                            self.play_sfx(ProceduralSfxPreset::UiClick);
                                        }
                                    });
                                    ui.add_space(10.0);
                                }
                            });

                            ui.add_space(16.0);
                            let confirm = egui::Button::new(
                                egui::RichText::new(format!(
                                    "CONFIRMAR MULLIGAN ({} a cambiar)",
                                    self.mulligan_marks.len()
                                ))
                                .strong()
                                .size(16.0)
                                .color(egui::Color32::from_rgb(14, 16, 24)),
                            )
                            .fill(egui::Color32::from_rgb(245, 200, 82))
                            .min_size(egui::vec2(280.0, 42.0));
                            if ui.add(confirm).clicked() {
                                let replace: Vec<EntityInstanceId> =
                                    self.mulligan_marks.iter().copied().collect();
                                self.mulligan_marks.clear();
                                self.submit_command(
                                    HUMAN_PLAYER,
                                    RuleCommand::SubmitMulligan {
                                        replace_instance_ids: replace,
                                    },
                                );
                            }
                        });
                    });
            });
    }

    fn ui_match_finished_overlay(&mut self, ctx: &egui::Context, outcome: &MatchOutcome) {
        let (title, col) = match outcome {
            MatchOutcome::Winner { player, .. } if *player == HUMAN_PLAYER => (
                "¡VICTORIA EN ETERNUM!",
                egui::Color32::from_rgb(250, 204, 21),
            ),
            MatchOutcome::Winner { .. } => ("DERROTA", egui::Color32::from_rgb(248, 113, 113)),
            MatchOutcome::Draw { .. } => ("EMPATE", egui::Color32::from_rgb(148, 163, 184)),
        };

        egui::Area::new(egui::Id::new("match_end_overlay"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(12, 16, 28, 245))
                    .rounding(16.0)
                    .stroke(egui::Stroke::new(2.5_f32, col))
                    .inner_margin(egui::Margin::same(28.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading(egui::RichText::new(title).size(28.0).strong().color(col));
                            if let Some(eng) = &self.engine {
                                ui.label(format!(
                                    "Turnos: {} · Comandos: {} · Eventos deterministas: {}",
                                    eng.state.turn_number,
                                    eng.replay.commands.len(),
                                    eng.replay.events.len()
                                ));
                            }
                            if let Some(ref saved) = self.last_replay_saved {
                                ui.label(
                                    egui::RichText::new(format!("Replay guardado en: {saved}"))
                                        .small()
                                        .color(egui::Color32::from_rgb(52, 211, 153)),
                                );
                            }
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                if ui.button("Guardar Replay (.json)").clicked() {
                                    self.save_active_replay();
                                }
                                if ui.button("Revancha").clicked() {
                                    self.start_new_match();
                                }
                                if ui.button("Cambiar Mazos").clicked() {
                                    self.screen = AppScreen::Setup;
                                }
                            });
                        });
                    });
            });
    }

    fn can_creature_attack(&self, view: &PlayerView, inst: &CardInstance) -> bool {
        if view.status != MatchStatus::InProgress
            || view.active_player != HUMAN_PLAYER
            || view.reaction_prompt.is_some()
        {
            return false;
        }
        if inst.attack <= 0 || inst.is_frozen() {
            return false;
        }
        let max_atk = if inst.keywords.contains(&Keyword::DoubleAttack) {
            2
        } else {
            1
        };
        if inst.attacks_used_this_turn >= max_atk {
            return false;
        }
        if inst.summoned_on_turn == view.turn_number {
            let has_rush = inst.keywords.contains(&Keyword::Assault)
                || inst.keywords.contains(&Keyword::Charge);
            if !has_rush {
                return false;
            }
            if !inst.keywords.contains(&Keyword::Charge) {
                // Assault can only attack if enemy has at least one non-stealth creature
                return view.players[BOT_PLAYER as usize]
                    .board
                    .iter()
                    .any(|e| !e.is_stealthed());
            }
        }
        true
    }

    fn is_target_legal(&self, view: &PlayerView, target: TargetRef) -> bool {
        let Some(mode) = &self.targeting else {
            return false;
        };
        let enemy_board = &view.players[BOT_PLAYER as usize].board;
        let my_board = &view.players[HUMAN_PLAYER as usize].board;

        match mode {
            TargetingMode::Attack { creatures_only, .. } => {
                let has_visible_guard = enemy_board
                    .iter()
                    .any(|c| c.keywords.contains(&Keyword::Guard) && !c.is_stealthed());
                match target {
                    TargetRef::Sovereign(BOT_PLAYER) => !*creatures_only && !has_visible_guard,
                    TargetRef::Entity(eid) => enemy_board.iter().any(|c| {
                        c.instance_id == eid
                            && !c.is_stealthed()
                            && (!has_visible_guard || c.keywords.contains(&Keyword::Guard))
                    }),
                    _ => false,
                }
            }
            TargetingMode::PlayCard { filter, .. } => match filter {
                TargetFilter::AnyEnemy => match target {
                    TargetRef::Sovereign(BOT_PLAYER) => true,
                    TargetRef::Entity(eid) => {
                        enemy_board.iter().any(|c| c.instance_id == eid && !c.is_stealthed())
                    }
                    _ => false,
                },
                TargetFilter::EnemyCreature => match target {
                    TargetRef::Entity(eid) => {
                        enemy_board.iter().any(|c| c.instance_id == eid && !c.is_stealthed())
                    }
                    _ => false,
                },
                TargetFilter::FriendlyCreature => match target {
                    TargetRef::Entity(eid) => my_board.iter().any(|c| c.instance_id == eid),
                    _ => false,
                },
                TargetFilter::AnyCreature => match target {
                    TargetRef::Entity(eid) => {
                        my_board.iter().any(|c| c.instance_id == eid)
                            || enemy_board
                                .iter()
                                .any(|c| c.instance_id == eid && !c.is_stealthed())
                    }
                    _ => false,
                },
                TargetFilter::AnyCharacter => match target {
                    TargetRef::Sovereign(_) => true,
                    TargetRef::Entity(eid) => {
                        my_board.iter().any(|c| c.instance_id == eid)
                            || enemy_board
                                .iter()
                                .any(|c| c.instance_id == eid && !c.is_stealthed())
                    }
                },
                TargetFilter::AnyAlly => match target {
                    TargetRef::Sovereign(HUMAN_PLAYER) => true,
                    TargetRef::Entity(eid) => my_board.iter().any(|c| c.instance_id == eid),
                    _ => false,
                },
                _ => false,
            },
            TargetingMode::ReorganizeHand => false,
        }
    }

    fn resolve_targeting_click(&mut self, target: TargetRef) -> Option<RuleCommand> {
        let mode = self.targeting.take()?;
        match mode {
            TargetingMode::Attack { attacker, .. } => Some(RuleCommand::Attack { attacker, target }),
            TargetingMode::PlayCard { instance_id, .. } => Some(RuleCommand::PlayCard {
                card_instance_id: instance_id,
                board_position: None,
                target: Some(target),
                choose_option: None,
            }),
            TargetingMode::ReorganizeHand => None,
        }
    }
}

fn paint_bezier_targeting_arrow(
    ctx: &egui::Context,
    start: egui::Pos2,
    end: egui::Pos2,
    color: egui::Color32,
) {
    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("ccg_bezier_arrow"),
    ));
    let mid = egui::pos2((start.x + end.x) * 0.5, start.y.min(end.y) - 90.0);
    let curve = QuadraticBezier {
        p0: Vec3::new(start.x, start.y, 0.0),
        control: Vec3::new(mid.x, mid.y, 0.0),
        p2: Vec3::new(end.x, end.y, 0.0),
    };
    let pts: Vec<egui::Pos2> = curve
        .sample_polyline(24)
        .into_iter()
        .map(|v| egui::pos2(v.x, v.y))
        .collect();
    for pair in pts.windows(2) {
        fg.line_segment([pair[0], pair[1]], egui::Stroke::new(4.0_f32, color));
    }
    // Arrowhead at end
    let tang = curve.tangent(1.0);
    let dir = egui::vec2(tang.x, tang.y);
    let perp = egui::vec2(-dir.y, dir.x);
    let tip = end;
    let left = tip - dir * 16.0 + perp * 9.0;
    let right = tip - dir * 16.0 - perp * 9.0;
    fg.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        egui::Stroke::NONE,
    ));
}

fn paint_floating_popups(ctx: &egui::Context, popups: &[FloatingPopup]) {
    if popups.is_empty() {
        return;
    }
    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("ccg_popups"),
    ));
    for pop in popups {
        let t = (pop.elapsed / pop.duration.max(0.01)).clamp(0.0, 1.0);
        let rise = Easing::EaseOutCubic.sample(t) * 48.0;
        let alpha = ((1.0 - t) * 255.0).clamp(0.0, 255.0) as u8;
        let col = egui::Color32::from_rgba_unmultiplied(pop.color.r(), pop.color.g(), pop.color.b(), alpha);
        let pos = pop.anchor - egui::vec2(0.0, rise);
        fg.text(
            pos + egui::vec2(1.5, 1.5),
            egui::Align2::CENTER_CENTER,
            &pop.text,
            egui::FontId::proportional(20.0),
            egui::Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
        );
        fg.text(
            pos,
            egui::Align2::CENTER_CENTER,
            &pop.text,
            egui::FontId::proportional(20.0),
            col,
        );
    }
}

fn needs_manual_target(filter: TargetFilter) -> bool {
    matches!(
        filter,
        TargetFilter::AnyEnemy
            | TargetFilter::EnemyCreature
            | TargetFilter::FriendlyCreature
            | TargetFilter::AnyCreature
            | TargetFilter::AnyCharacter
            | TargetFilter::AnyAlly
    )
}

fn rarity_color(r: Rarity) -> egui::Color32 {
    match r {
        Rarity::Common => egui::Color32::from_rgb(148, 163, 184),
        Rarity::Uncommon => egui::Color32::from_rgb(52, 211, 153),
        Rarity::Rare => egui::Color32::from_rgb(56, 189, 248),
        Rarity::Epic => egui::Color32::from_rgb(192, 132, 252),
        Rarity::Legendary => egui::Color32::from_rgb(250, 204, 21),
    }
}

fn pretty_card_name(id: &str) -> String {
    let parts: Vec<&str> = id.split('_').collect();
    let skip = if parts.len() >= 3 && parts[1].chars().all(|c| c.is_ascii_digit()) {
        2
    } else if parts.len() >= 2 && (parts[0] == "cel" || parts[0] == "leg") {
        1
    } else {
        0
    };
    parts[skip..]
        .iter()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn pretty_sovereign_name(id: &str) -> String {
    match id {
        "sov_aurelia" => "Aurelia — Orden Celestial".into(),
        "sov_malachar" => "Malachar — Legión Condenada".into(),
        other => pretty_card_name(other),
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn describe_trigger(t: TriggerKind) -> &'static str {
    match t {
        TriggerKind::OnPlay => "Al jugar",
        TriggerKind::OnSummon => "Al invocar",
        TriggerKind::OnAttack => "Al atacar",
        TriggerKind::BeforeDamageDeath => "Al recibir daño mortal",
        TriggerKind::OnDeath => "Al morir",
        TriggerKind::OnTurnStart => "Inicio de turno",
        TriggerKind::OnTurnEnd => "Fin de turno",
        TriggerKind::OnSpellCast => "Al lanzar hechizo",
        TriggerKind::OnReaction => "Reacción",
        TriggerKind::OnSurviveDamage => "Al sobrevivir daño",
        TriggerKind::OnKill => "Al destruir",
    }
}

fn describe_rule_op(op: &RuleOp) -> String {
    match op {
        RuleOp::DealDamage { amount, pierce_armor } => {
            if *pierce_armor {
                format!("Inflige {amount} daño perforante")
            } else {
                format!("Inflige {amount} daño")
            }
        }
        RuleOp::Heal { amount } => format!("Cura {amount} HP"),
        RuleOp::DrawCard { count } => format!("Roba {count} carta(s)"),
        RuleOp::PreventDamage { amount } => format!("Previene {amount} de daño"),
        RuleOp::ModifyStats { attack_delta, health_delta } => {
            format!("Otorga {attack_delta:+}/{health_delta:+}")
        }
        RuleOp::Silence => "Silencia al objetivo".into(),
        RuleOp::Destroy => "Destruye a la criatura".into(),
        RuleOp::Exile => "Exilia permanentemente".into(),
        RuleOp::Resurrect { count } => format!("Resucita {count} aliado"),
        RuleOp::EquipWeapon { attack, durability } => format!("Equipa arma {attack}/{durability}"),
        RuleOp::ApplyStatus { status } => format!("Aplica estado {status:?}"),
        RuleOp::PreventDeath { remaining_health } => {
            format!("Sobrevive con {remaining_health} HP (1/partida)")
        }
        RuleOp::CheckWinCondition { bonus_armor } if *bonus_armor > 0 => {
            format!("+{bonus_armor} Armadura")
        }
        other => format!("{other:?}"),
    }
}

fn short_card_summary(def: &CardDefinition) -> String {
    if let Some(eff) = def.effects.first() {
        return describe_rule_op(&eff.op);
    }
    if !def.keywords.is_empty() {
        return def
            .keywords
            .iter()
            .take(2)
            .map(|k| format!("{k:?}"))
            .collect::<Vec<_>>()
            .join(" · ");
    }
    format!("{:?}", def.card_type)
}

fn load_project_decks(project_dir: &Path) -> Vec<DeckList> {
    let mut decks = Vec::new();
    let dir = project_dir.join("decks");
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()) == Some("json")
                    && p.file_name().and_then(|n| n.to_str()) != Some("deck_codes.json")
            })
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(d) = serde_json::from_str::<DeckList>(&raw) {
                    decks.push(d);
                }
            }
        }
    }
    decks
}

fn current_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(2026)
}

fn install_clean_os_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        "C:/Windows/Fonts/segoeui.ttf",
        "C:/Windows/Fonts/arial.ttf",
        "/System/Library/Fonts/SFNS.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert("os_sans".into(), egui::FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "os_sans".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn main() -> eframe::Result<()> {
    let project_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("examples/eternum_vertical_slice"));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Eternum: The War of Realms — Luro Engine CCG")
            .with_inner_size([1440.0, 860.0])
            .with_min_inner_size([1120.0, 700.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Eternum — Luro CCG",
        options,
        Box::new(move |cc| Ok(Box::new(LuroCcgApp::new(cc, project_dir)))),
    )
}
