//! Luro Engine — Living 3D Cards Interactive CCG Client (`luro-ccg`).
//!
//! Combines a live 3D PBR `wgpu` arena (`WgpuSceneRenderer` + dynamic lights + GPU particles +
//! 3D creature figures synced with `RuleEngine`) with full-screen Living 3D Cards:
//! - Procedural dark-fantasy portrait artwork (`CardArtAtlas`, auto-overridden by `assets/cards/<id>.png`)
//! - Physical Drag & Drop + Click-to-Target with marching glowing Bézier targeting arrows
//! - Physical combat lunges (`ActiveLunge`), curved `SpellBolt` projectiles, `FlyingCardAnim` (Draw/Summon/EnemyReveal)
//! - 60–144 FPS physics particle bursts, shockwave rings, hit-flashes, 3D camera trauma & Foil shimmer
//! - Circular monumental Sovereigns, glowing radial Energy & Reaction Reserve gems, floating auto-fade log & cursor tooltips

use eframe::egui;
use glam::{EulerRot, Quat, Vec3};
use luro_audio::{
    ensure_dark_fantasy_audio_bank, AmbientMusicMood, AudioBus, AudioEngine, ProceduralSfxPreset,
    VoiceCueRequest, VoicePriority,
};
use luro_core::{
    EntityBlueprint, LightComponent, LightKind, LuroWorld, MeshComponent, Name,
    ParticleEmitterComponent, SceneDocument, SceneMode, Transform3D,
};
use crate::ccg_beast_rigs::BeastRigLibrary;
use crate::ccg_ui_assets::{
    paint_keyword_badges_row, upload_arena_pbr_textures, UiSpriteAtlas,
};
use crate::ccg_vfx::{
    paint_animated_bezier_arrow, paint_foil_shimmer, paint_gothic_hero_frame,
    rune_ring_rgba_for_3d, CardArtAtlas, CcgVfxEngine, FlyingCardAnim, VfxSpriteAtlas,
};
use luro_net::{
    AsyncMatchWsClient, CcgLanBrowser, CcgLanRoomInfo, ClientNetEvent, ClientWireMessage,
    HostPrivateRoomConfig, LiveMatchHost, ReconnectPolicy, ServerWireMessage, WsClientIntent,
    WsConnState, CCG_LAN_DISCOVERY_PORT,
};
use luro_render::{
    BeastAnimState, PostProcessSettings, RenderOverlayOptions, SkinnedAsset, ViewportCamera,
    WgpuSceneRenderer,
};
use luro_rules::{
    BotDifficulty, CardCatalog, CardDefinition, CardInstance, CardType, DeckList,
    DeterministicRng, EntityInstanceId, GameFormat, Keyword, MatchOutcome, MatchReplay,
    MatchStatus, PlayerId, PlayerView, Rarity, RuleBot, RuleCommand, RuleCommandEnvelope,
    RuleEngine, RuleEvent, RuleEventKind, RuleOp, RulesetConfig, SpectatorView, TargetFilter,
    TargetRef, TriggerKind,
};
use luro_stdlib::tabletop::{AnimationSpeedMode, Easing, Tabletop25DLayout};
use luro_ui::{
    render_rich_text, render_turn_clock, AccessibilitySettings, ColorblindMode, GameUiTheme,
    I18nCatalog, TurnClockState,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppScreen {
    MainMenu,
    OnlineLobby,
    DeckBuilder,
    Replays,
    Options,
    Match,
}

enum MatchSession {
    OfflineBot,
    OnlineHost {
        host: LiveMatchHost,
        client: AsyncMatchWsClient,
        room_code: String,
        connect_hint: String,
        opponent_name: Option<String>,
        opponent_connected: bool,
        last_view: Option<PlayerView>,
        online_replay: Option<MatchReplay>,
    },
    OnlineClient {
        client: AsyncMatchWsClient,
        server_addr: String,
        room_code: String,
        local_player: PlayerId,
        opponent_name: Option<String>,
        opponent_connected: bool,
        last_view: Option<PlayerView>,
        online_replay: Option<MatchReplay>,
    },
    OnlineSpectator {
        client: AsyncMatchWsClient,
        server_addr: String,
        room_code: String,
        delayed_by_secs: u32,
        perspective: PlayerId,
        last_view: Option<PlayerView>,
    },
    ReplayPlayback {
        replay: MatchReplay,
        step_index: usize,
        auto_play: bool,
        step_timer: f32,
        speed: f32,
        perspective: PlayerId,
        verified_deterministic: bool,
    },
}

struct OnlineLobbyState {
    player_name: String,
    host_port: String,
    spectator_delay_secs: u32,
    enable_lan_beacon: bool,
    join_addr: String,
    join_room_code: String,
    discovered_lan_rooms: Vec<CcgLanRoomInfo>,
    status_msg: Option<(String, bool)>,
}

struct ReplayEntrySummary {
    path: PathBuf,
    file_name: String,
    match_id: String,
    p0_sovereign: String,
    p1_sovereign: String,
    commands_count: usize,
    events_count: usize,
    outcome_label: String,
    seed_commitment_short: String,
}

struct ReplayBrowserState {
    entries: Vec<ReplayEntrySummary>,
    status_msg: Option<(String, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UiLang {
    Es,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GraphicsPreset {
    Ultra,
    High,
    Performance,
}

#[derive(Debug, Clone)]
struct GraphicsQualitySettings {
    preset: GraphicsPreset,
    msaa_4x: bool,
    bloom: bool,
    ssao: bool,
    shadows: bool,
    particles: bool,
}

impl Default for GraphicsQualitySettings {
    fn default() -> Self {
        Self {
            preset: GraphicsPreset::Ultra,
            msaa_4x: true,
            bloom: true,
            ssao: true,
            shadows: true,
            particles: true,
        }
    }
}

struct LiveRigInstance {
    uri: String,
    rig: Arc<SkinnedAsset>,
    state: BeastAnimState,
    state_time: f32,
}

struct DyingBeast3D {
    uri: String,
    entity_uuid: uuid::Uuid,
    card_uuid: Option<uuid::Uuid>,
    rig: Arc<SkinnedAsset>,
    elapsed: f32,
    duration: f32,
}

struct DeckBuilderState {
    deck: DeckList,
    search_query: String,
    faction_filter: String,
    cost_filter: Option<u32>,
    rarity_filter: Option<Rarity>,
    deck_code_input: String,
    status_msg: Option<(String, bool)>,
}

#[derive(Debug, Clone)]
enum TargetingMode {
    PlaceCreature {
        instance_id: EntityInstanceId,
        def_id: String,
        cost: u32,
        rarity: Rarity,
        play_target: TargetFilter,
        source_pos: egui::Pos2,
        is_drag: bool,
    },
    PlayCard {
        instance_id: EntityInstanceId,
        def_id: String,
        filter: TargetFilter,
        chosen_plinth: Option<usize>,
        source_pos: egui::Pos2,
        is_drag: bool,
    },
    DragUntargetedCard {
        instance_id: EntityInstanceId,
        def_id: String,
        cost: u32,
        rarity: Rarity,
    },
    Attack {
        attacker: TargetRef,
        creatures_only: bool,
        source_pos: egui::Pos2,
        is_drag: bool,
    },
    ReorganizeHand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DarkSfx {
    CardHover,
    CardDrag,
    CardPlace,
    CardDraw,
    HitLight,
    HitMedium,
    HitHeavy,
    ShieldBreak,
    SummonLegendary,
    SummonLegion,
    ManaGain,
    SpellCast,
    SovereignPower,
    TurnEnd,
    VictoryFanfare,
}

impl DarkSfx {
    fn spec(self) -> (&'static str, AudioBus, f32, f32, ProceduralSfxPreset) {
        match self {
            Self::CardHover => ("sfx/card_hover.wav", AudioBus::Ui, 0.34, 0.08, ProceduralSfxPreset::UiClick),
            Self::CardDrag => ("sfx/card_drag.wav", AudioBus::Ui, 0.50, 0.07, ProceduralSfxPreset::UiClick),
            Self::CardPlace => ("sfx/card_place.wav", AudioBus::Sfx, 0.72, 0.06, ProceduralSfxPreset::Footstep),
            Self::CardDraw => ("sfx/card_draw.wav", AudioBus::Ui, 0.56, 0.07, ProceduralSfxPreset::UiClick),
            Self::HitLight => ("sfx/combat_hit_light.wav", AudioBus::Sfx, 0.72, 0.08, ProceduralSfxPreset::SwordSlash),
            Self::HitMedium => ("sfx/combat_hit_medium.wav", AudioBus::Sfx, 0.82, 0.07, ProceduralSfxPreset::EnemyHit),
            Self::HitHeavy => ("sfx/combat_hit_heavy.wav", AudioBus::Sfx, 0.94, 0.05, ProceduralSfxPreset::PlayerHurt),
            Self::ShieldBreak => ("sfx/shield_break.wav", AudioBus::Sfx, 0.86, 0.05, ProceduralSfxPreset::ShieldParry),
            Self::SummonLegendary => ("sfx/summon_legendary.wav", AudioBus::Sfx, 0.92, 0.03, ProceduralSfxPreset::VictoryFanfare),
            Self::SummonLegion => ("sfx/summon_legion.wav", AudioBus::Sfx, 0.84, 0.05, ProceduralSfxPreset::CrateBreak),
            Self::ManaGain => ("sfx/mana_gain.wav", AudioBus::Ui, 0.62, 0.05, ProceduralSfxPreset::CoinPickup),
            Self::SpellCast => ("sfx/spell_cast.wav", AudioBus::Sfx, 0.78, 0.06, ProceduralSfxPreset::LaserHit),
            Self::SovereignPower => ("sfx/sovereign_power.wav", AudioBus::Sfx, 0.88, 0.04, ProceduralSfxPreset::LaserHit),
            Self::TurnEnd => ("sfx/turn_end.wav", AudioBus::Ui, 0.74, 0.04, ProceduralSfxPreset::UiClick),
            Self::VictoryFanfare => ("sfx/victory_fanfare.wav", AudioBus::Sfx, 0.92, 0.02, ProceduralSfxPreset::VictoryFanfare),
        }
    }
}

struct ArenaTarget3D {
    width: u32,
    height: u32,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    egui_id: egui::TextureId,
}

struct TempImpactLight3D {
    uuid: uuid::Uuid,
    elapsed: f32,
    duration: f32,
    peak_intensity: f32,
}

pub struct LuroCcgApp {
    project_dir: PathBuf,
    ruleset: RulesetConfig,
    catalog: CardCatalog,
    decks: Vec<DeckList>,
    i18n: I18nCatalog,
    theme: GameUiTheme,
    accessibility: AccessibilitySettings,

    // Live 3D PBR Arena (`wgpu`)
    renderer: WgpuSceneRenderer,
    arena_target: Option<ArenaTarget3D>,
    arena_world: LuroWorld,
    arena_camera: ViewportCamera,
    match_cam_pos: Vec3,
    match_cam_target: Vec3,
    match_cam_fov: f32,
    arena_time: f32,
    live_3d_entities: HashMap<EntityInstanceId, uuid::Uuid>,
    live_3d_card_bases: HashMap<EntityInstanceId, uuid::Uuid>,
    live_3d_summon_pillars: HashMap<EntityInstanceId, uuid::Uuid>,
    live_3d_summon_seals: HashMap<EntityInstanceId, uuid::Uuid>,
    live_3d_rigs: HashMap<EntityInstanceId, LiveRigInstance>,
    dying_3d_beasts: Vec<DyingBeast3D>,
    pending_3d_rig_uploads: Vec<(String, Arc<SkinnedAsset>)>,
    pending_3d_rig_removals: Vec<String>,
    beast_rigs: BeastRigLibrary,
    impact_lights_3d: Vec<TempImpactLight3D>,
    live_3d_spawn_age: HashMap<EntityInstanceId, f32>,
    live_3d_world_pos: HashMap<EntityInstanceId, Vec3>,
    /// Persistent physical 3D plinth occupancy (`0..7` per side: `[HUMAN, BOT]`).
    /// Every creature stays anchored to its exact chosen/assigned plinth until it leaves the board.
    board_plinths: [[Option<EntityInstanceId>; 7]; 2],
    /// Player's chosen target plinth (`0..=6`) for the creature currently being summoned.
    pending_human_plinth: Option<usize>,

    // Living Cards Artwork, Sculpted UI Sprites & 60-144 FPS VFX Engine
    art: CardArtAtlas,
    ui_sprites: UiSpriteAtlas,
    vfx_sprites: VfxSpriteAtlas,
    pending_3d_card_uploads: Vec<(String, CardDefinition)>,
    vfx: CcgVfxEngine,

    // Product Screens, Live Language, Deck Builder & Graphics/Audio Settings
    screen: AppScreen,
    lang: UiLang,
    graphics: GraphicsQualitySettings,
    deck_builder: DeckBuilderState,
    master_vol: f32,
    music_vol: f32,
    sfx_vol: f32,
    voice_vol: f32,
    selected_player_deck: usize,
    selected_bot_deck: usize,
    bot_difficulty: BotDifficulty,
    anim_speed: AnimationSpeedMode,
    sound_enabled: bool,
    music_started: bool,

    // Active match state (Offline Bot, Online 1v1 Host/Client, Spectator, or 3D Replay Playback)
    session: MatchSession,
    online_lobby: OnlineLobbyState,
    replay_browser: ReplayBrowserState,
    engine: Option<RuleEngine>,
    bot: RuleBot,
    bot_rng: DeterministicRng,
    bot_think_timer: f32,
    cmd_counter: u64,
    mulligan_marks: BTreeSet<EntityInstanceId>,
    targeting: Option<TargetingMode>,
    hovered_card: Option<(CardDefinition, Option<(i32, i32, i32)>, egui::Pos2)>,
    turn_clock: TurnClockState,
    entity_rects: HashMap<EntityInstanceId, egui::Rect>,
    sovereign_rects: [Option<egui::Rect>; 2],
    deck_rects: [Option<egui::Rect>; 2],
    last_viewport: egui::Rect,
    banner_msg: Option<(String, egui::Color32, f32, f32)>,
    last_replay_saved: Option<String>,

    // Audio & timing
    audio_root: PathBuf,
    audio: AudioEngine,
    last_hovered_hand_id: Option<EntityInstanceId>,
    last_frame: Instant,
}

impl Drop for LuroCcgApp {
    fn drop(&mut self) {
        self.leave_online_session();
        self.audio.stop_music();
    }
}

impl LuroCcgApp {
    pub fn new(cc: &eframe::CreationContext<'_>, project_dir: PathBuf) -> Self {
        install_epic_os_fonts(&cc.egui_ctx);

        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .expect("luro-ccg requires eframe wgpu backend");
        Self::build_with_render_state(render_state, project_dir, None, None)
    }

    /// Creates a Play-In-Editor CCG runtime embedded directly inside `luro-editor`'s 3D Viewport,
    /// using the Editor's live edited scene and optional live `Rules & Cards Studio` catalog.
    pub fn new_embedded_in_editor(
        render_state: &eframe::egui_wgpu::RenderState,
        project_dir: PathBuf,
        edited_scene: Option<SceneDocument>,
        catalog_override: Option<CardCatalog>,
    ) -> Self {
        Self::build_with_render_state(render_state, project_dir, edited_scene, catalog_override)
    }

    fn build_with_render_state(
        render_state: &eframe::egui_wgpu::RenderState,
        project_dir: PathBuf,
        edited_scene: Option<SceneDocument>,
        catalog_override: Option<CardCatalog>,
    ) -> Self {
        let mut renderer = WgpuSceneRenderer::new(
            &render_state.device,
            &render_state.queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        upload_arena_pbr_textures(
            &mut renderer,
            &render_state.device,
            &render_state.queue,
            &project_dir,
        );
        let (rw, rh, r_rgba) = rune_ring_rgba_for_3d(&project_dir);
        renderer.register_pbr_rgba(
            &render_state.device,
            &render_state.queue,
            "pbr://vfx_rune_ring",
            rw,
            rh,
            &r_rgba,
            None,
        );

        let scene_file = project_dir.join("scenes/main.lscene");
        let mut arena_world = edited_scene
            .or_else(|| SceneDocument::load_from_file(&scene_file).ok())
            .map(|mut doc| {
                // Remove static sample cards from the arena so LIVE 3D cards occupy the slots dynamically!
                doc.entities.retain(|e| {
                    !e.name.starts_with("Card_") && !e.name.starts_with("PlayerHandCard_")
                });
                LuroWorld::from_scene(&doc)
            })
            .unwrap_or_else(|| LuroWorld::new("EternumArena", SceneMode::D3));
        apply_eternum_pbr_materials(&mut arena_world);

        let (match_cam_pos, match_cam_target, match_cam_fov) = extract_scene_main_camera(&arena_world);
        let mut arena_camera = ViewportCamera::default();
        arena_camera.position = match_cam_pos;
        arena_camera.target = match_cam_target;
        arena_camera.fov_degrees = match_cam_fov;

        let ruleset: RulesetConfig = fs::read_to_string(project_dir.join("rules/ruleset.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let catalog = catalog_override
            .filter(|c| !c.cards.is_empty() && !c.sovereigns.is_empty())
            .unwrap_or_else(|| {
                fs::read_to_string(project_dir.join("rules/catalog.json"))
                    .ok()
                    .and_then(|s| CardCatalog::from_json(&s).ok())
                    .unwrap_or_else(|| CardCatalog::new(1))
            });

        let decks = load_project_decks(&project_dir);

        let i18n = fs::read_to_string(project_dir.join("ui/i18n.json"))
            .ok()
            .and_then(|s| I18nCatalog::from_json(&s).ok())
            .unwrap_or_else(I18nCatalog::with_default_ccg_keywords);

        let audio_root = project_dir.join("assets/audio");
        let _ = ensure_dark_fantasy_audio_bank(&audio_root);
        let mut audio = AudioEngine::new_with_hardware();
        audio.set_bus_volume(AudioBus::Music, 0.42);
        audio.set_bus_volume(AudioBus::Sfx, 0.78);
        audio.set_bus_volume(AudioBus::Ui, 0.64);
        audio.set_bus_volume(AudioBus::Voice, 0.90);

        let selected_bot_deck = if decks.len() > 1 { 1 } else { 0 };
        let initial_builder_deck = decks.first().cloned().unwrap_or_else(|| DeckList {
            name: "Custom Celestial".into(),
            sovereign_id: "sov_aurelia".into(),
            faction: "Celestial".into(),
            format: GameFormat::Eternal,
            cards: Vec::new(),
        });
        let seed = current_seed();

        let mut app = Self {
            art: CardArtAtlas::new(project_dir.clone()),
            ui_sprites: UiSpriteAtlas::new(project_dir.clone()),
            vfx_sprites: VfxSpriteAtlas::new(project_dir.clone()),
            beast_rigs: BeastRigLibrary::new(project_dir.clone()),
            pending_3d_card_uploads: Vec::new(),
            pending_3d_rig_uploads: Vec::new(),
            pending_3d_rig_removals: Vec::new(),
            project_dir,
            ruleset,
            catalog,
            decks,
            i18n,
            theme: GameUiTheme::dark_fantasy_obsidian(),
            accessibility: AccessibilitySettings::default(),
            renderer,
            arena_target: None,
            arena_world,
            arena_camera,
            match_cam_pos,
            match_cam_target,
            match_cam_fov,
            arena_time: 0.0,
            live_3d_entities: HashMap::new(),
            live_3d_card_bases: HashMap::new(),
            live_3d_summon_pillars: HashMap::new(),
            live_3d_summon_seals: HashMap::new(),
            live_3d_rigs: HashMap::new(),
            dying_3d_beasts: Vec::new(),
            impact_lights_3d: Vec::new(),
            live_3d_spawn_age: HashMap::new(),
            live_3d_world_pos: HashMap::new(),
            board_plinths: [[None; 7]; 2],
            pending_human_plinth: None,
            vfx: CcgVfxEngine::default(),
            screen: AppScreen::MainMenu,
            lang: UiLang::Es,
            graphics: GraphicsQualitySettings::default(),
            deck_builder: DeckBuilderState {
                deck: initial_builder_deck,
                search_query: String::new(),
                faction_filter: "All".into(),
                cost_filter: None,
                rarity_filter: None,
                deck_code_input: String::new(),
                status_msg: None,
            },
            master_vol: 0.75,
            music_vol: 0.42,
            sfx_vol: 0.78,
            voice_vol: 0.90,
            selected_player_deck: 0,
            selected_bot_deck,
            bot_difficulty: BotDifficulty::Normal,
            anim_speed: AnimationSpeedMode::Full,
            sound_enabled: true,
            music_started: false,
            session: MatchSession::OfflineBot,
            online_lobby: OnlineLobbyState {
                player_name: "Soberano".into(),
                host_port: "7878".into(),
                spectator_delay_secs: 0,
                enable_lan_beacon: true,
                join_addr: "127.0.0.1:7878".into(),
                join_room_code: String::new(),
                discovered_lan_rooms: Vec::new(),
                status_msg: None,
            },
            replay_browser: ReplayBrowserState {
                entries: Vec::new(),
                status_msg: None,
            },
            engine: None,
            bot: RuleBot::new(BotDifficulty::Normal),
            bot_rng: DeterministicRng::from_seed(seed ^ 0xBEEF_1337),
            bot_think_timer: 0.0,
            cmd_counter: 0,
            mulligan_marks: BTreeSet::new(),
            targeting: None,
            hovered_card: None,
            turn_clock: TurnClockState {
                remaining_seconds: 60.0,
                total_seconds: 60.0,
                is_reaction_window: false,
                is_own_turn: true,
            },
            entity_rects: HashMap::new(),
            sovereign_rects: [None, None],
            deck_rects: [None, None],
            last_viewport: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1480.0, 880.0)),
            banner_msg: None,
            last_replay_saved: None,
            audio_root,
            audio,
            last_hovered_hand_id: None,
            last_frame: Instant::now(),
        };
        app.start_adaptive_soundtrack();
        app
    }

    fn ensure_arena_target(
        &mut self,
        render_state: &eframe::egui_wgpu::RenderState,
        width: u32,
        height: u32,
    ) {
        let w = width.clamp(128, 3840);
        let h = height.clamp(128, 2160);
        if self
            .arena_target
            .as_ref()
            .is_some_and(|t| t.width == w && t.height == h)
        {
            return;
        }
        let texture = render_state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_ccg_3d_arena_tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.renderer.format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut egui_renderer = render_state.renderer.write();
        let egui_id = if let Some(old) = &self.arena_target {
            egui_renderer.update_egui_texture_from_wgpu_texture(
                &render_state.device,
                &view,
                wgpu::FilterMode::Linear,
                old.egui_id,
            );
            old.egui_id
        } else {
            egui_renderer.register_native_texture(
                &render_state.device,
                &view,
                wgpu::FilterMode::Linear,
            )
        };
        self.arena_target = Some(ArenaTarget3D {
            width: w,
            height: h,
            _texture: texture,
            view,
            egui_id,
        });
    }

    fn local_player(&self) -> PlayerId {
        match &self.session {
            MatchSession::OfflineBot => 0,
            MatchSession::OnlineHost { .. } => 0,
            MatchSession::OnlineClient { local_player, .. } => *local_player,
            MatchSession::OnlineSpectator { perspective, .. } => *perspective,
            MatchSession::ReplayPlayback { perspective, .. } => *perspective,
        }
    }

    fn rival_player(&self) -> PlayerId {
        if self.local_player() == 0 {
            1
        } else {
            0
        }
    }

    fn is_read_only_session(&self) -> bool {
        matches!(
            self.session,
            MatchSession::OnlineSpectator { .. } | MatchSession::ReplayPlayback { .. }
        )
    }

    fn has_active_match(&self) -> bool {
        self.active_player_view().is_some()
    }

    fn active_player_view(&self) -> Option<PlayerView> {
        match &self.session {
            MatchSession::OfflineBot => self
                .engine
                .as_ref()
                .map(|e| e.state.project_for_player(0)),
            MatchSession::OnlineHost { last_view, .. }
            | MatchSession::OnlineClient { last_view, .. }
            | MatchSession::OnlineSpectator { last_view, .. } => last_view.clone(),
            MatchSession::ReplayPlayback { perspective, .. } => self
                .engine
                .as_ref()
                .map(|e| e.state.project_for_player(*perspective)),
        }
    }

    fn reset_arena_visuals_for_new_session(&mut self) {
        for &u in self.live_3d_entities.values() {
            let _ = self.arena_world.despawn_by_uuid(u);
        }
        for &u in self.live_3d_card_bases.values() {
            let _ = self.arena_world.despawn_by_uuid(u);
        }
        for &u in self.live_3d_summon_pillars.values() {
            let _ = self.arena_world.despawn_by_uuid(u);
        }
        for &u in self.live_3d_summon_seals.values() {
            let _ = self.arena_world.despawn_by_uuid(u);
        }
        for live in self.live_3d_rigs.values() {
            self.pending_3d_rig_removals.push(live.uri.clone());
        }
        for dying in self.dying_3d_beasts.drain(..) {
            let _ = self.arena_world.despawn_by_uuid(dying.entity_uuid);
            if let Some(cu) = dying.card_uuid {
                let _ = self.arena_world.despawn_by_uuid(cu);
            }
            self.pending_3d_rig_removals.push(dying.uri);
        }
        self.live_3d_entities.clear();
        self.live_3d_card_bases.clear();
        self.live_3d_summon_pillars.clear();
        self.live_3d_summon_seals.clear();
        self.live_3d_rigs.clear();
        self.live_3d_spawn_age.clear();
        self.live_3d_world_pos.clear();
        self.board_plinths = [[None; 7]; 2];
        self.pending_human_plinth = None;
        self.entity_rects.clear();
        self.targeting = None;
        self.mulligan_marks.clear();
        self.vfx = CcgVfxEngine::default();
        self.last_replay_saved = None;
    }

    fn leave_online_session(&mut self) {
        match &self.session {
            MatchSession::OnlineHost { host, client, .. } => {
                client.disconnect();
                host.stop();
            }
            MatchSession::OnlineClient { client, .. }
            | MatchSession::OnlineSpectator { client, .. } => {
                client.disconnect();
            }
            _ => {}
        }
        self.session = MatchSession::OfflineBot;
    }

    fn target_world_pos_3d(&self, target: TargetRef) -> Vec3 {
        let local = self.local_player();
        match target {
            TargetRef::Entity(eid) => {
                if let Some(&pos) = self.live_3d_world_pos.get(&eid) {
                    return pos;
                }
                if let Some((side_idx, plinth_idx)) = self.plinth_of(eid) {
                    return plinth_world_pos(plinth_idx, side_idx != local as usize);
                }
                Vec3::new(0.0, 0.45, 0.0)
            }
            TargetRef::Sovereign(pid) => {
                if pid == local {
                    Vec3::new(0.0, 0.75, 4.35)
                } else {
                    Vec3::new(0.0, 0.75, -4.35)
                }
            }
        }
    }

    fn spawn_impact_light_3d(
        &mut self,
        pos: Vec3,
        color: [f32; 3],
        peak_intensity: f32,
        duration: f32,
    ) {
        let mut bp = EntityBlueprint::new("ImpactLight3D");
        bp.transform = Transform3D::from_xyz(pos.x, pos.y + 0.95, pos.z);
        bp.transform.scale = Vec3::splat(0.32);
        let mut mesh = MeshComponent::primitive(
            "builtin://crystal",
            [color[0] * 1.4, color[1] * 1.4, color[2] * 1.4, 1.0],
        );
        mesh.metallic = 0.95;
        mesh.roughness = 0.05;
        bp.mesh = Some(mesh);
        bp.light = Some(LightComponent {
            kind: LightKind::Point,
            color,
            intensity: peak_intensity,
            shadows: false,
        });
        let uuid = bp.uuid;
        let _ = self.arena_world.spawn_blueprint(&bp);
        self.impact_lights_3d.push(TempImpactLight3D {
            uuid,
            elapsed: 0.0,
            duration: duration.max(0.12),
            peak_intensity,
        });
    }

    fn animate_and_sync_3d_arena(&mut self, dt: f32, _ctx: &egui::Context, _viewport: egui::Rect) {
        // Hit-Stop (40–60ms) pauses 3D combat motion while camera shake & impact light flares keep pulsing!
        let sim_dt = if self.vfx.is_hit_stopped() { 0.0 } else { dt };
        self.arena_time += sim_dt;
        let t = self.arena_time;

        // Tick & decay ephemeral 3D impact PointLights
        let mut expired_lights = Vec::new();
        for light in &mut self.impact_lights_3d {
            light.elapsed += dt;
            let prog = (light.elapsed / light.duration).clamp(0.0, 1.0);
            let decay = (1.0 - prog).powf(2.2);
            if let Some(ent) = self.arena_world.entity_by_uuid(light.uuid) {
                if let Ok(mut lc) = self.arena_world.ecs.get::<&mut LightComponent>(ent) {
                    lc.intensity = light.peak_intensity * decay;
                }
                if let Ok(mut tr) = self.arena_world.ecs.get::<&mut Transform3D>(ent) {
                    tr.scale = Vec3::splat((0.02 + 0.34 * decay).max(0.01));
                    tr.rotation = Quat::from_rotation_y(light.elapsed * 14.0);
                }
            }
            if light.elapsed >= light.duration {
                expired_lights.push(light.uuid);
            }
        }
        for u in expired_lights {
            let _ = self.arena_world.despawn_by_uuid(u);
        }
        self.impact_lights_3d.retain(|l| l.elapsed < l.duration);

        // Rock-steady tabletop camera tilted steeper downward during matches (ZERO mouse sway!)
        // Keeps brief combat impact trauma shake & legendary push-in focus.
        let trauma = self.vfx.camera_trauma * self.vfx.camera_trauma;
        let shake_phase = self.arena_time + self.vfx.hit_stop_timer * 40.0;
        let shake_x = if trauma > 0.001 { (shake_phase * 62.0).sin() * trauma * 0.48 } else { 0.0 };
        let shake_y = if trauma > 0.001 { (shake_phase * 49.0).cos() * trauma * 0.32 } else { 0.0 };

        let mut goal_pos = if self.screen != AppScreen::Match {
            // Cinematic slow orbital showcase camera gliding over the live 3D PBR Eternum Arena!
            let orbit = t * 0.14;
            Vec3::new(
                orbit.sin() * 4.4,
                (self.match_cam_pos.y + 0.4) + (t * 0.35).cos() * 0.30,
                self.match_cam_pos.z + orbit.cos() * 1.6,
            )
        } else {
            // Fixed camera driven directly by the scene's `MainCamera` entity — ZERO mouse sway!
            self.match_cam_pos + Vec3::new(shake_x, shake_y, 0.0)
        };
        let mut goal_target = if self.screen != AppScreen::Match {
            Vec3::new(0.0, 0.55, 0.0)
        } else {
            self.match_cam_target + Vec3::new(shake_x * 0.25, 0.0, 0.0)
        };
        let mut goal_fov = if self.screen != AppScreen::Match {
            43.0_f32
        } else {
            self.match_cam_fov
        };
        if self.screen == AppScreen::Match {
            if let Some((focus_world, blend)) = self.vfx.sample_camera_push_in() {
                let cam_offset = (self.match_cam_pos - self.match_cam_target) * 0.58;
                let zoom_pos = focus_world + cam_offset;
                goal_pos = goal_pos.lerp(zoom_pos + Vec3::new(shake_x, shake_y, 0.0), blend * 0.36);
                goal_target = goal_target.lerp(focus_world + Vec3::new(0.0, 0.65, 0.0), blend * 0.48);
                goal_fov = (self.match_cam_fov - blend * 5.0).max(24.0);
            }
        }
        let smooth = if self.screen == AppScreen::Match {
            (dt * 9.5).min(1.0)
        } else {
            (dt * 5.2).min(1.0)
        };
        self.arena_camera.position = self.arena_camera.position.lerp(goal_pos, smooth);
        self.arena_camera.target = self.arena_camera.target.lerp(goal_target, (dt * 10.0).min(1.0));
        self.arena_camera.fov_degrees += (goal_fov - self.arena_camera.fov_degrees) * smooth;

        // Spin & levitate the central Eternum Arcane Rift Crystal & Sovereign Altars in real 3D,
        // and physically illuminate empty Celestial 3D rune plinths when placing a creature!
        let local_pid = self.local_player();
        let placing_creature = matches!(self.targeting, Some(TargetingMode::PlaceCreature { .. }));
        let human_plinths = self.board_plinths[local_pid as usize];
        for (_ent, (name, tr)) in self.arena_world.ecs.query_mut::<(&Name, &mut Transform3D)>() {
            if name.0 == "EternumRiftCrystal" {
                tr.position.y = 1.15 + (t * 2.1).sin() * 0.18;
                tr.rotation = Quat::from_euler(EulerRot::YXZ, t * 1.25, 0.15, 0.0);
            } else if name.0.starts_with("SovereignAltar_") {
                tr.position.y = 1.05 + (t * 1.8).cos() * 0.10;
                tr.rotation = Quat::from_euler(EulerRot::YXZ, -t * 0.8, 0.0, 0.0);
            }
        }
        let pulse = 0.85 + 0.25 * (t * 5.2).sin();
        for (_ent, (name, mesh)) in self.arena_world.ecs.query_mut::<(&Name, &mut MeshComponent)>() {
            if let Some(num_str) = name.0.strip_prefix("CelestialSlot_") {
                if let Ok(idx1) = num_str.parse::<usize>() {
                    let idx0 = idx1.saturating_sub(1);
                    let is_empty = idx0 < 7 && human_plinths[idx0].is_none();
                    if placing_creature && is_empty {
                        mesh.material_uri = Some("pbr://plinth_active".into());
                        mesh.base_color = [0.65 * pulse, 1.25 * pulse, 1.45 * pulse, 1.0];
                        mesh.metallic = 0.82;
                        mesh.roughness = 0.16;
                    } else {
                        mesh.material_uri = Some("pbr://plinth_celestial".into());
                        mesh.base_color = [1.0, 1.0, 1.0, 1.0];
                        mesh.metallic = 0.28;
                        mesh.roughness = 0.42;
                    }
                }
            }
        }

        // Sync LIVE SCULPTED 3D BEASTS on their EXACT assigned physical 3D obsidian board plinths!
        self.sync_board_plinths();
        let active_view = self.active_player_view();
        let mut active_ids: BTreeSet<EntityInstanceId> = BTreeSet::new();
        let mut base_slots_3d: HashMap<EntityInstanceId, Vec3> = HashMap::new();
        if let Some(ref view) = active_view {
            for (side_idx, player) in view.players.iter().enumerate() {
                let is_enemy = side_idx != local_pid as usize;
                for (slot_i, inst) in player.board.iter().enumerate() {
                    let plinth_idx = self
                        .plinth_of(inst.instance_id)
                        .map(|(_, p)| p)
                        .unwrap_or(slot_i.min(6));
                    base_slots_3d.insert(
                        inst.instance_id,
                        plinth_world_pos(plinth_idx, is_enemy),
                    );
                }
            }
        }

        let target_world_3d = |tr: TargetRef, map: &HashMap<EntityInstanceId, Vec3>| -> Vec3 {
            match tr {
                TargetRef::Entity(eid) => map.get(&eid).copied().unwrap_or(Vec3::new(0.0, 0.38, 0.0)),
                TargetRef::Sovereign(pid) => {
                    if pid == local_pid {
                        Vec3::new(0.0, 0.50, 4.4)
                    } else {
                        Vec3::new(0.0, 0.50, -4.4)
                    }
                }
            }
        };

        if let Some(ref view) = active_view {
            for (side_idx, player) in view.players.iter().enumerate() {
                let is_enemy = side_idx != local_pid as usize;
                for inst in &player.board {
                    active_ids.insert(inst.instance_id);
                    let home = base_slots_3d
                        .get(&inst.instance_id)
                        .copied()
                        .unwrap_or(Vec3::new(0.0, 0.38, 0.0));
                    let def = self.catalog.get_card(&inst.def_id).ok();
                    let rarity = def.map(|d| d.rarity).unwrap_or(Rarity::Common);
                    let base_scale = match rarity {
                        Rarity::Legendary => 1.32,
                        Rarity::Epic => 1.18,
                        Rarity::Rare => 1.08,
                        _ => 0.96,
                    };

                    // Track 3D emergence age (Card slams onto board -> Rotating Runic Seal + Light Pillar -> 3D Beast rises!)
                    let age = self.live_3d_spawn_age.entry(inst.instance_id).or_insert(0.0);
                    *age = (*age + sim_dt).min(10.0);
                    let beast_t = ((*age - 0.14) / 0.52).clamp(0.0, 1.0);
                    let emerge = Easing::EaseOutBack.sample(beast_t);
                    let emerge_y = (1.0 - beast_t) * -0.95;
                    let emerge_spin = (1.0 - beast_t) * std::f32::consts::TAU * 0.5;

                    // Update / fade 3D Card Base resting under the beast, 3D Rotating Runic Seal, and Summon Light Pillar!
                    if let Some(&card_uuid) = self.live_3d_card_bases.get(&inst.instance_id) {
                        if let Some(ent) = self.arena_world.entity_by_uuid(card_uuid) {
                            if let Ok(mut tr) = self.arena_world.ecs.get::<&mut Transform3D>(ent) {
                                tr.position = tr.position.lerp(
                                    Vec3::new(home.x, 0.40, home.z),
                                    (sim_dt * 12.0).min(1.0),
                                );
                            }
                        }
                    }
                    if let Some(&seal_uuid) = self.live_3d_summon_seals.get(&inst.instance_id) {
                        let seal_dur = if rarity == Rarity::Legendary { 1.35 } else { 0.92 };
                        if *age >= seal_dur {
                            let _ = self.arena_world.despawn_by_uuid(seal_uuid);
                            self.live_3d_summon_seals.remove(&inst.instance_id);
                        } else if let Some(ent) = self.arena_world.entity_by_uuid(seal_uuid) {
                            let st = (*age / seal_dur).clamp(0.0, 1.0);
                            let env = if st < 0.22 {
                                Easing::EaseOutCubic.sample(st / 0.22)
                            } else {
                                (1.0 - ((st - 0.22) / 0.78)).clamp(0.0, 1.0)
                            };
                            let max_diam = if rarity == Rarity::Legendary { 2.95 } else { 2.15 };
                            let diam = (0.35 + env * max_diam).max(0.05);
                            if let Ok(mut tr) = self.arena_world.ecs.get::<&mut Transform3D>(ent) {
                                tr.position = Vec3::new(home.x, 0.435, home.z);
                                tr.scale = Vec3::new(diam, 0.018, diam);
                                tr.rotation = Quat::from_rotation_y(
                                    t * (if rarity == Rarity::Legendary { 4.2 } else { 2.8 }),
                                );
                            }
                        }
                    }
                    if let Some(&pillar_uuid) = self.live_3d_summon_pillars.get(&inst.instance_id) {
                        let pillar_dur = if rarity == Rarity::Legendary { 1.05 } else { 0.72 };
                        if *age >= pillar_dur {
                            let _ = self.arena_world.despawn_by_uuid(pillar_uuid);
                            self.live_3d_summon_pillars.remove(&inst.instance_id);
                        } else if let Some(ent) = self.arena_world.entity_by_uuid(pillar_uuid) {
                            let pt = (*age / pillar_dur).clamp(0.0, 1.0);
                            let radius = (1.0 - pt) * (if rarity == Rarity::Legendary { 0.92 } else { 0.65 });
                            if let Ok(mut tr) = self.arena_world.ecs.get::<&mut Transform3D>(ent) {
                                tr.position = Vec3::new(home.x, 1.85, home.z);
                                tr.scale = Vec3::new(radius.max(0.02), 3.4, radius.max(0.02));
                                tr.rotation = Quat::from_rotation_y(t * 5.0);
                            }
                        }
                    }

                    // Compute REAL 3D PHYSICAL LUNGE + independent articulated skeletal state (Idle/Summon/Windup/Strike/Hit)!
                    let is_ranged_caster = def.is_some_and(|d| pick_beast_3d_mesh(d) == "builtin://beast_seraph");
                    let mut lunge_delta = Vec3::ZERO;
                    let mut lunge_jump_y = 0.0_f32;
                    let mut lunge_pitch = 0.0_f32;
                    let mut lunge_scale = 1.0_f32;
                    let mut attack_state: Option<BeastAnimState> = None;
                    for l in &self.vfx.lunges {
                        if l.attacker == TargetRef::Entity(inst.instance_id) {
                            let u = (l.elapsed / l.duration.max(0.01)).clamp(0.0, 1.0);
                            attack_state = Some(if u < 0.28 {
                                BeastAnimState::Windup
                            } else {
                                BeastAnimState::Strike
                            });
                            if is_ranged_caster {
                                // Ranged Seraph elevates heroically & leans forward channeling golden solar beam!
                                let arc = (u * std::f32::consts::PI).sin();
                                lunge_jump_y = arc * 0.95;
                                lunge_pitch = 0.25 * arc;
                                lunge_scale = 1.0 + 0.16 * arc;
                            } else {
                                let dst = target_world_3d(l.target, &base_slots_3d);
                                let dir = dst - home;
                                if u < 0.28 {
                                    let k = Easing::EaseOutCubic.sample(u / 0.28);
                                    lunge_delta = dir * (-0.18 * k);
                                    lunge_pitch = -0.25 * k;
                                    lunge_scale = 1.0 + 0.08 * k;
                                } else if u < 0.52 {
                                    let k = ((u - 0.28) / 0.24).powi(2);
                                    lunge_delta = dir * (-0.18 + 1.00 * k);
                                    lunge_jump_y = (k * std::f32::consts::PI).sin() * 1.25;
                                    lunge_pitch = 0.42 * k;
                                    lunge_scale = 1.08 + 0.24 * k;
                                } else {
                                    let k = Easing::EaseOutBack.sample(((u - 0.52) / 0.48).clamp(0.0, 1.0));
                                    lunge_delta = dir * (0.82 * (1.0 - k));
                                    lunge_jump_y = ((1.0 - k) * std::f32::consts::PI).sin() * 0.45;
                                    lunge_pitch = 0.42 * (1.0 - k);
                                    lunge_scale = 1.32 - 0.32 * k;
                                }
                            }
                        }
                    }

                    // Impact recoil + white flash on damaged 3D beast!
                    let hit_flash = self.vfx.hit_flash_for(TargetRef::Entity(inst.instance_id));
                    let recoil_z = if hit_flash > 0.05 {
                        (if is_enemy { -0.45 } else { 0.45 }) * hit_flash
                    } else {
                        0.0
                    };
                    let breath = ((t * 2.8) + (inst.instance_id as f32 * 1.3)).sin() * 0.04;
                    let target_pos = home + lunge_delta + Vec3::new(0.0, 0.06 + emerge_y + lunge_jump_y, recoil_z);
                    let facing_yaw = if is_enemy { 0.0 } else { std::f32::consts::PI };
                    let sway_yaw = (t * 1.15 + inst.instance_id as f32).sin() * 0.14;
                    let pitch_sign = if is_enemy { 1.0 } else { -1.0 };

                    let tint_col = if hit_flash > 0.15 {
                        [1.8, 1.8, 1.8, 1.0]
                    } else if inst.is_frozen() {
                        [0.45, 0.85, 1.0, 1.0]
                    } else if inst.has_shield() {
                        [0.72, 0.96, 1.0, 1.0]
                    } else if inst.is_stealthed() {
                        [0.55, 0.58, 0.72, 0.75]
                    } else {
                        [1.0, 1.0, 1.0, 1.0]
                    };

                    if let Some(&world_uuid) = self.live_3d_entities.get(&inst.instance_id) {
                        // Drive independent articulated skeletal animation state (`Summon`/`Windup`/`Strike`/`Hit`/`Idle`)!
                        let desired_state = if let Some(ast) = attack_state {
                            ast
                        } else if hit_flash > 0.18 {
                            BeastAnimState::Hit
                        } else if *age < 0.75 {
                            BeastAnimState::Summon
                        } else {
                            BeastAnimState::Idle
                        };
                        if let Some(live_rig) = self.live_3d_rigs.get_mut(&inst.instance_id) {
                            if live_rig.state != desired_state {
                                live_rig.state = desired_state;
                                live_rig.state_time = 0.0;
                            } else {
                                live_rig.state_time += sim_dt;
                            }
                        }
                        if let Some(ent) = self.arena_world.entity_by_uuid(world_uuid) {
                            if let Ok(mut tr) = self.arena_world.ecs.get::<&mut Transform3D>(ent) {
                                tr.position = if lunge_delta.length_squared() > 0.001 || beast_t < 1.0 {
                                    target_pos
                                } else {
                                    tr.position.lerp(target_pos, (dt * 12.0).min(1.0))
                                };
                                tr.rotation = Quat::from_euler(
                                    EulerRot::YXZ,
                                    facing_yaw + sway_yaw + emerge_spin,
                                    lunge_pitch * pitch_sign,
                                    0.0,
                                );
                                let s = base_scale * emerge.max(0.04) * lunge_scale;
                                tr.scale = Vec3::new(s, s * (1.0 + breath), s);
                                self.live_3d_world_pos.insert(inst.instance_id, tr.position);
                            }
                            if let Ok(mut mc) = self.arena_world.ecs.get::<&mut MeshComponent>(ent) {
                                mc.base_color = tint_col;
                            }
                        }
                    } else {
                        // 1. Place the PHYSICAL TEXTURED 3D CARD PEDESTAL flat onto the 3D obsidian board slot!
                        let card_col = match rarity {
                            Rarity::Legendary => [1.0, 0.84, 0.28, 1.0],
                            Rarity::Epic => [0.76, 0.42, 0.98, 1.0],
                            _ if !is_enemy => [0.85, 0.70, 0.30, 1.0],
                            _ => [0.78, 0.16, 0.24, 1.0],
                        };
                        let card_mat_key = format!("card3d://{}", inst.def_id);
                        if !self.renderer.has_material(&card_mat_key) {
                            if let Some(d) = def {
                                self.pending_3d_card_uploads.push((card_mat_key.clone(), d.clone()));
                            }
                        }
                        let mut card_bp = EntityBlueprint::new(format!("LiveCardBase3D_{}", inst.instance_id));
                        card_bp.transform = Transform3D::from_xyz(home.x, 0.40, home.z);
                        card_bp.transform.scale = Vec3::new(1.28, 0.05, 1.68);
                        let mut card_mesh = MeshComponent::primitive("builtin://cube", [1.0, 1.0, 1.0, 1.0]);
                        card_mesh.material_uri = Some(card_mat_key);
                        card_mesh.metallic = 0.38;
                        card_mesh.roughness = 0.24;
                        card_bp.mesh = Some(card_mesh);
                        let card_uuid = card_bp.uuid;
                        let _ = self.arena_world.spawn_blueprint(&card_bp);
                        self.live_3d_card_bases.insert(inst.instance_id, card_uuid);

                        // 2. Erupt a glowing 3D Summon Light Pillar with dynamic 3D PointLight + GPU particles!
                        let mut pil_bp = EntityBlueprint::new(format!("SummonPillar3D_{}", inst.instance_id));
                        pil_bp.transform = Transform3D::from_xyz(home.x, 1.85, home.z);
                        pil_bp.transform.scale = Vec3::new(0.65, 3.4, 0.65);
                        let mut pil_mesh = MeshComponent::primitive("builtin://crystal", card_col);
                        pil_mesh.metallic = 0.9;
                        pil_mesh.roughness = 0.08;
                        pil_bp.mesh = Some(pil_mesh);
                        pil_bp.particle_emitter = Some(if !is_enemy {
                            ParticleEmitterComponent::sparks()
                        } else {
                            ParticleEmitterComponent::fire()
                        });
                        pil_bp.light = Some(LightComponent {
                            kind: LightKind::Point,
                            color: [card_col[0], card_col[1], card_col[2]],
                            intensity: if rarity == Rarity::Legendary { 8.5 } else { 5.5 },
                            shadows: false,
                        });
                        let pil_uuid = pil_bp.uuid;
                        let _ = self.arena_world.spawn_blueprint(&pil_bp);
                        self.live_3d_summon_pillars.insert(inst.instance_id, pil_uuid);

                        // 2b. Spawn a Rotating 3D Runic Summon Seal disc textured with `pbr://vfx_rune_ring`!
                        let mut seal_bp = EntityBlueprint::new(format!("SummonSeal3D_{}", inst.instance_id));
                        seal_bp.transform = Transform3D::from_xyz(home.x, 0.435, home.z);
                        seal_bp.transform.scale = Vec3::new(0.4, 0.018, 0.4);
                        let mut seal_mesh = MeshComponent::primitive(
                            "builtin://cube",
                            [card_col[0] * 1.35, card_col[1] * 1.35, card_col[2] * 1.35, 1.0],
                        );
                        seal_mesh.material_uri = Some("pbr://vfx_rune_ring".into());
                        seal_mesh.metallic = 0.9;
                        seal_mesh.roughness = 0.08;
                        seal_bp.mesh = Some(seal_mesh);
                        let seal_uuid = seal_bp.uuid;
                        let _ = self.arena_world.spawn_blueprint(&seal_bp);
                        self.live_3d_summon_seals.insert(inst.instance_id, seal_uuid);

                        // 3. Spawn the ARTICULATED GPU-SKINNED 3D BEAST (auto-loading `assets/models/<card_id>.glb`
                        //    or `assets/models/<archetype>.glb` when present, else 7-bone procedural dark-fantasy rig)!
                        let archetype = def
                            .map(BeastRigLibrary::archetype_for_card)
                            .unwrap_or("paladin");
                        let rig = self.beast_rigs.resolve_rig(&inst.def_id, archetype);
                        let skinned_uri = format!("beast_inst://{}", inst.instance_id);
                        self.pending_3d_rig_uploads
                            .push((skinned_uri.clone(), rig.clone()));
                        self.live_3d_rigs.insert(
                            inst.instance_id,
                            LiveRigInstance {
                                uri: skinned_uri.clone(),
                                rig,
                                state: BeastAnimState::Summon,
                                state_time: 0.0,
                            },
                        );

                        let mut bp = EntityBlueprint::new(format!("LiveBeast3D_{}", inst.instance_id));
                        bp.transform = Transform3D::from_xyz(home.x, home.y - 0.85, home.z);
                        bp.transform.rotation = Quat::from_rotation_y(facing_yaw);
                        bp.transform.scale = Vec3::splat(0.04);
                        let mut mesh = MeshComponent::primitive(skinned_uri, tint_col);
                        mesh.metallic = 0.55;
                        mesh.roughness = 0.28;
                        bp.mesh = Some(mesh);

                        if matches!(rarity, Rarity::Epic | Rarity::Legendary) || inst.has_shield() {
                            bp.particle_emitter = Some(if !is_enemy {
                                ParticleEmitterComponent::sparks()
                            } else {
                                ParticleEmitterComponent::fire()
                            });
                            bp.light = Some(LightComponent {
                                kind: LightKind::Point,
                                color: if inst.has_shield() {
                                    [0.35, 0.85, 1.0]
                                } else if !is_enemy {
                                    [1.0, 0.84, 0.35]
                                } else {
                                    [0.98, 0.22, 0.26]
                                },
                                intensity: if rarity == Rarity::Legendary { 3.6 } else { 2.4 },
                                shadows: false,
                            });
                        }
                        bp.tag = Some("Live3DCreature".into());
                        let spawned_uuid = bp.uuid;
                        let _ = self.arena_world.spawn_blueprint(&bp);
                        self.live_3d_entities.insert(inst.instance_id, spawned_uuid);
                        self.live_3d_world_pos.insert(inst.instance_id, home);
                    }
                }
            }
        }

        // Transition leaving/killed 3D beasts into articulated `Death` collapse animation before despawning!
        let stale: Vec<(EntityInstanceId, uuid::Uuid)> = self
            .live_3d_entities
            .iter()
            .filter(|(eid, _)| !active_ids.contains(eid))
            .map(|(&eid, &u)| (eid, u))
            .collect();
        for (eid, u) in stale {
            self.live_3d_entities.remove(&eid);
            let card_u = self.live_3d_card_bases.remove(&eid);
            if let Some(pu) = self.live_3d_summon_pillars.remove(&eid) {
                let _ = self.arena_world.despawn_by_uuid(pu);
            }
            if let Some(su) = self.live_3d_summon_seals.remove(&eid) {
                let _ = self.arena_world.despawn_by_uuid(su);
            }
            self.live_3d_spawn_age.remove(&eid);
            self.live_3d_world_pos.remove(&eid);
            if let Some(live_rig) = self.live_3d_rigs.remove(&eid) {
                self.dying_3d_beasts.push(DyingBeast3D {
                    uri: live_rig.uri,
                    entity_uuid: u,
                    card_uuid: card_u,
                    rig: live_rig.rig,
                    elapsed: 0.0,
                    duration: 0.55,
                });
            } else {
                let _ = self.arena_world.despawn_by_uuid(u);
                if let Some(cu) = card_u {
                    let _ = self.arena_world.despawn_by_uuid(cu);
                }
            }
        }

        // Tick dying 3D beasts playing articulated `Death` clip, then despawn & free GPU skin buffers cleanly
        let mut finished_deaths = Vec::new();
        for (idx, dying) in self.dying_3d_beasts.iter_mut().enumerate() {
            dying.elapsed += sim_dt;
            let prog = (dying.elapsed / dying.duration).clamp(0.0, 1.0);
            if let Some(ent) = self.arena_world.entity_by_uuid(dying.entity_uuid) {
                if let Ok(mut mc) = self.arena_world.ecs.get::<&mut MeshComponent>(ent) {
                    let fade = (1.0 - prog * 0.75).max(0.15);
                    mc.base_color = [fade * 1.15, fade * 0.45, fade * 0.45, 1.0];
                }
            }
            if dying.elapsed >= dying.duration {
                finished_deaths.push(idx);
            }
        }
        for idx in finished_deaths.into_iter().rev() {
            let dying = self.dying_3d_beasts.remove(idx);
            let _ = self.arena_world.despawn_by_uuid(dying.entity_uuid);
            if let Some(cu) = dying.card_uuid {
                let _ = self.arena_world.despawn_by_uuid(cu);
            }
            self.pending_3d_rig_removals.push(dying.uri);
        }
        self.arena_world.propagate_transforms();
    }

    fn start_new_match(&mut self) {
        if self.decks.is_empty() {
            return;
        }
        self.leave_online_session();
        self.reset_arena_visuals_for_new_session();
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
                self.session = MatchSession::OfflineBot;
                self.engine = Some(eng);
                self.bot = RuleBot::new(self.bot_difficulty);
                self.bot_rng = DeterministicRng::from_seed(seed ^ 0xA5A5_5555);
                self.bot_think_timer = 0.55;
                self.cmd_counter = 0;
                self.mulligan_marks.clear();
                self.targeting = None;
                self.board_plinths = [[None; 7]; 2];
                self.pending_human_plinth = None;
                self.entity_rects.clear();
                self.vfx = CcgVfxEngine::default();
                self.last_replay_saved = None;
                self.turn_clock = TurnClockState {
                    remaining_seconds: self.ruleset.turn_clock_seconds as f32,
                    total_seconds: self.ruleset.turn_clock_seconds as f32,
                    is_reaction_window: false,
                    is_own_turn: true,
                };
                self.vfx.push_floating_log(
                    format!("{} vs {}", p_deck.name, b_deck.name),
                    false,
                );
                self.show_banner(
                    "MULLIGAN — Elige tus cartas iniciales",
                    egui::Color32::from_rgb(245, 200, 82),
                    2.2,
                );
                self.play_dark_sfx(DarkSfx::CardDraw);
                if self.sound_enabled && !self.music_started {
                    self.start_adaptive_soundtrack();
                }
                // Opening Sovereign voice duel banter (non-overlapping queue + optional .ogg/.wav override)
                let p_sov = p_deck.sovereign_id.clone();
                let b_sov = b_deck.sovereign_id.clone();
                let (p_open, b_open) = (
                    sovereign_quote(&p_sov, "intro"),
                    sovereign_quote(&b_sov, "intro"),
                );
                self.queue_sovereign_voice(&p_sov, "intro", p_open, 3.2, VoicePriority::Normal);
                self.queue_sovereign_voice(&b_sov, "intro", b_open, 3.2, VoicePriority::Normal);
                self.screen = AppScreen::Match;
            }
            Err(e) => {
                self.show_banner(
                    &format!("Error: {e}"),
                    egui::Color32::from_rgb(248, 113, 113),
                    3.0,
                );
            }
        }
    }

    fn start_adaptive_soundtrack(&mut self) {
        let base = self.audio_root.join("music/eternum_stem_base.wav");
        let perc = self.audio_root.join("music/eternum_stem_percussion.wav");
        let lead = self.audio_root.join("music/eternum_stem_lead.wav");
        let ok = self.audio.start_adaptive_music_stems(
            &base.to_string_lossy(),
            &perc.to_string_lossy(),
            &lead.to_string_lossy(),
        );
        if !ok {
            self.audio.start_ambient_music(AmbientMusicMood::Dungeon);
        }
        self.music_started = true;
    }

    fn play_dark_sfx(&mut self, cue: DarkSfx) {
        if !self.sound_enabled {
            return;
        }
        let (rel_path, bus, volume, jitter, fallback) = cue.spec();
        let full_path = self.audio_root.join(rel_path);
        if !self.audio.play_audio_file_pitched(
            &full_path.to_string_lossy(),
            bus,
            volume,
            jitter,
        ) {
            self.audio.play_procedural(fallback, volume);
        }
    }

    fn queue_sovereign_voice(
        &mut self,
        sovereign_id: &str,
        event_tag: &str,
        quote: impl Into<String>,
        duration_secs: f32,
        priority: VoicePriority,
    ) {
        let voices_dir = self.audio_root.join("voices");
        let ogg = voices_dir.join(format!("{sovereign_id}_{event_tag}.ogg"));
        let wav = voices_dir.join(format!("{sovereign_id}_{event_tag}.wav"));
        let clip_uri = if ogg.is_file() {
            ogg.to_string_lossy().to_string()
        } else if wav.is_file() {
            wav.to_string_lossy().to_string()
        } else {
            String::new()
        };
        self.audio.enqueue_voice_cue(VoiceCueRequest {
            cue_id: format!("{sovereign_id}|{event_tag}"),
            clip_uri,
            subtitle_key: quote.into(),
            duration_secs,
            priority,
            volume: 0.95,
        });
    }

    fn paint_sovereign_voice_subtitle(&self, ctx: &egui::Context, full_rect: egui::Rect) {
        if !self.accessibility.subtitles_enabled {
            return;
        }
        let Some((ref cue, elapsed)) = self.audio.director.active_voice else {
            return;
        };
        let dur = cue.duration_secs.max(0.5);
        let fade_in = (elapsed / 0.22).clamp(0.0, 1.0);
        let fade_out = ((dur - elapsed) / 0.45).clamp(0.0, 1.0);
        let alpha_f = (fade_in * fade_out).clamp(0.0, 1.0);
        if alpha_f <= 0.02 {
            return;
        }
        let alpha = (alpha_f * 245.0) as u8;
        let sov_id = cue.cue_id.split('|').next().unwrap_or("");
        let speaker = short_sovereign_name(sov_id);
        let is_legion = sov_id.contains("malachar") || sov_id.starts_with("leg_");
        let accent = if is_legion {
            egui::Color32::from_rgba_unmultiplied(244, 88, 98, alpha)
        } else {
            egui::Color32::from_rgba_unmultiplied(245, 206, 98, alpha)
        };
        let text_col = egui::Color32::from_rgba_unmultiplied(242, 238, 228, alpha);
        let bg_col = egui::Color32::from_rgba_unmultiplied(10, 13, 22, (alpha_f * 212.0) as u8);

        let fg = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("sovereign_voice_subtitle"),
        ));
        let center = egui::pos2(full_rect.center().x, full_rect.min.y + 132.0);
        let plaque_w = (cue.subtitle_key.chars().count() as f32 * 7.6 + 150.0).clamp(320.0, 660.0);
        let box_r = egui::Rect::from_center_size(center, egui::vec2(plaque_w, 44.0));
        fg.rect_filled(box_r, 12.0, bg_col);
        fg.rect_stroke(box_r, 12.0, egui::Stroke::new(1.5_f32, accent));
        fg.text(
            egui::pos2(center.x, box_r.min.y + 13.0),
            egui::Align2::CENTER_CENTER,
            format!("◈ {speaker} ◈"),
            egui::FontId::proportional(11.0),
            accent,
        );
        fg.text(
            egui::pos2(center.x, box_r.min.y + 30.0),
            egui::Align2::CENTER_CENTER,
            format!("«{}»", cue.subtitle_key),
            egui::FontId::proportional(13.5),
            text_col,
        );
    }

    fn show_banner(&mut self, msg: &str, color: egui::Color32, secs: f32) {
        self.banner_msg = Some((msg.to_string(), color, secs, secs));
    }

    /// Synchronizes persistent physical 3D plinth occupancy (`0..=6`) with active match boards.
    /// Creatures stay permanently anchored to their chosen/assigned plinth until they leave the board.
    fn sync_board_plinths(&mut self) {
        let Some(view) = self.active_player_view() else {
            return;
        };
        let local_pid = self.local_player() as usize;
        const CENTER_OUT_ORDER: [usize; 7] = [3, 2, 4, 1, 5, 0, 6];
        for (side_idx, player) in view.players.iter().enumerate().take(2) {
            // 1. Free plinths whose creature has died or left the board (without shifting survivors!)
            for slot in &mut self.board_plinths[side_idx] {
                if let Some(eid) = *slot {
                    if !player.board.iter().any(|c| c.instance_id == eid) {
                        *slot = None;
                    }
                }
            }
            // 2. Assign newly summoned creatures to their chosen plinth (local) or next center-out free plinth
            for inst in &player.board {
                let already_placed = self.board_plinths[side_idx]
                    .iter()
                    .any(|&s| s == Some(inst.instance_id));
                if already_placed {
                    continue;
                }
                let chosen = if side_idx == local_pid {
                    if let Some(p) = self.pending_human_plinth.take() {
                        if p < 7 && self.board_plinths[side_idx][p].is_none() {
                            Some(p)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
                .or_else(|| {
                    CENTER_OUT_ORDER
                        .into_iter()
                        .find(|&p| self.board_plinths[side_idx][p].is_none())
                });
                if let Some(p) = chosen {
                    self.board_plinths[side_idx][p] = Some(inst.instance_id);
                }
            }
        }
    }

    fn plinth_of(&self, eid: EntityInstanceId) -> Option<(usize, usize)> {
        for (side_idx, row) in self.board_plinths.iter().enumerate() {
            if let Some(p) = row.iter().position(|&s| s == Some(eid)) {
                return Some((side_idx, p));
            }
        }
        None
    }

    /// Maps a chosen physical plinth (`0..=6`) to the matching left-to-right `board_position` index in `RuleEngine`.
    fn board_insert_index_for_plinth(&self, plinth_idx: usize) -> usize {
        let local_idx = self.local_player() as usize;
        let occupied_left = (0..plinth_idx.min(7))
            .filter(|&k| self.board_plinths[local_idx][k].is_some())
            .count();
        let cur_len = self
            .active_player_view()
            .and_then(|v| v.players.get(local_idx).map(|p| p.board.len()))
            .unwrap_or(0);
        occupied_left.min(cur_len)
    }

    fn has_any_legal_target_for_filter(&self, view: &PlayerView, filter: TargetFilter) -> bool {
        let enemy_board = &view.players[self.rival_player() as usize].board;
        let my_board = &view.players[self.local_player() as usize].board;
        match filter {
            TargetFilter::AnyEnemy | TargetFilter::AnyCharacter | TargetFilter::AnyAlly => true,
            TargetFilter::EnemyCreature => enemy_board.iter().any(|c| !c.is_stealthed()),
            TargetFilter::FriendlyCreature => !my_board.is_empty(),
            TargetFilter::AnyCreature => {
                !my_board.is_empty() || enemy_board.iter().any(|c| !c.is_stealthed())
            }
            _ => false,
        }
    }

    fn target_pos(&self, target: TargetRef) -> egui::Pos2 {
        let local = self.local_player();
        match target {
            TargetRef::Sovereign(pid) => self
                .sovereign_rects
                .get(pid as usize)
                .and_then(|r| *r)
                .map(|r| r.center())
                .unwrap_or(egui::pos2(720.0, if pid == local { 640.0 } else { 115.0 })),
            TargetRef::Entity(eid) => {
                if let Some(r) = self.entity_rects.get(&eid) {
                    return r.center();
                }
                if let Some((side_idx, plinth_idx)) = self.plinth_of(eid) {
                    let vp = self.arena_camera.view_projection();
                    let wpos = plinth_world_pos(plinth_idx, side_idx != local as usize);
                    if let Some(sp) = project_world_to_screen(vp, wpos, self.last_viewport) {
                        return sp;
                    }
                }
                self.last_viewport.center()
            }
        }
    }

    fn speed_mult(&self) -> f32 {
        match self.anim_speed {
            AnimationSpeedMode::Full => 1.0,
            AnimationSpeedMode::Fast => 1.75,
            AnimationSpeedMode::ReducedMotion | AnimationSpeedMode::Competitive => 2.4,
        }
    }

    fn submit_command(&mut self, actor: PlayerId, command: RuleCommand) -> bool {
        match &self.session {
            MatchSession::OnlineSpectator { .. } | MatchSession::ReplayPlayback { .. } => {
                return false;
            }
            MatchSession::OnlineHost {
                client, last_view, ..
            }
            | MatchSession::OnlineClient {
                client, last_view, ..
            } => {
                let Some(view) = last_view.as_ref() else {
                    return false;
                };
                self.cmd_counter += 1;
                let env = RuleCommandEnvelope {
                    command_id: format!("net_{}_{}", actor, self.cmd_counter),
                    match_id: view.match_id.clone(),
                    expected_state_version: Some(view.state_version),
                    actor,
                    command,
                };
                self.targeting = None;
                let sent = client.send(ClientWireMessage::SendCommand(env));
                if !sent {
                    self.pending_human_plinth = None;
                    self.show_banner(
                        self.tr("Sin conexión al servidor", "Disconnected from server"),
                        egui::Color32::from_rgb(248, 113, 113),
                        2.0,
                    );
                }
                return sent;
            }
            MatchSession::OfflineBot => {}
        }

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
                self.pending_human_plinth = None;
                if actor == self.local_player() {
                    self.show_banner(
                        &format!("{err}"),
                        egui::Color32::from_rgb(248, 113, 113),
                        1.8,
                    );
                    self.play_dark_sfx(DarkSfx::CardHover);
                }
                false
            }
        }
    }

    fn process_rule_events(&mut self, events: &[RuleEvent]) {
        self.sync_board_plinths();
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let snapshot_view = self.active_player_view();
        let mult = self.speed_mult();
        for ev in events {
            match &ev.kind {
                RuleEventKind::TurnStarted {
                    turn_number,
                    player,
                    current_energy,
                    ..
                } => {
                    let is_mine = *player == local_pid;
                    self.turn_clock = TurnClockState {
                        remaining_seconds: self.ruleset.turn_clock_seconds as f32,
                        total_seconds: self.ruleset.turn_clock_seconds as f32,
                        is_reaction_window: false,
                        is_own_turn: is_mine,
                    };
                    self.show_banner(
                        &format!(
                            "{} — TURNO {turn_number} ({current_energy}⚡)",
                            if is_mine { "TU TURNO" } else { "TURNO DEL RIVAL" }
                        ),
                        if is_mine {
                            egui::Color32::from_rgb(255, 214, 92)
                        } else {
                            egui::Color32::from_rgb(248, 113, 113)
                        },
                        1.45,
                    );
                    self.play_dark_sfx(DarkSfx::ManaGain);
                }
                RuleEventKind::CardDrawn { player, .. } => {
                    self.play_dark_sfx(DarkSfx::CardDraw);
                    let deck_p = self
                        .deck_rects
                        .get(*player as usize)
                        .and_then(|r| *r)
                        .map(|r| r.center())
                        .unwrap_or(egui::pos2(1320.0, if *player == 0 { 720.0 } else { 140.0 }));
                    let hand_p = egui::pos2(720.0, if *player == 0 { 780.0 } else { 40.0 });
                    self.vfx.spawn_flying_card(FlyingCardAnim {
                        title: String::new(),
                        cost: 0,
                        rarity: Rarity::Common,
                        is_card_back: true,
                        start: deck_p,
                        end: hand_p,
                        elapsed: 0.0,
                        duration: 0.42 / mult,
                        hold_center: false,
                        burst_color: None,
                        burst_done: true,
                    });
                }
                RuleEventKind::CardPlayed {
                    player,
                    instance_id,
                    def_id,
                    energy_spent,
                } => {
                    let is_enemy = *player == rival_pid;
                    let name = pretty_card_name(def_id);
                    let def = self.catalog.get_card(def_id).ok();
                    let rarity = def.map(|d| d.rarity).unwrap_or(Rarity::Common);
                    let start = egui::pos2(
                        self.last_viewport.center().x,
                        if is_enemy { 50.0 } else { self.last_viewport.max.y - 100.0 },
                    );
                    let end = if let Some((side_idx, plinth_idx)) = self.plinth_of(*instance_id) {
                        let vp = self.arena_camera.view_projection();
                        project_world_to_screen(
                            vp,
                            plinth_world_pos(plinth_idx, side_idx == rival_pid as usize),
                            self.last_viewport,
                        )
                        .unwrap_or(egui::pos2(
                            self.last_viewport.center().x,
                            if is_enemy { 285.0 } else { 495.0 },
                        ))
                    } else {
                        egui::pos2(
                            self.last_viewport.center().x,
                            if is_enemy { 285.0 } else { 495.0 },
                        )
                    };
                    let burst_col = if is_enemy {
                        egui::Color32::from_rgb(248, 86, 98)
                    } else {
                        egui::Color32::from_rgb(255, 212, 82)
                    };
                    self.vfx.spawn_flying_card(FlyingCardAnim {
                        title: name.clone(),
                        cost: *energy_spent,
                        rarity,
                        is_card_back: false,
                        start,
                        end,
                        elapsed: 0.0,
                        duration: (if is_enemy { 0.88 } else { 0.45 }) / mult,
                        hold_center: is_enemy,
                        burst_color: Some(burst_col),
                        burst_done: false,
                    });
                    let is_spell_like = def
                        .is_some_and(|d| matches!(d.card_type, CardType::Spell | CardType::Reaction));
                    self.vfx
                        .push_floating_log(format!("{name} ({energy_spent}⚡)"), is_enemy);
                    self.play_dark_sfx(if is_spell_like {
                        DarkSfx::SpellCast
                    } else {
                        DarkSfx::CardPlace
                    });
                }
                RuleEventKind::CreatureSummoned {
                    player,
                    instance_id,
                    def_id,
                    ..
                } => {
                    let pos = self.target_pos(TargetRef::Entity(*instance_id));
                    let is_leg = self
                        .catalog
                        .get_card(def_id)
                        .is_ok_and(|d| d.rarity == Rarity::Legendary);
                    let is_legion = def_id.starts_with("leg_");
                    let col = if is_leg {
                        egui::Color32::from_rgb(255, 224, 92)
                    } else if *player == local_pid {
                        egui::Color32::from_rgb(245, 198, 72)
                    } else {
                        egui::Color32::from_rgb(245, 62, 76)
                    };
                    // Epic Summon Ritual: vertical beam + 3D rotating runic seal + dynamic 3D PointLight + Legendary Camera Push-In!
                    self.vfx.spawn_summon_ritual(pos, col, is_leg);
                    self.vfx
                        .spawn_popup(pos, pretty_card_name(def_id), col, is_leg);
                    let wpos = self.target_world_pos_3d(TargetRef::Entity(*instance_id));
                    let light_rgb = if is_leg {
                        [1.0, 0.85, 0.35]
                    } else if is_legion {
                        [1.0, 0.25, 0.32]
                    } else {
                        [0.95, 0.80, 0.36]
                    };
                    self.spawn_impact_light_3d(
                        wpos,
                        light_rgb,
                        if is_leg { 13.0 } else { 7.0 },
                        if is_leg { 0.72 } else { 0.42 },
                    );
                    if is_leg {
                        self.vfx.trigger_camera_push_in(wpos, 0.85, 1.15);
                        self.vfx.trigger_hit_stop(0.042);
                        self.play_dark_sfx(DarkSfx::SummonLegendary);
                        let sov_id = snapshot_view
                            .as_ref()
                            .and_then(|v| v.players.get(*player as usize))
                            .map(|p| p.sovereign_id.clone())
                            .unwrap_or_else(|| "sov_aurelia".into());
                        let line = format!(
                            "¡{}, responde al llamado de Eternum!",
                            pretty_card_name(def_id)
                        );
                        self.queue_sovereign_voice(
                            &sov_id,
                            "legendary",
                            line,
                            3.0,
                            VoicePriority::High,
                        );
                    } else if is_legion {
                        self.play_dark_sfx(DarkSfx::SummonLegion);
                    }
                }
                RuleEventKind::AttackDeclared { attacker, target } => {
                    let a_pos = self.target_pos(*attacker);
                    let t_pos = self.target_pos(*target);
                    let (is_seraph, has_drain, has_poison, owner_pid) = match attacker {
                        TargetRef::Entity(eid) => {
                            let mut info = (false, false, false, local_pid);
                            if let Some(ref view) = snapshot_view {
                                for p in &view.players {
                                    if let Some(c) = p.board.iter().find(|c| c.instance_id == *eid) {
                                        let is_s = self
                                            .catalog
                                            .get_card(&c.def_id)
                                            .is_ok_and(|d| pick_beast_3d_mesh(d) == "builtin://beast_seraph");
                                        info = (
                                            is_s,
                                            c.keywords.contains(&Keyword::Drain),
                                            c.keywords.contains(&Keyword::Poison),
                                            p.id,
                                        );
                                    }
                                }
                            }
                            info
                        }
                        TargetRef::Sovereign(pid) => (false, false, false, *pid),
                    };

                    let impact_col = if has_poison {
                        egui::Color32::from_rgb(52, 235, 96)
                    } else if is_seraph {
                        egui::Color32::from_rgb(255, 224, 92)
                    } else {
                        egui::Color32::from_rgb(255, 92, 62)
                    };

                    // Ranged Seraph fires a radiant golden solar beam while elevating in 3D!
                    if is_seraph {
                        self.vfx.spawn_spell_bolt(a_pos, t_pos, impact_col);
                    }
                    // Drain launches a life-stealing emerald soul orb back from victim to Sovereign!
                    if has_drain {
                        let sov_pos = self.target_pos(TargetRef::Sovereign(owner_pid));
                        self.vfx
                            .spawn_spell_bolt(t_pos, sov_pos, egui::Color32::from_rgb(52, 224, 152));
                    }

                    self.vfx.trigger_lunge(
                        *attacker,
                        *target,
                        a_pos,
                        t_pos,
                        impact_col,
                        mult,
                    );
                    self.play_dark_sfx(if is_seraph {
                        DarkSfx::SpellCast
                    } else {
                        DarkSfx::HitLight
                    });
                }
                RuleEventKind::ReactionWindowOpened { responder, trigger } => {
                    if *responder == local_pid {
                        self.turn_clock = TurnClockState {
                            remaining_seconds: self.ruleset.reaction_clock_seconds as f32,
                            total_seconds: self.ruleset.reaction_clock_seconds as f32,
                            is_reaction_window: true,
                            is_own_turn: true,
                        };
                        self.show_banner(
                            &format!("¡VENTANA DE REACCIÓN! ({trigger:?})"),
                            egui::Color32::from_rgb(168, 85, 247),
                            2.2,
                        );
                        self.play_dark_sfx(DarkSfx::SpellCast);
                    }
                }
                RuleEventKind::ReactionPlayed {
                    responder, def_id, ..
                } => {
                    let name = pretty_card_name(def_id);
                    let pos = self.target_pos(TargetRef::Sovereign(*responder));
                    self.vfx
                        .spawn_shockwave(pos, 110.0, egui::Color32::from_rgb(168, 85, 247));
                    self.vfx
                        .spawn_burst(pos, egui::Color32::from_rgb(192, 132, 252), 34, 1.15);
                    self.show_banner(
                        &format!("¡REACCIÓN: {name}!"),
                        egui::Color32::from_rgb(192, 132, 252),
                        1.5,
                    );
                    self.vfx.push_floating_log(
                        format!("Reacción: {name}"),
                        *responder == rival_pid,
                    );
                    self.play_dark_sfx(DarkSfx::SpellCast);
                }
                RuleEventKind::DamagePrevented { target, amount, .. } => {
                    let pos = self.target_pos(*target);
                    let wpos = self.target_world_pos_3d(*target);
                    let cyan = egui::Color32::from_rgb(56, 189, 248);
                    self.vfx.spawn_shield_shatter(pos);
                    self.vfx.trigger_hit_stop(0.048);
                    self.spawn_impact_light_3d(wpos, [0.35, 0.88, 1.0], 10.0, 0.38);
                    self.vfx
                        .spawn_popup(pos, format!("ESCUDO -{amount}"), cyan, true);
                    self.play_dark_sfx(DarkSfx::ShieldBreak);
                }
                RuleEventKind::DamageDealt {
                    source,
                    target,
                    effective_amount,
                    ..
                } => {
                    if *effective_amount > 0 {
                        let t_pos = self.target_pos(*target);
                        let t_wpos = self.target_world_pos_3d(*target);
                        // Determine attacker archetype for differentiated impact VFX
                        let arch_tag = source
                            .and_then(|s| match s {
                                TargetRef::Entity(eid) => snapshot_view.as_ref().and_then(|view| {
                                    view.players.iter().find_map(|p| {
                                        p.board.iter().find(|c| c.instance_id == eid).map(|c| {
                                            if c.keywords.contains(&Keyword::Poison) {
                                                "poison"
                                            } else {
                                                match self
                                                    .catalog
                                                    .get_card(&c.def_id)
                                                    .map(pick_beast_3d_mesh)
                                                {
                                                    Ok("builtin://beast_seraph") => "seraph",
                                                    Ok("builtin://beast_reaper") => "reaper",
                                                    Ok("builtin://beast_behemoth") => "behemoth",
                                                    _ => "hit",
                                                }
                                            }
                                        })
                                    })
                                }),
                                TargetRef::Sovereign(_) => Some("radiant"),
                            })
                            .unwrap_or(if *effective_amount >= 5 { "heavy" } else { "hit" });

                        // If damage came from a spell/sovereign (no active melee lunge), fire a glowing SpellBolt!
                        if let Some(src) = source {
                            if !self.vfx.lunges.iter().any(|l| l.attacker == *src) {
                                let s_pos = self.target_pos(*src);
                                self.vfx.spawn_spell_bolt(
                                    s_pos,
                                    t_pos,
                                    egui::Color32::from_rgb(255, 130, 50),
                                );
                            }
                        }
                        self.vfx
                            .trigger_hit_flash(*target, (*effective_amount as f32 * 0.14).min(0.85));
                        let impact_col = match arch_tag {
                            "poison" => egui::Color32::from_rgb(68, 232, 102),
                            "seraph" | "radiant" => egui::Color32::from_rgb(255, 224, 96),
                            "reaper" => egui::Color32::from_rgb(220, 58, 128),
                            _ => egui::Color32::from_rgb(248, 62, 62),
                        };
                        self.vfx.spawn_archetype_impact(t_pos, arch_tag, impact_col);
                        self.spawn_impact_light_3d(
                            t_wpos,
                            [
                                impact_col.r() as f32 / 255.0,
                                impact_col.g() as f32 / 255.0,
                                impact_col.b() as f32 / 255.0,
                            ],
                            (5.5 + *effective_amount as f32 * 1.4).min(14.0),
                            0.36,
                        );
                        // Hit-Stop (45–60ms) on heavy hits & Sovereign strikes + dynamic Camera Push-In on lethal blows!
                        let is_sovereign = matches!(target, TargetRef::Sovereign(_));
                        let is_lethal_sovereign = match target {
                            TargetRef::Sovereign(pid) => self
                                .engine
                                .as_ref()
                                .and_then(|e| e.state.players.get(*pid as usize))
                                .is_some_and(|p| p.health <= 0),
                            _ => false,
                        };
                        if is_lethal_sovereign || (*effective_amount >= 5 && is_sovereign) {
                            self.vfx.trigger_hit_stop(0.060);
                            self.vfx.trigger_camera_push_in(t_wpos, 0.82, 0.90);
                        } else if *effective_amount >= 4 || is_sovereign {
                            self.vfx.trigger_hit_stop(0.048);
                        }
                        self.vfx.spawn_popup(
                            t_pos,
                            format!("-{effective_amount}"),
                            egui::Color32::from_rgb(255, 82, 82),
                            true,
                        );
                        if *effective_amount >= 5 || is_sovereign {
                            self.play_dark_sfx(DarkSfx::HitHeavy);
                        } else if *effective_amount >= 3 {
                            self.play_dark_sfx(DarkSfx::HitMedium);
                        } else {
                            self.play_dark_sfx(DarkSfx::HitLight);
                        }
                    }
                }
                RuleEventKind::Healed { target, amount } => {
                    if *amount > 0 {
                        let pos = self.target_pos(*target);
                        let green = egui::Color32::from_rgb(52, 211, 153);
                        self.vfx.spawn_shockwave(pos, 68.0, green);
                        self.vfx.spawn_burst(pos, green, 20, 0.75);
                        self.vfx.spawn_popup(pos, format!("+{amount} HP"), green, true);
                    }
                }
                RuleEventKind::DeathPrevented {
                    entity_id,
                    remaining_health,
                } => {
                    let pos = self.target_pos(TargetRef::Entity(*entity_id));
                    let gold = egui::Color32::from_rgb(255, 224, 92);
                    self.vfx.spawn_shockwave(pos, 105.0, gold);
                    self.vfx.spawn_burst(pos, gold, 36, 1.2);
                    self.vfx.spawn_popup(
                        pos,
                        format!("INMORTAL ({remaining_health} HP)"),
                        gold,
                        true,
                    );
                }
                RuleEventKind::CreatureDied {
                    owner,
                    entity_id,
                    def_id,
                } => {
                    let pos = self.target_pos(TargetRef::Entity(*entity_id));
                    let wpos = self.target_world_pos_3d(TargetRef::Entity(*entity_id));
                    self.vfx.spawn_archetype_impact(
                        pos,
                        "death",
                        egui::Color32::from_rgb(220, 38, 38),
                    );
                    self.vfx.trigger_hit_stop(0.042);
                    self.spawn_impact_light_3d(wpos, [0.95, 0.18, 0.28], 8.5, 0.36);
                    self.vfx.push_floating_log(
                        format!("KO: {}", pretty_card_name(def_id)),
                        *owner == rival_pid,
                    );
                    self.play_dark_sfx(DarkSfx::HitMedium);
                }
                RuleEventKind::SovereignPowerUsed { player, .. } => {
                    let s_pos = self.target_pos(TargetRef::Sovereign(*player));
                    let s_wpos = self.target_world_pos_3d(TargetRef::Sovereign(*player));
                    let other = if *player == local_pid { rival_pid } else { local_pid };
                    let col = if *player == local_pid {
                        egui::Color32::from_rgb(255, 215, 90)
                    } else {
                        egui::Color32::from_rgb(248, 68, 86)
                    };
                    self.spawn_impact_light_3d(
                        s_wpos,
                        if *player == local_pid { [1.0, 0.85, 0.32] } else { [1.0, 0.24, 0.32] },
                        11.5,
                        0.48,
                    );
                    self.vfx.spawn_spell_bolt(
                        s_pos,
                        self.target_pos(TargetRef::Sovereign(other)),
                        col,
                    );
                    self.vfx.push_floating_log(
                        "Poder de Soberano",
                        *player == rival_pid,
                    );
                    self.play_dark_sfx(DarkSfx::SovereignPower);
                    let sov_id = snapshot_view
                        .as_ref()
                        .and_then(|v| v.players.get(*player as usize))
                        .map(|p| p.sovereign_id.clone())
                        .unwrap_or_else(|| "sov_aurelia".into());
                    self.queue_sovereign_voice(
                        &sov_id,
                        "power",
                        sovereign_quote(&sov_id, "power"),
                        2.8,
                        VoicePriority::Normal,
                    );
                }
                RuleEventKind::MatchEnded { outcome } => {
                    self.play_dark_sfx(DarkSfx::VictoryFanfare);
                    let (winner_pid, tag) = match outcome {
                        MatchOutcome::Winner { player, .. } => (*player, "victory"),
                        MatchOutcome::Draw { .. } => (local_pid, "victory"),
                    };
                    let sov_id = snapshot_view
                        .as_ref()
                        .and_then(|v| v.players.get(winner_pid as usize))
                        .map(|p| p.sovereign_id.clone())
                        .unwrap_or_else(|| "sov_aurelia".into());
                    self.queue_sovereign_voice(
                        &sov_id,
                        tag,
                        sovereign_quote(&sov_id, tag),
                        4.2,
                        VoicePriority::Interrupt,
                    );
                }
                _ => {}
            }
        }
    }

    fn tick_bot_and_timers(&mut self, dt: f32, viewport: egui::Rect) {
        self.vfx.tick(
            dt,
            viewport,
            self.accessibility.reduced_motion
                || self.anim_speed == AnimationSpeedMode::ReducedMotion,
        );

        if let Some((_, _, ref mut rem, _)) = self.banner_msg {
            *rem -= dt;
            if *rem <= 0.0 {
                self.banner_msg = None;
            }
        }

        // Keep hardware audio engine synchronized with mute toggle & 3-layer adaptive music mixer
        self.audio.muted = !self.sound_enabled;
        let (min_hp_ratio, turn_num) = if self.screen == AppScreen::Match {
            if let Some(view) = self.active_player_view() {
                let ratio = view
                    .players
                    .iter()
                    .map(|p| (p.health.max(0) as f32) / (p.max_health.max(1) as f32))
                    .fold(1.0_f32, f32::min);
                (ratio, view.turn_number)
            } else {
                (1.0, 0)
            }
        } else {
            (1.0, 0)
        };
        self.audio.tick_adaptive(dt, min_hp_ratio, turn_num);

        // Poll online WebSocket push events & 3D replay playback timer
        self.tick_online_and_replay(dt);

        if !matches!(self.session, MatchSession::OfflineBot) {
            if let Some(view) = self.active_player_view() {
                if view.status == MatchStatus::InProgress && !self.is_read_only_session() {
                    self.turn_clock.remaining_seconds =
                        (self.turn_clock.remaining_seconds - dt).max(0.0);
                }
            }
            return;
        }

        let Some(eng) = &self.engine else {
            return;
        };

        if matches!(eng.state.status, MatchStatus::Finished(_)) {
            return;
        }
        if eng.state.status == MatchStatus::InProgress {
            self.turn_clock.remaining_seconds = (self.turn_clock.remaining_seconds - dt).max(0.0);
        }

        let bot_must_act = if eng.state.status == MatchStatus::Mulligan {
            eng.state.players[0].mulligan_done && !eng.state.players[1].mulligan_done
        } else if let Some(rw) = &eng.state.reaction_window {
            rw.responder == 1
        } else {
            eng.state.active_player == 1
        };

        // Wait cleanly while big bot lunge/reveal animations play so each move is cinematic and legible!
        let anim_busy = !self.vfx.lunges.is_empty()
            || self.vfx.flying_cards.iter().any(|f| f.hold_center);

        if bot_must_act && !anim_busy {
            let step_delay = match self.anim_speed {
                AnimationSpeedMode::Full => 0.68,
                AnimationSpeedMode::Fast => 0.30,
                AnimationSpeedMode::ReducedMotion | AnimationSpeedMode::Competitive => 0.16,
            };
            self.bot_think_timer -= dt;
            if self.bot_think_timer <= 0.0 {
                self.bot_think_timer = step_delay;
                let view = eng.state.project_for_player(1);
                let cmd = self.bot.choose_command(
                    &view,
                    &self.catalog,
                    &self.ruleset,
                    &mut self.bot_rng,
                );
                if !self.submit_command(1, cmd) {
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
                    let _ = self.submit_command(1, fallback);
                }
            }
        }
    }

    fn tick_online_and_replay(&mut self, dt: f32) {
        // 1. Live 3D Replay auto-step timer
        let should_step_replay = if let MatchSession::ReplayPlayback {
            ref replay,
            step_index,
            auto_play,
            ref mut step_timer,
            speed,
            ..
        } = self.session
        {
            let anim_busy = !self.vfx.lunges.is_empty()
                || self.vfx.flying_cards.iter().any(|f| f.hold_center);
            if auto_play && step_index < replay.commands.len() && !anim_busy {
                *step_timer -= dt * speed.max(0.25);
                if *step_timer <= 0.0 {
                    *step_timer = 0.85;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        } else {
            false
        };
        if should_step_replay {
            self.replay_step_forward();
        }

        // 2. Non-blocking drain of WebSocket server push messages
        let polled: Vec<ClientNetEvent> = match &mut self.session {
            MatchSession::OnlineHost { client, .. }
            | MatchSession::OnlineClient { client, .. }
            | MatchSession::OnlineSpectator { client, .. } => client.poll_events(),
            _ => return,
        };

        let mut events_to_animate: Vec<Vec<RuleEvent>> = Vec::new();
        let mut entered_live_match = false;
        let mut auto_save_replay: Option<MatchReplay> = None;
        let mut toast_banner: Option<(String, egui::Color32, f32)> = None;

        for net_ev in polled {
            match net_ev {
                ClientNetEvent::LatencyUpdated {
                    server_turn_clock_secs,
                    ..
                } => {
                    if server_turn_clock_secs > 0 {
                        self.turn_clock.remaining_seconds = server_turn_clock_secs as f32;
                    }
                }
                ClientNetEvent::StateChanged(WsConnState::Reconnecting {
                    attempt,
                    max_attempts,
                    ..
                }) => {
                    toast_banner = Some((
                        format!("Reconectando ({attempt}/{max_attempts})..."),
                        egui::Color32::from_rgb(245, 200, 82),
                        2.0,
                    ));
                }
                ClientNetEvent::StateChanged(WsConnState::Disconnected(ref reason)) => {
                    self.online_lobby.status_msg = Some((reason.clone(), false));
                    if self.screen == AppScreen::Match {
                        toast_banner = Some((
                            format!("Desconectado: {reason}"),
                            egui::Color32::from_rgb(248, 113, 113),
                            3.0,
                        ));
                    }
                }
                ClientNetEvent::Error(err) => {
                    self.online_lobby.status_msg = Some((err, false));
                }
                ClientNetEvent::ServerMessage(msg) => match msg {
                    ServerWireMessage::LobbyWaiting { room_code, .. } => {
                        self.online_lobby.status_msg = Some((
                            format!("Sala {room_code} abierta — esperando retador..."),
                            true,
                        ));
                    }
                    ServerWireMessage::OpponentStatus {
                        connected,
                        player_name,
                        reconnecting,
                    } => {
                        match &mut self.session {
                            MatchSession::OnlineHost {
                                opponent_name,
                                opponent_connected,
                                ..
                            }
                            | MatchSession::OnlineClient {
                                opponent_name,
                                opponent_connected,
                                ..
                            } => {
                                *opponent_name = Some(player_name.clone());
                                *opponent_connected = connected;
                            }
                            _ => {}
                        }
                        if connected {
                            toast_banner = Some((
                                format!("{player_name} conectado al duelo 1v1"),
                                egui::Color32::from_rgb(52, 211, 153),
                                2.2,
                            ));
                        } else if reconnecting {
                            toast_banner = Some((
                                format!("{player_name} perdió conexión (reconectando...)"),
                                egui::Color32::from_rgb(251, 191, 36),
                                2.6,
                            ));
                        }
                    }
                    ServerWireMessage::Authenticated { player, view, .. } => {
                        let was_waiting = self.active_player_view().is_none();
                        match &mut self.session {
                            MatchSession::OnlineHost { last_view, .. } => {
                                *last_view = Some(view);
                            }
                            MatchSession::OnlineClient {
                                local_player,
                                last_view,
                                ..
                            } => {
                                *local_player = player;
                                *last_view = Some(view);
                            }
                            _ => {}
                        }
                        if was_waiting {
                            entered_live_match = true;
                        }
                    }
                    ServerWireMessage::EventsDelta { events, view, .. } => {
                        match &mut self.session {
                            MatchSession::OnlineHost { last_view, .. }
                            | MatchSession::OnlineClient { last_view, .. } => {
                                *last_view = Some(view);
                            }
                            _ => {}
                        }
                        if !events.is_empty() {
                            events_to_animate.push(events);
                        }
                    }
                    ServerWireMessage::SpectatorSnapshot {
                        view,
                        delayed_by_secs,
                    } => {
                        let was_waiting = self.active_player_view().is_none();
                        if let MatchSession::OnlineSpectator {
                            delayed_by_secs: d,
                            perspective,
                            last_view,
                            ..
                        } = &mut self.session
                        {
                            *d = delayed_by_secs;
                            *last_view = Some(spectator_to_player_view(&view, *perspective));
                        }
                        if was_waiting {
                            entered_live_match = true;
                        }
                    }
                    ServerWireMessage::CommandRejected { reason, .. } => {
                        self.pending_human_plinth = None;
                        self.online_lobby.status_msg = Some((reason.clone(), false));
                        toast_banner = Some((reason, egui::Color32::from_rgb(248, 113, 113), 2.2));
                        self.play_dark_sfx(DarkSfx::CardHover);
                    }
                    ServerWireMessage::MatchReplayReady(rep) => {
                        match &mut self.session {
                            MatchSession::OnlineHost { online_replay, .. }
                            | MatchSession::OnlineClient { online_replay, .. } => {
                                *online_replay = Some(rep.clone());
                            }
                            _ => {}
                        }
                        auto_save_replay = Some(rep);
                    }
                    ServerWireMessage::HeartbeatAck { .. } => {}
                },
                _ => {}
            }
        }

        if entered_live_match {
            self.reset_arena_visuals_for_new_session();
            self.turn_clock = TurnClockState {
                remaining_seconds: self.ruleset.turn_clock_seconds as f32,
                total_seconds: self.ruleset.turn_clock_seconds as f32,
                is_reaction_window: false,
                is_own_turn: true,
            };
            self.screen = AppScreen::Match;
            self.play_dark_sfx(DarkSfx::CardDraw);
            self.show_banner(
                if matches!(self.session, MatchSession::OnlineSpectator { .. }) {
                    self.tr("MODO ESPECTADOR EN VIVO", "LIVE SPECTATOR MODE")
                } else {
                    self.tr(
                        "¡DUELO ONLINE 1v1 INICIADO! — MULLIGAN",
                        "ONLINE 1v1 DUEL STARTED! — MULLIGAN",
                    )
                },
                egui::Color32::from_rgb(245, 200, 82),
                2.5,
            );
            if self.sound_enabled && !self.music_started {
                self.start_adaptive_soundtrack();
            }
        }

        for ev_batch in events_to_animate {
            self.process_rule_events(&ev_batch);
        }

        if let Some(rep) = auto_save_replay {
            self.save_replay_document(&rep);
        }

        if let Some((msg, col, dur)) = toast_banner {
            self.show_banner(&msg, col, dur);
        }
    }

    fn host_private_online_room(&mut self) {
        if self.decks.is_empty() {
            self.online_lobby.status_msg = Some(("No hay mazos cargados".into(), false));
            return;
        }
        self.leave_online_session();
        self.engine = None;

        let p_deck = self.decks[self.selected_player_deck.min(self.decks.len() - 1)].clone();
        let seed = current_seed();
        let port: u16 = self.online_lobby.host_port.trim().parse().unwrap_or(7878);
        let bind_addr = format!("0.0.0.0:{port}");
        let room_code = format!("ETR{:04}", seed % 10000);
        let match_id = format!("eternum_online_{seed}");
        let host_token = format!("host_tok_{seed:x}");
        let host_name = if self.online_lobby.player_name.trim().is_empty() {
            "Anfitrión".to_string()
        } else {
            self.online_lobby.player_name.trim().to_string()
        };

        let host = match LiveMatchHost::start_private_room(HostPrivateRoomConfig {
            bind_addr: bind_addr.clone(),
            room_code: room_code.clone(),
            match_id: match_id.clone(),
            host_name,
            host_token: host_token.clone(),
            host_sovereign: p_deck.sovereign_id.clone(),
            host_deck: p_deck.cards.clone(),
            ruleset: self.ruleset.clone(),
            catalog: self.catalog.clone(),
            seed,
            spectator_delay_secs: self.online_lobby.spectator_delay_secs,
            reveal_hands_secret: None,
            enable_lan_beacon: self.online_lobby.enable_lan_beacon,
            lan_discovery_port: CCG_LAN_DISCOVERY_PORT,
        }) {
            Ok(h) => h,
            Err(e) => {
                self.online_lobby.status_msg =
                    Some((format!("Error abriendo puerto {port}: {e}"), false));
                return;
            }
        };

        let local_ws = format!("127.0.0.1:{}", host.listen_addr.port());
        let connect_hint = format!("{}:{}", detect_local_lan_ip(), host.listen_addr.port());
        let client = AsyncMatchWsClient::spawn(
            local_ws,
            "/ws".into(),
            WsClientIntent::Authenticate {
                session_token: host_token,
                match_id,
            },
            ReconnectPolicy::default(),
        );
        self.online_lobby.status_msg = Some((
            format!("Sala {room_code} lista en {connect_hint}"),
            true,
        ));
        self.session = MatchSession::OnlineHost {
            host,
            client,
            room_code,
            connect_hint,
            opponent_name: None,
            opponent_connected: false,
            last_view: None,
            online_replay: None,
        };
    }

    fn join_private_online_room(&mut self, addr: String, room_code: String) {
        if self.decks.is_empty() {
            self.online_lobby.status_msg = Some(("No hay mazos cargados".into(), false));
            return;
        }
        let clean_addr = addr.trim().to_string();
        let clean_code = room_code.trim().to_uppercase();
        if clean_addr.is_empty() || clean_code.is_empty() {
            self.online_lobby.status_msg =
                Some(("Ingresa dirección IP:puerto y Código de Sala".into(), false));
            return;
        }
        self.leave_online_session();
        self.engine = None;

        let p_deck = self.decks[self.selected_player_deck.min(self.decks.len() - 1)].clone();
        let seed = current_seed();
        let guest_token = format!("guest_tok_{seed:x}");
        let player_name = if self.online_lobby.player_name.trim().is_empty() {
            "Retador".to_string()
        } else {
            self.online_lobby.player_name.trim().to_string()
        };

        let client = AsyncMatchWsClient::spawn(
            clean_addr.clone(),
            "/ws".into(),
            WsClientIntent::JoinPrivateRoom {
                room_code: clean_code.clone(),
                player_name,
                sovereign_id: p_deck.sovereign_id,
                deck_cards: p_deck.cards,
                session_token: guest_token,
            },
            ReconnectPolicy::default(),
        );
        self.online_lobby.status_msg = Some((format!("Conectando a {clean_addr}..."), true));
        self.session = MatchSession::OnlineClient {
            client,
            server_addr: clean_addr,
            room_code: clean_code,
            local_player: 1,
            opponent_name: None,
            opponent_connected: false,
            last_view: None,
            online_replay: None,
        };
    }

    fn spectate_online_room(&mut self, addr: String, room_code_or_match: String) {
        let clean_addr = addr.trim().to_string();
        let clean_id = room_code_or_match.trim().to_string();
        if clean_addr.is_empty() {
            self.online_lobby.status_msg =
                Some(("Ingresa la dirección IP:puerto de la sala".into(), false));
            return;
        }
        self.leave_online_session();
        self.engine = None;

        let client = AsyncMatchWsClient::spawn(
            clean_addr.clone(),
            "/ws".into(),
            WsClientIntent::WatchAsSpectator {
                match_id: clean_id.clone(),
                reveal_hands_token: None,
            },
            ReconnectPolicy::default(),
        );
        self.online_lobby.status_msg =
            Some((format!("Conectando como espectador a {clean_addr}..."), true));
        self.session = MatchSession::OnlineSpectator {
            client,
            server_addr: clean_addr,
            room_code: clean_id,
            delayed_by_secs: 0,
            perspective: 0,
            last_view: None,
        };
    }

    fn refresh_replay_catalog(&mut self) {
        let dir = self.project_dir.join("replays");
        let mut entries = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(rep) = serde_json::from_str::<MatchReplay>(&raw) else {
                    continue;
                };
                let outcome_label = match &rep.outcome {
                    Some(MatchOutcome::Winner { player, .. }) => format!(
                        "Ganador: {} (P{})",
                        short_sovereign_name(&rep.player_sovereigns[*player as usize]),
                        player + 1
                    ),
                    Some(MatchOutcome::Draw { .. }) => "Empate".into(),
                    None => "En curso".into(),
                };
                let seed_short: String = rep.seed_commitment.chars().take(12).collect();
                entries.push(ReplayEntrySummary {
                    file_name: path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                    path,
                    match_id: rep.match_id,
                    p0_sovereign: rep.player_sovereigns[0].clone(),
                    p1_sovereign: rep.player_sovereigns[1].clone(),
                    commands_count: rep.commands.len(),
                    events_count: rep.events.len(),
                    outcome_label,
                    seed_commitment_short: seed_short,
                });
            }
        }
        entries.sort_by(|a, b| b.file_name.cmp(&a.file_name));
        self.replay_browser.entries = entries;
    }

    fn start_3d_replay(&mut self, path: &Path) {
        let raw = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                self.replay_browser.status_msg = Some((format!("Error leyendo replay: {e}"), false));
                return;
            }
        };
        let replay: MatchReplay = match serde_json::from_str(&raw) {
            Ok(r) => r,
            Err(e) => {
                self.replay_browser.status_msg = Some((format!("JSON inválido: {e}"), false));
                return;
            }
        };

        // Audit bit-for-bit determinism using RuleEngine::replay_from_scratch!
        let verified = RuleEngine::replay_from_scratch(&replay, &self.catalog)
            .is_ok_and(|rebuilt| rebuilt.replay.events.len() == replay.events.len());

        let initial_eng = match RuleEngine::new_match(
            replay.match_id.clone(),
            replay.ruleset.clone(),
            self.catalog.clone(),
            replay.seed,
            replay.player_sovereigns[0].clone(),
            replay.initial_decks[0].clone(),
            replay.player_sovereigns[1].clone(),
            replay.initial_decks[1].clone(),
        ) {
            Ok(e) => e,
            Err(e) => {
                self.replay_browser.status_msg =
                    Some((format!("Error inicializando replay: {e}"), false));
                return;
            }
        };

        self.leave_online_session();
        self.reset_arena_visuals_for_new_session();
        self.engine = Some(initial_eng);
        self.session = MatchSession::ReplayPlayback {
            replay,
            step_index: 0,
            auto_play: true,
            step_timer: 0.75,
            speed: 1.0,
            perspective: 0,
            verified_deterministic: verified,
        };
        self.screen = AppScreen::Match;
        self.show_banner(
            if verified {
                self.tr(
                    "🎬 REPLAY 3D · DETERMINISMO VERIFICADO 100%",
                    "🎬 3D REPLAY · 100% DETERMINISM VERIFIED",
                )
            } else {
                self.tr("🎬 REPLAY 3D CARGADO", "🎬 3D REPLAY LOADED")
            },
            egui::Color32::from_rgb(52, 211, 153),
            2.4,
        );
    }

    fn replay_step_forward(&mut self) {
        let next_cmd = if let MatchSession::ReplayPlayback {
            ref replay,
            ref mut step_index,
            ref mut auto_play,
            ..
        } = self.session
        {
            if *step_index < replay.commands.len() {
                let c = replay.commands[*step_index].clone();
                *step_index += 1;
                if *step_index >= replay.commands.len() {
                    *auto_play = false;
                }
                Some(c)
            } else {
                *auto_play = false;
                None
            }
        } else {
            None
        };

        if let Some(cmd) = next_cmd {
            if let Some(eng) = self.engine.as_mut() {
                if let Ok(events) = eng.apply_command(cmd) {
                    self.process_rule_events(&events);
                }
            }
        }
    }

    fn replay_seek_to_step(&mut self, target_step: usize) {
        let replay_clone = if let MatchSession::ReplayPlayback {
            ref replay,
            ref mut step_index,
            ref mut auto_play,
            ..
        } = self.session
        {
            let clamped = target_step.min(replay.commands.len());
            *step_index = clamped;
            if clamped >= replay.commands.len() {
                *auto_play = false;
            }
            Some((replay.clone(), clamped))
        } else {
            None
        };

        let Some((replay, clamped)) = replay_clone else {
            return;
        };

        if let Ok(mut eng) = RuleEngine::new_match(
            replay.match_id.clone(),
            replay.ruleset.clone(),
            self.catalog.clone(),
            replay.seed,
            replay.player_sovereigns[0].clone(),
            replay.initial_decks[0].clone(),
            replay.player_sovereigns[1].clone(),
            replay.initial_decks[1].clone(),
        ) {
            for cmd in replay.commands.iter().take(clamped) {
                let _ = eng.apply_command(cmd.clone());
            }
            self.reset_arena_visuals_for_new_session();
            self.engine = Some(eng);
            self.sync_board_plinths();
        }
    }

    fn save_replay_document(&mut self, replay: &MatchReplay) {
        let out_dir = self.project_dir.join("replays");
        let _ = fs::create_dir_all(&out_dir);
        let file = out_dir.join(format!("{}.json", replay.match_id));
        if let Ok(text) = serde_json::to_string_pretty(replay) {
            if fs::write(&file, text).is_ok() {
                self.last_replay_saved = Some(file.to_string_lossy().to_string());
                self.show_banner(
                    "Replay determinista guardado en replays/",
                    egui::Color32::from_rgb(52, 211, 153),
                    2.2,
                );
            }
        }
    }

    fn save_active_replay(&mut self) {
        let replay_opt: Option<MatchReplay> = match &self.session {
            MatchSession::OfflineBot => self.engine.as_ref().map(|e| e.replay.clone()),
            MatchSession::OnlineHost {
                host,
                online_replay,
                ..
            } => online_replay.clone().or_else(|| host.export_replay()),
            MatchSession::OnlineClient { online_replay, .. } => online_replay.clone(),
            MatchSession::ReplayPlayback { replay, .. } => Some(replay.clone()),
            MatchSession::OnlineSpectator { .. } => None,
        };
        if let Some(rep) = replay_opt {
            self.save_replay_document(&rep);
        } else {
            self.show_banner(
                self.tr(
                    "El replay online estará listo al finalizar la partida",
                    "Online replay becomes ready when the match finishes",
                ),
                egui::Color32::from_rgb(245, 200, 82),
                2.0,
            );
        }
    }
}

impl LuroCcgApp {
    /// Steps and renders the complete interactive 3D CCG experience inside ANY `egui::Ui` rectangle
    /// (both fullscreen standalone `luro-ccg` AND docked Play-In-Editor inside `luro-editor`'s Viewport!).
    pub fn update_in_viewport(
        &mut self,
        ui: &mut egui::Ui,
        render_state: Option<&eframe::egui_wgpu::RenderState>,
        paused: bool,
    ) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        let dt = if paused {
            0.0
        } else {
            (now - self.last_frame).as_secs_f32().clamp(0.001, 0.05)
        };
        self.last_frame = now;

        let avail = ui.available_size();
        let (full_rect, _) = ui.allocate_exact_size(avail, egui::Sense::hover());
        self.last_viewport = full_rect;

        if !paused {
            self.tick_bot_and_timers(dt, full_rect);
            self.animate_and_sync_3d_arena(dt, &ctx, full_rect);
        }

        // Render LIVE 3D PBR Arena onto texture with MSAA 4x + Bloom HDR + SSAO + ACES!
        let mut arena_tex_id: Option<egui::TextureId> = None;
        if let Some(rs) = render_state {
            for dead_uri in self.pending_3d_rig_removals.drain(..) {
                self.renderer.remove_skinned_asset(&dead_uri);
            }
            for (uri, rig) in self.pending_3d_rig_uploads.drain(..) {
                self.renderer.upload_skinned_asset(&rs.device, uri, &rig);
            }
            for live in self.live_3d_rigs.values() {
                let clip_idx = BeastRigLibrary::match_clip_index(&live.rig, live.state);
                let mats = live.rig.evaluate_skin_matrices_mode(
                    clip_idx,
                    live.state_time,
                    live.state.is_looping(),
                );
                self.renderer.update_skin_pose(&rs.queue, &live.uri, &mats);
            }
            for dying in &self.dying_3d_beasts {
                let clip_idx = BeastRigLibrary::match_clip_index(&dying.rig, BeastAnimState::Death);
                let mats = dying.rig.evaluate_skin_matrices_mode(clip_idx, dying.elapsed, false);
                self.renderer.update_skin_pose(&rs.queue, &dying.uri, &mats);
            }
            for (mat_key, def) in self.pending_3d_card_uploads.drain(..) {
                if !self.renderer.has_material(&mat_key) {
                    let (cw, ch, rgba) = self.art.card_rgba_for_3d(&def);
                    self.renderer.register_pbr_rgba(
                        &rs.device,
                        &rs.queue,
                        mat_key,
                        cw,
                        ch,
                        &rgba,
                        None,
                    );
                }
            }
            let ppp = ctx.pixels_per_point();
            let pw = (full_rect.width() * ppp).round().max(64.0) as u32;
            let ph = (full_rect.height() * ppp).round().max(64.0) as u32;
            self.ensure_arena_target(rs, pw, ph);
            if let Some(target) = &self.arena_target {
                self.arena_camera.aspect_ratio =
                    (target.width as f32 / target.height.max(1) as f32).max(0.5);
                let eternum_post = PostProcessSettings {
                    exposure: 1.08,
                    bloom_intensity: if self.graphics.bloom { 0.72 } else { 0.0 },
                    ssao_strength: if self.graphics.ssao { 1.15 } else { 0.0 },
                    saturation: 1.16,
                    contrast: 1.08,
                    vignette: 0.34,
                    chromatic_aberration: 0.0012,
                    fog_scale: 0.55,
                    ..PostProcessSettings::default()
                };
                let _ = self.renderer.render_to_view(
                    &rs.device,
                    &rs.queue,
                    &target.view,
                    target.width,
                    target.height,
                    &self.arena_world,
                    &self.arena_camera,
                    RenderOverlayOptions {
                        msaa_4x: self.graphics.msaa_4x,
                        enable_bloom: self.graphics.bloom,
                        enable_shadows: self.graphics.shadows,
                        enable_particles: self.graphics.particles,
                        post_process: eternum_post,
                        ..RenderOverlayOptions::default()
                    },
                );
                arena_tex_id = Some(target.egui_id);
            }
        }

        if self.targeting.is_some()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.pointer.secondary_clicked())
        {
            self.targeting = None;
        }

        // Paint live 3D PBR arena texture inside `full_rect`
        ui.painter()
            .rect_filled(full_rect, 0.0, egui::Color32::from_rgb(6, 8, 14));
        if let Some(tex_id) = arena_tex_id {
            ui.painter().image(
                tex_id,
                full_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            ui.painter().rect_filled(
                full_rect,
                0.0,
                egui::Color32::from_rgba_unmultiplied(6, 9, 18, 28),
            );
        }

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(full_rect)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
        );
        child.set_clip_rect(full_rect);

        match self.screen {
            AppScreen::MainMenu => self.ui_main_menu_screen(&mut child, &ctx, full_rect),
            AppScreen::OnlineLobby => self.ui_online_lobby_screen(&mut child, &ctx, full_rect),
            AppScreen::DeckBuilder => self.ui_deck_builder_screen(&mut child, &ctx, full_rect),
            AppScreen::Replays => self.ui_replays_screen(&mut child, &ctx, full_rect),
            AppScreen::Options => self.ui_options_screen(&mut child, full_rect),
            AppScreen::Match => self.ui_match_screen(&mut child, &ctx, full_rect),
        }

        // Paint global 60-144 FPS VFX layer strictly clipped inside `full_rect`
        self.vfx
            .paint_overlays_with_sprites(&ctx, full_rect, Some(&mut self.vfx_sprites));

        ctx.request_repaint();
    }
}

impl eframe::App for LuroCcgApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let rs = frame.wgpu_render_state().cloned();
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::from_rgb(6, 8, 14)))
            .show(ctx, |ui| {
                self.update_in_viewport(ui, rs.as_ref(), false);
            });
    }
}

impl LuroCcgApp {
    fn tr<'a>(&self, es: &'a str, en: &'a str) -> &'a str {
        match self.lang {
            UiLang::Es => es,
            UiLang::En => en,
        }
    }

    fn set_lang(&mut self, lang: UiLang) {
        self.lang = lang;
        let locale = match lang {
            UiLang::Es => "es",
            UiLang::En => "en",
        };
        let _ = self.i18n.set_locale(locale);
    }

    fn ui_top_product_nav(&mut self, ui: &mut egui::Ui) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        egui::Frame::none()
            .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 218))
            .rounding(14.0)
            .stroke(egui::Stroke::new(1.4_f32, egui::Color32::from_rgba_unmultiplied(235, 192, 84, 150)))
            .inner_margin(egui::Margin::symmetric(16.0, 8.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("◈ ETERNUM").strong().size(16.0).color(gold));
                    ui.separator();
                    let nav_btn = |ui: &mut egui::Ui, label: &str, active: bool| -> bool {
                        let fill = if active {
                            gold
                        } else {
                            egui::Color32::from_rgba_unmultiplied(26, 32, 52, 220)
                        };
                        let txt_col = if active {
                            egui::Color32::from_rgb(14, 16, 24)
                        } else {
                            egui::Color32::from_rgb(232, 236, 248)
                        };
                        ui.add(
                            egui::Button::new(egui::RichText::new(label).strong().size(13.5).color(txt_col))
                                .fill(fill)
                                .rounding(10.0),
                        )
                        .clicked()
                    };
                    if nav_btn(ui, self.tr("⚔ Duelo 1v1", "⚔ 1v1 Duel"), self.screen == AppScreen::MainMenu) {
                        self.play_dark_sfx(DarkSfx::CardHover);
                        self.screen = AppScreen::MainMenu;
                    }
                    if nav_btn(
                        ui,
                        self.tr("🌐 Online 1v1", "🌐 Online 1v1"),
                        self.screen == AppScreen::OnlineLobby,
                    ) {
                        self.play_dark_sfx(DarkSfx::CardHover);
                        self.screen = AppScreen::OnlineLobby;
                    }
                    if nav_btn(
                        ui,
                        self.tr("🃏 Constructor de Mazos", "🃏 Deck Builder"),
                        self.screen == AppScreen::DeckBuilder,
                    ) {
                        self.play_dark_sfx(DarkSfx::CardHover);
                        self.screen = AppScreen::DeckBuilder;
                    }
                    if nav_btn(
                        ui,
                        self.tr("🎬 Replays 3D", "🎬 3D Replays"),
                        self.screen == AppScreen::Replays,
                    ) {
                        self.play_dark_sfx(DarkSfx::CardHover);
                        self.refresh_replay_catalog();
                        self.screen = AppScreen::Replays;
                    }
                    if nav_btn(
                        ui,
                        self.tr("⚙ Opciones & Calidad", "⚙ Options & Quality"),
                        self.screen == AppScreen::Options,
                    ) {
                        self.play_dark_sfx(DarkSfx::CardHover);
                        self.screen = AppScreen::Options;
                    }
                    ui.separator();
                    // Live ES / EN language switcher
                    if nav_btn(ui, "ES", self.lang == UiLang::Es) {
                        self.set_lang(UiLang::Es);
                    }
                    if nav_btn(ui, "EN", self.lang == UiLang::En) {
                        self.set_lang(UiLang::En);
                    }
                });
            });
    }

    fn ui_main_menu_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full_rect: egui::Rect) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        let float_y = (self.arena_time * 1.6).sin() * 5.0;

        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            self.ui_top_product_nav(ui);
            ui.add_space((full_rect.height() * 0.055 + float_y).max(16.0));
            ui.label(
                egui::RichText::new("ETERNUM")
                    .size(56.0)
                    .strong()
                    .color(gold),
            );
            ui.label(
                egui::RichText::new(self.tr(
                    "LA GUERRA DE LOS REINOS  ·  MOTOR LURO 3D AAA",
                    "THE WAR OF REALMS  ·  LURO 3D AAA ENGINE",
                ))
                .size(14.0)
                .color(egui::Color32::from_rgb(218, 226, 244)),
            );
            ui.add_space(20.0);

            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 224))
                .rounding(18.0)
                .stroke(egui::Stroke::new(2.2_f32, gold))
                .inner_margin(egui::Margin::same(26.0))
                .show(ui, |ui| {
                    ui.set_width((full_rect.width() - 48.0).clamp(480.0, 640.0));

                    // Sovereign matchup portrait header
                    let p_sov = self
                        .decks
                        .get(self.selected_player_deck)
                        .map(|d| (d.sovereign_id.clone(), d.faction.clone()))
                        .unwrap_or_else(|| ("sov_aurelia".into(), "Celestial".into()));
                    let b_sov = self
                        .decks
                        .get(self.selected_bot_deck)
                        .map(|d| (d.sovereign_id.clone(), d.faction.clone()))
                        .unwrap_or_else(|| ("sov_malachar".into(), "Legion".into()));
                    let p_tex = self.art.sovereign_texture(ctx, &p_sov.0, &p_sov.1).id();
                    let b_tex = self.art.sovereign_texture(ctx, &b_sov.0, &b_sov.1).id();

                    ui.horizontal(|ui| {
                        ui.add_space(135.0);
                        ui.vertical_centered(|ui| {
                            ui.image((p_tex, egui::vec2(72.0, 72.0)));
                            ui.label(
                                egui::RichText::new(short_sovereign_name(&p_sov.0))
                                    .strong()
                                    .color(gold),
                            );
                        });
                        ui.add_space(46.0);
                        ui.label(
                            egui::RichText::new("VS")
                                .size(28.0)
                                .strong()
                                .color(egui::Color32::from_rgb(248, 92, 96)),
                        );
                        ui.add_space(46.0);
                        ui.vertical_centered(|ui| {
                            ui.image((b_tex, egui::vec2(72.0, 72.0)));
                            ui.label(
                                egui::RichText::new(short_sovereign_name(&b_sov.0))
                                    .strong()
                                    .color(egui::Color32::from_rgb(248, 114, 118)),
                            );
                        });
                    });
                    ui.add_space(14.0);

                    let lbl_pdeck = self.tr("Tu Soberano y Mazo:", "Your Sovereign & Deck:").to_string();
                    let lbl_bdeck = self.tr("Mazo del Bot Rival:", "Rival AI Deck:").to_string();
                    let lbl_diff = self.tr("Nivel Bot IA:", "AI Difficulty:").to_string();
                    let lbl_spd = self.tr("Ritmo de Animaciones:", "Animation Pace:").to_string();
                    let lbl_snd = self.tr("Audio:", "Audio:").to_string();
                    let lbl_snd_chk = self
                        .tr("SFX dark-fantasy + Música adaptativa 3 capas", "Dark-fantasy SFX + 3-layer adaptive music")
                        .to_string();
                    let lbl_epic = self.tr("Épica", "Epic").to_string();
                    let lbl_fast = self.tr("Rápida", "Fast").to_string();
                    let lbl_red = self.tr("Reducida", "Reduced").to_string();

                    egui::Grid::new("setup_grid_v3")
                        .num_columns(2)
                        .spacing([20.0, 12.0])
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(lbl_pdeck).strong().size(14.5));
                            egui::ComboBox::from_id_salt("p_deck_v3")
                                .width(360.0)
                                .selected_text(
                                    self.decks
                                        .get(self.selected_player_deck)
                                        .map(|d| format!("{} ({} cartas)", d.name, d.cards.len()))
                                        .unwrap_or_else(|| "Sin mazos".into()),
                                )
                                .show_ui(ui, |ui| {
                                    for (i, d) in self.decks.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.selected_player_deck,
                                            i,
                                            format!("{} [{}]", d.name, d.faction),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new(lbl_bdeck).strong().size(14.5));
                            egui::ComboBox::from_id_salt("b_deck_v3")
                                .width(360.0)
                                .selected_text(
                                    self.decks
                                        .get(self.selected_bot_deck)
                                        .map(|d| format!("{} ({} cartas)", d.name, d.cards.len()))
                                        .unwrap_or_else(|| "Sin mazos".into()),
                                )
                                .show_ui(ui, |ui| {
                                    for (i, d) in self.decks.iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.selected_bot_deck,
                                            i,
                                            format!("{} [{}]", d.name, d.faction),
                                        );
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new(lbl_diff).strong().size(14.5));
                            egui::ComboBox::from_id_salt("b_diff_v3")
                                .width(360.0)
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
                                        ui.selectable_value(&mut self.bot_difficulty, diff, format!("{diff:?}"));
                                    }
                                });
                            ui.end_row();

                            ui.label(egui::RichText::new(lbl_spd).strong().size(14.5));
                            ui.horizontal(|ui| {
                                ui.selectable_value(&mut self.anim_speed, AnimationSpeedMode::Full, lbl_epic);
                                ui.selectable_value(&mut self.anim_speed, AnimationSpeedMode::Fast, lbl_fast);
                                ui.selectable_value(&mut self.anim_speed, AnimationSpeedMode::ReducedMotion, lbl_red);
                            });
                            ui.end_row();

                            ui.label(egui::RichText::new(lbl_snd).strong().size(14.5));
                            ui.checkbox(&mut self.sound_enabled, lbl_snd_chk);
                            ui.end_row();
                        });

                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        let cta = self.tr("⚔ ENTRAR A LA ARENA 3D", "⚔ ENTER THE 3D ARENA");
                        let btn = egui::Button::new(
                            egui::RichText::new(cta)
                                .size(20.0)
                                .strong()
                                .color(egui::Color32::from_rgb(12, 14, 22)),
                        )
                        .fill(gold)
                        .min_size(egui::vec2(330.0, 50.0))
                        .rounding(25.0);
                        if ui.add(btn).clicked() {
                            self.start_new_match();
                        }
                    });
                });
        });
    }

    fn ui_online_lobby_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full_rect: egui::Rect) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        let cyan = egui::Color32::from_rgb(56, 189, 248);
        let emerald = egui::Color32::from_rgb(52, 211, 153);
        let is_en = self.lang == UiLang::En;
        let t = |es: &'static str, en: &'static str| if is_en { en } else { es };

        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            self.ui_top_product_nav(ui);
            ui.add_space((full_rect.height() * 0.025).clamp(10.0, 26.0));
            ui.label(
                egui::RichText::new(t("🌐 SALA ONLINE 1v1 AUTORITATIVA", "🌐 AUTHORITATIVE 1v1 ONLINE LOBBY"))
                    .size(28.0)
                    .strong()
                    .color(gold),
            );
            ui.label(
                egui::RichText::new(t(
                    "WebSocket RFC 6455 · Anti-Trampas por Proyección · Reconexión Automática · Espectador Diferido",
                    "RFC 6455 WebSocket · Anti-Cheat Projection · Automatic Reconnect · Delayed Spectator",
                ))
                .size(13.0)
                .color(egui::Color32::from_rgb(196, 208, 232)),
            );
            ui.add_space(14.0);

            // Top player profile & active deck selector strip
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 226))
                .rounding(14.0)
                .stroke(egui::Stroke::new(1.5_f32, gold))
                .inner_margin(egui::Margin::symmetric(20.0, 12.0))
                .show(ui, |ui| {
                    ui.set_width((full_rect.width() - 40.0).clamp(520.0, 980.0));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(t("Nombre:", "Callsign:")).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut self.online_lobby.player_name)
                                .desired_width(160.0),
                        );
                        ui.separator();
                        ui.label(egui::RichText::new(t("Tu Mazo:", "Your Deck:")).strong());
                        egui::ComboBox::from_id_salt("online_deck_sel")
                            .width(290.0)
                            .selected_text(
                                self.decks
                                    .get(self.selected_player_deck)
                                    .map(|d| format!("{} [{}]", d.name, d.faction))
                                    .unwrap_or_else(|| "Sin mazos".into()),
                            )
                            .show_ui(ui, |ui| {
                                for (i, d) in self.decks.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.selected_player_deck,
                                        i,
                                        format!("{} [{}]", d.name, d.faction),
                                    );
                                }
                            });
                        if let Some(d) = self.decks.get(self.selected_player_deck) {
                            let sov_tex = self
                                .art
                                .sovereign_texture(ctx, &d.sovereign_id, &d.faction)
                                .id();
                            ui.image((sov_tex, egui::vec2(32.0, 32.0)));
                            ui.label(
                                egui::RichText::new(short_sovereign_name(&d.sovereign_id))
                                    .strong()
                                    .color(gold),
                            );
                        }
                    });
                });

            ui.add_space(12.0);

            // If currently hosting & waiting in Lobby, show live Shareable Room Banner!
            let waiting_host_info = match &self.session {
                MatchSession::OnlineHost {
                    room_code,
                    connect_hint,
                    client,
                    last_view,
                    ..
                } if last_view.is_none() => Some((
                    room_code.clone(),
                    connect_hint.clone(),
                    format!("{:?}", client.state),
                )),
                _ => None,
            };
            if let Some((code, addr_hint, state_lbl)) = waiting_host_info {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(16, 28, 22, 238))
                    .rounding(16.0)
                    .stroke(egui::Stroke::new(2.2_f32, emerald))
                    .inner_margin(egui::Margin::same(18.0))
                    .show(ui, |ui| {
                        ui.set_width((full_rect.width() - 40.0).clamp(520.0, 980.0));
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "⏳ {}  ·  {code}",
                                        t("SALA PRIVADA ABIERTA — ESPERANDO RETADOR", "PRIVATE ROOM OPEN — WAITING FOR CHALLENGER")
                                    ))
                                    .strong()
                                    .size(17.0)
                                    .color(emerald),
                                );
                                ui.label(format!(
                                    "{}: {addr_hint}   |   {}: {code}   |   ({state_lbl})",
                                    t("Dirección IP:Puerto", "Host Address"),
                                    t("Código de Sala", "Room Code")
                                ));
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(t("Cancelar Sala", "Close Room"))
                                                .strong()
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(egui::Color32::from_rgb(175, 42, 48))
                                        .rounding(10.0),
                                    )
                                    .clicked()
                                {
                                    self.leave_online_session();
                                    self.online_lobby.status_msg = None;
                                }
                                if ui
                                    .button(t("📋 Copiar Invitación", "📋 Copy Invite"))
                                    .clicked()
                                {
                                    ctx.output_mut(|o| {
                                        o.copied_text = format!("{addr_hint} | {code}");
                                    });
                                    self.online_lobby.status_msg = Some((
                                        t("Invitación copiada al portapapeles", "Invite copied to clipboard").into(),
                                        true,
                                    ));
                                }
                            });
                        });
                    });
                ui.add_space(12.0);
            }

            // Two side-by-side cards: Left = Host Private Room, Right = Join / Spectate + LAN Browser
            let mut action_host = false;
            let mut action_join: Option<(String, String)> = None;
            let mut action_spectate: Option<(String, String)> = None;
            let mut action_scan_lan = false;

            egui::Frame::none()
                .fill(egui::Color32::TRANSPARENT)
                .show(ui, |ui| {
                    ui.set_width((full_rect.width() - 40.0).clamp(520.0, 980.0));
                    ui.columns(2, |cols| {
                        // LEFT COLUMN: HOST PRIVATE / LAN ROOM
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 232))
                            .rounding(16.0)
                            .stroke(egui::Stroke::new(1.8_f32, gold))
                            .inner_margin(egui::Margin::same(20.0))
                            .show(&mut cols[0], |ui| {
                                ui.set_min_height(330.0);
                                ui.label(
                                    egui::RichText::new(t("👑 CREAR SALA PRIVADA (HOST)", "👑 HOST PRIVATE ROOM"))
                                        .strong()
                                        .size(18.0)
                                        .color(gold),
                                );
                                ui.label(
                                    egui::RichText::new(t(
                                        "Tu PC corre el servidor autoritativo luro-rules (Player 1) y envía deltas en tiempo real.",
                                        "Your PC hosts the authoritative luro-rules server (Player 1) pushing real-time deltas.",
                                    ))
                                    .small()
                                    .color(egui::Color32::from_rgb(185, 198, 222)),
                                );
                                ui.add_space(12.0);

                                egui::Grid::new("online_host_grid")
                                    .num_columns(2)
                                    .spacing([14.0, 10.0])
                                    .show(ui, |ui| {
                                        ui.label(t("Puerto WebSocket:", "WebSocket Port:"));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.online_lobby.host_port)
                                                .desired_width(120.0),
                                        );
                                        ui.end_row();

                                        ui.label(t("Retraso Espectador:", "Spectator Delay:"));
                                        ui.horizontal(|ui| {
                                            ui.selectable_value(&mut self.online_lobby.spectator_delay_secs, 0, "0s");
                                            ui.selectable_value(&mut self.online_lobby.spectator_delay_secs, 30, "30s");
                                            ui.selectable_value(&mut self.online_lobby.spectator_delay_secs, 60, "60s");
                                        });
                                        ui.end_row();

                                        ui.label(t("Anunciar en LAN:", "LAN Discovery:"));
                                        ui.checkbox(
                                            &mut self.online_lobby.enable_lan_beacon,
                                            t("Visible en red local (UDP 7779)", "Broadcast on local LAN (UDP 7779)"),
                                        );
                                        ui.end_row();
                                    });

                                ui.add_space(20.0);
                                ui.vertical_centered(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(t(
                                                    "⚔ ABRIR SALA 1v1",
                                                    "⚔ OPEN 1v1 ROOM",
                                                ))
                                                .strong()
                                                .size(16.0)
                                                .color(egui::Color32::from_rgb(12, 14, 22)),
                                            )
                                            .fill(gold)
                                            .min_size(egui::vec2(260.0, 44.0))
                                            .rounding(22.0),
                                        )
                                        .clicked()
                                    {
                                        action_host = true;
                                    }
                                });
                            });

                        // RIGHT COLUMN: JOIN ROOM / SPECTATE / LAN BROWSER
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 232))
                            .rounding(16.0)
                            .stroke(egui::Stroke::new(1.8_f32, cyan))
                            .inner_margin(egui::Margin::same(20.0))
                            .show(&mut cols[1], |ui| {
                                ui.set_min_height(330.0);
                                ui.label(
                                    egui::RichText::new(t("🔗 UNIRSE A SALA / ESPECTAR", "🔗 JOIN ROOM / SPECTATE"))
                                        .strong()
                                        .size(18.0)
                                        .color(cyan),
                                );
                                ui.add_space(8.0);
                                egui::Grid::new("online_join_grid")
                                    .num_columns(2)
                                    .spacing([12.0, 8.0])
                                    .show(ui, |ui| {
                                        ui.label(t("IP:Puerto:", "Host IP:Port:"));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.online_lobby.join_addr)
                                                .desired_width(220.0),
                                        );
                                        ui.end_row();

                                        ui.label(t("Código Sala:", "Room Code:"));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.online_lobby.join_room_code)
                                                .hint_text("ETR1234")
                                                .desired_width(220.0),
                                        );
                                        ui.end_row();
                                    });
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(t("⚔ Unirse como Jugador", "⚔ Join as Player"))
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(10, 14, 22)),
                                            )
                                            .fill(cyan)
                                            .rounding(12.0),
                                        )
                                        .clicked()
                                    {
                                        action_join = Some((
                                            self.online_lobby.join_addr.clone(),
                                            self.online_lobby.join_room_code.clone(),
                                        ));
                                    }
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(t("👁 Espectar", "👁 Spectate"))
                                                    .strong()
                                                    .color(egui::Color32::WHITE),
                                            )
                                            .fill(egui::Color32::from_rgb(112, 58, 178))
                                            .rounding(12.0),
                                        )
                                        .clicked()
                                    {
                                        action_spectate = Some((
                                            self.online_lobby.join_addr.clone(),
                                            self.online_lobby.join_room_code.clone(),
                                        ));
                                    }
                                });

                                ui.add_space(12.0);
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(t("📡 Salas LAN Locales", "📡 Local LAN Rooms"))
                                            .strong()
                                            .color(emerald),
                                    );
                                    if ui.small_button(t("🔍 Buscar LAN", "🔍 Scan LAN")).clicked() {
                                        action_scan_lan = true;
                                    }
                                });
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical().max_height(110.0).show(ui, |ui| {
                                    if self.online_lobby.discovered_lan_rooms.is_empty() {
                                        ui.label(
                                            egui::RichText::new(t(
                                                "Pulsa 'Buscar LAN' para detectar salas abiertas en tu red local.",
                                                "Click 'Scan LAN' to discover open rooms on your local network.",
                                            ))
                                            .small()
                                            .color(egui::Color32::from_rgb(155, 168, 192)),
                                        );
                                    } else {
                                        for room in self.online_lobby.discovered_lan_rooms.clone() {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} · {} ({})",
                                                        room.room_code,
                                                        room.host_name,
                                                        short_sovereign_name(&room.host_sovereign)
                                                    ))
                                                    .small()
                                                    .strong(),
                                                );
                                                if !room.in_progress
                                                    && ui.small_button(t("Unirse", "Join")).clicked()
                                                {
                                                    action_join = Some((
                                                        room.connect_addr.clone(),
                                                        room.room_code.clone(),
                                                    ));
                                                }
                                                if ui.small_button("👁").clicked() {
                                                    action_spectate = Some((
                                                        room.connect_addr.clone(),
                                                        room.room_code.clone(),
                                                    ));
                                                }
                                            });
                                        }
                                    }
                                });
                            });
                    });
                });

            if let Some((ref msg, ok)) = self.online_lobby.status_msg {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(msg)
                        .strong()
                        .color(if ok { emerald } else { egui::Color32::from_rgb(248, 113, 113) }),
                );
            }

            if action_host {
                self.host_private_online_room();
            }
            if let Some((addr, code)) = action_join {
                self.join_private_online_room(addr, code);
            }
            if let Some((addr, code)) = action_spectate {
                self.spectate_online_room(addr, code);
            }
            if action_scan_lan {
                self.online_lobby.discovered_lan_rooms =
                    CcgLanBrowser::discover_once(Duration::from_millis(320));
                let cnt = self.online_lobby.discovered_lan_rooms.len();
                self.online_lobby.status_msg = Some((
                    format!("Escaneo LAN completado: {cnt} sala(s) encontrada(s)"),
                    true,
                ));
            }
        });
    }

    fn ui_replays_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full_rect: egui::Rect) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        let emerald = egui::Color32::from_rgb(52, 211, 153);
        let is_en = self.lang == UiLang::En;
        let t = |es: &'static str, en: &'static str| if is_en { en } else { es };

        let mut selected_replay_path: Option<PathBuf> = None;

        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            self.ui_top_product_nav(ui);
            ui.add_space((full_rect.height() * 0.025).clamp(10.0, 24.0));
            ui.label(
                egui::RichText::new(t(
                    "🎬 ARCHIVO DE REPLAYS DETERMINISTAS 3D",
                    "🎬 DETERMINISTIC 3D REPLAY ARCHIVE",
                ))
                .size(28.0)
                .strong()
                .color(gold),
            );
            ui.add_space(10.0);

            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 234))
                .rounding(18.0)
                .stroke(egui::Stroke::new(2.0_f32, gold))
                .inner_margin(egui::Margin::same(22.0))
                .show(ui, |ui| {
                    ui.set_width((full_rect.width() - 40.0).clamp(520.0, 920.0));
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} ({})",
                                t("Partidas guardadas en replays/", "Saved matches in replays/"),
                                self.replay_browser.entries.len()
                            ))
                            .strong()
                            .size(15.0)
                            .color(gold),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t("🔄 Actualizar Lista", "🔄 Refresh")).clicked() {
                                self.refresh_replay_catalog();
                            }
                        });
                    });
                    ui.separator();

                    egui::ScrollArea::vertical()
                        .max_height((full_rect.height() - 290.0).max(240.0))
                        .show(ui, |ui| {
                            if self.replay_browser.entries.is_empty() {
                                ui.add_space(24.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        egui::RichText::new(t(
                                            "No se encontraron archivos .json en replays/. Guarda un replay al terminar cualquier duelo.",
                                            "No .json replay files found in replays/. Save a replay after any match.",
                                        ))
                                        .color(egui::Color32::from_rgb(175, 188, 210)),
                                    );
                                });
                            } else {
                                for entry in &self.replay_browser.entries {
                                    egui::Frame::none()
                                        .fill(egui::Color32::from_rgba_unmultiplied(18, 24, 40, 224))
                                        .rounding(12.0)
                                        .stroke(egui::Stroke::new(
                                            1.2_f32,
                                            egui::Color32::from_rgba_unmultiplied(235, 192, 84, 110),
                                        ))
                                        .inner_margin(egui::Margin::same(12.0))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let p0_tex = self
                                                    .art
                                                    .sovereign_texture(ctx, &entry.p0_sovereign, "Celestial")
                                                    .id();
                                                let p1_tex = self
                                                    .art
                                                    .sovereign_texture(ctx, &entry.p1_sovereign, "Legion")
                                                    .id();
                                                ui.image((p0_tex, egui::vec2(40.0, 40.0)));
                                                ui.label(
                                                    egui::RichText::new("VS")
                                                        .strong()
                                                        .color(egui::Color32::from_rgb(248, 92, 96)),
                                                );
                                                ui.image((p1_tex, egui::vec2(40.0, 40.0)));
                                                ui.add_space(10.0);
                                                ui.vertical(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{}  vs  {}   ·   {}",
                                                            short_sovereign_name(&entry.p0_sovereign),
                                                            short_sovereign_name(&entry.p1_sovereign),
                                                            entry.outcome_label
                                                        ))
                                                        .strong()
                                                        .size(14.5)
                                                        .color(egui::Color32::WHITE),
                                                    );
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{} · {} cmds · {} eventos · seed: {}…",
                                                            entry.match_id,
                                                            entry.commands_count,
                                                            entry.events_count,
                                                            entry.seed_commitment_short
                                                        ))
                                                        .small()
                                                        .color(egui::Color32::from_rgb(175, 190, 215)),
                                                    );
                                                });
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add(
                                                                egui::Button::new(
                                                                    egui::RichText::new(t(
                                                                        "▶ Ver en Arena 3D",
                                                                        "▶ Watch in 3D Arena",
                                                                    ))
                                                                    .strong()
                                                                    .color(egui::Color32::from_rgb(12, 14, 22)),
                                                                )
                                                                .fill(gold)
                                                                .rounding(10.0),
                                                            )
                                                            .clicked()
                                                        {
                                                            selected_replay_path = Some(entry.path.clone());
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(8.0);
                                }
                            }
                        });

                    if let Some((ref msg, ok)) = self.replay_browser.status_msg {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new(msg)
                                .strong()
                                .color(if ok { emerald } else { egui::Color32::from_rgb(248, 113, 113) }),
                        );
                    }
                });
        });

        if let Some(path) = selected_replay_path {
            self.start_3d_replay(&path);
        }
    }

    fn ui_online_reconnecting_overlay(&mut self, ctx: &egui::Context) {
        let recon_info = match &self.session {
            MatchSession::OnlineHost {
                client,
                connect_hint,
                ..
            } => match &client.state {
                WsConnState::Reconnecting {
                    attempt,
                    max_attempts,
                    next_retry_secs,
                } => Some((
                    true,
                    format!(
                        "{connect_hint} · Intento {attempt}/{max_attempts} (reintento en {next_retry_secs:.1}s)"
                    ),
                )),
                WsConnState::Disconnected(reason) => Some((false, format!("{connect_hint}: {reason}"))),
                _ => None,
            },
            MatchSession::OnlineClient {
                client,
                server_addr,
                ..
            }
            | MatchSession::OnlineSpectator {
                client,
                server_addr,
                ..
            } => match &client.state {
                WsConnState::Reconnecting {
                    attempt,
                    max_attempts,
                    next_retry_secs,
                } => Some((
                    true,
                    format!(
                        "{server_addr} · Intento {attempt}/{max_attempts} (reintento en {next_retry_secs:.1}s)"
                    ),
                )),
                WsConnState::Disconnected(reason) => Some((false, format!("{server_addr}: {reason}"))),
                _ => None,
            },
            _ => None,
        };

        let Some((is_reconnecting, detail)) = recon_info else {
            return;
        };

        let mut leave = false;
        viewport_area(
            "online_reconnecting_modal",
            self.last_viewport,
            egui::Align2::CENTER_CENTER,
            egui::Vec2::ZERO,
        )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let border = if is_reconnecting {
                    egui::Color32::from_rgb(245, 200, 82)
                } else {
                    egui::Color32::from_rgb(248, 86, 86)
                };
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 244))
                    .rounding(18.0)
                    .stroke(egui::Stroke::new(2.5_f32, border))
                    .inner_margin(egui::Margin::same(26.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(if is_reconnecting {
                                    self.tr("🟡 RECONECTANDO AL DUELO...", "🟡 RECONNECTING TO MATCH...")
                                } else {
                                    self.tr("🔴 CONEXIÓN PERDIDA", "🔴 CONNECTION LOST")
                                })
                                .strong()
                                .size(22.0)
                                .color(border),
                            );
                            ui.add_space(6.0);
                            ui.label(detail);
                            ui.add_space(14.0);
                            if ui
                                .button(self.tr("Volver al Lobby Online", "Return to Online Lobby"))
                                .clicked()
                            {
                                leave = true;
                            }
                        });
                    });
            });

        if leave {
            self.leave_online_session();
            self.screen = AppScreen::OnlineLobby;
        }
    }

    fn ui_replay_playback_bar(&mut self, ctx: &egui::Context) {
        let (total_cmds, mut cur_step, mut auto_play, mut speed, mut perspective, verified) =
            match &self.session {
                MatchSession::ReplayPlayback {
                    replay,
                    step_index,
                    auto_play,
                    speed,
                    perspective,
                    verified_deterministic,
                    ..
                } => (
                    replay.commands.len(),
                    *step_index,
                    *auto_play,
                    *speed,
                    *perspective,
                    *verified_deterministic,
                ),
                _ => return,
            };

        let mut seek_target: Option<usize> = None;
        let mut step_fwd = false;
        let mut exit_replay = false;
        let gold = egui::Color32::from_rgb(235, 192, 84);

        viewport_area(
            "replay_playback_bar_3d",
            self.last_viewport,
            egui::Align2::CENTER_BOTTOM,
            egui::vec2(0.0, -14.0),
        )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 240))
                    .rounding(16.0)
                    .stroke(egui::Stroke::new(2.0_f32, gold))
                    .inner_margin(egui::Margin::symmetric(18.0, 10.0))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.button("⏮").clicked() {
                                auto_play = false;
                                seek_target = Some(0);
                            }
                            if ui.button("◀").clicked() {
                                auto_play = false;
                                seek_target = Some(cur_step.saturating_sub(1));
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(if auto_play { "⏸ Pausa" } else { "▶ Play" })
                                            .strong()
                                            .color(egui::Color32::from_rgb(12, 14, 22)),
                                    )
                                    .fill(gold)
                                    .rounding(10.0),
                                )
                                .clicked()
                            {
                                auto_play = !auto_play;
                            }
                            if ui.button("▶|").clicked() {
                                auto_play = false;
                                step_fwd = true;
                            }
                            if ui.button("⏭").clicked() {
                                auto_play = false;
                                seek_target = Some(total_cmds);
                            }

                            ui.separator();
                            let prev_step = cur_step;
                            ui.add(
                                egui::Slider::new(&mut cur_step, 0..=total_cmds.max(1))
                                    .text(format!("/ {total_cmds}")),
                            );
                            if cur_step != prev_step {
                                auto_play = false;
                                seek_target = Some(cur_step);
                            }

                            ui.separator();
                            for spd in [0.5_f32, 1.0, 2.0, 4.0] {
                                if ui
                                    .selectable_label((speed - spd).abs() < 0.05, format!("{spd}x"))
                                    .clicked()
                                {
                                    speed = spd;
                                }
                            }

                            ui.separator();
                            if ui
                                .button(format!("👁 P{}", perspective + 1))
                                .clicked()
                            {
                                perspective = if perspective == 0 { 1 } else { 0 };
                            }
                            if verified {
                                ui.label(
                                    egui::RichText::new("✔ Determinismo")
                                        .small()
                                        .strong()
                                        .color(egui::Color32::from_rgb(52, 211, 153)),
                                );
                            }
                            if ui.button(self.tr("Salir", "Exit")).clicked() {
                                exit_replay = true;
                            }
                        });
                    });
            });

        if let MatchSession::ReplayPlayback {
            auto_play: ref mut ap,
            speed: ref mut sp,
            perspective: ref mut pers,
            ..
        } = self.session
        {
            *ap = auto_play;
            *sp = speed;
            *pers = perspective;
        }

        if let Some(target) = seek_target {
            self.replay_seek_to_step(target);
        } else if step_fwd {
            self.replay_step_forward();
        }
        if exit_replay {
            self.session = MatchSession::OfflineBot;
            self.engine = None;
            self.refresh_replay_catalog();
            self.screen = AppScreen::Replays;
        }
    }

    fn ui_options_screen(&mut self, ui: &mut egui::Ui, full_rect: egui::Rect) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        let is_en = self.lang == UiLang::En;
        let t = |es: &'static str, en: &'static str| if is_en { en } else { es };
        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            self.ui_top_product_nav(ui);
            ui.add_space((full_rect.height() * 0.04).max(16.0));

            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 236))
                .rounding(18.0)
                .stroke(egui::Stroke::new(2.0_f32, gold))
                .inner_margin(egui::Margin::same(26.0))
                .show(ui, |ui| {
                    ui.set_width(720.0);
                    ui.label(
                        egui::RichText::new(t(
                            "OPCIONES DE CALIDAD GRÁFICA, AUDIO & ACCESIBILIDAD",
                            "GRAPHICS QUALITY, AUDIO & ACCESSIBILITY OPTIONS",
                        ))
                        .size(20.0)
                        .strong()
                        .color(gold),
                    );
                    ui.add_space(14.0);

                    ui.columns(2, |cols| {
                        // Left column: 3D Graphics Quality & Audio Mixer
                        cols[0].group(|ui| {
                            ui.label(
                                egui::RichText::new(t("Calidad Gráfica 3D (wgpu)", "3D Graphics Quality (wgpu)"))
                                    .strong()
                                    .color(gold),
                            );
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(self.graphics.preset == GraphicsPreset::Ultra, "Ultra")
                                    .clicked()
                                {
                                    self.graphics = GraphicsQualitySettings::default();
                                }
                                if ui
                                    .selectable_label(
                                        self.graphics.preset == GraphicsPreset::High,
                                        t("Alta", "High"),
                                    )
                                    .clicked()
                                {
                                    self.graphics = GraphicsQualitySettings {
                                        preset: GraphicsPreset::High,
                                        msaa_4x: true,
                                        bloom: true,
                                        ssao: false,
                                        shadows: true,
                                        particles: true,
                                    };
                                }
                                if ui
                                    .selectable_label(
                                        self.graphics.preset == GraphicsPreset::Performance,
                                        t("Rendimiento", "Performance"),
                                    )
                                    .clicked()
                                {
                                    self.graphics = GraphicsQualitySettings {
                                        preset: GraphicsPreset::Performance,
                                        msaa_4x: false,
                                        bloom: false,
                                        ssao: false,
                                        shadows: false,
                                        particles: true,
                                    };
                                }
                            });
                            ui.checkbox(&mut self.graphics.msaa_4x, "MSAA 4x Antialiasing");
                            ui.checkbox(&mut self.graphics.bloom, "Bloom HDR Emissive Glow");
                            ui.checkbox(&mut self.graphics.ssao, "SSAO Ambient Occlusion");
                            ui.checkbox(&mut self.graphics.shadows, t("Sombras 3D Dinámicas", "Dynamic 3D Shadows"));
                            ui.checkbox(&mut self.graphics.particles, t("Partículas GPU", "GPU Particles"));
                        });

                        cols[0].add_space(10.0);
                        cols[0].group(|ui| {
                            ui.label(
                                egui::RichText::new(t("Mezclador de Audio", "Audio Mixer"))
                                    .strong()
                                    .color(gold),
                            );
                            ui.checkbox(
                                &mut self.sound_enabled,
                                t("Sonido Habilitado", "Audio Enabled"),
                            );
                            if ui
                                .add(egui::Slider::new(&mut self.master_vol, 0.0..=1.0).text("Master"))
                                .changed()
                            {
                                self.audio.set_bus_volume(AudioBus::Master, self.master_vol);
                            }
                            if ui
                                .add(
                                    egui::Slider::new(&mut self.music_vol, 0.0..=1.0)
                                        .text(t("Música", "Music")),
                                )
                                .changed()
                            {
                                self.audio.set_bus_volume(AudioBus::Music, self.music_vol);
                            }
                            if ui
                                .add(egui::Slider::new(&mut self.sfx_vol, 0.0..=1.0).text("SFX"))
                                .changed()
                            {
                                self.audio.set_bus_volume(AudioBus::Sfx, self.sfx_vol);
                            }
                            if ui
                                .add(
                                    egui::Slider::new(&mut self.voice_vol, 0.0..=1.0)
                                        .text(t("Voces", "Voice")),
                                )
                                .changed()
                            {
                                self.audio.set_bus_volume(AudioBus::Voice, self.voice_vol);
                            }
                        });

                        // Right column: Language & Accessibility
                        cols[1].group(|ui| {
                            ui.label(
                                egui::RichText::new(t("Idioma & Accesibilidad", "Language & Accessibility"))
                                    .strong()
                                    .color(gold),
                            );
                            ui.horizontal(|ui| {
                                ui.label(t("Idioma:", "Language:"));
                                if ui.selectable_label(self.lang == UiLang::Es, "Español").clicked() {
                                    self.set_lang(UiLang::Es);
                                }
                                if ui.selectable_label(self.lang == UiLang::En, "English").clicked() {
                                    self.set_lang(UiLang::En);
                                }
                            });
                            ui.add_space(6.0);
                            ui.checkbox(
                                &mut self.accessibility.reduced_motion,
                                t("Movimiento Reducido (desactiva sacudidas)", "Reduced Motion (disables shake)"),
                            );
                            ui.checkbox(
                                &mut self.accessibility.subtitles_enabled,
                                t("Subtítulos de Soberanos", "Sovereign Voice Subtitles"),
                            );
                            ui.checkbox(
                                &mut self.accessibility.show_non_color_badges,
                                t("Insignias de rareza no dependientes del color", "Non-color rarity badges"),
                            );
                            ui.checkbox(
                                &mut self.accessibility.streamer_mode,
                                t("Modo Streamer (oculta rutas locales)", "Streamer Mode (hides local paths)"),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.label(t("Daltonismo:", "Colorblind:"));
                                egui::ComboBox::from_id_salt("cb_mode_opt")
                                    .selected_text(format!("{:?}", self.accessibility.colorblind_mode))
                                    .show_ui(ui, |ui| {
                                        for m in [
                                            ColorblindMode::None,
                                            ColorblindMode::Protanopia,
                                            ColorblindMode::Deuteranopia,
                                            ColorblindMode::Tritanopia,
                                            ColorblindMode::HighContrast,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.accessibility.colorblind_mode,
                                                m,
                                                format!("{m:?}"),
                                            );
                                        }
                                    });
                            });
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(t(
                                    "Pipeline .glb activo: coloca tus modelos 3D riggeados en assets/models/<card_id>.glb o <arquetipo>.glb",
                                    "Live .glb pipeline: drop rigged 3D models into assets/models/<card_id>.glb or <archetype>.glb",
                                ))
                                .size(11.5)
                                .color(egui::Color32::from_rgb(168, 198, 232)),
                            );
                        });
                    });

                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(t("← Volver al Menú", "← Back to Menu"))
                                        .strong()
                                        .color(egui::Color32::from_rgb(12, 14, 22)),
                                )
                                .fill(gold)
                                .min_size(egui::vec2(210.0, 38.0))
                                .rounding(18.0),
                            )
                            .clicked()
                        {
                            self.screen = AppScreen::MainMenu;
                        }
                        if self.has_active_match()
                            && ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new(t("⚔ Volver al Duelo", "⚔ Return to Duel"))
                                            .strong()
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(egui::Color32::from_rgb(44, 152, 92))
                                    .min_size(egui::vec2(210.0, 38.0))
                                    .rounding(18.0),
                                )
                                .clicked()
                        {
                            self.screen = AppScreen::Match;
                        }
                    });
                });
        });
    }

    fn ui_deck_builder_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full_rect: egui::Rect) {
        let gold = egui::Color32::from_rgb(235, 192, 84);
        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            self.ui_top_product_nav(ui);
        });
        ui.add_space(10.0);

        let panel_h = (full_rect.height() - 92.0).max(420.0);
        let deck_faction = self.deck_builder.deck.faction.clone();
        let validation = self.deck_builder.deck.validate(&self.catalog, &self.ruleset);

        // Count current copies in the active builder deck
        let mut copy_counts: BTreeMap<String, usize> = BTreeMap::new();
        for cid in &self.deck_builder.deck.cards {
            *copy_counts.entry(cid.clone()).or_insert(0) += 1;
        }

        // Filter catalog cards matching faction legality + user filters
        let search_lc = self.deck_builder.search_query.to_lowercase();
        let faction_filter = self.deck_builder.faction_filter.clone();
        let cost_filter = self.deck_builder.cost_filter;
        let rarity_filter = self.deck_builder.rarity_filter;
        let mut filtered_cards: Vec<CardDefinition> = self
            .catalog
            .cards
            .values()
            .filter(|def| {
                if !def.collectible || !def.enabled {
                    return false;
                }
                if !def.faction.eq_ignore_ascii_case("Neutral")
                    && !def.faction.eq_ignore_ascii_case(&deck_faction)
                {
                    return false;
                }
                if faction_filter != "All" && !def.faction.eq_ignore_ascii_case(&faction_filter) {
                    return false;
                }
                if let Some(cf) = cost_filter {
                    if cf >= 7 {
                        if def.cost < 7 {
                            return false;
                        }
                    } else if def.cost != cf {
                        return false;
                    }
                }
                if let Some(rf) = rarity_filter {
                    if def.rarity != rf {
                        return false;
                    }
                }
                if !search_lc.is_empty()
                    && !def.id.to_lowercase().contains(&search_lc)
                    && !pretty_card_name(&def.id).to_lowercase().contains(&search_lc)
                {
                    return false;
                }
                true
            })
            .cloned()
            .collect();
        filtered_cards.sort_by(|a, b| a.cost.cmp(&b.cost).then_with(|| a.id.cmp(&b.id)));

        let mut add_card_id: Option<String> = None;
        let mut remove_card_id: Option<String> = None;
        let mut trigger_export = false;
        let mut trigger_import = false;
        let mut trigger_autofill = false;
        let mut trigger_save = false;

        let lbl_search = self.tr("Buscar carta:", "Search card:").to_string();
        let lbl_cost = self.tr("Coste:", "Cost:").to_string();
        let lbl_all = self.tr("Todas", "All").to_string();
        let lbl_deck_name = self.tr("Nombre:", "Name:").to_string();
        let lbl_sov = self.tr("Soberano:", "Sovereign:").to_string();
        let lbl_curve = self.tr("Curva de Energía", "Energy Curve").to_string();
        let lbl_export = self.tr("Exportar LURO1", "Export LURO1").to_string();
        let lbl_import = self.tr("Importar", "Import").to_string();
        let lbl_autofill = self.tr("Auto-Completar", "Auto-Fill").to_string();
        let lbl_save = self.tr("Guardar & Usar", "Save & Play").to_string();
        let lbl_legal = self.tr("✔ MAZO LEGAL", "✔ LEGAL DECK").to_string();
        let lbl_code_hint = self.tr("Pega código LURO1-...", "Paste LURO1-... code").to_string();

        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let total_w = (full_rect.width() - 32.0).max(860.0);
            let left_w = total_w * 0.63;
            let right_w = total_w - left_w - 12.0;

            // LEFT PANEL: Visual Card Catalog Gallery
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 232))
                .rounding(16.0)
                .stroke(egui::Stroke::new(1.8_f32, gold))
                .inner_margin(egui::Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_width(left_w - 28.0);
                    ui.set_min_height(panel_h - 28.0);

                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&lbl_search).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut self.deck_builder.search_query)
                                .desired_width(160.0),
                        );
                        ui.separator();
                        ui.label(&lbl_cost);
                        if ui
                            .selectable_label(self.deck_builder.cost_filter.is_none(), &lbl_all)
                            .clicked()
                        {
                            self.deck_builder.cost_filter = None;
                        }
                        for c in 1..=7 {
                            let label = if c == 7 { "7+".to_string() } else { format!("{c}") };
                            if ui
                                .selectable_label(self.deck_builder.cost_filter == Some(c), label)
                                .clicked()
                            {
                                self.deck_builder.cost_filter = Some(c);
                            }
                        }
                        ui.separator();
                        for (lbl, rf) in [
                            ("★", None),
                            ("C", Some(Rarity::Common)),
                            ("R", Some(Rarity::Rare)),
                            ("E", Some(Rarity::Epic)),
                            ("L", Some(Rarity::Legendary)),
                        ] {
                            if ui
                                .selectable_label(self.deck_builder.rarity_filter == rf, lbl)
                                .clicked()
                            {
                                self.deck_builder.rarity_filter = rf;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    egui::ScrollArea::vertical()
                        .max_height(panel_h - 86.0)
                        .show(ui, |ui| {
                            let cols = ((left_w - 52.0) / 148.0).floor().max(3.0) as usize;
                            for row in filtered_cards.chunks(cols) {
                                ui.horizontal(|ui| {
                                    for def in row {
                                        let owned = copy_counts.get(&def.id).copied().unwrap_or(0);
                                        let max_c = if def.rarity == Rarity::Legendary {
                                            self.ruleset.max_copies_legendary
                                        } else {
                                            self.ruleset.max_copies_ordinary
                                        };
                                        let can_add = owned < max_c
                                            && self.deck_builder.deck.cards.len() < self.ruleset.deck_size;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            egui::vec2(134.0, 176.0),
                                            egui::Sense::click(),
                                        );
                                        let p = ui.painter();
                                        let border = if resp.hovered() && can_add {
                                            egui::Color32::from_rgb(74, 245, 142)
                                        } else {
                                            rarity_color(def.rarity)
                                        };
                                        p.rect_filled(
                                            rect,
                                            10.0,
                                            egui::Color32::from_rgb(16, 18, 30),
                                        );
                                        let tex_id = self.art.card_texture(ctx, def).id();
                                        let art_r = egui::Rect::from_min_max(
                                            rect.min + egui::vec2(7.0, 7.0),
                                            egui::pos2(rect.max.x - 7.0, rect.min.y + 96.0),
                                        );
                                        p.image(
                                            tex_id,
                                            art_r,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            if can_add {
                                                egui::Color32::WHITE
                                            } else {
                                                egui::Color32::from_rgb(130, 134, 148)
                                            },
                                        );
                                        if let Some(fid) = self.ui_sprites.card_frame(ctx, def.rarity) {
                                            p.image(
                                                fid,
                                                rect,
                                                egui::Rect::from_min_max(
                                                    egui::pos2(0.0, 0.0),
                                                    egui::pos2(1.0, 1.0),
                                                ),
                                                egui::Color32::WHITE,
                                            );
                                        } else {
                                            p.rect_stroke(rect, 10.0, egui::Stroke::new(2.0_f32, border));
                                        }
                                        // Cost & Copy badge
                                        paint_metallic_orb(
                                            p,
                                            rect.min + egui::vec2(14.0, 14.0),
                                            12.5,
                                            egui::Color32::from_rgb(32, 118, 245),
                                            gold,
                                            &format!("{}", def.cost),
                                            12.0,
                                        );
                                        p.rect_filled(
                                            egui::Rect::from_center_size(
                                                egui::pos2(rect.max.x - 22.0, rect.min.y + 16.0),
                                                egui::vec2(34.0, 18.0),
                                            ),
                                            6.0,
                                            egui::Color32::from_rgba_unmultiplied(10, 14, 24, 220),
                                        );
                                        p.text(
                                            egui::pos2(rect.max.x - 22.0, rect.min.y + 16.0),
                                            egui::Align2::CENTER_CENTER,
                                            format!("{owned}/{max_c}"),
                                            egui::FontId::proportional(11.0),
                                            if owned >= max_c {
                                                gold
                                            } else {
                                                egui::Color32::WHITE
                                            },
                                        );
                                        p.text(
                                            egui::pos2(rect.center().x, art_r.max.y + 14.0),
                                            egui::Align2::CENTER_CENTER,
                                            truncate_str(&pretty_card_name(&def.id), 16),
                                            egui::FontId::proportional(11.5),
                                            egui::Color32::from_rgb(252, 244, 224),
                                        );
                                        let stats_line = if def.card_type == CardType::Creature {
                                            format!("⚔{}  ♥{}", def.attack, def.health)
                                        } else {
                                            format!("{:?}", def.card_type)
                                        };
                                        p.text(
                                            egui::pos2(rect.center().x, rect.max.y - 20.0),
                                            egui::Align2::CENTER_CENTER,
                                            stats_line,
                                            egui::FontId::proportional(11.5),
                                            egui::Color32::from_rgb(212, 220, 240),
                                        );
                                        if resp.clicked() && can_add {
                                            add_card_id = Some(def.id.clone());
                                        }
                                        ui.add_space(6.0);
                                    }
                                });
                                ui.add_space(6.0);
                            }
                        });
                });

            ui.add_space(12.0);

            // RIGHT PANEL: Active Deck, Visual Energy Curve & LURO1 Import/Export
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 236))
                .rounding(16.0)
                .stroke(egui::Stroke::new(1.8_f32, gold))
                .inner_margin(egui::Margin::same(14.0))
                .show(ui, |ui| {
                    ui.set_width(right_w - 28.0);
                    ui.set_min_height(panel_h - 28.0);

                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&lbl_deck_name).strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut self.deck_builder.deck.name)
                                .desired_width(185.0),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}/{}",
                                self.deck_builder.deck.cards.len(),
                                self.ruleset.deck_size
                            ))
                            .strong()
                            .size(16.0)
                            .color(if self.deck_builder.deck.cards.len() == self.ruleset.deck_size {
                                egui::Color32::from_rgb(74, 245, 142)
                            } else {
                                gold
                            }),
                        );
                    });

                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&lbl_sov).strong());
                        for (sid, fac, label) in [
                            ("sov_aurelia", "Celestial", "Aurelia (Celestial)"),
                            ("sov_malachar", "Legion", "Malachar (Legion)"),
                        ] {
                            let active = self.deck_builder.deck.sovereign_id == sid;
                            if ui.selectable_label(active, label).clicked() && !active {
                                self.deck_builder.deck.sovereign_id = sid.into();
                                self.deck_builder.deck.faction = fac.into();
                                self.deck_builder.deck.cards.retain(|cid| {
                                    self.catalog.get_card(cid).is_ok_and(|d| {
                                        d.faction.eq_ignore_ascii_case("Neutral")
                                            || d.faction.eq_ignore_ascii_case(fac)
                                    })
                                });
                            }
                        }
                    });

                    // Validation status badge
                    match &validation {
                        Ok(analytics) => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{lbl_legal}  ·  Avg {:.1}⚡  ·  {:?}",
                                    analytics.average_cost, analytics.estimated_archetype
                                ))
                                .strong()
                                .color(egui::Color32::from_rgb(74, 245, 142)),
                            );
                        }
                        Err(errs) => {
                            if let Some(first) = errs.first() {
                                ui.label(
                                    egui::RichText::new(format!("⚠ {first}"))
                                        .size(11.5)
                                        .color(egui::Color32::from_rgb(248, 128, 128)),
                                );
                            }
                        }
                    }

                    // Visual Energy Curve Bar Chart (1..7+)
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(&lbl_curve).size(12.0).color(gold));
                    let mut buckets = [0u32; 7];
                    for cid in &self.deck_builder.deck.cards {
                        if let Ok(d) = self.catalog.get_card(cid) {
                            let idx = (d.cost.saturating_sub(1) as usize).min(6);
                            buckets[idx] += 1;
                        }
                    }
                    let max_b = buckets.iter().copied().max().unwrap_or(1).max(1) as f32;
                    let (curve_r, _) =
                        ui.allocate_exact_size(egui::vec2(right_w - 40.0, 56.0), egui::Sense::hover());
                    let cp = ui.painter();
                    cp.rect_filled(curve_r, 8.0, egui::Color32::from_rgb(14, 18, 30));
                    let bw = curve_r.width() / 7.0;
                    for (i, &cnt) in buckets.iter().enumerate() {
                        let bh = (cnt as f32 / max_b) * 32.0;
                        let bx = curve_r.min.x + i as f32 * bw + 6.0;
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(bx, curve_r.max.y - 16.0 - bh),
                            egui::pos2(bx + bw - 12.0, curve_r.max.y - 16.0),
                        );
                        cp.rect_filled(bar, 3.0, gold);
                        cp.text(
                            egui::pos2(bar.center().x, curve_r.max.y - 8.0),
                            egui::Align2::CENTER_CENTER,
                            if i == 6 { "7+".to_string() } else { format!("{}", i + 1) },
                            egui::FontId::proportional(10.0),
                            egui::Color32::from_rgb(200, 210, 232),
                        );
                        if cnt > 0 {
                            cp.text(
                                egui::pos2(bar.center().x, bar.min.y - 6.0),
                                egui::Align2::CENTER_CENTER,
                                format!("{cnt}"),
                                egui::FontId::proportional(9.5),
                                egui::Color32::WHITE,
                            );
                        }
                    }

                    ui.add_space(6.0);
                    // Compact deck list with quick remove (`-`)
                    egui::ScrollArea::vertical()
                        .max_height((panel_h - 290.0).max(140.0))
                        .show(ui, |ui| {
                            let mut entries: Vec<(String, usize, u32, Rarity)> = copy_counts
                                .iter()
                                .filter_map(|(cid, &cnt)| {
                                    self.catalog
                                        .get_card(cid)
                                        .ok()
                                        .map(|d| (cid.clone(), cnt, d.cost, d.rarity))
                                })
                                .collect();
                            entries.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
                            for (cid, cnt, cost, rar) in entries {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!("[{cost}⚡]"))
                                            .strong()
                                            .color(egui::Color32::from_rgb(96, 188, 255)),
                                    );
                                    ui.label(
                                        egui::RichText::new(pretty_card_name(&cid))
                                            .color(rarity_color(rar)),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui.small_button("−").clicked() {
                                                remove_card_id = Some(cid.clone());
                                            }
                                            ui.label(egui::RichText::new(format!("x{cnt}")).strong());
                                        },
                                    );
                                });
                            }
                        });

                    ui.separator();
                    // LURO1-... Deck Code Import / Export bar
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.deck_builder.deck_code_input)
                                .hint_text(&lbl_code_hint)
                                .desired_width((right_w - 220.0).max(130.0)),
                        );
                        if ui.button(&lbl_export).clicked() {
                            trigger_export = true;
                        }
                        if ui.button(&lbl_import).clicked() {
                            trigger_import = true;
                        }
                    });
                    if let Some((ref msg, ok)) = self.deck_builder.status_msg {
                        ui.label(
                            egui::RichText::new(msg)
                                .size(11.5)
                                .color(if ok {
                                    egui::Color32::from_rgb(74, 245, 142)
                                } else {
                                    egui::Color32::from_rgb(248, 128, 128)
                                }),
                        );
                    }

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button(&lbl_autofill).clicked() {
                            trigger_autofill = true;
                        }
                        let save_btn = egui::Button::new(
                            egui::RichText::new(&lbl_save)
                                .strong()
                                .color(egui::Color32::from_rgb(12, 14, 22)),
                        )
                        .fill(gold)
                        .rounding(12.0);
                        if ui.add(save_btn).clicked() {
                            trigger_save = true;
                        }
                    });
                });
        });

        // Apply Deck Builder actions
        if let Some(cid) = add_card_id {
            self.deck_builder.deck.cards.push(cid);
            self.play_dark_sfx(DarkSfx::CardHover);
        }
        if let Some(cid) = remove_card_id {
            if let Some(pos) = self.deck_builder.deck.cards.iter().position(|c| c == &cid) {
                self.deck_builder.deck.cards.remove(pos);
                self.play_dark_sfx(DarkSfx::CardDrag);
            }
        }
        if trigger_export {
            match self.deck_builder.deck.encode_deck_code() {
                Ok(code) => {
                    ctx.copy_text(code.clone());
                    self.deck_builder.deck_code_input = code;
                    self.deck_builder.status_msg = Some((
                        self.tr("Código LURO1 copiado al portapapeles ✔", "LURO1 code copied to clipboard ✔")
                            .to_string(),
                        true,
                    ));
                }
                Err(e) => {
                    self.deck_builder.status_msg = Some((format!("Error: {e}"), false));
                }
            }
        }
        if trigger_import {
            let raw = self.deck_builder.deck_code_input.trim().to_string();
            match DeckList::decode_deck_code(&raw) {
                Ok(decoded) => {
                    self.deck_builder.deck = decoded;
                    self.deck_builder.status_msg = Some((
                        self.tr("Mazo LURO1 importado ✔", "LURO1 deck imported ✔").to_string(),
                        true,
                    ));
                    self.play_dark_sfx(DarkSfx::CardDraw);
                }
                Err(e) => {
                    self.deck_builder.status_msg = Some((format!("Código inválido: {e}"), false));
                }
            }
        }
        if trigger_autofill {
            let fac = self.deck_builder.deck.faction.clone();
            let pool: Vec<CardDefinition> = self
                .catalog
                .cards
                .values()
                .filter(|d| {
                    d.collectible
                        && d.enabled
                        && (d.faction.eq_ignore_ascii_case("Neutral")
                            || d.faction.eq_ignore_ascii_case(&fac))
                })
                .cloned()
                .collect();
            for def in pool {
                if self.deck_builder.deck.cards.len() >= self.ruleset.deck_size {
                    break;
                }
                let max_c = if def.rarity == Rarity::Legendary {
                    self.ruleset.max_copies_legendary
                } else {
                    self.ruleset.max_copies_ordinary
                };
                let cur = self
                    .deck_builder
                    .deck
                    .cards
                    .iter()
                    .filter(|c| *c == &def.id)
                    .count();
                for _ in cur..max_c {
                    if self.deck_builder.deck.cards.len() >= self.ruleset.deck_size {
                        break;
                    }
                    self.deck_builder.deck.cards.push(def.id.clone());
                }
            }
            self.play_dark_sfx(DarkSfx::ManaGain);
        }
        if trigger_save {
            match self.deck_builder.deck.validate(&self.catalog, &self.ruleset) {
                Ok(_) => {
                    let saved = self.deck_builder.deck.clone();
                    let safe_name: String = saved
                        .name
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
                        .collect();
                    let out_dir = self.project_dir.join("decks");
                    let _ = fs::create_dir_all(&out_dir);
                    let out_path = out_dir.join(format!("{safe_name}.json"));
                    if let Ok(json) = serde_json::to_string_pretty(&saved) {
                        let _ = fs::write(&out_path, json);
                    }
                    if let Some(pos) = self.decks.iter().position(|d| d.name == saved.name) {
                        self.decks[pos] = saved;
                        self.selected_player_deck = pos;
                    } else {
                        self.decks.push(saved);
                        self.selected_player_deck = self.decks.len() - 1;
                    }
                    self.deck_builder.status_msg = Some((
                        self.tr("Mazo guardado y seleccionado ✔", "Deck saved & selected ✔").to_string(),
                        true,
                    ));
                    self.play_dark_sfx(DarkSfx::VictoryFanfare);
                    self.screen = AppScreen::MainMenu;
                }
                Err(errs) => {
                    self.deck_builder.status_msg = Some((
                        errs.first()
                            .cloned()
                            .unwrap_or_else(|| "Invalid deck".into()),
                        false,
                    ));
                }
            }
        }
    }

    fn ui_match_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, full_rect: egui::Rect) {
        let Some(view) = self.active_player_view() else {
            self.screen = AppScreen::MainMenu;
            return;
        };
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let read_only = self.is_read_only_session();

        let time_s = ctx.input(|i| i.time);
        let pointer_pos = ctx.pointer_hover_pos();
        let primary_released = ctx.input(|i| i.pointer.primary_released());

        self.hovered_card = None;
        let mut pending_cmd: Option<RuleCommand> = None;
        let mut new_targeting: Option<TargetingMode> = None;

        // 1. CORNER FLOATING HUDs (Full-screen Mythic-Cards/Hearthstone Layout — ZERO side panel!)
        self.ui_corner_huds(ctx, &view, full_rect, &mut pending_cmd, &mut new_targeting);

        // 1B. INTERACTIVE 3D BOARD PLINTH SELECTOR (highlights every available empty plinth 0..7 when placing a creature!)
        if !read_only {
            self.ui_interactive_empty_plinths(
                ui,
                ctx,
                &view,
                full_rect,
                time_s,
                pointer_pos,
                &mut pending_cmd,
                &mut new_targeting,
            );
        }

        // 2. LIVE 3D PROJECTED BEASTS INTERACTION & FLOATING NAMEPLATES DIRECTLY ON THE 3D ARENA!
        self.ui_projected_3d_beasts(
            ui,
            &view,
            full_rect,
            time_s,
            &mut pending_cmd,
            &mut new_targeting,
        );

        // 3. PIXEL-PERFECT ANCHORED TOP & BOTTOM CHROME (Exact Hearthstone Reference at ANY resolution!)
        // Top-Center: Arched Oval Enemy Hand Fan + Enemy Gothic Arch Sovereign + Enemy Power
        viewport_area(
            "hs_top_enemy_chrome",
            full_rect,
            egui::Align2::CENTER_TOP,
            egui::vec2(0.0, -4.0),
        )
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    self.ui_enemy_hand_backs(ui, &view);
                    ui.add_space(4.0);
                    self.ui_sovereign_medallion(
                        ui,
                        ctx,
                        &view,
                        rival_pid,
                        time_s,
                        &mut pending_cmd,
                        &mut new_targeting,
                    );
                });
            });

        // Center: Reaction Banner (only when active) & 3D Summon Drop Ring (only while dragging)
        if !read_only && view.reaction_prompt.is_some() {
            viewport_area(
                "hs_center_reaction",
                full_rect,
                egui::Align2::CENTER_CENTER,
                egui::vec2(0.0, 0.0),
            )
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    self.ui_center_rift_and_reaction(ui, &view, &mut pending_cmd);
                });
        }
        if matches!(self.targeting, Some(TargetingMode::DragUntargetedCard { .. })) {
            let p = ui.painter();
            let c = egui::pos2(full_rect.center().x, full_rect.center().y + 42.0);
            p.circle_stroke(
                c,
                46.0 + ((time_s * 6.0).sin() as f32) * 5.0,
                egui::Stroke::new(2.5_f32, egui::Color32::from_rgb(255, 212, 82)),
            );
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "SOLTAR PARA\nLANZAR",
                egui::FontId::proportional(13.0),
                egui::Color32::from_rgb(255, 232, 145),
            );
        }

        // Bottom-Center: Player Gothic Arch Sovereign + HP Orb positioned cleanly ABOVE the player's hand!
        viewport_area(
            "hs_bottom_player_hero",
            full_rect,
            egui::Align2::CENTER_BOTTOM,
            egui::vec2(0.0, -162.0),
        )
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                self.ui_sovereign_medallion(
                    ui,
                    ctx,
                    &view,
                    local_pid,
                    time_s,
                    &mut pending_cmd,
                    &mut new_targeting,
                );
            });

        // Very Bottom-Center: Player Fanned Living 3D Hand tucked cleanly below the Sovereign's HP orb!
        if !matches!(self.session, MatchSession::ReplayPlayback { .. }) {
            viewport_area(
                "hs_bottom_player_hand",
                full_rect,
                egui::Align2::CENTER_BOTTOM,
                egui::vec2(0.0, 56.0),
            )
                .order(egui::Order::Middle)
                .show(ctx, |ui| {
                    self.ui_player_living_hand(
                        ui,
                        ctx,
                        &view,
                        time_s,
                        &mut pending_cmd,
                        &mut new_targeting,
                    );
                });
        }

        // 3. HANDLE PHYSICAL DRAG & DROP RELEASE!
        if !read_only && primary_released {
            if let Some(mode) = self.targeting.clone() {
                match mode {
                    TargetingMode::PlaceCreature {
                        source_pos,
                        is_drag: true,
                        ..
                    } => {
                        if let Some(p) = pointer_pos {
                            let chosen = self.hit_test_empty_plinth(full_rect, p).or_else(|| {
                                if p.y < full_rect.max.y - 160.0 && p.y > full_rect.min.y + 120.0 {
                                    self.nearest_empty_plinth(full_rect, p, 115.0)
                                } else {
                                    None
                                }
                            });
                            if let Some(plinth_idx) = chosen {
                                self.finalize_creature_placement(
                                    &view,
                                    plinth_idx,
                                    full_rect,
                                    &mut pending_cmd,
                                    &mut new_targeting,
                                );
                            } else if p.distance(source_pos) < 35.0 {
                                // Convert quick click into accessible click-to-place mode!
                                if let Some(TargetingMode::PlaceCreature { is_drag, .. }) =
                                    &mut self.targeting
                                {
                                    *is_drag = false;
                                }
                            } else {
                                self.targeting = None;
                            }
                        } else {
                            self.targeting = None;
                        }
                    }
                    TargetingMode::DragUntargetedCard { instance_id, .. } => {
                        // Drop anywhere above the bottom hand strip to play the card!
                        if pointer_pos.is_some_and(|p| p.y < full_rect.max.y - 165.0) {
                            let auto_target = view
                                .own_hand
                                .iter()
                                .find(|c| c.instance_id == instance_id)
                                .and_then(|c| self.catalog.get_card(&c.def_id).ok())
                                .map(|d| d.play_target)
                                .and_then(|f| match f {
                                    TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(local_pid)),
                                    TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(rival_pid)),
                                    _ => None,
                                });
                            pending_cmd = Some(RuleCommand::PlayCard {
                                card_instance_id: instance_id,
                                board_position: None,
                                target: auto_target,
                                choose_option: None,
                            });
                        }
                        self.targeting = None;
                    }
                    TargetingMode::Attack { is_drag: true, .. }
                    | TargetingMode::PlayCard { is_drag: true, .. } => {
                        if let Some(p) = pointer_pos {
                            if let Some(hit_target) = self.hit_test_legal_target(&view, p) {
                                pending_cmd = self.resolve_targeting_click(hit_target);
                            } else {
                                // Keep targeting active if they clicked without dragging far; cancel if dragged onto empty space
                                let src = match &mode {
                                    TargetingMode::Attack { source_pos, .. }
                                    | TargetingMode::PlayCard { source_pos, .. } => *source_pos,
                                    _ => p,
                                };
                                if p.distance(src) > 35.0 {
                                    self.targeting = None;
                                } else {
                                    // Convert quick click into accessible click-to-target mode!
                                    match &mut self.targeting {
                                        Some(TargetingMode::Attack { is_drag, .. }) => *is_drag = false,
                                        Some(TargetingMode::PlayCard { is_drag, .. }) => *is_drag = false,
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        if !read_only {
            if let Some(t) = new_targeting {
                self.targeting = Some(t);
            }
            if let Some(cmd) = pending_cmd {
                self.submit_command(local_pid, cmd);
            }
        }

        // 4. PAINT DRAGGED CARD OR MARCHING BÉZIER TARGETING ARROW!
        if let (Some(mode), Some(cursor)) = (self.targeting.clone(), pointer_pos) {
            match &mode {
                TargetingMode::PlaceCreature {
                    instance_id,
                    def_id,
                    cost,
                    rarity,
                    source_pos,
                    is_drag,
                    ..
                } => {
                    let hovered_plinth = self.hit_test_empty_plinth(full_rect, cursor);
                    if *is_drag {
                        // Draw full AAA living dragged card slightly lifted above hovered plinth so the glowing square stays visible!
                        let card_center = if hovered_plinth.is_some() {
                            cursor + egui::vec2(0.0, -34.0)
                        } else {
                            cursor
                        };
                        let fg = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Tooltip,
                            egui::Id::new("dragged_living_card"),
                        ));
                        let rect = egui::Rect::from_center_size(card_center, egui::vec2(126.0, 176.0));
                        if let (Some(inst), Ok(def)) = (
                            view.own_hand.iter().find(|c| c.instance_id == *instance_id),
                            self.catalog.get_card(def_id).cloned(),
                        ) {
                            let tex_id = self.art.card_texture(ctx, &def).id();
                            let frame_tex = self.ui_sprites.card_frame(ctx, def.rarity);
                            paint_living_hand_card(
                                &fg,
                                rect,
                                inst,
                                &def,
                                tex_id,
                                frame_tex,
                                true,
                                false,
                                true,
                                egui::vec2(0.35, -0.25),
                                time_s,
                            );
                            if hovered_plinth.is_some() {
                                fg.rect_stroke(
                                    rect.expand(4.0),
                                    13.0,
                                    egui::Stroke::new(3.2_f32, egui::Color32::from_rgb(74, 245, 142)),
                                );
                            }
                        } else {
                            fg.rect_filled(rect, 11.0, egui::Color32::from_rgb(22, 24, 38));
                            fg.rect_stroke(rect, 11.0, egui::Stroke::new(3.0_f32, rarity_color(*rarity)));
                            fg.text(
                                rect.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("[{cost}⚡]\n{}", pretty_card_name(def_id)),
                                egui::FontId::proportional(13.5),
                                egui::Color32::WHITE,
                            );
                        }
                    } else {
                        let aim = hovered_plinth
                            .and_then(|idx| {
                                plinth_screen_quad(
                                    self.arena_camera.view_projection(),
                                    idx,
                                    false,
                                    full_rect,
                                )
                                .map(|q| quad_center(&q))
                            })
                            .unwrap_or(cursor);
                        paint_animated_bezier_arrow(
                            ctx,
                            *source_pos,
                            aim,
                            if hovered_plinth.is_some() {
                                egui::Color32::from_rgb(74, 245, 142)
                            } else {
                                egui::Color32::from_rgb(245, 200, 82)
                            },
                            time_s,
                        );
                        let fg = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Tooltip,
                            egui::Id::new("place_creature_label"),
                        ));
                        fg.text(
                            cursor + egui::vec2(0.0, -28.0),
                            egui::Align2::CENTER_CENTER,
                            format!("Invocar: {}", pretty_card_name(def_id)),
                            egui::FontId::proportional(13.5),
                            egui::Color32::from_rgb(255, 232, 130),
                        );
                    }
                }
                TargetingMode::DragUntargetedCard {
                    instance_id,
                    def_id,
                    cost,
                    rarity,
                } => {
                    let fg = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("dragged_living_card"),
                    ));
                    let rect = egui::Rect::from_center_size(cursor, egui::vec2(126.0, 176.0));
                    if let (Some(inst), Ok(def)) = (
                        view.own_hand.iter().find(|c| c.instance_id == *instance_id),
                        self.catalog.get_card(def_id).cloned(),
                    ) {
                        let tex_id = self.art.card_texture(ctx, &def).id();
                        let frame_tex = self.ui_sprites.card_frame(ctx, def.rarity);
                        paint_living_hand_card(
                            &fg,
                            rect,
                            inst,
                            &def,
                            tex_id,
                            frame_tex,
                            true,
                            def.card_type == CardType::Reaction,
                            true,
                            egui::vec2(0.35, -0.25),
                            time_s,
                        );
                    } else {
                        fg.rect_filled(rect, 11.0, egui::Color32::from_rgb(22, 24, 38));
                        fg.rect_stroke(rect, 11.0, egui::Stroke::new(3.0_f32, rarity_color(*rarity)));
                        fg.text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            format!("[{cost}⚡]\n{}", pretty_card_name(def_id)),
                            egui::FontId::proportional(14.0),
                            egui::Color32::WHITE,
                        );
                    }
                }
                TargetingMode::Attack { source_pos, .. } => {
                    paint_animated_bezier_arrow(
                        ctx,
                        *source_pos,
                        cursor,
                        egui::Color32::from_rgb(255, 68, 68),
                        time_s,
                    );
                }
                TargetingMode::PlayCard {
                    def_id, source_pos, ..
                } => {
                    paint_animated_bezier_arrow(
                        ctx,
                        *source_pos,
                        cursor,
                        egui::Color32::from_rgb(56, 189, 248),
                        time_s,
                    );
                    let fg = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("cast_target_label"),
                    ));
                    fg.text(
                        cursor + egui::vec2(0.0, -28.0),
                        egui::Align2::CENTER_CENTER,
                        pretty_card_name(def_id),
                        egui::FontId::proportional(14.0),
                        egui::Color32::from_rgb(125, 211, 252),
                    );
                }
                TargetingMode::ReorganizeHand => {}
            }
        }

        // 5. FLOATING CURSOR TOOLTIP (Mythic-Cards Style!)
        if self.targeting.is_none() {
            if let Some((ref def, stats, anchor)) = self.hovered_card.clone() {
                self.ui_floating_cursor_tooltip(ctx, def, stats, anchor, full_rect);
            }
        }

        // 6. DRAMATIC ELASTIC TURN / REACTION BANNER
        if let Some((ref text, col, rem, total)) = self.banner_msg {
            let progress = 1.0 - (rem / total.max(0.01)).clamp(0.0, 1.0);
            let scale = if progress < 0.15 {
                0.6 + 0.5 * (progress / 0.15)
            } else {
                1.05 - progress * 0.08
            };
            let alpha = if progress > 0.78 {
                ((1.0 - (progress - 0.78) / 0.22) * 255.0) as u8
            } else {
                255
            };
            let fg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new("epic_banner"),
            ));
            let c = egui::pos2(full_rect.center().x, full_rect.center().y - 10.0);
            let box_r = egui::Rect::from_center_size(c, egui::vec2(520.0 * scale, 52.0 * scale));
            fg.rect_filled(
                box_r,
                14.0,
                egui::Color32::from_rgba_unmultiplied(8, 12, 22, (alpha as f32 * 0.85) as u8),
            );
            fg.rect_stroke(
                box_r,
                14.0,
                egui::Stroke::new(
                    2.2_f32,
                    egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
                ),
            );
            fg.text(
                c,
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(20.0 * scale),
                egui::Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), alpha),
            );
        }

        // 6b. NON-INTRUSIVE SOVEREIGN VOICE SUBTITLE OVERLAY
        self.paint_sovereign_voice_subtitle(ctx, full_rect);

        // 7. MULLIGAN, RECONNECTION, 3D REPLAY BAR & VICTORY OVERLAYS
        if !read_only && view.status == MatchStatus::Mulligan {
            let my_done = view
                .players
                .get(local_pid as usize)
                .map(|p| p.mulligan_done)
                .unwrap_or(false);
            if !my_done {
                self.ui_mulligan_overlay(ctx, &view, time_s);
            } else {
                viewport_area(
                    "waiting_rival_mulligan",
                    full_rect,
                    egui::Align2::CENTER_CENTER,
                    egui::Vec2::ZERO,
                )
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 232))
                            .rounding(14.0)
                            .stroke(egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(235, 192, 84)))
                            .inner_margin(egui::Margin::symmetric(24.0, 14.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(self.tr(
                                        "⏳ Esperando Mulligan del rival...",
                                        "⏳ Waiting for opponent's Mulligan...",
                                    ))
                                    .strong()
                                    .size(18.0)
                                    .color(egui::Color32::from_rgb(245, 206, 98)),
                                );
                            });
                    });
            }
        }
        if matches!(self.session, MatchSession::ReplayPlayback { .. }) {
            self.ui_replay_playback_bar(ctx);
        } else if let MatchStatus::Finished(outcome) = &view.status {
            self.ui_match_finished_overlay(ctx, outcome);
        }
        self.ui_online_reconnecting_overlay(ctx);
    }

    fn ui_corner_huds(
        &mut self,
        ctx: &egui::Context,
        view: &PlayerView,
        full_rect: egui::Rect,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let read_only = self.is_read_only_session();
        let me = &view.players[local_pid as usize];
        let enemy = &view.players[rival_pid as usize];
        let my_turn = !read_only
            && view.status == MatchStatus::InProgress
            && view.active_player == local_pid
            && view.reaction_prompt.is_none();

        let opponent_badge = match &self.session {
            MatchSession::OfflineBot => format!(
                "{}  (Bot {:?})",
                short_sovereign_name(&enemy.sovereign_id),
                self.bot_difficulty
            ),
            MatchSession::OnlineHost {
                opponent_name,
                opponent_connected,
                ..
            }
            | MatchSession::OnlineClient {
                opponent_name,
                opponent_connected,
                ..
            } => {
                let opp = opponent_name
                    .as_deref()
                    .unwrap_or(self.tr("Rival Online", "Online Rival"));
                let dot = if *opponent_connected { "🟢" } else { "🟡" };
                format!("{dot} {opp}  ·  {}", short_sovereign_name(&enemy.sovereign_id))
            }
            MatchSession::OnlineSpectator {
                delayed_by_secs, ..
            } => format!(
                "👁 {}  (-{delayed_by_secs}s)",
                short_sovereign_name(&enemy.sovereign_id)
            ),
            MatchSession::ReplayPlayback { .. } => {
                format!("🎬 {}", short_sovereign_name(&enemy.sovereign_id))
            }
        };

        let net_pill: Option<(String, egui::Color32)> = match &self.session {
            MatchSession::OnlineHost {
                client, room_code, ..
            } => Some((
                format!(
                    "🌐 HOST {room_code} · {} ms · P{}",
                    client.rtt_ms,
                    local_pid + 1
                ),
                egui::Color32::from_rgb(52, 211, 153),
            )),
            MatchSession::OnlineClient {
                client, room_code, ..
            } => Some((
                format!(
                    "🌐 ONLINE {room_code} · {} ms · P{}",
                    client.rtt_ms,
                    local_pid + 1
                ),
                egui::Color32::from_rgb(56, 189, 248),
            )),
            MatchSession::OnlineSpectator {
                client,
                room_code,
                delayed_by_secs,
                ..
            } => Some((
                format!(
                    "👁 ESPECTADOR {room_code} (-{delayed_by_secs}s) · {} ms",
                    client.rtt_ms
                ),
                egui::Color32::from_rgb(192, 132, 252),
            )),
            MatchSession::ReplayPlayback {
                verified_deterministic,
                ..
            } => Some((
                if *verified_deterministic {
                    self.tr("🎬 REPLAY 3D · DETERMINISMO OK", "🎬 3D REPLAY · DETERMINISM OK")
                        .to_string()
                } else {
                    self.tr("🎬 REPLAY 3D", "🎬 3D REPLAY").to_string()
                },
                egui::Color32::from_rgb(245, 200, 82),
            )),
            MatchSession::OfflineBot => None,
        };

        // TOP-LEFT (Hearthstone Reference): Clean Opponent Nameplate + Network Pill + Turn Clock
        egui::Area::new(egui::Id::new("hud_top_left"))
            .fixed_pos(full_rect.min + egui::vec2(18.0, 14.0))
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(opponent_badge)
                        .strong()
                        .size(15.0)
                        .color(egui::Color32::from_rgb(245, 224, 210)),
                );
                if let Some((pill_txt, pill_col)) = net_pill {
                    ui.label(egui::RichText::new(pill_txt).small().strong().color(pill_col));
                }
                ui.add_space(4.0);
                render_turn_clock(ui, &self.turn_clock, &self.theme, &self.accessibility);
                if matches!(self.session, MatchSession::OnlineSpectator { .. }) {
                    ui.add_space(4.0);
                    if ui
                        .small_button(self.tr("🔄 Cambiar Perspectiva", "🔄 Flip Perspective"))
                        .clicked()
                    {
                        if let MatchSession::OnlineSpectator {
                            perspective,
                            last_view,
                            ..
                        } = &mut self.session
                        {
                            *perspective = if *perspective == 0 { 1 } else { 0 };
                            if let Some(ref mut v) = last_view {
                                v.viewer = *perspective;
                            }
                        }
                    }
                }
            });

        // TOP-RIGHT (Hearthstone Reference): Compact Opponent Energy Counter (`10/10`)
        let mana_full_tex = self.ui_sprites.mana_gem(ctx, true);
        let mana_empty_tex = self.ui_sprites.mana_gem(ctx, false);
        let react_gem_tex = self.ui_sprites.reaction_gem(ctx);
        let card_back_tex = self.ui_sprites.card_back(ctx);
        let has_playable_actions = my_turn && self.has_any_playable_action(view);
        let end_turn_tex = self.ui_sprites.end_turn_plate(ctx, has_playable_actions);

        viewport_area(
            "hud_top_right",
            full_rect,
            egui::Align2::RIGHT_TOP,
            egui::vec2(-18.0, 14.0),
        )
            .show(ctx, |ui| {
                paint_mana_panel(
                    ui,
                    "RIVAL",
                    enemy.current_energy,
                    enemy.natural_energy,
                    enemy.reaction_reserve,
                    true,
                    mana_full_tex,
                    mana_empty_tex,
                    react_gem_tex,
                );
            });

        // CENTER-RIGHT STACK (Exact Hearthstone Reference!): Enemy Deck -> Sculpted END TURN -> Player Deck!
        viewport_area(
            "hud_right_hearthstone_dock",
            full_rect,
            egui::Align2::RIGHT_CENTER,
            egui::vec2(-18.0, -4.0),
        )
            .show(ctx, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    let er = paint_3d_deck_box(ui, enemy.deck_count, true, card_back_tex);
                    self.deck_rects[rival_pid as usize] = Some(er);
                    ui.add_space(10.0);

                    let bank = me.current_energy.min(self.ruleset.max_reaction_reserve);
                    let (label, txt_col) = if my_turn {
                        (
                            format!("END TURN\n(+{bank} Res)"),
                            if has_playable_actions {
                                egui::Color32::from_rgb(24, 18, 8)
                            } else {
                                egui::Color32::WHITE
                            },
                        )
                    } else if view.reaction_prompt.is_some() {
                        ("REACCIÓN\nACTIVA".into(), egui::Color32::WHITE)
                    } else {
                        ("ENEMY\nTURN".into(), egui::Color32::from_rgb(210, 210, 220))
                    };
                    let (btn_r, btn_resp) = ui.allocate_exact_size(
                        egui::vec2(158.0, 64.0),
                        if my_turn { egui::Sense::click() } else { egui::Sense::hover() },
                    );
                    let bp = ui.painter();
                    let hover_scale = if my_turn && btn_resp.hovered() { 1.05 } else { 1.0 };
                    let draw_r = egui::Rect::from_center_size(btn_r.center(), btn_r.size() * hover_scale);
                    if my_turn {
                        let aura = if has_playable_actions {
                            egui::Color32::from_rgba_unmultiplied(245, 198, 62, 65)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(52, 211, 153, 85)
                        };
                        bp.rect_filled(draw_r.expand(4.0), 16.0, aura);
                    }
                    if let Some(et_id) = end_turn_tex {
                        let tint = if my_turn {
                            egui::Color32::WHITE
                        } else if view.reaction_prompt.is_some() {
                            egui::Color32::from_rgb(185, 120, 255)
                        } else {
                            egui::Color32::from_rgb(100, 102, 118)
                        };
                        bp.image(
                            et_id,
                            draw_r,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                    } else {
                        bp.rect_filled(draw_r, 12.0, egui::Color32::from_rgb(235, 198, 52));
                    }
                    bp.text(
                        draw_r.center() + egui::vec2(1.2, 1.2),
                        egui::Align2::CENTER_CENTER,
                        &label,
                        egui::FontId::proportional(15.0),
                        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 165),
                    );
                    bp.text(
                        draw_r.center(),
                        egui::Align2::CENTER_CENTER,
                        label,
                        egui::FontId::proportional(15.0),
                        txt_col,
                    );
                    if my_turn && btn_resp.clicked() {
                        self.play_dark_sfx(DarkSfx::TurnEnd);
                        *pending_cmd = Some(RuleCommand::EndTurn);
                    }

                    ui.add_space(10.0);
                    let pr = paint_3d_deck_box(ui, me.deck_count, false, card_back_tex);
                    self.deck_rects[local_pid as usize] = Some(pr);
                });
            });

        // BOTTOM-LEFT (Hearthstone Reference): Player Emblem & Name + Tactical Initiative/Reorganize buttons
        viewport_area(
            "hud_bottom_left",
            full_rect,
            egui::Align2::LEFT_BOTTOM,
            egui::vec2(18.0, -16.0),
        )
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ·  TURNO {}",
                        short_sovereign_name(&me.sovereign_id),
                        view.turn_number
                    ))
                    .strong()
                    .size(15.0)
                    .color(egui::Color32::from_rgb(255, 226, 130)),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if view.own_has_initiative_token && my_turn {
                        if ui
                            .button(egui::RichText::new("+1⚡ Iniciativa").color(egui::Color32::GOLD))
                            .clicked()
                        {
                            *pending_cmd = Some(RuleCommand::UseInitiativeToken);
                        }
                    }
                    if view.own_can_reorganize
                        && my_turn
                        && me.current_energy >= self.ruleset.reorganize_energy_cost
                    {
                        if ui.button("Reorganizar (1⚡)").clicked() {
                            *new_targeting = Some(TargetingMode::ReorganizeHand);
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.small_button(self.tr("Menú", "Menu")).clicked() {
                        self.screen = AppScreen::MainMenu;
                    }
                    if !read_only
                        && ui.small_button(self.tr("Rendirse", "Concede")).clicked()
                        && !matches!(view.status, MatchStatus::Finished(_))
                    {
                        *pending_cmd = Some(RuleCommand::Concede);
                    }
                    if ui
                        .small_button(if self.sound_enabled { "Audio: ON" } else { "Audio: OFF" })
                        .clicked()
                    {
                        self.sound_enabled = !self.sound_enabled;
                    }
                    if ui.small_button(self.tr("Opciones", "Options")).clicked() {
                        self.screen = AppScreen::Options;
                    }
                    if ui.small_button("Replay").clicked() {
                        self.save_active_replay();
                    }
                });
            });

        // BOTTOM-RIGHT (Exact Hearthstone Reference!): Horizontal Mana Crystal Bar (`6/10` + 10 gems + Reaction Reserve)
        viewport_area(
            "hud_bottom_right",
            full_rect,
            egui::Align2::RIGHT_BOTTOM,
            egui::vec2(-18.0, -14.0),
        )
            .show(ctx, |ui| {
                paint_mana_panel(
                    ui,
                    "ENERGÍA",
                    me.current_energy,
                    me.natural_energy,
                    me.reaction_reserve,
                    false,
                    mana_full_tex,
                    mana_empty_tex,
                    react_gem_tex,
                );
            });
    }

    fn has_any_playable_action(&self, view: &PlayerView) -> bool {
        let me = &view.players[self.local_player() as usize];
        let can_play_card = view.own_hand.iter().any(|c| {
            let Ok(def) = self.catalog.get_card(&c.def_id) else {
                return false;
            };
            if c.cost > me.current_energy {
                return false;
            }
            if def.card_type == CardType::Creature && me.board.len() >= self.ruleset.max_board_slots {
                return false;
            }
            self.has_any_legal_target_for_filter(view, def.play_target)
        });
        let can_attack = me.board.iter().any(|inst| self.can_creature_attack(view, inst));
        let sov_cost = self
            .catalog
            .get_sovereign(&me.sovereign_id)
            .map(|s| s.power_cost)
            .unwrap_or(self.ruleset.sovereign_power_cost);
        let can_power = view.own_sovereign_power_available && me.current_energy >= sov_cost;
        can_play_card || can_attack || can_power
    }

    fn ui_enemy_hand_backs(&mut self, ui: &mut egui::Ui, view: &PlayerView) {
        let count = view.players[self.rival_player() as usize].hand_count.min(10);
        let back_tex = self.ui_sprites.card_back(ui.ctx());
        let fan_w = (count.max(1) as f32 * 44.0 + 96.0).clamp(180.0, 520.0);
        let fan_h = 74.0;
        let (area, resp) = ui.allocate_exact_size(egui::vec2(fan_w, fan_h), egui::Sense::hover());
        let p = ui.painter();

        if count == 0 {
            return;
        }

        let card_size = egui::vec2(64.0, 92.0);
        let spacing = if count <= 5 {
            42.0
        } else {
            (360.0 / (count - 1) as f32).clamp(28.0, 40.0)
        };
        let total_span = spacing * (count.saturating_sub(1)) as f32;
        let start_x = area.center().x - total_span * 0.5;

        for i in 0..count {
            let norm = if count <= 1 {
                0.0
            } else {
                (i as f32 / (count - 1) as f32) * 2.0 - 1.0
            };
            // Oval downward-arching hand fan peeking smoothly from the top edge!
            let cx = start_x + i as f32 * spacing;
            let arch_y = (1.0 - norm * norm) * 16.0;
            let cy = area.min.y + 10.0 + arch_y;
            let angle = -norm * 0.28; // tilted naturally along the oval arc
            paint_rotated_card_back(p, egui::pos2(cx, cy), card_size, angle, back_tex);
        }

        // Crisp subtle hand-count medallion on the right edge of the enemy fan
        if resp.hovered() || count > 0 {
            let badge_c = egui::pos2(area.center().x + total_span * 0.5 + 42.0, area.min.y + 34.0);
            let badge_r = egui::Rect::from_center_size(badge_c, egui::vec2(48.0, 22.0));
            p.rect_filled(
                badge_r,
                10.0,
                egui::Color32::from_rgba_unmultiplied(12, 14, 24, 215),
            );
            p.rect_stroke(
                badge_r,
                10.0,
                egui::Stroke::new(1.3_f32, egui::Color32::from_rgb(212, 168, 67)),
            );
            p.text(
                badge_c,
                egui::Align2::CENTER_CENTER,
                format!("🂠 {count}"),
                egui::FontId::proportional(11.5),
                egui::Color32::from_rgb(245, 224, 165),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_sovereign_medallion(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        view: &PlayerView,
        pid: PlayerId,
        time_s: f64,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let proj = &view.players[pid as usize];
        let is_human = pid == local_pid;
        let is_legal_target = self.is_target_legal(view, TargetRef::Sovereign(pid));
        let my_turn = !self.is_read_only_session()
            && view.status == MatchStatus::InProgress
            && view.active_player == local_pid
            && view.reaction_prompt.is_none();

        let (lunge_off, lunge_scale) = self.vfx.lunge_transform_for(TargetRef::Sovereign(pid));
        let flash = self.vfx.hit_flash_for(TargetRef::Sovereign(pid));
        let shake_x = if flash > 0.05 {
            ((time_s * 70.0).sin() as f32) * flash * 9.0
        } else {
            0.0
        };

        let faction = self
            .catalog
            .get_sovereign(&proj.sovereign_id)
            .map(|s| s.faction.clone())
            .unwrap_or_default();
        let sov_tex_id = self.art.sovereign_texture(ctx, &proj.sovereign_id, &faction).id();

        let arch_w = 96.0;
        let arch_h = 104.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            // Left slot: Weapon Emblem if equipped (Hearthstone left side of Gothic Arch!)
            let (weap_rect, _) =
                ui.allocate_exact_size(egui::vec2(66.0, arch_h), egui::Sense::hover());
            if let Some(w) = &proj.weapon {
                let wc = weap_rect.center() + egui::vec2(-4.0, 8.0);
                let wp = ui.painter();
                wp.circle_filled(wc, 26.0, egui::Color32::from_rgb(66, 48, 30));
                wp.circle_stroke(
                    wc,
                    26.0,
                    egui::Stroke::new(2.8_f32, egui::Color32::from_rgb(223, 185, 92)),
                );
                wp.text(
                    wc,
                    egui::Align2::CENTER_CENTER,
                    format!("{}/{}", w.attack, w.durability),
                    egui::FontId::proportional(14.5),
                    egui::Color32::WHITE,
                );
            }

            // Center Pointed Gothic Arch Hero Portrait (Matches `hearthtone_reference.jpeg`!)
            let (base_rect, resp) =
                ui.allocate_exact_size(egui::vec2(arch_w, arch_h), egui::Sense::click_and_drag());
            let rect = egui::Rect::from_center_size(
                base_rect.center() + lunge_off + egui::vec2(shake_x, 0.0),
                base_rect.size() * lunge_scale,
            );
            self.sovereign_rects[pid as usize] = Some(rect);

            let sov_frame_tex = self.ui_sprites.sovereign_frame(ctx, is_human);
            let hp_orb_tex = self.ui_sprites.hp_orb(ctx);
            paint_gothic_hero_frame(
                ui.painter(),
                rect,
                sov_tex_id,
                sov_frame_tex,
                hp_orb_tex,
                is_human,
                is_legal_target,
                is_human && my_turn && proj.weapon.is_some(),
                flash,
                proj.health,
                proj.armor,
                time_s,
            );

            if resp.clicked() && is_legal_target {
                *pending_cmd = self.resolve_targeting_click(TargetRef::Sovereign(pid));
            } else if is_human
                && my_turn
                && proj.weapon.is_some()
                && (resp.drag_started() || resp.clicked())
            {
                *new_targeting = Some(TargetingMode::Attack {
                    attacker: TargetRef::Sovereign(local_pid),
                    creatures_only: false,
                    source_pos: rect.center(),
                    is_drag: resp.drag_started(),
                });
            }

            // Right slot: Circular Sovereign Power Medallion on BOTH Heroes (Exact Hearthstone Reference!)
            let (pow_slot, _) =
                ui.allocate_exact_size(egui::vec2(86.0, arch_h), egui::Sense::hover());
            if let Some(sov) = self.catalog.get_sovereign(&proj.sovereign_id).cloned() {
                let can_pow = is_human
                    && my_turn
                    && view.own_sovereign_power_available
                    && proj.current_energy >= sov.power_cost;
                let pc = pow_slot.center() + egui::vec2(14.0, 6.0);
                let pr = egui::Rect::from_center_size(pc, egui::vec2(64.0, 64.0));
                let presp = ui.interact(
                    pr,
                    egui::Id::new(("sov_power_orb", pid)),
                    egui::Sense::click(),
                );
                let pp = ui.painter();
                // Bright Hearthstone green glow ring when Hero Power is ready!
                if can_pow {
                    let glow_r = 32.0 + ((time_s * 4.5).sin() as f32) * 3.0;
                    pp.circle_stroke(
                        pc,
                        glow_r,
                        egui::Stroke::new(3.8_f32, egui::Color32::from_rgb(52, 238, 96)),
                    );
                }
                pp.circle_filled(
                    pc + egui::vec2(0.0, 4.0),
                    29.0,
                    egui::Color32::from_rgba_unmultiplied(0, 0, 0, 155),
                );
                pp.circle_filled(
                    pc,
                    28.0,
                    if is_human {
                        if can_pow {
                            egui::Color32::from_rgb(168, 92, 18)
                        } else {
                            egui::Color32::from_rgb(56, 46, 36)
                        }
                    } else {
                        egui::Color32::from_rgb(108, 28, 36)
                    },
                );
                pp.circle_stroke(
                    pc,
                    28.0,
                    egui::Stroke::new(3.0_f32, egui::Color32::from_rgb(176, 138, 66)),
                );
                pp.text(
                    pc,
                    egui::Align2::CENTER_CENTER,
                    if is_human { "SOLAR" } else { "CENIZA" },
                    egui::FontId::proportional(10.5),
                    egui::Color32::from_rgb(255, 240, 195),
                );
                // Blue cost crystal centered at the TOP of the Hero Power circle (exact Hearthstone style!)
                paint_metallic_orb(
                    pp,
                    pc + egui::vec2(0.0, -28.0),
                    12.5,
                    egui::Color32::from_rgb(32, 118, 245),
                    egui::Color32::from_rgb(235, 192, 84),
                    &format!("{}", sov.power_cost),
                    12.5,
                );
                if presp.hovered() {
                    let fg = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new(("sov_pow_tip", pid)),
                    ));
                    let tr = egui::Rect::from_min_size(
                        pc + egui::vec2(38.0, -20.0),
                        egui::vec2(215.0, 42.0),
                    );
                    fg.rect_filled(tr, 8.0, egui::Color32::from_rgba_unmultiplied(10, 14, 24, 242));
                    fg.rect_stroke(tr, 8.0, egui::Stroke::new(1.4_f32, egui::Color32::GOLD));
                    fg.text(
                        tr.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("Poder ({}⚡): {}", sov.power_cost, describe_rule_op(&sov.power_op)),
                        egui::FontId::proportional(11.5),
                        egui::Color32::WHITE,
                    );
                }
                if presp.clicked() && can_pow {
                    let auto_t = match sov.power_target {
                        TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(local_pid)),
                        TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(rival_pid)),
                        _ => None,
                    };
                    *pending_cmd = Some(RuleCommand::UseSovereignPower {
                        target: auto_t,
                        choose_option: None,
                    });
                }
            }
        });
    }

    /// Highlights every AVAILABLE (unoccupied) physical 3D obsidian board plinth (`0..=6`) on the
    /// player's side in exact 3D perspective when materializing a creature from hand!
    /// Supports both drag-and-drop onto any glowing plinth AND click-card -> click-plinth.
    #[allow(clippy::too_many_arguments)]
    fn ui_interactive_empty_plinths(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        view: &PlayerView,
        full_rect: egui::Rect,
        time_s: f64,
        pointer_pos: Option<egui::Pos2>,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let Some(TargetingMode::PlaceCreature { is_drag, .. }) = self.targeting.clone() else {
            return;
        };

        let vp = self.arena_camera.view_projection();
        let p = ui.painter();
        let pulse = 0.5 + 0.5 * ((time_s * 5.2).sin() as f32);
        let primary_clicked = !is_drag && ctx.input(|i| i.pointer.primary_clicked());
        let mut clicked_plinth: Option<usize> = None;
        let local_idx = self.local_player() as usize;

        for plinth_idx in 0..7usize {
            if self.board_plinths[local_idx][plinth_idx].is_some() {
                continue;
            }
            let Some(quad) = plinth_screen_quad(vp, plinth_idx, false, full_rect) else {
                continue;
            };
            let hovered = pointer_pos.is_some_and(|pt| point_in_quad(pt, &quad));
            let center = quad_center(&quad);

            let (fill_col, border_col, halo_col, stroke_w) = if hovered {
                (
                    egui::Color32::from_rgba_unmultiplied(64, 245, 138, 92),
                    egui::Color32::from_rgb(120, 255, 175),
                    egui::Color32::from_rgba_unmultiplied(64, 245, 138, 125),
                    3.4_f32,
                )
            } else {
                let a_fill = (32.0 + pulse * 24.0) as u8;
                let a_halo = (55.0 + pulse * 45.0) as u8;
                (
                    egui::Color32::from_rgba_unmultiplied(245, 200, 82, a_fill),
                    egui::Color32::from_rgb(245, 206, 98),
                    egui::Color32::from_rgba_unmultiplied(245, 200, 82, a_halo),
                    2.2_f32,
                )
            };

            // 1. Translucent 3D perspective highlight filling the exact obsidian square
            p.add(egui::Shape::convex_polygon(
                quad.to_vec(),
                fill_col,
                egui::Stroke::NONE,
            ));

            // 2. Outer halo + crisp glowing edges
            for i in 0..4 {
                let a = quad[i];
                let b = quad[(i + 1) % 4];
                p.line_segment([a, b], egui::Stroke::new(stroke_w * 2.5, halo_col));
                p.line_segment([a, b], egui::Stroke::new(stroke_w, border_col));
            }

            // 3. Center runic beacon ring + clear prompt when hovered
            let rx = ((quad[1].x - quad[0].x).abs() * 0.32).clamp(14.0, 34.0);
            let ry = rx * 0.42;
            paint_ground_ring(
                p,
                center,
                rx * (if hovered { 1.12 + pulse * 0.1 } else { 0.88 + pulse * 0.08 }),
                ry * (if hovered { 1.12 + pulse * 0.1 } else { 0.88 + pulse * 0.08 }),
                border_col,
                if hovered { 2.6 } else { 1.6 },
            );

            if hovered {
                let badge_r = egui::Rect::from_center_size(
                    center + egui::vec2(0.0, -4.0),
                    egui::vec2(104.0, 22.0),
                );
                p.rect_filled(
                    badge_r,
                    8.0,
                    egui::Color32::from_rgba_unmultiplied(8, 18, 14, 232),
                );
                p.rect_stroke(badge_r, 8.0, egui::Stroke::new(1.5_f32, border_col));
                p.text(
                    badge_r.center(),
                    egui::Align2::CENTER_CENTER,
                    "INVOCAR AQUÍ",
                    egui::FontId::proportional(11.5),
                    egui::Color32::from_rgb(165, 255, 200),
                );
                if primary_clicked {
                    clicked_plinth = Some(plinth_idx);
                }
            } else {
                p.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    format!("{}", plinth_idx + 1),
                    egui::FontId::proportional(13.0),
                    egui::Color32::from_rgba_unmultiplied(255, 234, 165, 195),
                );
            }
        }

        // Sleek floating instruction pill right between the two halves of the 3D arena
        let hint_c = egui::pos2(full_rect.center().x, full_rect.center().y - 16.0);
        let hint_r = egui::Rect::from_center_size(hint_c, egui::vec2(430.0, 30.0));
        p.rect_filled(
            hint_r,
            12.0,
            egui::Color32::from_rgba_unmultiplied(10, 14, 24, 226),
        );
        p.rect_stroke(
            hint_r,
            12.0,
            egui::Stroke::new(1.6_f32, egui::Color32::from_rgb(245, 200, 82)),
        );
        p.text(
            hint_c,
            egui::Align2::CENTER_CENTER,
            if is_drag {
                "Suelta sobre cualquier recuadro iluminado del tablero"
            } else {
                "Haz clic en el recuadro donde quieres invocar (Clic derecho / ESC cancela)"
            },
            egui::FontId::proportional(12.5),
            egui::Color32::from_rgb(255, 236, 165),
        );

        if let Some(plinth_idx) = clicked_plinth {
            self.finalize_creature_placement(
                view,
                plinth_idx,
                full_rect,
                pending_cmd,
                new_targeting,
            );
        }
    }

    fn hit_test_empty_plinth(&self, full_rect: egui::Rect, pos: egui::Pos2) -> Option<usize> {
        let vp = self.arena_camera.view_projection();
        let local_idx = self.local_player() as usize;
        for plinth_idx in 0..7usize {
            if self.board_plinths[local_idx][plinth_idx].is_some() {
                continue;
            }
            if let Some(quad) = plinth_screen_quad(vp, plinth_idx, false, full_rect) {
                if point_in_quad(pos, &quad) {
                    return Some(plinth_idx);
                }
            }
        }
        None
    }

    fn nearest_empty_plinth(
        &self,
        full_rect: egui::Rect,
        pos: egui::Pos2,
        max_dist: f32,
    ) -> Option<usize> {
        let vp = self.arena_camera.view_projection();
        let local_idx = self.local_player() as usize;
        let mut best: Option<(usize, f32)> = None;
        for plinth_idx in 0..7usize {
            if self.board_plinths[local_idx][plinth_idx].is_some() {
                continue;
            }
            if let Some(quad) = plinth_screen_quad(vp, plinth_idx, false, full_rect) {
                let d = quad_center(&quad).distance(pos);
                if d <= max_dist && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((plinth_idx, d));
                }
            }
        }
        best.map(|(idx, _)| idx)
    }

    fn finalize_creature_placement(
        &mut self,
        view: &PlayerView,
        plinth_idx: usize,
        full_rect: egui::Rect,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let Some(TargetingMode::PlaceCreature {
            instance_id,
            def_id,
            play_target,
            ..
        }) = self.targeting.take()
        else {
            return;
        };

        // If this creature has a manual Battlecry target and at least one legal target exists, transition to target selection!
        if needs_manual_target(play_target)
            && self.has_any_legal_target_for_filter(view, play_target)
        {
            let vp = self.arena_camera.view_projection();
            let plinth_screen = project_world_to_screen(
                vp,
                plinth_world_pos(plinth_idx, false),
                full_rect,
            )
            .unwrap_or(full_rect.center());
            *new_targeting = Some(TargetingMode::PlayCard {
                instance_id,
                def_id,
                filter: play_target,
                chosen_plinth: Some(plinth_idx),
                source_pos: plinth_screen,
                is_drag: false,
            });
            self.play_dark_sfx(DarkSfx::CardDrag);
            return;
        }

        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let auto_target = match play_target {
            TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(local_pid)),
            TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(rival_pid)),
            _ => None,
        };
        let insert_idx = self.board_insert_index_for_plinth(plinth_idx);
        self.pending_human_plinth = Some(plinth_idx);
        *pending_cmd = Some(RuleCommand::PlayCard {
            card_instance_id: instance_id,
            board_position: Some(insert_idx),
            target: auto_target,
            choose_option: None,
        });
    }

    /// Projects every LIVE 3D Beast standing on the 3D obsidian board into exact screen coordinates:
    /// - Draws glowing 3D-perspective runic ground rings around the beast's feet (Ready / Target / Guard / Shield)
    /// - Draws a sleek compact `[ATK] Name [HP]` plate at the beast's feet (NEVER blocking the 3D model!)
    /// - Binds direct Click, Drag-to-Attack, and Hover-Tooltip directly onto the 3D beast's silhouette!
    fn ui_projected_3d_beasts(
        &mut self,
        ui: &mut egui::Ui,
        view: &PlayerView,
        full_rect: egui::Rect,
        time_s: f64,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let vp = self.arena_camera.view_projection();
        let p = ui.painter();

        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        for owner in [rival_pid, local_pid] {
            let is_friendly = owner == local_pid;
            let board = &view.players[owner as usize].board;

            for (slot_i, inst) in board.iter().enumerate() {
                let Ok(def) = self.catalog.get_card(&inst.def_id).cloned() else {
                    continue;
                };
                let plinth_idx = self
                    .plinth_of(inst.instance_id)
                    .map(|(_, pl)| pl)
                    .unwrap_or(slot_i.min(6));
                let world_base = self
                    .live_3d_world_pos
                    .get(&inst.instance_id)
                    .copied()
                    .unwrap_or_else(|| plinth_world_pos(plinth_idx, !is_friendly));

                let Some(foot_screen) = project_world_to_screen(vp, world_base, full_rect) else {
                    continue;
                };
                let body_screen = project_world_to_screen(
                    vp,
                    world_base + Vec3::new(0.0, 1.25, 0.0),
                    full_rect,
                )
                .unwrap_or(foot_screen - egui::vec2(0.0, 70.0));

                let beast_h = ((foot_screen.y - body_screen.y) * 2.05).clamp(96.0, 210.0);
                let beast_w = (beast_h * 0.72).clamp(76.0, 152.0);
                let hit_rect = egui::Rect::from_center_size(
                    egui::pos2(body_screen.x, foot_screen.y - beast_h * 0.45),
                    egui::vec2(beast_w, beast_h),
                );
                self.entity_rects.insert(inst.instance_id, hit_rect);

                let can_atk = is_friendly && self.can_creature_attack(view, inst);
                let is_target = self.is_target_legal(view, TargetRef::Entity(inst.instance_id));

                let resp = ui.interact(
                    hit_rect,
                    egui::Id::new(("live_3d_beast", inst.instance_id)),
                    egui::Sense::click_and_drag(),
                );

                // 1. 3D-Perspective Runic Ground Ring painted around the 3D beast's feet!
                let ring_rx = beast_w * 0.56;
                let ring_ry = ring_rx * 0.34;
                if is_target {
                    let pulse = 1.0 + ((time_s * 7.5).sin() as f32) * 0.12;
                    paint_ground_ring(
                        p,
                        foot_screen,
                        ring_rx * pulse,
                        ring_ry * pulse,
                        egui::Color32::from_rgb(255, 68, 68),
                        3.4,
                    );
                } else if can_atk {
                    let pulse = 1.0 + ((time_s * 4.5).sin() as f32) * 0.09;
                    paint_ground_ring(
                        p,
                        foot_screen,
                        ring_rx * pulse,
                        ring_ry * pulse,
                        egui::Color32::from_rgb(64, 245, 130),
                        3.0,
                    );
                } else if resp.hovered() {
                    paint_ground_ring(
                        p,
                        foot_screen,
                        ring_rx * 1.06,
                        ring_ry * 1.06,
                        egui::Color32::from_rgb(245, 210, 92),
                        2.4,
                    );
                }
                if inst.keywords.contains(&Keyword::Guard) {
                    paint_ground_ring(
                        p,
                        foot_screen,
                        ring_rx * 1.18,
                        ring_ry * 1.18,
                        egui::Color32::from_rgb(235, 192, 84),
                        2.8,
                    );
                }
                if inst.has_shield() {
                    // Shimmering translucent cyan arcane bubble around the 3D beast!
                    p.circle_stroke(
                        body_screen,
                        beast_w * 0.54,
                        egui::Stroke::new(2.2_f32, egui::Color32::from_rgba_unmultiplied(72, 220, 255, 175)),
                    );
                    p.circle_filled(
                        body_screen,
                        beast_w * 0.52,
                        egui::Color32::from_rgba_unmultiplied(56, 189, 248, 22),
                    );
                }

                // 2. Sleek Compact RPG Foot Plate: [ATK] Name [HP] (zero occlusion of the 3D beast!)
                let plate_center = foot_screen + egui::vec2(0.0, 14.0);
                let plate_r = egui::Rect::from_center_size(plate_center, egui::vec2(106.0, 24.0));
                p.rect_filled(
                    plate_r,
                    10.0,
                    egui::Color32::from_rgba_unmultiplied(8, 11, 20, 222),
                );
                p.rect_stroke(
                    plate_r,
                    10.0,
                    egui::Stroke::new(
                        1.5_f32,
                        if is_target {
                            egui::Color32::from_rgb(255, 72, 72)
                        } else if can_atk {
                            egui::Color32::from_rgb(64, 245, 130)
                        } else {
                            rarity_color(def.rarity)
                        },
                    ),
                );
                p.text(
                    plate_center,
                    egui::Align2::CENTER_CENTER,
                    truncate_str(&pretty_card_name(&inst.def_id), 10),
                    egui::FontId::proportional(10.5),
                    egui::Color32::WHITE,
                );
                // Crisp graphical Keyword Icon Badges under 3D creature plate
                let mut active_kws: Vec<Keyword> = inst.keywords.iter().copied().collect();
                if inst.has_shield() && !active_kws.contains(&Keyword::Shield) {
                    active_kws.push(Keyword::Shield);
                }
                if !active_kws.is_empty() {
                    paint_keyword_badges_row(
                        p,
                        plate_center + egui::vec2(0.0, 21.0),
                        8.5,
                        &active_kws,
                    );
                }

                // Metallic Attack & Health orbs flanking the sleek foot plate
                paint_metallic_orb(
                    p,
                    egui::pos2(plate_r.min.x - 4.0, plate_center.y),
                    14.0,
                    egui::Color32::from_rgb(225, 132, 18),
                    egui::Color32::from_rgb(235, 192, 84),
                    &format!("{}", inst.attack),
                    13.5,
                );
                paint_metallic_orb(
                    p,
                    egui::pos2(plate_r.max.x + 4.0, plate_center.y),
                    14.0,
                    if inst.health < inst.max_health {
                        egui::Color32::from_rgb(235, 34, 34)
                    } else {
                        egui::Color32::from_rgb(185, 24, 32)
                    },
                    egui::Color32::from_rgb(235, 192, 84),
                    &format!("{}", inst.health),
                    13.5,
                );

                // 3. Direct Hover / Click / Drag-to-Attack on the 3D Beast!
                if resp.hovered() {
                    self.hovered_card = Some((
                        def.clone(),
                        Some((inst.attack, inst.health, inst.max_health)),
                        resp.hover_pos().unwrap_or(body_screen),
                    ));
                }
                if resp.clicked() && is_target {
                    *pending_cmd = self.resolve_targeting_click(TargetRef::Entity(inst.instance_id));
                } else if can_atk && (resp.drag_started() || resp.clicked()) {
                    let creatures_only = inst.summoned_on_turn == view.turn_number
                        && inst.keywords.contains(&Keyword::Assault)
                        && !inst.keywords.contains(&Keyword::Charge);
                    *new_targeting = Some(TargetingMode::Attack {
                        attacker: TargetRef::Entity(inst.instance_id),
                        creatures_only,
                        source_pos: body_screen,
                        is_drag: resp.drag_started(),
                    });
                    self.play_dark_sfx(DarkSfx::CardDrag);
                }
            }
        }
    }

    fn ui_center_rift_and_reaction(
        &mut self,
        ui: &mut egui::Ui,
        view: &PlayerView,
        pending_cmd: &mut Option<RuleCommand>,
    ) {
        if let Some((trigger, ref legal_ids)) = view.reaction_prompt {
            ui.add_space(4.0);
            egui::Frame::none()
                .fill(egui::Color32::from_rgba_unmultiplied(36, 16, 68, 238))
                .rounding(12.0)
                .stroke(egui::Stroke::new(2.2_f32, egui::Color32::from_rgb(192, 132, 252)))
                .inner_margin(egui::Margin::symmetric(16.0, 6.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "¡VENTANA DE REACCIÓN ({trigger:?})! Haz clic en tu carta púrpura ({} disponibles)",
                                legal_ids.len()
                            ))
                            .strong()
                            .color(egui::Color32::from_rgb(233, 213, 255)),
                        );
                        if ui.button("PASAR REACCIÓN").clicked() {
                            *pending_cmd = Some(RuleCommand::PassReaction);
                        }
                    });
                });
            ui.add_space(4.0);
        } else {
            ui.add_space(10.0);
        }
    }

    fn ui_player_living_hand(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        view: &PlayerView,
        time_s: f64,
        pending_cmd: &mut Option<RuleCommand>,
        new_targeting: &mut Option<TargetingMode>,
    ) {
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let me = &view.players[local_pid as usize];
        let hand = &view.own_hand;
        let my_turn = !self.is_read_only_session()
            && view.status == MatchStatus::InProgress
            && view.active_player == local_pid
            && view.reaction_prompt.is_none();

        let card_w = 120.0;
        let card_h = 168.0;
        let overlap = match hand.len() {
            0..=4 => -6.0,
            5..=6 => -16.0,
            7..=8 => -26.0,
            _ => -36.0,
        };
        let mut hovered_hand_this_frame: Option<EntityInstanceId> = None;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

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

                let norm = if hand.len() <= 1 {
                    0.0
                } else {
                    (idx as f32 / (hand.len() - 1) as f32) * 2.0 - 1.0
                };
                // Gentle oval hand curve tucked cleanly below the Sovereign's HP orb!
                let arch_drop = norm * norm * 14.0 + 4.0;

                let (base_rect, resp) = ui.allocate_exact_size(
                    egui::vec2(card_w, card_h),
                    egui::Sense::click_and_drag(),
                );
                let is_being_dragged = matches!(
                    &self.targeting,
                    Some(TargetingMode::DragUntargetedCard { instance_id, .. })
                        if *instance_id == card.instance_id
                ) || matches!(
                    &self.targeting,
                    Some(TargetingMode::PlaceCreature { instance_id, is_drag: true, .. })
                        if *instance_id == card.instance_id
                );
                let is_selected_to_place = matches!(
                    &self.targeting,
                    Some(TargetingMode::PlaceCreature { instance_id, is_drag: false, .. })
                        if *instance_id == card.instance_id
                );

                let hovered = resp.hovered() && !is_being_dragged;
                let lifted = hovered || is_selected_to_place;
                let scale = if hovered {
                    1.26
                } else if is_selected_to_place {
                    1.12
                } else {
                    1.0
                };
                let lift_y = if hovered {
                    -52.0
                } else if is_selected_to_place {
                    -36.0
                } else {
                    arch_drop
                };
                let rect = egui::Rect::from_center_size(
                    base_rect.center() + egui::vec2(0.0, lift_y),
                    base_rect.size() * scale,
                );

                if !is_being_dragged {
                    let tex_id = self.art.card_texture(ctx, &def).id();
                    let frame_tex = self.ui_sprites.card_frame(ctx, def.rarity);
                    let painter = if lifted {
                        ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::new("hovered_hand_card_top"),
                        ))
                    } else {
                        ui.painter().clone()
                    };
                    let cursor_tilt = if hovered {
                        resp.hover_pos()
                            .map(|p| {
                                egui::vec2(
                                    ((p.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0),
                                    ((p.y - rect.center().y) / (rect.height() * 0.5).max(1.0)).clamp(-1.0, 1.0),
                                )
                            })
                            .unwrap_or(egui::Vec2::ZERO)
                    } else {
                        egui::Vec2::ZERO
                    };
                    paint_living_hand_card(
                        &painter,
                        rect,
                        card,
                        &def,
                        tex_id,
                        frame_tex,
                        playable,
                        is_reaction_playable,
                        lifted,
                        cursor_tilt,
                        time_s,
                    );
                    if is_selected_to_place {
                        painter.rect_stroke(
                            rect.expand(3.0),
                            12.0,
                            egui::Stroke::new(3.2_f32, egui::Color32::from_rgb(74, 245, 142)),
                        );
                    }
                }

                if hovered {
                    hovered_hand_this_frame = Some(card.instance_id);
                    self.hovered_card = Some((
                        def.clone(),
                        Some((card.attack, card.health, card.max_health)),
                        resp.hover_pos().unwrap_or(rect.center()),
                    ));
                }

                if playable {
                    if resp.drag_started() {
                        if is_reorg {
                            *pending_cmd = Some(RuleCommand::ReorganizeHand {
                                card_instance_id: card.instance_id,
                            });
                        } else if is_reaction_playable {
                            *pending_cmd = Some(RuleCommand::RespondReaction {
                                card_instance_id: card.instance_id,
                            });
                        } else if def.card_type == CardType::Creature {
                            *new_targeting = Some(TargetingMode::PlaceCreature {
                                instance_id: card.instance_id,
                                def_id: def.id.clone(),
                                cost: card.cost,
                                rarity: def.rarity,
                                play_target: def.play_target,
                                source_pos: rect.center(),
                                is_drag: true,
                            });
                            self.play_dark_sfx(DarkSfx::CardDrag);
                        } else if needs_manual_target(def.play_target) {
                            *new_targeting = Some(TargetingMode::PlayCard {
                                instance_id: card.instance_id,
                                def_id: def.id.clone(),
                                filter: def.play_target,
                                chosen_plinth: None,
                                source_pos: rect.center(),
                                is_drag: true,
                            });
                            self.play_dark_sfx(DarkSfx::CardDrag);
                        } else {
                            *new_targeting = Some(TargetingMode::DragUntargetedCard {
                                instance_id: card.instance_id,
                                def_id: def.id.clone(),
                                cost: card.cost,
                                rarity: def.rarity,
                            });
                            self.play_dark_sfx(DarkSfx::CardDrag);
                        }
                    } else if resp.clicked() {
                        if is_reorg {
                            *pending_cmd = Some(RuleCommand::ReorganizeHand {
                                card_instance_id: card.instance_id,
                            });
                        } else if is_reaction_playable {
                            *pending_cmd = Some(RuleCommand::RespondReaction {
                                card_instance_id: card.instance_id,
                            });
                        } else if def.card_type == CardType::Creature {
                            if is_selected_to_place {
                                self.targeting = None;
                            } else {
                                *new_targeting = Some(TargetingMode::PlaceCreature {
                                    instance_id: card.instance_id,
                                    def_id: def.id.clone(),
                                    cost: card.cost,
                                    rarity: def.rarity,
                                    play_target: def.play_target,
                                    source_pos: rect.center(),
                                    is_drag: false,
                                });
                            }
                            self.play_dark_sfx(DarkSfx::CardDrag);
                        } else if needs_manual_target(def.play_target) {
                            *new_targeting = Some(TargetingMode::PlayCard {
                                instance_id: card.instance_id,
                                def_id: def.id.clone(),
                                filter: def.play_target,
                                chosen_plinth: None,
                                source_pos: rect.center(),
                                is_drag: false,
                            });
                            self.play_dark_sfx(DarkSfx::CardDrag);
                        } else {
                            let auto_t = match def.play_target {
                                TargetFilter::OwnSovereign => Some(TargetRef::Sovereign(local_pid)),
                                TargetFilter::EnemySovereign => Some(TargetRef::Sovereign(rival_pid)),
                                _ => None,
                            };
                            *pending_cmd = Some(RuleCommand::PlayCard {
                                card_instance_id: card.instance_id,
                                board_position: None,
                                target: auto_t,
                                choose_option: None,
                            });
                        }
                    }
                }
                ui.add_space(overlap);
            }
        });

        if hovered_hand_this_frame != self.last_hovered_hand_id {
            if hovered_hand_this_frame.is_some() {
                self.play_dark_sfx(DarkSfx::CardHover);
            }
            self.last_hovered_hand_id = hovered_hand_this_frame;
        }
    }

    fn ui_floating_cursor_tooltip(
        &self,
        ctx: &egui::Context,
        def: &CardDefinition,
        stats: Option<(i32, i32, i32)>,
        anchor: egui::Pos2,
        viewport: egui::Rect,
    ) {
        let mut x = anchor.x + 76.0;
        let mut y = anchor.y - 80.0;
        if x + 240.0 > viewport.max.x {
            x = anchor.x - 310.0;
        }
        y = y.clamp(viewport.min.y + 12.0, viewport.max.y - 185.0);

        egui::Area::new(egui::Id::new("living_card_tooltip"))
            .fixed_pos(egui::pos2(x, y))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 22, 244))
                    .rounding(12.0)
                    .stroke(egui::Stroke::new(1.8_f32, rarity_color(def.rarity)))
                    .inner_margin(egui::Margin::same(12.0))
                    .show(ui, |ui| {
                        ui.set_max_width(225.0);
                        ui.label(
                            egui::RichText::new(pretty_card_name(&def.id))
                                .strong()
                                .size(15.0)
                                .color(egui::Color32::from_rgb(255, 232, 145)),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}⚡ · {:?} · {:?}",
                                def.cost, def.card_type, def.rarity
                            ))
                            .small()
                            .color(egui::Color32::from_rgb(160, 185, 215)),
                        );
                        if let Some((a, h, mh)) = stats {
                            if def.card_type == CardType::Creature {
                                ui.label(
                                    egui::RichText::new(format!("ATK {a}  /  HP {h}/{mh}"))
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
                                12.0,
                            );
                        }
                        for eff in &def.effects {
                            ui.label(
                                egui::RichText::new(format!(
                                    "• {}: {}",
                                    describe_trigger(eff.trigger),
                                    describe_rule_op(&eff.op)
                                ))
                                .small()
                                .color(egui::Color32::from_rgb(230, 224, 205)),
                            );
                        }
                    });
            });
    }

    fn ui_mulligan_overlay(&mut self, ctx: &egui::Context, view: &PlayerView, time_s: f64) {
        viewport_area(
            "mulligan_overlay_v2",
            self.last_viewport,
            egui::Align2::CENTER_CENTER,
            egui::Vec2::ZERO,
        )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(10, 14, 24, 244))
                    .rounding(18.0)
                    .stroke(egui::Stroke::new(2.5_f32, egui::Color32::from_rgb(235, 192, 84)))
                    .inner_margin(egui::Margin::same(26.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.heading(
                                egui::RichText::new("MULLIGAN INICIAL")
                                    .size(24.0)
                                    .strong()
                                    .color(egui::Color32::from_rgb(245, 200, 82)),
                            );
                            ui.label("Haz clic en las cartas que quieras reemplazar:");
                            ui.add_space(14.0);

                            ui.horizontal(|ui| {
                                for card in &view.own_hand {
                                    let Ok(def) = self.catalog.get_card(&card.def_id).cloned() else {
                                        continue;
                                    };
                                    let marked = self.mulligan_marks.contains(&card.instance_id);
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(154.0, 216.0),
                                        egui::Sense::click(),
                                    );
                                    let tex_id = self.art.card_texture(ctx, &def).id();
                                    let frame_tex = self.ui_sprites.card_frame(ctx, def.rarity);
                                    let m_tilt = resp
                                        .hover_pos()
                                        .map(|p| {
                                            egui::vec2(
                                                ((p.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0),
                                                ((p.y - rect.center().y) / (rect.height() * 0.5).max(1.0)).clamp(-1.0, 1.0),
                                            )
                                        })
                                        .unwrap_or(egui::Vec2::ZERO);
                                    paint_living_hand_card(
                                        ui.painter(),
                                        rect,
                                        card,
                                        &def,
                                        tex_id,
                                        frame_tex,
                                        !marked,
                                        marked,
                                        resp.hovered(),
                                        m_tilt,
                                        time_s,
                                    );
                                    if marked {
                                        ui.painter().rect_filled(
                                            rect,
                                            10.0,
                                            egui::Color32::from_rgba_unmultiplied(180, 20, 30, 120),
                                        );
                                        ui.painter().text(
                                            rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            "CAMBIAR",
                                            egui::FontId::proportional(16.0),
                                            egui::Color32::WHITE,
                                        );
                                    }
                                    if resp.clicked() {
                                        if marked {
                                            self.mulligan_marks.remove(&card.instance_id);
                                        } else {
                                            self.mulligan_marks.insert(card.instance_id);
                                        }
                                        self.play_dark_sfx(DarkSfx::CardHover);
                                    }
                                    ui.add_space(12.0);
                                }
                            });

                            ui.add_space(18.0);
                            let btn = egui::Button::new(
                                egui::RichText::new(format!(
                                    "CONFIRMAR MULLIGAN ({} a cambiar)",
                                    self.mulligan_marks.len()
                                ))
                                .strong()
                                .size(17.0)
                                .color(egui::Color32::from_rgb(12, 14, 22)),
                            )
                            .fill(egui::Color32::from_rgb(235, 192, 84))
                            .min_size(egui::vec2(290.0, 44.0))
                            .rounding(22.0);
                            if ui.add(btn).clicked() {
                                let replace: Vec<EntityInstanceId> =
                                    self.mulligan_marks.iter().copied().collect();
                                self.mulligan_marks.clear();
                                self.submit_command(
                                    self.local_player(),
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
        let local_pid = self.local_player();
        let (title, col) = match outcome {
            MatchOutcome::Winner { player, .. } if *player == local_pid => {
                ("¡VICTORIA!", egui::Color32::from_rgb(255, 212, 72))
            }
            MatchOutcome::Winner { .. } => ("DERROTA", egui::Color32::from_rgb(248, 86, 86)),
            MatchOutcome::Draw { .. } => ("EMPATE", egui::Color32::from_rgb(180, 195, 215)),
        };

        viewport_area(
            "match_end_v2",
            self.last_viewport,
            egui::Align2::CENTER_CENTER,
            egui::Vec2::ZERO,
        )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(8, 10, 18, 245))
                    .rounding(20.0)
                    .stroke(egui::Stroke::new(3.0_f32, col))
                    .inner_margin(egui::Margin::same(32.0))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new(title).size(42.0).strong().color(col));
                            if let Some(eng) = &self.engine {
                                ui.label(format!(
                                    "Turnos: {} · Comandos: {} · Eventos deterministas: {}",
                                    eng.state.turn_number,
                                    eng.replay.commands.len(),
                                    eng.replay.events.len()
                                ));
                            } else if let Some(view) = self.active_player_view() {
                                ui.label(format!(
                                    "Duelo Online · Turnos: {} · Versión de estado: {}",
                                    view.turn_number, view.state_version
                                ));
                            }
                            if let Some(ref saved) = self.last_replay_saved {
                                ui.label(
                                    egui::RichText::new(format!("Guardado: {saved}"))
                                        .small()
                                        .color(egui::Color32::from_rgb(52, 211, 153)),
                                );
                            }
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                if ui.button("Guardar Replay (.json)").clicked() {
                                    self.save_active_replay();
                                }
                                if matches!(self.session, MatchSession::OfflineBot)
                                    && ui.button("REVANCHA").clicked()
                                {
                                    self.start_new_match();
                                }
                                if !matches!(self.session, MatchSession::OfflineBot)
                                    && ui
                                        .button(self.tr("Volver al Lobby Online", "Back to Online Lobby"))
                                        .clicked()
                                {
                                    self.leave_online_session();
                                    self.screen = AppScreen::OnlineLobby;
                                }
                                if ui.button(self.tr("Menú Principal", "Main Menu")).clicked() {
                                    self.leave_online_session();
                                    self.screen = AppScreen::MainMenu;
                                }
                            });
                        });
                    });
            });
    }

    fn hit_test_legal_target(&self, view: &PlayerView, pos: egui::Pos2) -> Option<TargetRef> {
        for pid in [self.rival_player(), self.local_player()] {
            if let Some(r) = self.sovereign_rects[pid as usize] {
                if r.expand(14.0).contains(pos)
                    && self.is_target_legal(view, TargetRef::Sovereign(pid))
                {
                    return Some(TargetRef::Sovereign(pid));
                }
            }
        }
        for (&eid, &r) in &self.entity_rects {
            if r.expand(12.0).contains(pos) && self.is_target_legal(view, TargetRef::Entity(eid)) {
                return Some(TargetRef::Entity(eid));
            }
        }
        None
    }

    fn can_creature_attack(&self, view: &PlayerView, inst: &CardInstance) -> bool {
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        if self.is_read_only_session()
            || view.status != MatchStatus::InProgress
            || view.active_player != local_pid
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
                return view.players[rival_pid as usize]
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
        let local_pid = self.local_player();
        let rival_pid = self.rival_player();
        let enemy_board = &view.players[rival_pid as usize].board;
        let my_board = &view.players[local_pid as usize].board;

        match mode {
            TargetingMode::Attack { creatures_only, .. } => {
                let has_visible_guard = enemy_board
                    .iter()
                    .any(|c| c.keywords.contains(&Keyword::Guard) && !c.is_stealthed());
                match target {
                    TargetRef::Sovereign(pid) if pid == rival_pid => {
                        !*creatures_only && !has_visible_guard
                    }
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
                    TargetRef::Sovereign(pid) if pid == rival_pid => true,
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
                    TargetRef::Sovereign(pid) if pid == local_pid => true,
                    TargetRef::Entity(eid) => my_board.iter().any(|c| c.instance_id == eid),
                    _ => false,
                },
                _ => false,
            },
            TargetingMode::PlaceCreature { .. }
            | TargetingMode::DragUntargetedCard { .. }
            | TargetingMode::ReorganizeHand => false,
        }
    }

    fn resolve_targeting_click(&mut self, target: TargetRef) -> Option<RuleCommand> {
        let mode = self.targeting.take()?;
        match mode {
            TargetingMode::Attack { attacker, .. } => Some(RuleCommand::Attack { attacker, target }),
            TargetingMode::PlayCard {
                instance_id,
                chosen_plinth,
                ..
            } => {
                let board_position = chosen_plinth.map(|p| {
                    self.pending_human_plinth = Some(p);
                    self.board_insert_index_for_plinth(p)
                });
                Some(RuleCommand::PlayCard {
                    card_instance_id: instance_id,
                    board_position,
                    target: Some(target),
                    choose_option: None,
                })
            }
            _ => None,
        }
    }
}

// ============================================================================
// 3D WORLD-TO-SCREEN PROJECTION & BEAST SELECTION HELPERS
// ============================================================================

/// Returns the EXACT 3D world center of physical board plinth `plinth_idx` (`0..=6`)
/// (`CelestialSlot_1..7` / `LegionSlot_1..7`) so every summoned 3D card & 3D beast
/// rests squarely ON its chosen board square.
fn plinth_world_pos(plinth_idx: usize, is_enemy: bool) -> Vec3 {
    let all_7 = Tabletop25DLayout::compute_board_slots(7, 7, None, false);
    let x = all_7
        .get(plinth_idx.min(6))
        .map(|s| s.position.x * 1.15)
        .unwrap_or(0.0);
    let z = if is_enemy { -1.75 } else { 1.75 };
    Vec3::new(x, 0.42, z)
}

/// Projects the 4 top-surface corners of physical board plinth `plinth_idx` (`0..=6`) into
/// exact 3D-perspective screen coordinates `[back_left, back_right, front_right, front_left]`.
fn plinth_screen_quad(
    vp: glam::Mat4,
    plinth_idx: usize,
    is_enemy: bool,
    viewport: egui::Rect,
) -> Option<[egui::Pos2; 4]> {
    let c = plinth_world_pos(plinth_idx, is_enemy);
    let hw = 0.675_f32;
    let hd = 0.925_f32;
    let y = c.y + 0.02;
    let bl = project_world_to_screen(vp, Vec3::new(c.x - hw, y, c.z - hd), viewport)?;
    let br = project_world_to_screen(vp, Vec3::new(c.x + hw, y, c.z - hd), viewport)?;
    let fr = project_world_to_screen(vp, Vec3::new(c.x + hw, y, c.z + hd), viewport)?;
    let fl = project_world_to_screen(vp, Vec3::new(c.x - hw, y, c.z + hd), viewport)?;
    Some([bl, br, fr, fl])
}

fn quad_center(q: &[egui::Pos2; 4]) -> egui::Pos2 {
    egui::pos2(
        (q[0].x + q[1].x + q[2].x + q[3].x) * 0.25,
        (q[0].y + q[1].y + q[2].y + q[3].y) * 0.25,
    )
}

fn point_in_quad(pt: egui::Pos2, q: &[egui::Pos2; 4]) -> bool {
    let mut pos_count = 0u8;
    let mut neg_count = 0u8;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (pt.y - a.y) - (b.y - a.y) * (pt.x - a.x);
        if cross >= 0.0 {
            pos_count += 1;
        }
        if cross <= 0.0 {
            neg_count += 1;
        }
    }
    pos_count == 4 || neg_count == 4
}

fn pick_beast_3d_mesh(def: &CardDefinition) -> &'static str {
    let id = def.id.to_lowercase();
    if id.contains("seraph")
        || id.contains("valkyrie")
        || id.contains("winged")
        || id.contains("solaris")
        || id.contains("aurelius")
        || id.contains("archon")
    {
        "builtin://beast_seraph"
    } else if id.contains("reaper")
        || id.contains("vaelgor")
        || id.contains("necro")
        || id.contains("wraith")
        || id.contains("undying")
        || id.contains("executioner")
    {
        "builtin://beast_reaper"
    } else if id.contains("colossus")
        || id.contains("behemoth")
        || id.contains("overlord")
        || id.contains("dreadnought")
        || id.contains("morgath")
        || id.contains("bulwark")
        || id.contains("duke")
    {
        "builtin://beast_behemoth"
    } else if id.contains("ghoul")
        || id.contains("viper")
        || id.contains("stalker")
        || id.contains("berserker")
        || id.contains("raider")
        || id.contains("thrall")
    {
        "builtin://beast_stalker"
    } else {
        "builtin://beast_paladin"
    }
}

fn project_world_to_screen(vp: glam::Mat4, world: Vec3, viewport: egui::Rect) -> Option<egui::Pos2> {
    let clip = vp * glam::Vec4::new(world.x, world.y, world.z, 1.0);
    if clip.w <= 0.001 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let sx = viewport.min.x + (ndc.x * 0.5 + 0.5) * viewport.width();
    let sy = viewport.min.y + (0.5 - ndc.y * 0.5) * viewport.height();
    Some(egui::pos2(sx, sy))
}

fn paint_ground_ring(
    p: &egui::Painter,
    center: egui::Pos2,
    rx: f32,
    ry: f32,
    color: egui::Color32,
    stroke_w: f32,
) {
    let segs = 28usize;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        pts.push(egui::pos2(center.x + a.cos() * rx, center.y + a.sin() * ry));
    }
    let halo = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 65);
    for pair in pts.windows(2) {
        p.line_segment([pair[0], pair[1]], egui::Stroke::new(stroke_w * 2.3, halo));
        p.line_segment([pair[0], pair[1]], egui::Stroke::new(stroke_w, color));
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_living_hand_card(
    p: &egui::Painter,
    rect: egui::Rect,
    inst: &CardInstance,
    def: &CardDefinition,
    art_tex: egui::TextureId,
    frame_tex: Option<egui::TextureId>,
    playable: bool,
    is_reaction_glow: bool,
    hovered: bool,
    cursor_tilt: egui::Vec2,
    time_s: f64,
) {
    let w = rect.width();
    let h = rect.height();
    let is_legion = def.faction.to_lowercase().contains("leg") || def.id.starts_with("leg_");
    let rarity_col = rarity_color(def.rarity);
    let gold = egui::Color32::from_rgb(228, 186, 86);
    let gold_dim = egui::Color32::from_rgba_unmultiplied(212, 168, 72, 150);

    let tilt = if hovered {
        egui::vec2(cursor_tilt.x.clamp(-1.0, 1.0), cursor_tilt.y.clamp(-1.0, 1.0))
    } else {
        egui::Vec2::ZERO
    };
    // 1. Dynamic Parallax 2.5D floating drop shadow opposite to cursor tilt
    let shadow_off = egui::vec2(-tilt.x * 10.0, if hovered { 16.0 - tilt.y * 5.0 } else { 8.0 });
    p.rect_filled(
        rect.translate(shadow_off),
        12.0,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, if hovered { 215 } else { 150 }),
    );

    // 2. Playable outer luminous aura (Hearthstone emerald / reaction violet / gold)
    if playable {
        let (aura_outer, aura_inner) = if is_reaction_glow {
            (
                egui::Color32::from_rgba_unmultiplied(192, 132, 252, if hovered { 120 } else { 65 }),
                egui::Color32::from_rgba_unmultiplied(216, 170, 255, if hovered { 215 } else { 145 }),
            )
        } else {
            (
                egui::Color32::from_rgba_unmultiplied(64, 232, 148, if hovered { 115 } else { 58 }),
                egui::Color32::from_rgba_unmultiplied(120, 255, 185, if hovered { 210 } else { 130 }),
            )
        };
        p.rect_stroke(rect.expand(if hovered { 6.0 } else { 4.0 }), 14.0, egui::Stroke::new(4.2_f32, aura_outer));
        p.rect_stroke(rect.expand(if hovered { 2.8 } else { 1.8 }), 12.0, egui::Stroke::new(2.0_f32, aura_inner));
    }

    // 3. Layered Collectible Chassis (rich dark obsidian-slate tinted subtly by faction)
    let chassis_base = match (is_legion, playable) {
        (true, true) => egui::Color32::from_rgb(28, 16, 24),
        (true, false) => egui::Color32::from_rgb(19, 13, 18),
        (false, true) => egui::Color32::from_rgb(18, 22, 36),
        (false, false) => egui::Color32::from_rgb(13, 15, 23),
    };
    let chassis_inner = if is_legion {
        egui::Color32::from_rgb(42, 20, 30)
    } else {
        egui::Color32::from_rgb(26, 32, 52)
    };
    p.rect_filled(rect, 11.0, chassis_base);
    p.rect_filled(rect.shrink(3.2), 9.0, chassis_inner);

    // 4. High-res Dark-Fantasy Artwork Window (top 52%) with recessed bezel & Parallax 2.5D UV
    let art_r = egui::Rect::from_min_max(
        rect.min + egui::vec2(w * 0.068, h * 0.052),
        egui::pos2(rect.max.x - w * 0.068, rect.min.y + h * 0.545),
    );
    p.rect_filled(
        art_r.expand(2.2),
        7.0,
        egui::Color32::from_rgb(8, 8, 14),
    );
    let tint = if playable {
        egui::Color32::WHITE
    } else {
        egui::Color32::from_rgb(152, 156, 170)
    };
    let uv_margin = if hovered { 0.065 } else { 0.01 };
    let uv_dx = -tilt.x * 0.055;
    let uv_dy = -tilt.y * 0.055;
    let art_uv = egui::Rect::from_min_max(
        egui::pos2((uv_margin + uv_dx).clamp(0.0, 0.14), (uv_margin + uv_dy).clamp(0.0, 0.14)),
        egui::pos2(
            (1.0 - uv_margin + uv_dx).clamp(0.86, 1.0),
            (1.0 - uv_margin + uv_dy).clamp(0.86, 1.0),
        ),
    );
    p.image(art_tex, art_r, art_uv, tint);

    // Soft bottom vignette over artwork so the sculpted nameplate ribbon blends seamlessly
    let vig_r = egui::Rect::from_min_max(
        egui::pos2(art_r.min.x, art_r.max.y - art_r.height() * 0.28),
        art_r.max,
    );
    p.rect_filled(
        vig_r,
        0.0,
        egui::Color32::from_rgba_unmultiplied(8, 10, 18, 115),
    );
    p.rect_stroke(
        art_r,
        5.0,
        egui::Stroke::new(
            1.6_f32,
            if def.rarity == Rarity::Legendary {
                gold
            } else {
                gold_dim
            },
        ),
    );

    // Subtle sculpted PNG frame texture blended softly as metallic relief if loaded
    if let Some(fid) = frame_tex {
        p.image(
            fid,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, if playable { 115 } else { 80 }),
        );
    }

    // Crisp Double-Bevel Rarity Frame + Inner Metallic Pinstripe + Corner Rivets
    let outer_rim = if is_reaction_glow {
        egui::Color32::from_rgb(196, 138, 255)
    } else if def.rarity == Rarity::Legendary {
        egui::Color32::from_rgb(252, 206, 78)
    } else if playable {
        rarity_col
    } else {
        egui::Color32::from_rgb(84, 90, 108)
    };
    p.rect_stroke(rect, 11.0, egui::Stroke::new(2.6_f32, outer_rim));
    p.rect_stroke(
        rect.shrink(3.2),
        8.5,
        egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgba_unmultiplied(255, 232, 168, if playable { 130 } else { 65 }),
        ),
    );

    // Legendary Golden Winged Crown Crest arching above the top edge!
    if def.rarity == Rarity::Legendary {
        paint_legendary_crown(p, egui::pos2(rect.center().x, rect.min.y + 1.0), w * 0.28);
    }

    // Top-right micro Card-Type tag
    let type_tag = match def.card_type {
        CardType::Creature => "CRI",
        CardType::Spell => "HEC",
        CardType::Reaction => "REA",
        CardType::Weapon => "ARM",
        _ => "ART",
    };
    let tag_r = egui::Rect::from_min_size(
        egui::pos2(art_r.max.x - 30.0, art_r.min.y + 3.0),
        egui::vec2(27.0, 14.0),
    );
    p.rect_filled(tag_r, 4.0, egui::Color32::from_rgba_unmultiplied(8, 10, 18, 205));
    p.rect_stroke(tag_r, 4.0, egui::Stroke::new(0.9_f32, gold_dim));
    p.text(
        tag_r.center(),
        egui::Align2::CENTER_CENTER,
        type_tag,
        egui::FontId::proportional(8.5),
        egui::Color32::from_rgb(240, 224, 178),
    );

    // Cursor-reactive Dual-Band Holographic Foil Shimmer
    paint_foil_shimmer(p, rect, def.rarity, time_s, tilt, hovered);

    // Specular edge gleam on hover
    if hovered {
        let edge_alpha = ((tilt.length() * 54.0).clamp(16.0, 66.0)) as u8;
        let gleam = egui::Color32::from_rgba_unmultiplied(255, 248, 224, edge_alpha);
        let x_edge = if tilt.x < 0.0 { rect.min.x + 2.2 } else { rect.max.x - 2.2 };
        p.line_segment(
            [egui::pos2(x_edge, rect.min.y + 12.0), egui::pos2(x_edge, rect.max.y - 12.0)],
            egui::Stroke::new(2.2_f32, gleam),
        );
    }

    // Foreground parallax shift for protruding UI banner & stat gems
    let fg_shift = tilt * 2.4;

    // 5. Sculpted Mid-Card Nameplate Ribbon Banner + Centered Faceted Rarity Diamond
    let ribbon_h = (h * 0.135).clamp(18.0, 26.0);
    let ribbon_r = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + 3.5, art_r.max.y - 3.0),
        egui::pos2(rect.max.x - 3.5, art_r.max.y - 3.0 + ribbon_h),
    )
    .translate(fg_shift * 0.35);
    let ribbon_bg = if is_legion {
        egui::Color32::from_rgb(48, 18, 28)
    } else {
        egui::Color32::from_rgb(24, 30, 52)
    };
    p.rect_filled(ribbon_r, 4.0, ribbon_bg);
    p.line_segment(
        [ribbon_r.left_top(), ribbon_r.right_top()],
        egui::Stroke::new(1.5_f32, gold),
    );
    p.line_segment(
        [ribbon_r.left_bottom(), ribbon_r.right_bottom()],
        egui::Stroke::new(1.3_f32, gold_dim),
    );

    let max_title_chars = if w >= 140.0 { 19 } else { 15 };
    let name_txt = truncate_str(&pretty_card_name(&def.id), max_title_chars);
    let name_font = egui::FontId::proportional((w * 0.095).clamp(10.5, 14.0));
    p.text(
        ribbon_r.center() + egui::vec2(1.0, 1.0),
        egui::Align2::CENTER_CENTER,
        &name_txt,
        name_font.clone(),
        egui::Color32::BLACK,
    );
    p.text(
        ribbon_r.center(),
        egui::Align2::CENTER_CENTER,
        name_txt,
        name_font,
        egui::Color32::from_rgb(255, 246, 222),
    );

    // Centered Faceted Rarity Diamond right on the ribbon's lower seam
    let gem_c = egui::pos2(ribbon_r.center().x, ribbon_r.max.y + 1.0);
    let gr = (w * 0.042).clamp(4.2, 6.2);
    let diamond = vec![
        egui::pos2(gem_c.x, gem_c.y - gr),
        egui::pos2(gem_c.x + gr * 1.15, gem_c.y),
        egui::pos2(gem_c.x, gem_c.y + gr),
        egui::pos2(gem_c.x - gr * 1.15, gem_c.y),
    ];
    p.add(egui::Shape::convex_polygon(
        diamond,
        rarity_col,
        egui::Stroke::new(1.2_f32, egui::Color32::from_rgb(250, 232, 178)),
    ));
    p.circle_filled(
        gem_c + egui::vec2(-gr * 0.25, -gr * 0.22),
        gr * 0.28,
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 165),
    );

    // 6. Inset Engraved Parchment/Obsidian Ability Box (lower 32%)
    let box_r = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + w * 0.08, ribbon_r.max.y + 5.5),
        egui::pos2(rect.max.x - w * 0.08, rect.max.y - h * 0.075),
    );
    p.rect_filled(
        box_r,
        6.0,
        egui::Color32::from_rgba_unmultiplied(10, 12, 20, 224),
    );
    p.rect_stroke(
        box_r,
        6.0,
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(212, 174, 88, 95)),
    );

    let kw_vec: Vec<Keyword> = def.keywords.iter().copied().collect();
    let summary = short_card_summary(def);
    if !kw_vec.is_empty() {
        let icon_y = box_r.min.y + (box_r.height() * 0.30).clamp(9.0, 14.0);
        paint_keyword_badges_row(
            p,
            egui::pos2(box_r.center().x, icon_y) + fg_shift * 0.3,
            (w * 0.056).clamp(6.0, 8.2),
            &kw_vec,
        );
        let kw_names = kw_vec
            .iter()
            .take(2)
            .map(|k| format!("{k:?}"))
            .collect::<Vec<_>>()
            .join(" · ");
        let body_txt = if !def.effects.is_empty() {
            truncate_str(&summary, if w >= 140.0 { 24 } else { 19 })
        } else {
            kw_names
        };
        p.text(
            egui::pos2(box_r.center().x, box_r.max.y - (box_r.height() * 0.28).clamp(8.0, 13.0)),
            egui::Align2::CENTER_CENTER,
            body_txt,
            egui::FontId::proportional((w * 0.076).clamp(8.8, 11.4)),
            egui::Color32::from_rgb(228, 224, 208),
        );
    } else {
        let (line1, line2) = split_card_two_lines(&summary, if w >= 140.0 { 22 } else { 17 });
        let body_font = egui::FontId::proportional((w * 0.078).clamp(9.0, 11.6));
        if line2.is_empty() {
            p.text(
                box_r.center(),
                egui::Align2::CENTER_CENTER,
                line1,
                body_font,
                egui::Color32::from_rgb(232, 228, 214),
            );
        } else {
            p.text(
                egui::pos2(box_r.center().x, box_r.center().y - 6.5),
                egui::Align2::CENTER_CENTER,
                line1,
                body_font.clone(),
                egui::Color32::from_rgb(232, 228, 214),
            );
            p.text(
                egui::pos2(box_r.center().x, box_r.center().y + 6.5),
                egui::Align2::CENTER_CENTER,
                line2,
                body_font,
                egui::Color32::from_rgb(232, 228, 214),
            );
        }
    }

    // 7. Distinct Sculpted Protruding Stat Emblems!
    // Top-Left: Faceted Hexagonal Blue Mana Crystal
    let mana_r = (w * 0.132).clamp(13.5, 18.0);
    let cost_text_col = if inst.cost < def.cost {
        egui::Color32::from_rgb(96, 255, 145)
    } else {
        egui::Color32::WHITE
    };
    paint_mana_crystal_gem(
        p,
        rect.min + egui::vec2(mana_r * 0.65, mana_r * 0.65) + fg_shift,
        mana_r,
        &format!("{}", inst.cost),
        cost_text_col,
    );

    if def.card_type == CardType::Creature {
        let stat_r = (w * 0.128).clamp(13.0, 17.5);
        // Bottom-Left: Forged Gold Sword/Attack Crest
        let atk_col = if inst.attack > def.attack {
            egui::Color32::from_rgb(104, 255, 148)
        } else {
            egui::Color32::WHITE
        };
        paint_attack_crest(
            p,
            egui::pos2(rect.min.x + stat_r * 0.72, rect.max.y - stat_r * 0.68) + fg_shift,
            stat_r,
            &format!("{}", inst.attack),
            atk_col,
        );
        // Bottom-Right: Sculpted Crimson Blood-Drop Health Emblem
        let hp_col = if inst.health < inst.max_health {
            egui::Color32::from_rgb(255, 180, 120)
        } else if inst.health > def.health {
            egui::Color32::from_rgb(104, 255, 148)
        } else {
            egui::Color32::WHITE
        };
        paint_health_drop(
            p,
            egui::pos2(rect.max.x - stat_r * 0.72, rect.max.y - stat_r * 0.68) + fg_shift,
            stat_r,
            &format!("{}", inst.health),
            hp_col,
        );
    } else {
        // Ornate Arcane Footer Seal on Spells & Reactions
        let sc = egui::pos2(rect.center().x, rect.max.y - 3.5);
        let sr = 5.0;
        p.add(egui::Shape::convex_polygon(
            vec![
                egui::pos2(sc.x, sc.y - sr),
                egui::pos2(sc.x + sr * 1.4, sc.y),
                egui::pos2(sc.x, sc.y + sr),
                egui::pos2(sc.x - sr * 1.4, sc.y),
            ],
            if is_reaction_glow {
                egui::Color32::from_rgb(178, 108, 255)
            } else {
                gold
            },
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(255, 244, 200)),
        ));
    }
}

fn split_card_two_lines(text: &str, max_per_line: usize) -> (String, String) {
    if text.chars().count() <= max_per_line {
        return (text.to_string(), String::new());
    }
    let mut l1 = String::new();
    let mut l2 = String::new();
    for word in text.split_whitespace() {
        if l2.is_empty() && (l1.is_empty() || l1.chars().count() + 1 + word.chars().count() <= max_per_line) {
            if !l1.is_empty() {
                l1.push(' ');
            }
            l1.push_str(word);
        } else {
            if !l2.is_empty() {
                l2.push(' ');
            }
            l2.push_str(word);
        }
    }
    (truncate_str(&l1, max_per_line), truncate_str(&l2, max_per_line))
}

fn paint_legendary_crown(p: &egui::Painter, center: egui::Pos2, half_w: f32) {
    let gold = egui::Color32::from_rgb(245, 198, 72);
    let bright = egui::Color32::from_rgb(255, 236, 156);
    let dark = egui::Color32::from_rgb(122, 82, 18);
    let pts = vec![
        egui::pos2(center.x - half_w, center.y + 3.0),
        egui::pos2(center.x - half_w * 0.72, center.y - 6.0),
        egui::pos2(center.x - half_w * 0.36, center.y - 1.5),
        egui::pos2(center.x, center.y - 10.5),
        egui::pos2(center.x + half_w * 0.36, center.y - 1.5),
        egui::pos2(center.x + half_w * 0.72, center.y - 6.0),
        egui::pos2(center.x + half_w, center.y + 3.0),
    ];
    p.add(egui::Shape::convex_polygon(
        pts,
        gold,
        egui::Stroke::new(1.4_f32, dark),
    ));
    p.circle_filled(egui::pos2(center.x, center.y - 4.0), 2.8, bright);
}

fn paint_mana_crystal_gem(
    p: &egui::Painter,
    center: egui::Pos2,
    r: f32,
    text: &str,
    text_col: egui::Color32,
) {
    let hex = |c: egui::Pos2, rad: f32| -> Vec<egui::Pos2> {
        vec![
            egui::pos2(c.x, c.y - rad * 1.08),
            egui::pos2(c.x + rad * 0.94, c.y - rad * 0.45),
            egui::pos2(c.x + rad * 0.94, c.y + rad * 0.45),
            egui::pos2(c.x, c.y + rad * 1.08),
            egui::pos2(c.x - rad * 0.94, c.y + rad * 0.45),
            egui::pos2(c.x - rad * 0.94, c.y - rad * 0.45),
        ]
    };
    // Drop shadow
    p.add(egui::Shape::convex_polygon(
        hex(center + egui::vec2(0.0, 2.5), r),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 170),
        egui::Stroke::NONE,
    ));
    // Deep sapphire gem body + bright cyan inner facet
    p.add(egui::Shape::convex_polygon(
        hex(center, r),
        egui::Color32::from_rgb(20, 96, 224),
        egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(238, 198, 92)),
    ));
    p.add(egui::Shape::convex_polygon(
        hex(center + egui::vec2(-1.2, -1.6), r * 0.62),
        egui::Color32::from_rgba_unmultiplied(92, 196, 255, 115),
        egui::Stroke::NONE,
    ));
    let font = egui::FontId::proportional((r * 1.02).clamp(13.0, 18.0));
    p.text(center + egui::vec2(1.1, 1.1), egui::Align2::CENTER_CENTER, text, font.clone(), egui::Color32::BLACK);
    p.text(center, egui::Align2::CENTER_CENTER, text, font, text_col);
}

fn paint_attack_crest(
    p: &egui::Painter,
    center: egui::Pos2,
    r: f32,
    text: &str,
    text_col: egui::Color32,
) {
    let crest = |c: egui::Pos2, rad: f32| -> Vec<egui::Pos2> {
        vec![
            egui::pos2(c.x, c.y - rad * 1.05),
            egui::pos2(c.x + rad * 0.98, c.y - rad * 0.25),
            egui::pos2(c.x + rad * 0.72, c.y + rad * 0.92),
            egui::pos2(c.x - rad * 0.72, c.y + rad * 0.92),
            egui::pos2(c.x - rad * 0.98, c.y - rad * 0.25),
        ]
    };
    p.add(egui::Shape::convex_polygon(
        crest(center + egui::vec2(0.0, 2.5), r),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 170),
        egui::Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        crest(center, r),
        egui::Color32::from_rgb(206, 122, 20),
        egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(245, 208, 102)),
    ));
    p.circle_filled(
        center + egui::vec2(-r * 0.26, -r * 0.30),
        r * 0.34,
        egui::Color32::from_rgba_unmultiplied(255, 240, 185, 85),
    );
    let font = egui::FontId::proportional((r * 0.98).clamp(12.5, 17.0));
    p.text(center + egui::vec2(1.1, 1.1), egui::Align2::CENTER_CENTER, text, font.clone(), egui::Color32::BLACK);
    p.text(center, egui::Align2::CENTER_CENTER, text, font, text_col);
}

fn paint_health_drop(
    p: &egui::Painter,
    center: egui::Pos2,
    r: f32,
    text: &str,
    text_col: egui::Color32,
) {
    let drop_pts = |c: egui::Pos2, rad: f32| -> Vec<egui::Pos2> {
        vec![
            egui::pos2(c.x, c.y - rad * 1.15),
            egui::pos2(c.x + rad * 0.84, c.y - rad * 0.10),
            egui::pos2(c.x + rad * 0.90, c.y + rad * 0.45),
            egui::pos2(c.x + rad * 0.48, c.y + rad * 0.95),
            egui::pos2(c.x, c.y + rad * 1.05),
            egui::pos2(c.x - rad * 0.48, c.y + rad * 0.95),
            egui::pos2(c.x - rad * 0.90, c.y + rad * 0.45),
            egui::pos2(c.x - rad * 0.84, c.y - rad * 0.10),
        ]
    };
    p.add(egui::Shape::convex_polygon(
        drop_pts(center + egui::vec2(0.0, 2.5), r),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 170),
        egui::Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        drop_pts(center, r),
        egui::Color32::from_rgb(192, 24, 36),
        egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(245, 206, 98)),
    ));
    p.circle_filled(
        center + egui::vec2(-r * 0.25, -r * 0.15),
        r * 0.30,
        egui::Color32::from_rgba_unmultiplied(255, 190, 195, 90),
    );
    let font = egui::FontId::proportional((r * 0.98).clamp(12.5, 17.0));
    p.text(
        center + egui::vec2(1.1, 2.1),
        egui::Align2::CENTER_CENTER,
        text,
        font.clone(),
        egui::Color32::BLACK,
    );
    p.text(
        center + egui::vec2(0.0, 1.0),
        egui::Align2::CENTER_CENTER,
        text,
        font,
        text_col,
    );
}

fn paint_rotated_card_back(
    p: &egui::Painter,
    center: egui::Pos2,
    size: egui::Vec2,
    angle_rad: f32,
    back_tex: Option<egui::TextureId>,
) {
    let (s, c) = angle_rad.sin_cos();
    let rot = |dx: f32, dy: f32| -> egui::Pos2 {
        egui::pos2(center.x + dx * c - dy * s, center.y + dx * s + dy * c)
    };
    let hw = size.x * 0.5;
    let hh = size.y * 0.5;

    // 1. Soft drop shadow underneath each fanned card
    let sh_off = egui::vec2(3.0, 5.0);
    let sh_pts = vec![
        rot(-hw, -hh) + sh_off,
        rot(hw, -hh) + sh_off,
        rot(hw, hh) + sh_off,
        rot(-hw, hh) + sh_off,
    ];
    p.add(egui::Shape::convex_polygon(
        sh_pts,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 135),
        egui::Stroke::NONE,
    ));

    let corners = [rot(-hw, -hh), rot(hw, -hh), rot(hw, hh), rot(-hw, hh)];

    // 2. Rotated UV-mapped card-back texture (or ornate dark crimson fallback)
    if let Some(tid) = back_tex {
        let mut mesh = egui::Mesh::with_texture(tid);
        let uvs = [
            egui::pos2(0.0, 0.0),
            egui::pos2(1.0, 0.0),
            egui::pos2(1.0, 1.0),
            egui::pos2(0.0, 1.0),
        ];
        for i in 0..4 {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: corners[i],
                uv: uvs[i],
                color: egui::Color32::WHITE,
            });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(egui::Shape::mesh(mesh));
    } else {
        p.add(egui::Shape::convex_polygon(
            corners.to_vec(),
            egui::Color32::from_rgb(56, 22, 42),
            egui::Stroke::NONE,
        ));
    }

    // 3. Crisp rotated metallic gold outer border & inner pinstripe
    let gold = egui::Color32::from_rgb(220, 176, 74);
    let inner_gold = egui::Color32::from_rgba_unmultiplied(245, 214, 128, 120);
    for i in 0..4 {
        p.line_segment([corners[i], corners[(i + 1) % 4]], egui::Stroke::new(2.0_f32, gold));
    }
    let ic = [
        rot(-(hw - 4.0), -(hh - 4.0)),
        rot(hw - 4.0, -(hh - 4.0)),
        rot(hw - 4.0, hh - 4.0),
        rot(-(hw - 4.0), hh - 4.0),
    ];
    for i in 0..4 {
        p.line_segment([ic[i], ic[(i + 1) % 4]], egui::Stroke::new(1.0_f32, inner_gold));
    }
}

fn paint_metallic_orb(
    p: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    fill: egui::Color32,
    rim: egui::Color32,
    text: &str,
    font_size: f32,
) {
    p.circle_filled(
        center + egui::vec2(0.0, 2.5),
        radius,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 150),
    );
    p.circle_filled(center, radius, fill);
    // Specular top-left highlight for 3D spherical sheen
    p.circle_filled(
        center + egui::vec2(-radius * 0.28, -radius * 0.28),
        radius * 0.35,
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 72),
    );
    p.circle_stroke(center, radius, egui::Stroke::new(2.0_f32, rim));
    p.text(
        center + egui::vec2(1.0, 1.0),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(font_size),
        egui::Color32::BLACK,
    );
    p.text(
        center,
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(font_size),
        egui::Color32::WHITE,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_mana_panel(
    ui: &mut egui::Ui,
    title: &str,
    cur: u32,
    nat: u32,
    reserve: u32,
    compact: bool,
    gem_full_tex: Option<egui::TextureId>,
    gem_empty_tex: Option<egui::TextureId>,
    reaction_gem_tex: Option<egui::TextureId>,
) {
    egui::Frame::none()
        .fill(egui::Color32::from_rgba_unmultiplied(8, 13, 22, 232))
        .rounding(14.0)
        .stroke(egui::Stroke::new(
            1.6_f32,
            if reserve > 0 {
                egui::Color32::from_rgb(168, 85, 247)
            } else {
                egui::Color32::from_rgba_unmultiplied(223, 185, 92, 165)
            },
        ))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{title} {cur}/{nat}"))
                        .strong()
                        .size(13.0)
                        .color(egui::Color32::from_rgb(120, 198, 255)),
                );
                if reserve > 0 {
                    ui.label(
                        egui::RichText::new(format!("+{reserve} Res"))
                            .strong()
                            .size(12.0)
                            .color(egui::Color32::from_rgb(216, 180, 254)),
                    );
                }
            });
            if !compact {
                ui.add_space(4.0);
                let gem_count = nat.max(cur).clamp(1, 10);
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(gem_count as f32 * 19.0 + 4.0, 22.0),
                    egui::Sense::hover(),
                );
                let p = ui.painter();
                for i in 0..gem_count {
                    let c = egui::pos2(rect.min.x + 11.0 + i as f32 * 19.0, rect.center().y);
                    let filled = i < cur;
                    let tex = if filled { gem_full_tex } else { gem_empty_tex };
                    if let Some(tid) = tex {
                        let gr = egui::Rect::from_center_size(c, egui::vec2(18.0, 18.0));
                        p.image(
                            tid,
                            gr,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    } else if filled {
                        p.circle_filled(c, 6.5, egui::Color32::from_rgb(56, 165, 255));
                    } else {
                        p.circle_filled(c, 6.0, egui::Color32::from_rgb(22, 26, 40));
                    }
                }
                // Reaction Reserve Arcane Gems (0..=2)
                ui.add_space(3.0);
                let (rr, _) = ui.allocate_exact_size(egui::vec2(146.0, 18.0), egui::Sense::hover());
                let rp = ui.painter();
                rp.text(
                    egui::pos2(rr.min.x, rr.center().y),
                    egui::Align2::LEFT_CENTER,
                    "Reserva:",
                    egui::FontId::proportional(10.5),
                    egui::Color32::from_rgb(200, 170, 240),
                );
                for i in 0..2u32 {
                    let c = egui::pos2(rr.min.x + 58.0 + i as f32 * 19.0, rr.center().y);
                    if i < reserve {
                        if let Some(tid) = reaction_gem_tex {
                            rp.image(
                                tid,
                                egui::Rect::from_center_size(c, egui::vec2(16.0, 16.0)),
                                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                egui::Color32::WHITE,
                            );
                        } else {
                            rp.circle_filled(c, 5.5, egui::Color32::from_rgb(192, 112, 255));
                        }
                    } else {
                        rp.circle_stroke(c, 5.0, egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(90, 68, 120)));
                    }
                }
            }
        });
}

fn paint_3d_deck_box(
    ui: &mut egui::Ui,
    count: usize,
    is_enemy: bool,
    card_back_tex: Option<egui::TextureId>,
) -> egui::Rect {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(96.0, 134.0), egui::Sense::hover());
    let p = ui.painter();
    let stack_layers = ((count + 5) / 6).clamp(1, 5);
    // Deep shadow beneath deck stack
    let max_off = stack_layers as f32 * 2.6;
    p.rect_filled(
        rect.translate(egui::vec2(max_off + 3.0, max_off + 5.0)),
        10.0,
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 165),
    );
    // 3D stacked card edges (visible layered parchment/gold thickness)
    for layer in (1..=stack_layers).rev() {
        let off = layer as f32 * 2.6;
        let edge_col = if layer % 2 == 0 {
            egui::Color32::from_rgb(42, 32, 54)
        } else {
            egui::Color32::from_rgb(28, 22, 38)
        };
        p.rect_filled(rect.translate(egui::vec2(off, off)), 9.0, edge_col);
        p.rect_stroke(
            rect.translate(egui::vec2(off, off)),
            9.0,
            egui::Stroke::new(0.8_f32, egui::Color32::from_rgba_unmultiplied(195, 160, 82, 95)),
        );
    }
    if let Some(tid) = card_back_tex {
        let tint = if is_enemy {
            egui::Color32::from_rgb(240, 198, 206)
        } else {
            egui::Color32::WHITE
        };
        p.image(
            tid,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );
        p.rect_filled(
            rect,
            9.0,
            egui::Color32::from_rgba_unmultiplied(6, 8, 14, 52),
        );
    } else {
        let fill = if is_enemy {
            egui::Color32::from_rgb(56, 20, 34)
        } else {
            egui::Color32::from_rgb(28, 32, 62)
        };
        p.rect_filled(rect, 9.0, fill);
    }
    p.rect_stroke(
        rect,
        9.0,
        egui::Stroke::new(2.6_f32, egui::Color32::from_rgb(225, 182, 76)),
    );
    p.rect_stroke(
        rect.shrink(4.0),
        6.5,
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 228, 150, 115)),
    );
    // Sculpted center count medallion
    let med_c = rect.center() - egui::vec2(0.0, 4.0);
    p.circle_filled(med_c, 22.0, egui::Color32::from_rgba_unmultiplied(8, 10, 18, 212));
    p.circle_stroke(med_c, 22.0, egui::Stroke::new(1.8_f32, egui::Color32::from_rgb(228, 186, 84)));
    p.text(
        med_c + egui::vec2(1.2, 1.2),
        egui::Align2::CENTER_CENTER,
        format!("{count}"),
        egui::FontId::proportional(26.0),
        egui::Color32::BLACK,
    );
    p.text(
        med_c,
        egui::Align2::CENTER_CENTER,
        format!("{count}"),
        egui::FontId::proportional(26.0),
        egui::Color32::WHITE,
    );
    let lbl_r = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.max.y - 16.0),
        egui::vec2(66.0, 18.0),
    );
    p.rect_filled(lbl_r, 6.0, egui::Color32::from_rgba_unmultiplied(8, 10, 18, 215));
    p.text(
        lbl_r.center(),
        egui::Align2::CENTER_CENTER,
        "MAZO",
        egui::FontId::proportional(11.0),
        egui::Color32::from_rgb(245, 224, 162),
    );
    rect
}

/// Applies sculpted 512x512 PBR Albedo + Normal maps onto the Eternum 3D Arena architecture & 14 plinths.
fn apply_eternum_pbr_materials(world: &mut LuroWorld) {
    for (_ent, (name, mesh)) in world.ecs.query_mut::<(&Name, &mut MeshComponent)>() {
        let n = name.0.as_str();
        if n == "ObsidianBattleBoard" || n == "Ground" {
            mesh.material_uri = Some("pbr://obsidian_board".into());
            mesh.base_color = [1.0, 1.0, 1.0, 1.0];
            mesh.metallic = 0.28;
            mesh.roughness = 0.36;
        } else if n.starts_with("Frame") {
            mesh.material_uri = Some("pbr://sacred_gold".into());
            mesh.base_color = [1.0, 1.0, 1.0, 1.0];
            mesh.metallic = 0.88;
            mesh.roughness = 0.24;
        } else if n == "ArcaneDivider" {
            mesh.material_uri = Some("pbr://arcane_rift".into());
            mesh.base_color = [1.15, 1.05, 1.35, 1.0];
            mesh.metallic = 0.82;
            mesh.roughness = 0.16;
        } else if n.starts_with("CelestialSlot_") {
            mesh.material_uri = Some("pbr://plinth_celestial".into());
            mesh.base_color = [1.0, 1.0, 1.0, 1.0];
            mesh.metallic = 0.28;
            mesh.roughness = 0.42;
        } else if n.starts_with("LegionSlot_") {
            mesh.material_uri = Some("pbr://plinth_legion".into());
            mesh.base_color = [1.0, 1.0, 1.0, 1.0];
            mesh.metallic = 0.28;
            mesh.roughness = 0.42;
        }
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
        Rarity::Common => egui::Color32::from_rgb(168, 178, 195),
        Rarity::Uncommon => egui::Color32::from_rgb(52, 211, 153),
        Rarity::Rare => egui::Color32::from_rgb(56, 189, 248),
        Rarity::Epic => egui::Color32::from_rgb(192, 132, 252),
        Rarity::Legendary => egui::Color32::from_rgb(255, 206, 64),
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

fn short_sovereign_name(id: &str) -> String {
    match id {
        "sov_aurelia" => "AURELIA".into(),
        "sov_malachar" => "MALACHAR".into(),
        other => pretty_card_name(other).to_uppercase(),
    }
}

fn sovereign_quote(sovereign_id: &str, event_tag: &str) -> &'static str {
    let is_malachar = sovereign_id.contains("malachar") || sovereign_id.starts_with("leg_");
    match (is_malachar, event_tag) {
        (false, "intro") => "Por el Alba Sagrada, la luz purificará este tablero.",
        (true, "intro") => "Tus plegarias arderán entre las cenizas de Eternum.",
        (false, "power") => "¡Que el resplandor dorado fortalezca nuestra vanguardia!",
        (true, "power") => "¡Siente el peso de la ceniza y el sacrificio!",
        (false, "victory") => "El amanecer prevalece. Eternum recuerda a sus guardianes.",
        (true, "victory") => "La Legión reclama el trono. Nada escapa a la llama.",
        (false, _) => "¡La luz responde a mi llamado!",
        (true, _) => "¡La oscuridad exige su tributo!",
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
        TriggerKind::BeforeDamageDeath => "Daño mortal",
        TriggerKind::OnDeath => "Al morir",
        TriggerKind::OnTurnStart => "Inicio turno",
        TriggerKind::OnTurnEnd => "Fin turno",
        TriggerKind::OnSpellCast => "Hechizo",
        TriggerKind::OnReaction => "Reacción",
        TriggerKind::OnSurviveDamage => "Al sobrevivir",
        TriggerKind::OnKill => "Al destruir",
    }
}

fn describe_rule_op(op: &RuleOp) -> String {
    match op {
        RuleOp::DealDamage { amount, pierce_armor } => {
            if *pierce_armor {
                format!("{amount} daño perforante")
            } else {
                format!("Inflige {amount} daño")
            }
        }
        RuleOp::Heal { amount } => format!("Cura {amount} HP"),
        RuleOp::DrawCard { count } => format!("Roba {count} carta(s)"),
        RuleOp::PreventDamage { amount } => format!("Previene {amount} daño"),
        RuleOp::ModifyStats { attack_delta, health_delta } => {
            format!("Otorga {attack_delta:+}/{health_delta:+}")
        }
        RuleOp::Silence => "Silencia".into(),
        RuleOp::Destroy => "Destruye criatura".into(),
        RuleOp::Exile => "Exilia".into(),
        RuleOp::Resurrect { count } => format!("Resucita {count}"),
        RuleOp::EquipWeapon { attack, durability } => format!("Arma {attack}/{durability}"),
        RuleOp::ApplyStatus { status } => format!("Estado {status:?}"),
        RuleOp::PreventDeath { remaining_health } => format!("Sobrevive ({remaining_health} HP)"),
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

fn spectator_to_player_view(sv: &SpectatorView, perspective: PlayerId) -> PlayerView {
    let own_hand = sv
        .revealed_hands
        .as_ref()
        .and_then(|h| h.get(perspective as usize))
        .cloned()
        .unwrap_or_default();
    PlayerView {
        viewer: perspective,
        match_id: sv.match_id.clone(),
        state_version: sv.state_version,
        turn_number: sv.turn_number,
        active_player: sv.active_player,
        status: sv.status.clone(),
        seed_commitment: String::new(),
        own_hand,
        own_traps: Vec::new(),
        own_has_initiative_token: false,
        own_can_reorganize: false,
        own_sovereign_power_available: false,
        players: sv.players.clone(),
        global_territory: sv.global_territory.clone(),
        reaction_prompt: None,
    }
}

fn detect_local_lan_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .ok()
        .and_then(|s| {
            s.connect("8.8.8.8:80").ok()?;
            s.local_addr().ok().map(|a| a.ip().to_string())
        })
        .unwrap_or_else(|| "127.0.0.1".into())
}

/// Extracts the active `CameraComponent` entity (`MainCamera`) from the scene so moving/rotating
/// `MainCamera` in `luro-editor` directly controls the live CCG tabletop camera!
fn extract_scene_main_camera(world: &LuroWorld) -> (Vec3, Vec3, f32) {
    let default_cam = (Vec3::new(0.0, 6.6, 10.6), Vec3::new(0.0, 0.40, 0.12), 42.0_f32);
    let mut found: Option<(Transform3D, luro_core::CameraComponent)> = None;
    for (_, (tr, cam)) in world.ecs.query::<(&Transform3D, &luro_core::CameraComponent)>().iter() {
        if cam.active || found.is_none() {
            found = Some((*tr, cam.clone()));
            if cam.active {
                break;
            }
        }
    }
    let Some((tr, cam)) = found else {
        return default_cam;
    };
    // Guard against unconfigured starter cameras sitting flat at identity rotation `(0,0,0,1)`
    if (tr.position - Vec3::new(0.0, 4.0, 8.0)).length() < 0.01
        && tr.rotation.angle_between(Quat::IDENTITY) < 0.01
    {
        return default_cam;
    }
    let fwd = (tr.rotation * -Vec3::Z).normalize_or_zero();
    if fwd.length_squared() < 0.001 {
        return default_cam;
    }
    let dist = if fwd.y < -0.05 {
        ((0.40 - tr.position.y) / fwd.y).clamp(4.0, 28.0)
    } else {
        12.0
    };
    let fov = match cam.projection {
        luro_core::CameraProjection::Perspective { fov_degrees } => fov_degrees.clamp(20.0, 100.0),
        luro_core::CameraProjection::Orthographic { .. } => 42.0,
    };
    (tr.position, tr.position + fwd * dist, fov)
}

fn viewport_area(
    id: &'static str,
    vp: egui::Rect,
    align: egui::Align2,
    offset: egui::Vec2,
) -> egui::Area {
    let pt = align.pos_in_rect(&vp) + offset;
    egui::Area::new(egui::Id::new(id))
        .fixed_pos(pt)
        .pivot(align)
        .constrain(false)
}

fn install_epic_os_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // Prefer classic fantasy serif fonts (Georgia/Palatino) on Windows/macOS for epic CCG typography!
    let candidates = [
        "C:/Windows/Fonts/georgia.ttf",
        "C:/Windows/Fonts/pala.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
        "/System/Library/Fonts/Supplemental/Georgia.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert("epic_serif".into(), egui::FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "epic_serif".into());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}
