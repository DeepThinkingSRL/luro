//! Luro Engine Pro — Unreal-5-Class Free-Docking Visual Editor (`egui_dock` + `wgpu` AAA PBR).
//!
//! Includes:
//! - Free-docking workspace (`egui_dock`: drag, split, stack & reset layouts)
//! - 2048px PCF Soft Shadows + PBR Normal Maps + HDR Bloom + Animated Water + 3D Particles
//! - Draggable 3D Gizmos + Unreal Fly Camera + Live Terrain Sculptor
//! - Live Skeletal Animator (Mixamo/Blender `.glb` + built-in 6-bone Rigged Hero Idle/Run/Slash)
//! - Visual Material / Shader Graph with draggable nodes, Bezier wires & `naga` WGSL validation
//! - Multimodal PBR Texture & 3D Asset Generator (ComfyUI / BYOK / $0 Local + Luro Vault cache)
//! - Interactive AI Copilot Chat + Luau Editor + Live Profiler & AI QA Playtester + Steam/Mobile Export

use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style as DockStyle, TabViewer};
use glam::{EulerRot, Quat, Vec3};
use luro_ai::{
    generate_or_reuse_pbr_texture, pick_mesh_for_3d_prompt, run_qa_audit, AiProvider,
    AiSceneAgent, MultimodalBackend, MultimodalConfig, OllamaProvider, OpenAiCompatibleProvider,
    QaReport, TerrainAiOp,
};
use luro_audio::{AmbientMusicMood, AudioBus, AudioEngine, ProceduralSfxPreset};
use luro_core::{
    AiBudgetMode, CinematicKeyframe, CinematicTrack, ColliderShape, EntityBlueprint, Hierarchy,
    LightComponent, LightKind, LuroWorld, MaterialDocument, MeshComponent, Name,
    ParticleEmitterComponent, ParticlePreset, PrefabDocument, PrefabOverride, RigidBodyKind,
    SceneDocument, SceneMode, ScriptAttachment, ScriptList, SpriteComponent, Tag,
    TerrainHeightData, Transform3D, UiAnchor, UiCanvas, UiWidget, UiWidgetKind, WeatherKind,
};
use luro_editor::{
    EditorCommand, EditorPlayState, EditorSession, GizmoMode, UiPreviewDevice,
};
use luro_input::{HardwareGamepadPoller, InputMap, InputSource, InputState};
use luro_net::{
    coop_color_for_peer, LanBrowser, LanDiscoveredHost, NetEnemyState, NetPlayerState,
    NetProjectileState, NetSession, NetworkRole,
};
use luro_physics::PhysicsWorld;
use luro_render::{
    validate_wgsl_with_naga, AnimCrossFadeState, CameraViewPreset, EditableTerrain, FrameStats,
    GizmoAxis, GizmoVisualMode, GraphicsQuality, HdriPreset, PostProcessSettings, RenderDebugMode,
    RenderOverlayOptions, ShaderGraph, ShaderNodeKind, SkinnedAsset, TerrainBrush, ViewportCamera,
    WgpuSceneRenderer,
};
use luro_runtime::{cook_and_export, CookReport, ExportTarget, LuroRuntime, SaveGameSlot, SteamPlatform};
use luro_scripting::{BehaviorGraph, BehaviorNodeKind, SandboxPolicy, ScriptHost};
use luro_stdlib::procedural::{self, GameTemplateKind};
use luro_stdlib::{apply_day_night_lighting, CapabilityMode, GamePlayStatus, StdlibRuntimeState};
use luro_vault::{AssetKind, AssetManifest, AssetOrigin, VaultIndex, VaultQuery};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

mod live_link;
mod rules_studio;

const REBIND_KEYS: &[(egui::Key, &str)] = &[
    (egui::Key::W, "W"),
    (egui::Key::A, "A"),
    (egui::Key::S, "S"),
    (egui::Key::D, "D"),
    (egui::Key::E, "E"),
    (egui::Key::F, "F"),
    (egui::Key::Q, "Q"),
    (egui::Key::R, "R"),
    (egui::Key::G, "G"),
    (egui::Key::H, "H"),
    (egui::Key::I, "I"),
    (egui::Key::J, "J"),
    (egui::Key::K, "K"),
    (egui::Key::L, "L"),
    (egui::Key::Z, "Z"),
    (egui::Key::X, "X"),
    (egui::Key::C, "C"),
    (egui::Key::V, "V"),
    (egui::Key::Space, "Space"),
    (egui::Key::ArrowUp, "ArrowUp"),
    (egui::Key::ArrowDown, "ArrowDown"),
    (egui::Key::ArrowLeft, "ArrowLeft"),
    (egui::Key::ArrowRight, "ArrowRight"),
    (egui::Key::Tab, "Tab"),
    (egui::Key::Enter, "Enter"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum EditorTab {
    Viewport,
    Hierarchy,
    AiCopilot,
    Inspector,
    Assets,
    UiDesigner,
    RulesStudio,
    ShaderGraph,
    BehaviorGraph,
    Animator,
    MultimodalAi,
    LuauEditor,
    ProfilerQa,
    Vault,
    Export,
    Console,
    AiSettings,
}

impl EditorTab {
    fn title(&self) -> &'static str {
        match self {
            EditorTab::Viewport => "Viewport",
            EditorTab::Hierarchy => "Jerarquía",
            EditorTab::AiCopilot => "Copiloto IA",
            EditorTab::Inspector => "Inspector",
            EditorTab::Assets => "Assets",
            EditorTab::UiDesigner => "UI Canvas",
            EditorTab::RulesStudio => "Rules & Cards Studio",
            EditorTab::ShaderGraph => "Shader Graph",
            EditorTab::BehaviorGraph => "Blueprints",
            EditorTab::Animator => "Animador",
            EditorTab::MultimodalAi => "Gen IA (PBR/3D)",
            EditorTab::LuauEditor => "Luau",
            EditorTab::ProfilerQa => "Profiler & QA",
            EditorTab::Vault => "Luro Vault",
            EditorTab::Export => "Exportar",
            EditorTab::Console => "Consola",
            EditorTab::AiSettings => "IA Config",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderChoice {
    NoneOffline,
    OllamaLocal,
    ByokOpenAi,
}

struct ChatEntry {
    is_user: bool,
    text: String,
    badge: Option<String>,
}

enum LiveAiAction {
    SculptTerrain(TerrainAiOp),
    SpawnEntity(EntityBlueprint),
    SetAmbient([f32; 4]),
    BeginWorld(SceneDocument),
    ApplyFinalScene(SceneDocument),
}

struct LiveAiStep {
    label: String,
    action: LiveAiAction,
}

#[derive(Debug, Clone)]
enum DragAssetPayload {
    Builtin {
        name: String,
        mesh_uri: String,
        color: [f32; 4],
        y_offset: f32,
        dynamic: bool,
        tag: Option<String>,
    },
    PrefabFile {
        name: String,
        path: PathBuf,
    },
    GltfFile {
        name: String,
        path: String,
    },
}

struct FreeDragState {
    entity_uuid: uuid::Uuid,
    before_scene: SceneDocument,
    start_transform: Transform3D,
    grab_offset_xz: Vec3,
    height_above_terrain: f32,
    footprint_radius: f32,
    is_clear: bool,
    /// Additional multi-selected peers moved together as a cohesive group: `(uuid, offset_xz_from_primary, height_above_terrain)`.
    peers: Vec<(uuid::Uuid, Vec3, f32)>,
}

struct LiveAiSession {
    prompt: String,
    before_scene: SceneDocument,
    before_terrain: EditableTerrain,
    before_camera: ViewportCamera,
    steps: Vec<LiveAiStep>,
    completed_labels: Vec<String>,
    next_index: usize,
    timer: f32,
    step_interval: f32,
    finished: bool,
    tokens_used: u32,
    tokens_saved: u32,
    used_llm_tool_calling: bool,
    tool_calls_executed: usize,
    final_message: String,
}

struct ViewportTarget {
    width: u32,
    height: u32,
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    egui_id: egui::TextureId,
}

fn default_dock_state() -> DockState<EditorTab> {
    let mut state = DockState::new(vec![EditorTab::Viewport]);
    let surface = state.main_surface_mut();

    let [_center, _bottom] = surface.split_below(
        NodeIndex::root(),
        0.76,
        vec![
            EditorTab::Assets,
            EditorTab::UiDesigner,
            EditorTab::RulesStudio,
            EditorTab::ShaderGraph,
            EditorTab::BehaviorGraph,
            EditorTab::Animator,
            EditorTab::MultimodalAi,
            EditorTab::LuauEditor,
            EditorTab::ProfilerQa,
            EditorTab::Vault,
            EditorTab::Export,
            EditorTab::Console,
            EditorTab::AiSettings,
        ],
    );
    let [_left, center_right] = surface.split_left(_center, 0.14, vec![EditorTab::Hierarchy]);
    // Generous ~37% total window width (~560px at 1520px) for AI Copilot & Inspector right out of the box
    let [_vp, _right] = surface.split_right(
        center_right,
        0.57,
        vec![EditorTab::AiCopilot, EditorTab::Inspector],
    );
    state
}

fn ai_studio_dock_state() -> DockState<EditorTab> {
    let mut state = DockState::new(vec![EditorTab::Viewport]);
    let surface = state.main_surface_mut();
    // Wide 46% (~700px) dedicated AI Copilot & Inspector workspace on the right
    let [left_col, _ai_side] = surface.split_right(
        NodeIndex::root(),
        0.54,
        vec![
            EditorTab::AiCopilot,
            EditorTab::Inspector,
            EditorTab::Hierarchy,
            EditorTab::AiSettings,
        ],
    );
    let [_vp, _bottom] = surface.split_below(
        left_col,
        0.76,
        vec![
            EditorTab::Assets,
            EditorTab::BehaviorGraph,
            EditorTab::ShaderGraph,
            EditorTab::Animator,
            EditorTab::UiDesigner,
            EditorTab::RulesStudio,
            EditorTab::LuauEditor,
            EditorTab::MultimodalAi,
            EditorTab::Vault,
            EditorTab::Console,
            EditorTab::ProfilerQa,
            EditorTab::Export,
        ],
    );
    state
}

fn ai_studio_2d_dock_state() -> DockState<EditorTab> {
    let mut state = DockState::new(vec![EditorTab::Viewport]);
    let surface = state.main_surface_mut();
    let [left_col, _side] = surface.split_right(
        NodeIndex::root(),
        0.60,
        vec![
            EditorTab::Hierarchy,
            EditorTab::Inspector,
            EditorTab::AiCopilot,
            EditorTab::AiSettings,
        ],
    );
    let [_vp, _bottom] = surface.split_below(
        left_col,
        0.74,
        vec![
            EditorTab::Assets,
            EditorTab::UiDesigner,
            EditorTab::RulesStudio,
            EditorTab::BehaviorGraph,
            EditorTab::LuauEditor,
            EditorTab::Vault,
            EditorTab::ProfilerQa,
            EditorTab::Export,
            EditorTab::Console,
        ],
    );
    state
}

fn shader_studio_dock_state() -> DockState<EditorTab> {
    let mut state = DockState::new(vec![EditorTab::Viewport]);
    let surface = state.main_surface_mut();
    let [_top, _bottom] = surface.split_below(
        NodeIndex::root(),
        0.54,
        vec![EditorTab::ShaderGraph, EditorTab::BehaviorGraph, EditorTab::MultimodalAi, EditorTab::Animator],
    );
    let [_vp, _right] = surface.split_right(_top, 0.62, vec![EditorTab::Inspector, EditorTab::AiCopilot]);
    state
}

struct LuroEditorApp {
    dock_state: DockState<EditorTab>,
    world: LuroWorld,
    session: EditorSession,
    camera: ViewportCamera,
    renderer: WgpuSceneRenderer,
    viewport_target: Option<ViewportTarget>,
    camera_preview_target: Option<ViewportTarget>,
    terrain: EditableTerrain,
    terrain_dirty: bool,
    physics: PhysicsWorld,
    stdlib: StdlibRuntimeState,
    scripts: ScriptHost,
    input: InputState,
    gamepad: HardwareGamepadPoller,
    debug_var_key: String,
    debug_var_val: String,
    audio: AudioEngine,
    vault: VaultIndex,

    // Skeletal Animation Engine & State Machine (GPU Hardware Skinning)
    skinned_rig: SkinnedAsset,
    skinned_rig_dirty: bool,
    motion_preview_playing: bool,
    motion_preview_rate: f32,
    anim_clip_idx: usize,
    anim_time: f32,
    anim_crossfade: AnimCrossFadeState,
    anim_blend_duration: f32,
    anim_foot_ik_enabled: bool,
    anim_playing: bool,
    anim_speed: f32,
    anim_attack_timer: f32,
    anim_glb_path: String,
    anim_status: String,
    cinematic_playing: bool,
    cinematic_time: f32,
    cinematic_subtitle: Option<String>,

    // Visual Shader Graph
    shader_graph: ShaderGraph,
    shader_prompt: String,
    shader_wgsl_preview: String,
    shader_validation_status: String,

    // Visual Behavior Graph ("Blueprints" -> --!strict Luau)
    behavior_graph: BehaviorGraph,
    behavior_luau_preview: String,
    behavior_status: String,
    behavior_selected_node: Option<u32>,
    behavior_link_source: Option<u32>,
    behavior_file_path: String,
    rebinding_action: Option<String>,
    camera_bookmarks: [Option<(Vec3, Vec3)>; 4],
    camera_glide_target: Option<(Vec3, Vec3)>,
    turntable_mode: bool,
    autosave_timer: f32,

    // Multimodal PBR & 3D Generator
    mm_config: MultimodalConfig,
    mm_pbr_prompt: String,
    mm_model_prompt: String,
    mm_status: String,
    pending_pbr_uploads: Vec<(String, PathBuf, PathBuf)>,

    // Graphics & Viewport options
    show_grid: bool,
    show_colliders: bool,
    enable_shadows: bool,
    enable_bloom: bool,
    enable_particles: bool,
    msaa_4x: bool,
    graphics_quality: GraphicsQuality,
    hdri_preset: HdriPreset,
    pending_hdri_preset: Option<HdriPreset>,
    pending_hdri_file: Option<PathBuf>,
    pending_custom_shaders: Vec<(String, String)>,
    debug_mode: RenderDebugMode,
    mobile_touch_preview: bool,
    fly_speed: f32,

    // Interactive Gizmo, Sims-Style Free Drag, Marquee Box & Terrain Sculptor state
    active_gizmo_axis: GizmoAxis,
    gizmo_drag_start_transform: Option<Transform3D>,
    free_drag: Option<FreeDragState>,
    marquee_start: Option<egui::Pos2>,
    marquee_current: Option<egui::Pos2>,
    sims_grid_snap: bool,
    sims_snap_step: f32,
    time_of_day: f32,
    sculpt_mode: bool,
    sculpt_brush: TerrainBrush,
    sculpt_radius: f32,
    sculpt_strength: f32,

    // Foliage / Prop Painting Brush Tool (Unreal Landscape Foliage style)
    foliage_mode: bool,
    foliage_preset: usize,
    foliage_radius: f32,
    foliage_spacing: f32,
    foliage_stroke_before: Option<SceneDocument>,
    foliage_paint_seed: u64,
    hover_terrain_hit: Option<Vec3>,
    // 2D Tilemap Paint Tool (active in SceneMode::D2)
    tilemap_mode: bool,
    tilemap_brush: usize,
    tilemap_stroke_before: Option<SceneDocument>,
    console_filter: usize,
    net_session: Option<NetSession>,
    coop_join_addr: String,
    coop_avatars: HashMap<u32, uuid::Uuid>,
    coop_projectiles: Vec<uuid::Uuid>,
    lan_browser: Option<LanBrowser>,
    lan_hosts: Vec<LanDiscoveredHost>,
    live_link: live_link::EditorLiveLink,
    rules_studio: rules_studio::RulesStudioState,
    ccg_play_runtime: Option<luro_editor::ccg_runtime::LuroCcgApp>,
    pending_ccg_play_dir: Option<PathBuf>,
    show_project_hub: bool,
    recent_projects: Vec<(String, String)>,
    hub_new_project_name: String,
    hub_new_project_template: usize,
    hub_brief: String,
    hub_seed: u32,
    hub_character: String,

    // Collapsible Hierarchy Tree & Reparenting state
    collapsed_entities: HashSet<uuid::Uuid>,
    collapsed_categories: HashSet<&'static str>,
    hierarchy_group_by_category: bool,
    dragging_hierarchy_entity: Option<uuid::Uuid>,

    // Editor UI state
    scene_path: String,
    import_glb_path: String,
    hierarchy_filter: String,
    last_frame: Instant,
    last_dt: f32,
    fps_smooth: f32,
    frame_ms_smooth: f32,
    frame_history_ms: VecDeque<f32>,
    last_stats: FrameStats,
    console_logs: Vec<String>,
    toast_msg: Option<(String, Instant)>,

    // Embedded Luau Code Editor
    luau_script_name: String,
    luau_code: String,
    luau_status: String,

    // AI QA & Export state
    last_qa: Option<QaReport>,
    last_cook_report: Option<CookReport>,
    export_status: String,

    // AI Copilot Chat + Real-Time Live Preview Session
    chat_history: Vec<ChatEntry>,
    chat_input: String,
    ai_quick_category: usize,
    live_ai: Option<LiveAiSession>,
    ai_budget: AiBudgetMode,
    provider_choice: ProviderChoice,
    ollama_url: String,
    ollama_model: String,
    byok_url: String,
    byok_model: String,
    byok_key: String,
    vault_search: String,

    // Quick Command Palette (`Ctrl+K`) & Camera View Preset
    command_palette_open: bool,
    command_palette_query: String,
    active_camera_preset: CameraViewPreset,

    // WYSIWYG UI Canvas Designer + Content Browser Drag & Drop / Prefabs
    ui_preview_device: UiPreviewDevice,
    selected_ui_widget: Option<uuid::Uuid>,
    dragging_asset: Option<DragAssetPayload>,
    project_sprites: Vec<(String, String)>,
    sprite_thumbnails: HashMap<String, egui::TextureHandle>,
    saved_prefabs: Vec<(String, PathBuf)>,
    saved_materials: Vec<(String, PathBuf, [f32; 4])>,
    saved_glb_models: Vec<(String, String)>,
    prefab_name_input: String,
    asset_filter: String,
    library_open: bool,
    library_category: String,
    personal_models: Vec<String>,
    movie_tab: bool,
    video: panels::VideoSettings,
    voice_job: Option<std::thread::JoinHandle<Result<CinematicTrack,String>>>,
    movie_job: Option<std::thread::JoinHandle<Result<String,String>>>,
    asset_thumbnails: HashMap<String, (wgpu::Texture, egui::TextureId)>,
    pre_play_camera: Option<ViewportCamera>,
    needs_initial_2d_fit: bool,
}


mod panels;
mod theme;
use theme::*;

impl LuroEditorApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_luro_fonts(&cc.egui_ctx);
        apply_luro_theme(&cc.egui_ctx);

        let render_state = cc
            .wgpu_render_state
            .as_ref()
            .expect("eframe must run with wgpu backend");

        let renderer = WgpuSceneRenderer::new(
            &render_state.device,
            &render_state.queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );

        let starter_scene = procedural::generate_3d_adventure_scene("LuroValley3D", 42);
        let mut active_world = LuroWorld::from_scene(&starter_scene);
        let mut active_camera = ViewportCamera::default();

        let vault = VaultIndex::load_or_init(".luro/vault")
            .unwrap_or_else(|_| VaultIndex::with_stdlib());

        let mut logs = vec![
            format!(
                "[Luro Pro] v{} — Free Docking + PCF Shadows + HDR Bloom + Skeletal Rig + Shader Graph (naga) + Multimodal PBR",
                env!("CARGO_PKG_VERSION")
            ),
            "[Tip] Arrastra cualquier pestaña para reorganizar tu workspace estilo Unreal Engine 5!".into(),
        ];

        let mut scene_path = "scenes/main.lscene".to_string();
        if let Some(arg_raw) = std::env::args().nth(1) {
            let p = PathBuf::from(&arg_raw);
            let resolved = if p.is_dir() {
                p.join("scenes/main.lscene")
            } else if p.file_name().and_then(|n| n.to_str()) == Some("luro.toml") {
                p.parent().unwrap_or(std::path::Path::new(".")).join("scenes/main.lscene")
            } else {
                p
            };
            let resolved_str = resolved.to_string_lossy().replace('\\', "/");
            if let Ok(doc) = SceneDocument::load_from_file(&resolved) {
                active_camera = match doc.mode {
                    SceneMode::D2 => ViewportCamera::default_2d(),
                    SceneMode::D3 => ViewportCamera::default(),
                };
                active_world = LuroWorld::from_scene(&doc);
                scene_path = resolved_str.clone();
                logs.push(format!("[Scene] Loaded '{resolved_str}'"));
            }
        }

        let terrain = EditableTerrain::from_data(active_world.terrain_data.as_ref(), 64);
        let mode = active_world.mode;
        let shader_graph = ShaderGraph::preset_lava();
        let shader_wgsl_preview = shader_graph.compile_to_wgsl();
        let shader_validation_status = validate_wgsl_with_naga(&shader_wgsl_preview)
            .unwrap_or_else(|e| format!("Error: {e}"));

        let welcome_chat = if mode == SceneMode::D2 {
            vec![ChatEntry {
                is_user: false,
                text: "¡Hola! Estás en **Luro Pro — Modo Proyecto 2D Limpio**.\nTus sprites PNG locales aparecen en la pestaña **Assets**, y la cámara 2D encuadra automáticamente tu escena tanto en Edición como en Play Mode.\n- Pulsa **Play** arriba para probar al instante.\n- Usa **Jerarquía** e **Inspector** para ajustar capas (`sorting_layer`), posiciones y parámetros.\n- Conecta un agente IA externo vía **MCP: ON** (`127.0.0.1:7799`).".into(),
                badge: Some("Proyecto 2D | 0 Tokens Base".into()),
            }]
        } else {
            vec![ChatEntry {
                is_user: false,
                text: "Crea una escena en Proyectos o prueba una variante con Nuevo 3D.\n\nPara modificar el mundo actual, prueba «agrega un bosque de 8 árboles» o «pon noche y agrega una luz dorada».\n\nPulsa Play para probar y Stop para volver a editar. Usa Ctrl+Z para deshacer cambios.".into(),
                badge: Some("Copiloto 3D".into()),
            }]
        };

        let default_luau = "--!strict\n-- Script Luau sandboxed en vivo\nfunction on_update(dt: number)\n    move(math.cos(pos_x + dt) * 0.5 * dt, 0.0, 0.0)\nend\n".to_string();
        let behavior_graph = BehaviorGraph::preset_orbital_patrol();
        let behavior_luau_preview = behavior_graph.compile_to_luau();
        let behavior_status = "OK · Blueprint compilado a Luau --!strict (0 tokens)".to_string();

        let studio=mode==SceneMode::D3 && std::env::args().skip(2).any(|s|s=="--studio");
        let initial_dock = if studio {
            if let Some(s)=active_world.cinematic_track.as_ref().and_then(|t|t.sample(0.)){
                active_camera.position=Vec3::from_array(s.camera_pos);
                active_camera.target=Vec3::from_array(s.camera_target);
                active_camera.fov_degrees=s.fov_degrees;
                active_world.cinematic_cursor=Some(0.);
            }
            let mut dock=DockState::new(vec![EditorTab::Viewport]);
            let surface=dock.main_surface_mut();
            let [top,_]=surface.split_below(NodeIndex::root(),0.57,vec![EditorTab::Animator,EditorTab::Assets,EditorTab::Console]);
            let [_,center]=surface.split_left(top,0.16,vec![EditorTab::Hierarchy]);
            surface.split_right(center,0.74,vec![EditorTab::Inspector,EditorTab::AiCopilot,EditorTab::Export]);
            dock
        } else if mode == SceneMode::D2 {
            ai_studio_2d_dock_state()
        } else {
            ai_studio_dock_state()
        };
        let initial_sprites = scan_sprites_dir(&scene_path);
        let initial_prefabs = scan_prefabs_dir_for(&scene_path);
        let initial_materials = scan_materials_dir_for(&scene_path);
        let initial_glbs = scan_glb_models_dir_for(&scene_path);

        Self {
            dock_state: initial_dock,
            world: active_world,
            session: EditorSession::default(),
            camera: active_camera,
            renderer,
            viewport_target: None,
            camera_preview_target: None,
            terrain,
            terrain_dirty: mode == SceneMode::D3,
            physics: PhysicsWorld::new(mode),
            stdlib: StdlibRuntimeState::default(),
            scripts: ScriptHost::new(SandboxPolicy::default()),
            input: InputState::new(InputMap::default_action_map()),
            gamepad: HardwareGamepadPoller::new(),
            debug_var_key: String::new(),
            debug_var_val: String::new(),
            audio: AudioEngine::new_with_hardware(),
            vault,
            skinned_rig: SkinnedAsset::procedural_rigged_hero(),
            skinned_rig_dirty: true,
            motion_preview_playing: true,
            motion_preview_rate: 1.0,
            anim_clip_idx: 0,
            anim_time: 0.0,
            anim_crossfade: AnimCrossFadeState::default(),
            anim_blend_duration: 0.18,
            anim_foot_ik_enabled: true,
            anim_playing: true,
            anim_speed: 1.0,
            anim_attack_timer: 0.0,
            anim_glb_path: "assets/models/mixamo_character.glb".into(),
            anim_status: "Rig integrado activo: 6 huesos (SLERP Cross-Fade + Foot IK)".into(),
            cinematic_playing: false,
            cinematic_time: 0.0,
            cinematic_subtitle: None,
            shader_graph,
            shader_prompt: "lava volcanica brillante".into(),
            shader_wgsl_preview,
            shader_validation_status,
            behavior_graph,
            behavior_luau_preview,
            behavior_status,
            behavior_selected_node: Some(2),
            behavior_link_source: None,
            behavior_file_path: "assets/blueprints/patrol.lblueprint".into(),
            rebinding_action: None,
            camera_bookmarks: [None, None, None, None],
            camera_glide_target: None,
            turntable_mode: false,
            autosave_timer: 0.0,
            mm_config: MultimodalConfig::default(),
            mm_pbr_prompt: "piedra volcanica con grietas de lava".into(),
            mm_model_prompt: "torre oscura de cristal".into(),
            mm_status: String::new(),
            pending_pbr_uploads: Vec::new(),
            show_grid: false,
            show_colliders: false,
            enable_shadows: true,
            enable_bloom: true,
            enable_particles: true,
            msaa_4x: false,
            graphics_quality: GraphicsQuality::HighDesktop,
            hdri_preset: HdriPreset::ProceduralSky,
            pending_hdri_preset: None,
            pending_hdri_file: None,
            pending_custom_shaders: Vec::new(),
            debug_mode: RenderDebugMode::LitPbr,
            mobile_touch_preview: false,
            fly_speed: 14.0,
            active_gizmo_axis: GizmoAxis::None,
            gizmo_drag_start_transform: None,
            free_drag: None,
            marquee_start: None,
            marquee_current: None,
            sims_grid_snap: false,
            sims_snap_step: 0.5,
            time_of_day: 13.5,
            sculpt_mode: false,
            sculpt_brush: TerrainBrush::Raise,
            sculpt_radius: 5.5,
            sculpt_strength: 0.14,
            foliage_mode: false,
            foliage_preset: 0,
            foliage_radius: 4.5,
            foliage_spacing: 2.2,
            foliage_stroke_before: None,
            foliage_paint_seed: 1337,
            hover_terrain_hit: None,
            tilemap_mode: false,
            tilemap_brush: 0,
            tilemap_stroke_before: None,
            console_filter: 0,
            net_session: None,
            coop_join_addr: "127.0.0.1:7777".into(),
            coop_avatars: HashMap::new(),
            coop_projectiles: Vec::new(),
            lan_browser: LanBrowser::new().ok(),
            lan_hosts: Vec::new(),
            live_link: live_link::EditorLiveLink::start(),
            rules_studio: {
                let mut rs = rules_studio::RulesStudioState::default();
                if let Some(dir) = ccg_project_dir_for_scene(&scene_path) {
                    rs.load_catalog_path(&format!("{dir}/rules/catalog.json"));
                }
                rs
            },
            ccg_play_runtime: None,
            pending_ccg_play_dir: None,
            show_project_hub: false,
            recent_projects: load_recent_projects(),
            hub_new_project_name: "MyLuroGame".into(),
            hub_new_project_template: 6,
            hub_brief: "Aventura en un bosque con cristales".into(),
            hub_seed: 42,
            hub_character: "Kaze".into(),
            collapsed_entities: HashSet::new(),
            collapsed_categories: HashSet::new(),
            hierarchy_group_by_category: true,
            dragging_hierarchy_entity: None,
            scene_path,
            import_glb_path: "assets/models/custom.glb".into(),
            hierarchy_filter: String::new(),
            last_frame: Instant::now(),
            last_dt: 1.0 / 60.0,
            fps_smooth: 60.0,
            frame_ms_smooth: 16.0,
            frame_history_ms: VecDeque::from(vec![16.0; 90]),
            last_stats: FrameStats::default(),
            console_logs: logs,
            toast_msg: None,
            luau_script_name: "scripts/custom_orbiter.luau".into(),
            luau_code: default_luau,
            luau_status: String::new(),
            last_qa: None,
            last_cook_report: None,
            export_status: String::new(),
            chat_history: welcome_chat,
            chat_input: String::new(),
            ai_quick_category: 0,
            live_ai: None,
            ai_budget: AiBudgetMode::ZeroCostLocal,
            provider_choice: ProviderChoice::NoneOffline,
            ollama_url: "http://localhost:11434/api/generate".into(),
            ollama_model: "qwen2.5-coder:7b".into(),
            byok_url: "https://api.openai.com/v1".into(),
            byok_model: "gpt-4o-mini".into(),
            byok_key: String::new(),
            vault_search: String::new(),
            command_palette_open: false,
            command_palette_query: String::new(),
            active_camera_preset: CameraViewPreset::Perspective,
            ui_preview_device: UiPreviewDevice::Pc16x9,
            selected_ui_widget: None,
            dragging_asset: None,
            project_sprites: initial_sprites,
            sprite_thumbnails: HashMap::new(),
            saved_prefabs: initial_prefabs,
            saved_materials: initial_materials,
            saved_glb_models: initial_glbs,
            prefab_name_input: String::new(),
            asset_filter: String::new(),
            library_open: false,
            library_category: "personajes".into(),
            personal_models: Vec::new(),
            movie_tab: studio,
            video: Default::default(),
            voice_job: None,
            movie_job: None,
            asset_thumbnails: HashMap::new(),
            pre_play_camera: None,
            needs_initial_2d_fit: mode == SceneMode::D2,
        }
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.console_logs.push(msg.into());
        if self.console_logs.len() > 200 {
            self.console_logs.remove(0);
        }
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast_msg = Some((msg.into(), Instant::now()));
    }

    fn refresh_project_assets(&mut self) {
        self.project_sprites = scan_sprites_dir(&self.scene_path);
        self.saved_prefabs = scan_prefabs_dir_for(&self.scene_path);
        self.saved_materials = scan_materials_dir_for(&self.scene_path);
        self.saved_glb_models = scan_glb_models_dir_for(&self.scene_path);
    }

    fn fit_fixed_2d_camera(&mut self) {
        let target_w = 8.0 * (16.0 / 9.0);
        self.camera.target = Vec3::ZERO;
        self.camera.position = Vec3::new(0.0, 0.0, 12.0);
        self.camera.ortho_size = (target_w / self.camera.aspect_ratio.max(0.25)).max(8.0);
    }

    fn spawn_sprite_2d(&mut self, name: &str, texture_path: &str) {
        let before = self.world.to_scene_document();
        let mut bp = EntityBlueprint::new(format!("{name}_{}", self.world.entity_count() + 1));
        bp.transform = Transform3D::from_xyz(self.camera.target.x, self.camera.target.y, 0.5);
        bp.transform.scale = Vec3::new(1.5, 1.5, 1.0);
        bp.sprite = Some(SpriteComponent {
            texture_path: texture_path.to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
            sorting_layer: 5,
            ..SpriteComponent::default()
        });
        let id = bp.uuid;
        self.world.spawn_blueprint(&bp);
        self.world.propagate_transforms();
        let after = self.world.to_scene_document();
        self.session.select_single(Some(id));
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: format!("Spawn Sprite {name}"),
            before,
            after,
        });
        self.toast(format!("Sprite 2D añadido: {name}"));
    }

    fn load_scene_doc(&mut self, doc: SceneDocument, label: &str) {
        let prev_mode = self.world.mode;
        self.ccg_play_runtime = None;
        self.pending_ccg_play_dir = None;
        self.session = EditorSession::default();
        self.pre_play_camera = None;
        self.sculpt_mode = false;
        self.foliage_mode = false;
        self.tilemap_mode = false;
        self.video.preview = false;
        self.cinematic_time = 0.0;
        self.cinematic_playing = false;
        self.cinematic_subtitle = None;
        self.camera = match doc.mode {
            SceneMode::D2 => ViewportCamera::default_2d(),
            SceneMode::D3 => ViewportCamera::default(),
        };
        self.world = LuroWorld::from_scene(&doc);
        if doc.mode != prev_mode {
            self.dock_state = if doc.mode == SceneMode::D2 {
                ai_studio_2d_dock_state()
            } else {
                ai_studio_dock_state()
            };
        }
        self.needs_initial_2d_fit = doc.mode == SceneMode::D2;
        if doc.mode == SceneMode::D3 {
            self.terrain = EditableTerrain::from_data(doc.terrain_data.as_ref(), 48);
            self.terrain_dirty = true;
        }
        self.physics.reset(doc.mode);
        self.stdlib.reset();
        self.refresh_project_assets();
        self.log(format!("[Scene] Loaded {} ({:?}, {} entities)", label, doc.mode, self.world.entity_count()));
    }

    fn ensure_viewport_target(&mut self, render_state: &eframe::egui_wgpu::RenderState, width: u32, height: u32) {
        let w = width.clamp(64, 4096);
        let h = height.clamp(64, 4096);
        if self.viewport_target.as_ref().map(|t| t.width == w && t.height == h).unwrap_or(false) {
            return;
        }
        let texture = render_state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_editor_viewport_tex"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.renderer.format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut egui_renderer = render_state.renderer.write();
        let egui_id = if let Some(old) = &self.viewport_target {
            egui_renderer.update_egui_texture_from_wgpu_texture(&render_state.device, &view, wgpu::FilterMode::Linear, old.egui_id);
            old.egui_id
        } else {
            egui_renderer.register_native_texture(&render_state.device, &view, wgpu::FilterMode::Linear)
        };
        self.viewport_target = Some(ViewportTarget { width: w, height: h, _texture: texture, view, egui_id });
    }

    fn ensure_camera_preview_target(
        &mut self,
        render_state: &eframe::egui_wgpu::RenderState,
        width: u32,
        height: u32,
    ) {
        let w = width.clamp(128, 1280);
        let h = height.clamp(72, 720);
        if self
            .camera_preview_target
            .as_ref()
            .map(|t| t.width == w && t.height == h)
            .unwrap_or(false)
        {
            return;
        }
        let texture = render_state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("luro_editor_camera_preview_tex"),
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
        let egui_id = if let Some(old) = &self.camera_preview_target {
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
        self.camera_preview_target = Some(ViewportTarget {
            width: w,
            height: h,
            _texture: texture,
            view,
            egui_id,
        });
    }

    pub(crate) fn set_active_scene_camera(&mut self, active_uuid: uuid::Uuid) {
        for (_, (sid, cam)) in self
            .world
            .ecs
            .query_mut::<(&luro_core::StableId, &mut luro_core::CameraComponent)>()
        {
            cam.active = sid.0 == active_uuid;
        }
    }

    pub(crate) fn spawn_scene_camera(&mut self) {
        let before = self.world.to_scene_document();
        let cam_count = self
            .world
            .ecs
            .query::<&luro_core::CameraComponent>()
            .iter()
            .count();
        let name = if cam_count == 0 {
            "MainCamera".to_string()
        } else {
            format!("Camera_{}", cam_count + 1)
        };
        let mut bp = EntityBlueprint::new(name.clone());
        bp.tag = Some(if cam_count == 0 { "MainCamera" } else { "Camera" }.into());
        let dir = (self.camera.target - self.camera.position).normalize_or_zero();
        let rot = if self.world.mode == SceneMode::D3 && dir.length_squared() > 0.001 {
            let yaw = (-dir.x).atan2(-dir.z);
            let pitch = dir.y.clamp(-0.99, 0.99).asin();
            Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
        } else {
            Quat::IDENTITY
        };
        bp.transform = Transform3D {
            position: if self.world.mode == SceneMode::D3 {
                self.camera.position
            } else {
                Vec3::new(self.camera.target.x, self.camera.target.y, 10.0)
            },
            rotation: rot,
            scale: Vec3::ONE,
        };
        bp.camera = Some(luro_core::CameraComponent {
            active: cam_count == 0,
            projection: match self.world.mode {
                SceneMode::D3 => luro_core::CameraProjection::Perspective {
                    fov_degrees: self.camera.fov_degrees.clamp(25.0, 90.0),
                },
                SceneMode::D2 => luro_core::CameraProjection::Orthographic {
                    vertical_size: self.camera.ortho_size.clamp(4.0, 24.0),
                },
            },
            near: 0.1,
            far: 500.0,
        });
        let id = bp.uuid;
        self.world.spawn_blueprint(&bp);
        self.world.propagate_transforms();
        let after = self.world.to_scene_document();
        self.session.select_single(Some(id));
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: format!("Create {name}"),
            before,
            after,
        });
        self.toast(format!("Cámara '{name}' creada en la vista actual"));
    }

    fn sync_keyboard_input(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        // If user clicked "Reasignar" in Controles menu, capture next pressed key live!
        if let Some(action_name) = self.rebinding_action.clone() {
            let mut captured: Option<&'static str> = None;
            ctx.input(|i| {
                for (k, lbl) in REBIND_KEYS {
                    if i.key_pressed(*k) {
                        captured = Some(*lbl);
                        break;
                    }
                }
            });
            if let Some(new_key) = captured {
                self.input.map.rebind_primary_key(&action_name, new_key);
                self.rebinding_action = None;
                self.toast(format!("Acción '{action_name}' reasignada a [{new_key}]"));
            }
            return;
        }

        self.input.begin_frame();
        self.gamepad.poll_into(&mut self.input);
        ctx.input(|i| {
            // Poll all standard & rebindable keys dynamically
            for (k, lbl) in REBIND_KEYS {
                self.input.set_source(InputSource::Key((*lbl).into()), i.key_down(*k));
            }
            self.input.set_source(InputSource::Key("Shift".into()), i.modifiers.shift);
            self.input.set_source(InputSource::Key("1".into()), i.key_down(egui::Key::Num1));
            self.input.set_source(InputSource::Key("2".into()), i.key_down(egui::Key::Num2));
            self.input.set_source(InputSource::Key("3".into()), i.key_down(egui::Key::Num3));
            self.input.set_source(InputSource::MouseButton("Right".into()), i.pointer.secondary_down());
            if self.input.is_action_just_pressed("attack") && self.skinned_rig.clips.len() >= 3 && self.anim_attack_timer <= 0.0 {
                self.anim_attack_timer = self.skinned_rig.clips[2].duration;
                self.anim_clip_idx = 2;
                self.anim_time = 0.0;
            }
        });

        // F5 QuickSave / F9 QuickLoad during Play Mode (uses SteamPlatform local cloud slot)
        let f5_pressed = ctx.input(|i| i.key_pressed(egui::Key::F5));
        let f9_pressed = ctx.input(|i| i.key_pressed(egui::Key::F9));
        if f5_pressed {
            let steam = SteamPlatform::init(".");
            let p_pos = self
                .world
                .ecs
                .query::<(&Tag, &Transform3D)>()
                .iter()
                .find(|(_, (t, _))| t.0 == "Player")
                .map(|(_, (_, tr))| tr.position)
                .unwrap_or(Vec3::new(0.0, 0.85, 0.0));
            let slot = SaveGameSlot {
                scene_name: self.world.scene_name.clone(),
                score: self.stdlib.score,
                collected_count: self.stdlib.collected_count,
                enemies_defeated: self.stdlib.enemies_defeated,
                player_hp: self.stdlib.player_hp,
                player_position: p_pos.to_array(),
            };
            if let Ok(bytes) = serde_json::to_vec_pretty(&slot) {
                if steam.cloud_write("editor_quicksave.json", &bytes).is_ok() {
                    self.stdlib.spawn_popup(p_pos, "QUICKSAVE [F5]", [56, 189, 248]);
                    self.toast("Partida guardada [F5] en Steam Cloud local");
                }
            }
        } else if f9_pressed {
            let steam = SteamPlatform::init(".");
            if let Ok(bytes) = steam.cloud_read("editor_quicksave.json") {
                if let Ok(slot) = serde_json::from_slice::<SaveGameSlot>(&bytes) {
                    self.stdlib.score = slot.score;
                    self.stdlib.collected_count = slot.collected_count;
                    self.stdlib.enemies_defeated = slot.enemies_defeated;
                    self.stdlib.player_hp = slot.player_hp;
                    let loaded_pos = Vec3::from_array(slot.player_position);
                    for (_e, (tag, t)) in self.world.ecs.query_mut::<(&Tag, &mut Transform3D)>() {
                        if tag.0 == "Player" {
                            t.position = loaded_pos;
                            break;
                        }
                    }
                    self.stdlib.spawn_popup(loaded_pos, "QUICKLOAD [F9]", [52, 211, 153]);
                    self.toast("Partida cargada [F9] desde Steam Cloud local");
                }
            }
        }
    }

    fn step_play_mode(&mut self, dt: f32) {
        if self.ccg_play_runtime.is_some() || self.pending_ccg_play_dir.is_some() {
            return;
        }
        let terrain_ref = &self.terrain;
        self.stdlib.tick_with_physics(
            &mut self.world,
            &mut self.physics,
            &self.input,
            dt,
            |x, z| terrain_ref.sample_height(x, z),
        );

        // Live Animation State Machine: Idle (0) <-> Run (1) <-> HeroSlash (2)
        if self.anim_attack_timer > 0.0 {
            self.anim_attack_timer = (self.anim_attack_timer - dt).max(0.0);
            if self.skinned_rig.clips.len() >= 3 {
                self.anim_clip_idx = 2;
                self.anim_crossfade.transition_to(2, self.anim_blend_duration * 0.6);
                self.anim_speed = 1.0;
            }
        } else {
            let moving = self.input.is_action_pressed("move_up")
                || self.input.is_action_pressed("move_down")
                || self.input.is_action_pressed("move_left")
                || self.input.is_action_pressed("move_right");
            if self.skinned_rig.clips.len() >= 2 {
                let target_clip = if moving { 1 } else { 0 };
                self.anim_clip_idx = target_clip;
                self.anim_crossfade.transition_to(target_clip, self.anim_blend_duration);
                self.anim_speed = if self.input.is_action_pressed("sprint") { 1.65 } else { 1.0 };
            }
        }

        let player_pos = self
            .world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (tag, _))| tag.0 == "Player")
            .map(|(_, (_, t))| t.position)
            .unwrap_or(self.camera.target);
        let (cam_right, _, _) = self.camera.camera_basis();
        for ev in &self.stdlib.events_emitted {
            let preset = match ev.as_str() {
                "sfx:jump" => Some((ProceduralSfxPreset::Jump, 0.50)),
                "sfx:coin" => Some((ProceduralSfxPreset::CoinPickup, 0.60)),
                "sfx:slash" => {
                    if self.skinned_rig.clips.len() >= 3 {
                        self.anim_attack_timer = self.skinned_rig.clips[2].duration;
                        self.anim_clip_idx = 2;
                        self.anim_time = 0.0;
                    }
                    Some((ProceduralSfxPreset::SwordSlash, 0.58))
                }
                "sfx:laser" => Some((ProceduralSfxPreset::LaserHit, 0.52)),
                "sfx:enemy_hit" | "sfx:enemy_defeated" => Some((ProceduralSfxPreset::EnemyHit, 0.62)),
                "sfx:player_hurt" => Some((ProceduralSfxPreset::PlayerHurt, 0.65)),
                "sfx:victory" => Some((ProceduralSfxPreset::VictoryFanfare, 0.72)),
                "sfx:nova" => Some((ProceduralSfxPreset::Nova, 0.70)),
                "sfx:lightning" => Some((ProceduralSfxPreset::Lightning, 0.61)),
                "sfx:dash" => Some((ProceduralSfxPreset::Dash, 0.58)),
                "sfx:parry" => Some((ProceduralSfxPreset::ShieldParry, 0.70)),
                "sfx:crate_break" => Some((ProceduralSfxPreset::CrateBreak, 0.62)),
                _ => None,
            };
            if let Some((p, vol)) = preset {
                self.audio.play_procedural_3d(
                    p,
                    self.camera.position,
                    cam_right,
                    player_pos,
                    28.0,
                    vol,
                );
            }
        }
        self.physics.step(&mut self.world, dt);
        let report = self.scripts.tick_custom_scripts(&mut self.world, &self.input, dt);
        for ev in &report.sfx_events {
            let p = match ev.as_str() {
                "sfx:jump" => ProceduralSfxPreset::Jump,
                "sfx:coin" => ProceduralSfxPreset::CoinPickup,
                "sfx:slash" => ProceduralSfxPreset::SwordSlash,
                "sfx:laser" => ProceduralSfxPreset::LaserHit,
                "sfx:hit" | "sfx:enemy_hit" => ProceduralSfxPreset::EnemyHit,
                "sfx:hurt" | "sfx:player_hurt" => ProceduralSfxPreset::PlayerHurt,
                "sfx:victory" => ProceduralSfxPreset::VictoryFanfare,
                "sfx:parry" => ProceduralSfxPreset::ShieldParry,
                "sfx:crate_break" => ProceduralSfxPreset::CrateBreak,
                _ => ProceduralSfxPreset::UiClick,
            };
            self.audio.play_procedural_3d(p, self.camera.position, cam_right, player_pos, 28.0, 0.52);
        }
        for msg in report.logs {
            self.log(format!("[Luau] {msg}"));
        }
        for err in report.errors {
            self.log(format!("[Luau Error] {err}"));
        }
        self.world.propagate_transforms();

        // Multi-level Portal transitions in Play Mode (preserving HP, Score & Inventory!)
        if let Some(target_uri) = self.stdlib.pending_scene_transition.take() {
            match procedural::resolve_scene_target(&target_uri) {
                Ok(next_doc) => {
                    let next_name = next_doc.name.clone();
                    self.world = LuroWorld::from_scene(&next_doc);
                    self.physics.reset(next_doc.mode);
                    if next_doc.mode == SceneMode::D3 {
                        self.terrain = EditableTerrain::from_data(next_doc.terrain_data.as_ref(), 64);
                        self.terrain_dirty = true;
                        self.physics.sync_terrain_heightfield(
                            self.terrain.grid_size,
                            self.terrain.world_size,
                            &self.terrain.heights,
                        );
                    }
                    self.stdlib.reset_for_scene_transition();
                    self.scripts.reset_runtime_state();
                    let mood = if next_name.to_lowercase().contains("neon")
                        || next_name.to_lowercase().contains("arena")
                    {
                        AmbientMusicMood::NeonArena
                    } else if next_doc.mode == SceneMode::D2 {
                        AmbientMusicMood::Dungeon
                    } else {
                        AmbientMusicMood::Adventure
                    };
                    self.audio.start_ambient_music(mood);
                    if self.world.cinematic_track.as_ref().is_some_and(|c| c.autoplay_on_enter && !c.keyframes.is_empty()) {
                        self.cinematic_playing = true;
                        self.cinematic_time = 0.0;
                        self.cinematic_subtitle = None;
                    }
                    self.toast(format!("Portal activado -> {next_name}"));
                }
                Err(err) => {
                    self.log(format!("[Portal Error] {err}"));
                }
            }
        }

        let shake_amp = self.stdlib.camera_shake * self.stdlib.camera_shake * 0.42;
        let shake_vec = if shake_amp > 0.002 {
            let t = self.stdlib.elapsed * 42.0;
            Vec3::new((t * 1.3).sin() * shake_amp, (t * 1.7).cos() * shake_amp * 0.7, 0.0)
        } else {
            Vec3::ZERO
        };

        let locked_pos = self.stdlib.locked_target_world_pos(&self.world).map(|(p, _)| p);
        if !self.cinematic_playing {
            for (_e, (tag, t)) in self.world.ecs.query::<(&Tag, &Transform3D)>().iter() {
                if tag.0 == "Player" {
                    match self.world.mode {
                        SceneMode::D3 => {
                            if let Some((eye, target)) = self.world.ecs.get::<&luro_core::ScriptList>(_e)
                                .ok().and_then(|s| luro_stdlib::first_person_view(t, &s)) {
                                self.camera.position = eye + shake_vec;
                                self.camera.target = target + shake_vec;
                                break;
                            }
                            let (desired_target, desired_pos) = if let Some(tp) = locked_pos {
                                let to_target = Vec3::new(tp.x - t.position.x, 0.0, tp.z - t.position.z).normalize_or_zero();
                                let back = if to_target.length_squared() > 0.01 { -to_target } else { Vec3::Z };
                                let mid = t.position.lerp(tp, 0.35) + Vec3::new(0.0, 1.15, 0.0) + shake_vec;
                                let cam_p = t.position + back * 8.6 + Vec3::new(0.0, 4.9, 0.0) + shake_vec;
                                (mid, cam_p)
                            } else {
                                let scripts = self.world.ecs.get::<&luro_core::ScriptList>(_e).ok();
                                let (eye, target) = luro_stdlib::third_person_view(t, scripts.as_deref());
                                (target + shake_vec, eye + shake_vec)
                            };
                            let smooth = 1.0 - (-dt * 8.5).exp();
                            self.camera.target = self.camera.target.lerp(desired_target, smooth);
                            self.camera.position = self.camera.position.lerp(desired_pos, smooth);
                        }
                        SceneMode::D2 => {
                            if luro_stdlib::is_fixed_camera_2d(&self.world) {
                                let target_w = 8.0 * (16.0 / 9.0);
                                self.camera.ortho_size =
                                    (target_w / self.camera.aspect_ratio.max(0.25)).max(8.0);
                                self.camera.target.x = shake_vec.x;
                                self.camera.target.y = shake_vec.y;
                            } else {
                                let smooth = 1.0 - (-dt * 9.0).exp();
                                self.camera.target.x += (t.position.x + shake_vec.x - self.camera.target.x) * smooth;
                                self.camera.target.y += (t.position.y + shake_vec.y - self.camera.target.y) * smooth;
                            }
                        }
                    }
                    break;
                }
            }
        }
        // Live Co-Op Multiplayer sync during Play Mode (Host or Client)
        if let Some(net) = self.net_session.as_mut() {
            let (player_pos, player_yaw) = self
                .world
                .ecs
                .query::<(&Tag, &Transform3D)>()
                .iter()
                .find(|(_, (tag, _))| tag.0 == "Player")
                .map(|(_, (_, t))| {
                    let (yaw, _, _) = t.rotation.to_euler(glam::EulerRot::YXZ);
                    (t.position, yaw)
                })
                .unwrap_or((Vec3::new(0.0, 0.85, 0.0), 0.0));

            let attacked = self
                .stdlib
                .events_emitted
                .iter()
                .any(|ev| ev == "sfx:slash" || ev == "sfx:laser");
            if attacked {
                net.send_coop_damage(player_pos.to_array(), self.stdlib.player_melee_damage);
            }

            let local_state = NetPlayerState {
                peer_id: net.local_peer_id(),
                name: if net.role() == NetworkRole::Host {
                    "EditorHost".into()
                } else {
                    format!("Ally#{}", net.local_peer_id())
                },
                position: player_pos.to_array(),
                yaw: player_yaw,
                hp: self.stdlib.player_hp,
                max_hp: self.stdlib.player_max_hp,
                score: self.stdlib.score,
                attacking: attacked,
                color: coop_color_for_peer(net.local_peer_id()),
            };
            let host_enemies: Vec<NetEnemyState> = if net.role() == NetworkRole::Host {
                self.world
                    .ecs
                    .query::<(&luro_core::StableId, &Tag, &Transform3D, Option<&Name>)>()
                    .iter()
                    .filter(|(_, (_, tag, _, _))| tag.0 == "Enemy")
                    .map(|(_, (sid, _, t, name_opt))| {
                        let (yaw, _, _) = t.rotation.to_euler(glam::EulerRot::YXZ);
                        NetEnemyState {
                            name: name_opt.map(|n| n.0.clone()).unwrap_or_else(|| "Enemy".into()),
                            position: t.position.to_array(),
                            yaw,
                            hp: *self.stdlib.enemy_hp.get(&sid.0).unwrap_or(&60.0),
                            alive: true,
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let host_projectiles: Vec<NetProjectileState> = if net.role() == NetworkRole::Host {
                self.stdlib
                    .projectiles
                    .iter()
                    .filter_map(|p| {
                        let ent = self.world.entity_by_uuid(p.entity_uuid)?;
                        let pos = self.world.ecs.get::<&Transform3D>(ent).ok()?.position;
                        Some(NetProjectileState {
                            position: pos.to_array(),
                            velocity: p.velocity.to_array(),
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            let boss_hp = self.stdlib.active_boss_hud.as_ref().map(|(_, hp, _, _)| *hp);
            let sync = net.poll_and_sync_full(
                dt,
                local_state,
                self.stdlib.score,
                self.stdlib.enemies_defeated,
                boss_hp,
                &host_enemies,
                &host_projectiles,
            );
            let role = net.role();
            let remotes = net.interpolated_remote_players();

            if role == NetworkRole::Host && !sync.incoming_damage.is_empty() {
                let mut defeated = Vec::new();
                for (hit_origin, dmg) in sync.incoming_damage {
                    let origin = Vec3::from_array(hit_origin);
                    for (_e, (stable, tag, t)) in
                        self.world.ecs.query::<(&luro_core::StableId, &Tag, &Transform3D)>().iter()
                    {
                        if tag.0 == "Enemy" && t.position.distance(origin) <= 4.2 {
                            let hp = self.stdlib.enemy_hp.entry(stable.0).or_insert(100.0);
                            *hp -= dmg;
                            if *hp <= 0.0 {
                                defeated.push(stable.0);
                            }
                        }
                    }
                }
                for id in defeated {
                    if self.world.despawn_by_uuid(id) {
                        self.stdlib.enemy_hp.remove(&id);
                        self.stdlib.enemies_defeated += 1;
                        self.stdlib.score += 50;
                    }
                }
            }
            if role == NetworkRole::Client {
                if let Some(sc) = sync.authoritative_score {
                    self.stdlib.score = sc;
                }
                if let Some(ko) = sync.authoritative_enemies_defeated {
                    self.stdlib.enemies_defeated = ko;
                }
                if let Some(auth_enemies) = sync.authoritative_enemies {
                    let mut alive_names = HashSet::new();
                    for ae in &auth_enemies {
                        if ae.alive {
                            alive_names.insert(ae.name.clone());
                        }
                    }
                    let mut to_despawn = Vec::new();
                    for (_e, (sid, tag, name)) in
                        self.world.ecs.query::<(&luro_core::StableId, &Tag, &Name)>().iter()
                    {
                        if tag.0 == "Enemy" && !alive_names.contains(&name.0) {
                            to_despawn.push(sid.0);
                        }
                    }
                    for id in to_despawn {
                        let _ = self.world.despawn_by_uuid(id);
                        self.stdlib.enemy_hp.remove(&id);
                    }
                    for ae in &auth_enemies {
                        for (_e, (sid, tag, name, t)) in self
                            .world
                            .ecs
                            .query_mut::<(&luro_core::StableId, &Tag, &Name, &mut Transform3D)>()
                        {
                            if tag.0 == "Enemy" && name.0 == ae.name {
                                let target_p = Vec3::from_array(ae.position);
                                t.position = t.position.lerp(target_p, 0.35);
                                t.rotation = Quat::from_rotation_y(ae.yaw);
                                self.stdlib.enemy_hp.insert(sid.0, ae.hp);
                                break;
                            }
                        }
                    }
                }
                if let Some(auth_projs) = sync.authoritative_projectiles {
                    for old in self.coop_projectiles.drain(..) {
                        let _ = self.world.despawn_by_uuid(old);
                    }
                    for (pi, p) in auth_projs.iter().enumerate() {
                        let mut bolt = EntityBlueprint::new(format!("CoOpBolt_{pi}"));
                        bolt.transform = Transform3D::from_xyz(p.position[0], p.position[1], p.position[2]);
                        bolt.transform.scale = Vec3::splat(0.24);
                        bolt.mesh = Some(MeshComponent {
                            mesh_uri: "builtin://sphere".into(),
                            material_uri: None,
                            base_color: [0.20, 0.96, 1.0, 1.0],
                            metallic: 0.9,
                            roughness: 0.1,
                            cast_shadows: false,
                        });
                        let bid = bolt.uuid;
                        self.world.spawn_blueprint(&bolt);
                        self.coop_projectiles.push(bid);
                    }
                }
            }

            let active_ids: std::collections::HashSet<u32> = remotes.iter().map(|p| p.peer_id).collect();
            let stale: Vec<u32> = self
                .coop_avatars
                .keys()
                .copied()
                .filter(|id| !active_ids.contains(id))
                .collect();
            for id in stale {
                if let Some(uuid) = self.coop_avatars.remove(&id) {
                    let _ = self.world.despawn_by_uuid(uuid);
                }
            }
            for remote in remotes {
                if let Some(&uuid) = self.coop_avatars.get(&remote.peer_id) {
                    if let Some(ent) = self.world.entity_by_uuid(uuid) {
                        if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(ent) {
                            t.position = Vec3::from_array(remote.position);
                            t.rotation = glam::Quat::from_rotation_y(remote.yaw);
                        }
                        continue;
                    }
                }
                let mut bp = EntityBlueprint::new(format!("CoOp_{}", remote.name));
                bp.tag = Some("CoopAlly".into());
                bp.transform = Transform3D {
                    position: Vec3::from_array(remote.position),
                    rotation: glam::Quat::from_rotation_y(remote.yaw),
                    scale: Vec3::ONE,
                };
                bp.mesh = Some(MeshComponent::primitive(
                    "builtin://hero",
                    [remote.color[0], remote.color[1], remote.color[2], 1.0],
                ));
                let aid = bp.uuid;
                self.world.spawn_blueprint(&bp);
                self.coop_avatars.insert(remote.peer_id, aid);
            }
            self.world.propagate_transforms();
            for msg in sync.notifications {
                self.toast(msg);
            }
        }
    }

    fn active_provider(&self) -> Option<Box<dyn AiProvider>> {
        match self.provider_choice {
            ProviderChoice::NoneOffline => None,
            ProviderChoice::OllamaLocal => Some(Box::new(OllamaProvider {
                endpoint: self.ollama_url.clone(),
                model: self.ollama_model.clone(),
            })),
            ProviderChoice::ByokOpenAi => {
                if self.byok_key.trim().is_empty() {
                    None
                } else {
                    Some(Box::new(OpenAiCompatibleProvider {
                        base_url: self.byok_url.clone(),
                        api_key: self.byok_key.clone(),
                        model: self.byok_model.clone(),
                    }))
                }
            }
        }
    }

    fn send_ai_chat(&mut self, prompt: String) {
        self.preview_prompt(prompt, false);
    }

    fn preview_prompt(&mut self, prompt: String, local_only: bool) {
        let prompt = prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        // If a previous live AI preview was waiting for accept, commit it cleanly first
        if self.live_ai.is_some() {
            self.accept_live_ai();
        }

        self.chat_history.push(ChatEntry { is_user: true, text: prompt.clone(), badge: None });

        self.sync_terrain_document();
        let before_scene = self.world.to_scene_document();
        let before_terrain = self.terrain.clone();

        // Stage execution on a cloned world so we can stream every change live into the Viewport!
        let mut staged_world = LuroWorld::from_scene(&before_scene);
        let provider = if local_only { None } else { self.active_provider() };
        let agent = AiSceneAgent::new(self.ai_budget);
        let reply = agent.execute_prompt_with_terrain(
            &prompt,
            &mut staged_world,
            self.session.selected_entity,
            &mut self.vault,
            provider.as_deref(),
            |x, z| before_terrain.sample_height(x, z),
        );

        let mut steps: Vec<LiveAiStep> = Vec::new();

        // 1. Progressive terrain sculpting steps (each mountain rises visibly in 3 smooth passes!)
        for (idx, op) in reply.terrain_ops.iter().enumerate() {
            match *op {
                TerrainAiOp::RaiseHill { x, z, radius, strength } => {
                    for sub in 1..=3 {
                        steps.push(LiveAiStep {
                            label: format!("Esculpiendo montaña {} (etapa {sub}/3)...", idx + 1),
                            action: LiveAiAction::SculptTerrain(TerrainAiOp::RaiseHill {
                                x,
                                z,
                                radius,
                                strength: strength / 3.0,
                            }),
                        });
                    }
                }
                TerrainAiOp::CarveValley { x, z, radius, strength } => {
                    steps.push(LiveAiStep {
                        label: format!("Tallando valle {}...", idx + 1),
                        action: LiveAiAction::SculptTerrain(TerrainAiOp::CarveValley { x, z, radius, strength }),
                    });
                }
                TerrainAiOp::FlattenAll => {
                    steps.push(LiveAiStep {
                        label: "▬ Aplanando terreno...".into(),
                        action: LiveAiAction::SculptTerrain(TerrainAiOp::FlattenAll),
                    });
                }
            }
        }

        if let Some(new_scene) = reply.replaced_scene {
            // Stream a brand-new generated world progressively: ground/lights first, then props one-by-one!
            let mut rt = LuroRuntime::from_scene(&new_scene, 60);
            if let Err(error) = rt.run_headless_smoke_test(60) {
                self.toast(format!("No se pudo simular la escena generada: {error}"));
                return;
            }

            let mut empty_base = new_scene;
            let entities = std::mem::take(&mut empty_base.entities);
            steps.push(LiveAiStep {
                label: format!("Preparando mundo '{}' ({:?})...", empty_base.name, empty_base.mode),
                action: LiveAiAction::BeginWorld(empty_base),
            });
            for bp in entities {
                steps.push(LiveAiStep {
                    label: format!("Colocando {}...", bp.name),
                    action: LiveAiAction::SpawnEntity(bp),
                });
            }
        } else {
            // Diff staged_world vs before_scene to stream each newly created entity live!
            let existing_ids: std::collections::HashSet<uuid::Uuid> =
                before_scene.entities.iter().map(|e| e.uuid).collect();
            let after_doc = staged_world.to_scene_document();

            for bp in &after_doc.entities {
                if !existing_ids.contains(&bp.uuid) {
                    steps.push(LiveAiStep {
                        label: format!("Construyendo {}...", bp.name),
                        action: LiveAiAction::SpawnEntity(bp.clone()),
                    });
                }
            }

            if after_doc.ambient_color != before_scene.ambient_color {
                steps.push(LiveAiStep {
                    label: "Ajustando atmósfera e iluminación...".into(),
                    action: LiveAiAction::SetAmbient(after_doc.ambient_color),
                });
            }

            // Final sync ensures deletes/parameter/color updates are 100% exact
            if !reply.actions_taken.is_empty() {
                steps.push(LiveAiStep {
                    label: "Aplicando ajustes finales de escena...".into(),
                    action: LiveAiAction::ApplyFinalScene(after_doc),
                });
            }
        }

        if steps.is_empty() {
            self.chat_history.push(ChatEntry {
                is_user: false,
                text: reply.message,
                badge: Some("0 tokens".into()),
            });
            return;
        }

        let total = steps.len();
        self.live_ai = Some(LiveAiSession {
            prompt: prompt.clone(),
            before_scene,
            before_terrain,
            before_camera: self.camera.clone(),
            steps,
            completed_labels: Vec::new(),
            next_index: 0,
            timer: 0.0,
            step_interval: (4.0 / total as f32).min(if total > 14 { 0.09 } else { 0.16 }),
            finished: false,
            tokens_used: reply.tokens_used,
            tokens_saved: reply.tokens_saved,
            used_llm_tool_calling: reply.used_llm_tool_calling,
            tool_calls_executed: reply.tool_calls_executed,
            final_message: reply.message,
        });
        let src_tag = if reply.used_llm_tool_calling {
            format!("LLM Tool-Calling ({} herramientas)", reply.tool_calls_executed)
        } else {
            "Local 0-tokens".into()
        };
        self.toast(format!("{src_tag} · Previsualizando {total} paso(s) en vivo..."));
    }

    fn execute_one_live_ai_step(&mut self) {
        let Some(session) = &mut self.live_ai else { return };
        if session.next_index >= session.steps.len() {
            session.finished = true;
            return;
        }

        let step = &session.steps[session.next_index];
        let label = step.label.clone();
        match &step.action {
            LiveAiAction::SculptTerrain(op) => {
                match *op {
                    TerrainAiOp::RaiseHill { x, z, radius, strength } => {
                        self.terrain.sculpt(x, z, radius, strength, TerrainBrush::Raise);
                    }
                    TerrainAiOp::CarveValley { x, z, radius, strength } => {
                        self.terrain.sculpt(x, z, radius, strength, TerrainBrush::Lower);
                    }
                    TerrainAiOp::FlattenAll => {
                        for h in &mut self.terrain.heights {
                            *h = 0.0;
                        }
                    }
                }
                self.terrain_dirty = true;
                self.audio.play_procedural(ProceduralSfxPreset::Footstep, 0.28);
            }
            LiveAiAction::SpawnEntity(bp) => {
                let id = bp.uuid;
                self.world.spawn_blueprint(bp);
                self.world.propagate_transforms();
                self.session.selected_entity = Some(id);
                self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.22);
            }
            LiveAiAction::SetAmbient(amb) => {
                self.world.ambient_color = *amb;
                self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.25);
            }
            LiveAiAction::BeginWorld(doc) | LiveAiAction::ApplyFinalScene(doc) => {
                let replacement = matches!(&step.action, LiveAiAction::BeginWorld(_));
                if replacement && doc.mode == SceneMode::D3 {
                    self.terrain = EditableTerrain::from_data(doc.terrain_data.as_ref(), 48);
                    self.terrain_dirty = true;
                    self.camera = ViewportCamera::default();
                }
                self.world = LuroWorld::from_scene(doc);
                self.physics.reset(doc.mode);
                if doc.mode == SceneMode::D2 {
                    self.camera = ViewportCamera::default_2d();
                }
            }
        }

        session.completed_labels.push(label);
        session.next_index += 1;
        if session.next_index >= session.steps.len() {
            session.finished = true;
            let badge = if session.used_llm_tool_calling {
                format!(
                    "LLM Tool-Calling ({} tools | {} tokens | ~{} ahorrados)",
                    session.tool_calls_executed, session.tokens_used, session.tokens_saved
                )
            } else if session.tokens_used == 0 {
                format!("0 tokens | ~{} ahorrados | Aceptar o Revertir", session.tokens_saved)
            } else {
                format!("{} tokens | Aceptar o Revertir", session.tokens_used)
            };
            let msg = session.final_message.clone();
            self.log(format!("[AI Copilot Live] {msg}"));
            self.chat_history.push(ChatEntry { is_user: false, text: msg, badge: Some(badge) });
            self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.35);
        }
    }

    fn tick_live_ai(&mut self, dt: f32) {
        let should_step = match &mut self.live_ai {
            Some(s) if !s.finished => {
                s.timer += dt;
                if s.timer >= s.step_interval {
                    s.timer = 0.0;
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if should_step {
            self.execute_one_live_ai_step();
        }
    }

    fn finish_live_ai_immediately(&mut self) {
        while self.live_ai.as_ref().map(|s| !s.finished).unwrap_or(false) {
            self.execute_one_live_ai_step();
        }
    }

    fn accept_live_ai(&mut self) {
        // A click during streaming must also include the remaining gameplay objects.
        self.finish_live_ai_immediately();
        if let Some(session) = self.live_ai.take() {
            self.sync_terrain_document();
            let after_scene = self.world.to_scene_document();
            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                label: session.prompt,
                before: session.before_scene,
                after: after_scene,
            });
            self.toast("Cambios de la IA confirmados (Ctrl+Z disponible)");
        }
    }

    fn revert_live_ai(&mut self) {
        if let Some(session) = self.live_ai.take() {
            self.world = LuroWorld::from_scene(&session.before_scene);
            self.terrain = session.before_terrain;
            self.camera = session.before_camera;
            self.terrain_dirty = true;
            self.physics.reset(self.world.mode);
            self.toast("↩ Cambios de la IA revertidos por completo");
            self.chat_history.push(ChatEntry {
                is_user: false,
                text: "Cambios revertidos: tu escena volvió exactamente al estado anterior.".into(),
                badge: Some("↩ Revertido".into()),
            });
        }
    }

    fn duplicate_selected(&mut self) {
        let selected_ids = self.session.all_selected();
        if selected_ids.is_empty() {
            return;
        }
        let before = self.world.to_scene_document();
        let mut new_ids = Vec::new();
        for sel in selected_ids {
            if let Some(mut bp) = self.world.extract_blueprint(sel) {
                bp.uuid = uuid::Uuid::new_v4();
                bp.name = format!("{}_Copy", bp.name);
                bp.transform.position += Vec3::new(1.5, 0.0, 0.0);
                let nid = bp.uuid;
                self.world.spawn_blueprint(&bp);
                new_ids.push(nid);
            }
        }
        if !new_ids.is_empty() {
            self.world.propagate_transforms();
            let after = self.world.to_scene_document();
            let count = new_ids.len();
            self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                label: format!("Duplicate {count} entity(s)"),
                before,
                after,
            });
            self.session.set_multi_selection(new_ids);
            self.toast(format!("Duplicada(s) {count} entidad(es) (Ctrl+D)"));
        }
    }

    fn delete_selected_entities(&mut self) {
        let selected_ids = self.session.all_selected();
        if selected_ids.is_empty() {
            return;
        }
        let before = self.world.to_scene_document();
        let count = selected_ids.len();
        for id in selected_ids {
            self.world.despawn_by_uuid(id);
        }
        let after = self.world.to_scene_document();
        self.session.undo_stack.push(EditorCommand::SceneSnapshot {
            label: format!("Delete {count} entity(s)"),
            before,
            after,
        });
        self.session.select_single(None);
        self.toast(format!("Eliminada(s) {count} entidad(es) (Ctrl+Z disponible)"));
    }

    fn apply_time_of_day(&mut self, hour: f32) {
        self.time_of_day = hour.clamp(5.0, 23.0);
        // Sun arc across sky from 6:00 (east) -> 12:00 (zenith) -> 18:30 (west) -> night
        let day_t = ((self.time_of_day - 6.0) / 12.5).clamp(-0.2, 1.3);
        let elev_angle = (day_t * std::f32::consts::PI).sin();
        let azimuth = (day_t - 0.5) * 2.6;
        let sun_pos = Vec3::new(
            azimuth.sin() * 24.0,
            (elev_angle * 26.0).max(3.5),
            azimuth.cos() * 14.0,
        );

        let (amb, sun_col, intensity) = if self.time_of_day < 7.5 || self.time_of_day > 19.5 {
            ([0.09, 0.09, 0.24, 1.0], [0.55, 0.66, 1.0], 1.35)
        } else if self.time_of_day < 9.2 || self.time_of_day > 17.2 {
            ([0.30, 0.18, 0.12, 1.0], [1.0, 0.68, 0.38], 2.35)
        } else {
            ([0.22, 0.25, 0.28, 1.0], [1.0, 0.96, 0.88], 2.25)
        };

        self.world.ambient_color = amb;
        for (_e, (light, transform)) in self.world.ecs.query_mut::<(&mut LightComponent, &mut Transform3D)>() {
            if light.kind == LightKind::Directional {
                transform.position = sun_pos;
                light.color = sun_col;
                light.intensity = intensity;
            }
        }
        self.world.propagate_transforms();
    }

    fn spawn_asset(&mut self, name: &str, mesh_uri: &str, color: [f32; 4], y_offset: f32, dynamic: bool, tag: Option<&str>) {
        let pos = Vec3::new(self.camera.target.x, 0.0, self.camera.target.z);
        self.spawn_asset_at(name, mesh_uri, color, y_offset, dynamic, tag, pos);
    }

    fn spawn_asset_at(
        &mut self,
        name: &str,
        mesh_uri: &str,
        color: [f32; 4],
        y_offset: f32,
        dynamic: bool,
        tag: Option<&str>,
        world_pos: Vec3,
    ) {
        let before = self.world.to_scene_document();
        let mut bp = EntityBlueprint::new(format!("{}_{}", name, self.world.entity_count() + 1));
        bp.tag = tag.map(ToString::to_string);
        let ground_y = if self.world.mode == SceneMode::D3 {
            self.terrain.sample_height(world_pos.x, world_pos.z)
        } else {
            0.0
        };
        bp.transform = Transform3D::from_xyz(world_pos.x, ground_y + y_offset, world_pos.z);

        if mesh_uri == "sprite2d" {
            bp.transform = Transform3D::from_xyz(self.camera.target.x, self.camera.target.y, 0.2);
            bp.sprite = Some(SpriteComponent {
                texture_path: "assets/sprites/player.png".into(),
                color,
                sorting_layer: 1,
                ..SpriteComponent::default()
            });
        } else if mesh_uri == "point_light" {
            bp.light = Some(LightComponent { kind: LightKind::Point, color: [color[0], color[1], color[2]], intensity: 3.0, shadows: false });
            bp.mesh = Some(MeshComponent {
                mesh_uri: "builtin://sphere".into(),
                material_uri: None,
                base_color: color,
                metallic: 0.9,
                roughness: 0.15,
                cast_shadows: false,
            });
            bp.transform.scale = Vec3::splat(0.32);
        } else {
            let mut mesh = MeshComponent::primitive(mesh_uri, color);
            if mesh_uri.ends_with(".glb") {
                let root = project_root_for_scene(&self.scene_path);
                if let Ok(local) = std::path::Path::new(mesh_uri).strip_prefix(&root) {
                    if local.starts_with("assets/models") {
                        mesh.mesh_uri = local.to_string_lossy().replace('\\', "/");
                        self.world.asset_root = Some(root);
                    }
                }
            }
            if mesh_uri == "builtin://crystal" {
                mesh.metallic = 0.85;
                mesh.roughness = 0.16;
            } else if mesh_uri == "builtin://water" {
                bp.transform.scale = Vec3::new(8.0, 1.0, 8.0);
                mesh.cast_shadows = false;
            }
            bp.mesh = Some(mesh);
            if dynamic {
                bp.rigid_body = Some(RigidBodyKind::Dynamic);
                bp.collider = Some(ColliderShape::Box { half_extents: [0.5, 0.5, 0.5] });
            }
            if tag == Some("Collectible") {
                bp.scripts.push(ScriptAttachment {
                    script_uri: "luro.gameplay.collectible".into(),
                    params: BTreeMap::from([("points".into(), "25".into())]),
                });
            } else if tag == Some("Enemy") {
                bp.scripts.push(ScriptAttachment {
                    script_uri: "luro.ai.patrol_enemy".into(),
                    params: BTreeMap::from([
                        ("patrol_speed".into(), "2.4".into()),
                        ("patrol_radius".into(), "3.5".into()),
                        ("aggro_range".into(), "7.0".into()),
                    ]),
                });
            }
        }
        let uuid = bp.uuid;
        self.world.spawn_blueprint(&bp);
        self.world.propagate_transforms();
        let after = self.world.to_scene_document();
        self.session.undo_stack.push(EditorCommand::SceneSnapshot { label: format!("Spawn {name}"), before, after });
        self.session.selected_entity = Some(uuid);
        self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.25);
        self.toast(format!("Añadido: {name}"));
    }

    fn save_selected_as_prefab(&mut self) {
        let Some(sel) = self.session.selected_entity else {
            self.toast("Selecciona una entidad primero para guardarla como .lprefab");
            return;
        };
        let default_name = self
            .world
            .entity_by_uuid(sel)
            .and_then(|e| self.world.ecs.get::<&Name>(e).ok().map(|n| n.0.clone()))
            .unwrap_or_else(|| "CustomPrefab".into());
        let raw_name = if self.prefab_name_input.trim().is_empty() {
            default_name
        } else {
            self.prefab_name_input.trim().to_string()
        };
        let safe_name: String = raw_name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let safe_name = if safe_name.is_empty() { "CustomPrefab".into() } else { safe_name };

        let Some(prefab) = self.world.extract_prefab(sel, &safe_name) else {
            self.toast("No se pudo extraer la entidad seleccionada");
            return;
        };
        let path = project_root_for_scene(&self.scene_path)
            .join(format!("assets/prefabs/{safe_name}.lprefab"));
        match prefab.save_to_file(&path) {
            Ok(()) => {
                self.prefab_name_input.clear();
                self.saved_prefabs = scan_prefabs_dir_for(&self.scene_path);
                self.log(format!("[Prefab] Guardado '{}' ({} hijos) en {}", safe_name, prefab.children.len(), path.display()));
                self.toast(format!("Prefab guardado: {safe_name}.lprefab"));
            }
            Err(e) => {
                self.log(format!("[Prefab Error] {e}"));
                self.toast(format!("Error guardando prefab: {e}"));
            }
        }
    }

    fn save_selected_material_lmat(&mut self) {
        let Some(sel) = self.session.selected_entity else {
            self.toast("Selecciona una entidad con Mesh para guardar su material .lmat");
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(sel) else {
            return;
        };
        let Some(mesh) = self.world.ecs.get::<&MeshComponent>(entity).ok().map(|m| (*m).clone()) else {
            self.toast("La entidad seleccionada no tiene MeshComponent");
            return;
        };
        let base_name = self
            .world
            .ecs
            .get::<&Name>(entity)
            .ok()
            .map(|n| n.0.clone())
            .unwrap_or_else(|| "Material".into());
        let safe_name: String = base_name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
            .collect();
        let safe_name = if safe_name.is_empty() { "Material".into() } else { format!("{safe_name}_Mat") };

        let mat = MaterialDocument::from_mesh_component(&safe_name, &mesh);
        let path = project_root_for_scene(&self.scene_path)
            .join(format!("assets/materials/{safe_name}.lmat"));
        match mat.save_to_file(&path) {
            Ok(()) => {
                self.saved_materials = scan_materials_dir_for(&self.scene_path);
                self.log(format!("[Material] Guardado '{safe_name}' en {}", path.display()));
                self.toast(format!("Material PBR guardado: {safe_name}.lmat"));
            }
            Err(e) => {
                self.log(format!("[Material Error] {e}"));
                self.toast(format!("Error guardando material: {e}"));
            }
        }
    }

    fn apply_material_lmat_to_selected(&mut self, path: &PathBuf) {
        let Some(sel) = self.session.selected_entity else {
            self.toast("Selecciona una entidad 3D antes de aplicar un material .lmat");
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(sel) else {
            return;
        };
        match MaterialDocument::load_from_file(path) {
            Ok(mat) => {
                let before = self.world.to_scene_document();
                let mut applied = false;
                if let Ok(mut mesh) = self.world.ecs.get::<&mut MeshComponent>(entity) {
                    let tex_uri = mat.albedo_texture.clone().or_else(|| mesh.material_uri.clone());
                    mat.apply_to_mesh(&mut mesh, tex_uri);
                    applied = true;
                }
                if applied {
                    let after = self.world.to_scene_document();
                    self.session.undo_stack.push(EditorCommand::SceneSnapshot {
                        label: format!("Aplicar Material {}", mat.name),
                        before,
                        after,
                    });
                    self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.25);
                    self.log(format!("[Material] Aplicado '{}' desde {}", mat.name, path.display()));
                    self.toast(format!("Material aplicado: {}", mat.name));
                } else {
                    self.toast("La entidad seleccionada no tiene MeshComponent");
                }
            }
            Err(e) => {
                self.log(format!("[Material Error] {e}"));
                self.toast(format!("Error cargando material .lmat: {e}"));
            }
        }
    }

    fn instantiate_prefab_from_path(&mut self, path: &PathBuf, world_pos: Vec3) {
        match PrefabDocument::load_from_file(path) {
            Ok(prefab) => {
                let ground_y = if self.world.mode == SceneMode::D3 {
                    self.terrain.sample_height(world_pos.x, world_pos.z)
                } else {
                    0.0
                };
                let y = if prefab.root.transform.position.y > 0.05 && prefab.root.transform.position.y < 3.0 {
                    ground_y + prefab.root.transform.position.y
                } else {
                    ground_y
                };
                let overrides = PrefabOverride {
                    position: Some(Vec3::new(world_pos.x, y, world_pos.z)),
                    ..Default::default()
                };
                let src = path.to_string_lossy().replace('\\', "/");
                let spawned = self.session.instantiate_prefab_with_undo(
                    &mut self.world,
                    &prefab,
                    Some(&src),
                    &overrides,
                );
                self.audio.play_procedural(ProceduralSfxPreset::UiClick, 0.28);
                self.log(format!("[Prefab] Instanciado '{}' ({} entidad/es)", prefab.name, spawned.len()));
                self.toast(format!("Prefab instanciado: {}", prefab.name));
            }
            Err(e) => {
                self.log(format!("[Prefab Error] {e}"));
                self.toast(format!("Error cargando prefab: {e}"));
            }
        }
    }

    fn drop_asset_at(&mut self, payload: DragAssetPayload, world_pos: Vec3) {
        match payload {
            DragAssetPayload::Builtin { name, mesh_uri, color, y_offset, dynamic, tag } => {
                self.spawn_asset_at(&name, &mesh_uri, color, y_offset, dynamic, tag.as_deref(), world_pos);
            }
            DragAssetPayload::PrefabFile { path, .. } => {
                self.instantiate_prefab_from_path(&path, world_pos);
            }
            DragAssetPayload::GltfFile { name, path } => {
                self.spawn_asset_at(&name, &path, [1.0, 1.0, 1.0, 1.0], 0.0, false, None, world_pos);
            }
        }
    }

    fn attach_script_to_selected(&mut self, asset_id: &str) {
        let Some(selected_uuid) = self.session.selected_entity else {
            self.toast("Selecciona una entidad en Jerarquía primero");
            return;
        };
        let Some(entity) = self.world.entity_by_uuid(selected_uuid) else { return };
        let mut params = BTreeMap::new();
        if let Some(manifest) = self.vault.get(asset_id) {
            for (k, spec) in &manifest.parameters {
                params.insert(k.clone(), spec.default_value.clone());
            }
        }
        let mut attached = false;
        if let Ok(mut scripts) = self.world.ecs.get::<&mut ScriptList>(entity) {
            if !scripts.0.iter().any(|s| s.script_uri == asset_id) {
                scripts.0.push(ScriptAttachment { script_uri: asset_id.to_string(), params });
                attached = true;
            }
        }
        if attached {
            self.vault.record_reuse(750);
            self.toast(format!("Adjuntado: {asset_id} (0 tokens)"));
        }
    }

    fn promote_selected_to_vault(&mut self) {
        let Some(selected_uuid) = self.session.selected_entity else { return };
        let Some(entity) = self.world.entity_by_uuid(selected_uuid) else { return };
        let name = self.world.ecs.get::<&Name>(entity).map(|n| n.0.clone()).unwrap_or_else(|_| "CustomPrefab".into());
        let slug: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let id = format!("vault.user.{slug}");
        self.vault.register(AssetManifest {
            id: id.clone(),
            version: "1.0.0".into(),
            kind: AssetKind::Prefab,
            mode: match self.world.mode {
                SceneMode::D2 => CapabilityMode::D2,
                SceneMode::D3 => CapabilityMode::D3,
            },
            license: "MIT".into(),
            origin: AssetOrigin::Manual,
            verified: true,
            summary: format!("Prefab '{name}' promovido desde Luro Pro."),
            capabilities: vec![slug.clone(), "prefab".into()],
            tags: vec![slug, "prefab".into()],
            entry: format!("prefabs/{id}.lprefab"),
            parameters: BTreeMap::new(),
        });
        self.toast(format!("Guardado en Luro Vault: {id}"));
    }

    fn sync_terrain_document(&mut self) {
        if self.world.mode == SceneMode::D3 {
            self.world.terrain_data = Some(TerrainHeightData {
                grid_size: self.terrain.grid_size as u32,
                world_size: self.terrain.world_size,
                heights: self.terrain.heights.clone(),
                splat_weights: self.terrain.splat_weights.clone(),
            });
        }
    }

    fn save_current_scene(&mut self) {
        self.sync_terrain_document();
        let doc = self.world.to_scene_document();
        if let Some(parent) = PathBuf::from(&self.scene_path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if doc.save_to_file(&self.scene_path).is_ok() {
            self.toast(format!("Guardado (incluye relieve de terreno): {}", self.scene_path));
        }
    }

    fn focus_selected_entity(&mut self) {
        if let Some(sel) = self.session.selected_entity {
            let pos = self
                .world
                .entity_by_uuid(sel)
                .and_then(|e| self.world.ecs.get::<&Transform3D>(e).ok().map(|t| t.position));
            if let Some(pos) = pos {
                let r = self.estimate_entity_footprint(sel).max(1.2);
                self.camera.focus_on(pos, r);
                self.active_camera_preset = CameraViewPreset::Perspective;
                self.toast("Cámara enfocada en la selección");
            }
        }
    }

    fn focus_or_open_tab(&mut self, tab: EditorTab) {
        if let Some(loc) = self.dock_state.find_tab(&tab) {
            self.dock_state.set_active_tab(loc);
        } else {
            self.dock_state.push_to_focused_leaf(tab);
        }
    }

}

struct LuroTabViewer<'a> {
    app: &'a mut LuroEditorApp,
    render_state: Option<&'a eframe::egui_wgpu::RenderState>,
}

impl TabViewer for LuroTabViewer<'_> {
    type Tab = EditorTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            EditorTab::Viewport => self.app.ui_viewport(ui, self.render_state),
            EditorTab::Hierarchy => self.app.ui_hierarchy(ui),
            EditorTab::AiCopilot => self.app.ui_ai_copilot(ui),
            EditorTab::Inspector => self.app.ui_inspector(ui),
            EditorTab::Assets => self.app.ui_assets(ui, self.render_state),
            EditorTab::UiDesigner => self.app.ui_designer(ui),
            EditorTab::RulesStudio => self.app.rules_studio.ui(ui),
            EditorTab::ShaderGraph => self.app.ui_shader_graph(ui),
            EditorTab::BehaviorGraph => self.app.ui_behavior_graph(ui),
            EditorTab::Animator => self.app.ui_animator(ui),
            EditorTab::MultimodalAi => self.app.ui_multimodal_ai(ui),
            EditorTab::LuauEditor => self.app.ui_luau_editor(ui),
            EditorTab::ProfilerQa => self.app.ui_profiler_qa(ui),
            EditorTab::Vault => self.app.ui_vault(ui),
            EditorTab::Export => self.app.ui_export(ui),
            EditorTab::Console => self.app.ui_console(ui),
            EditorTab::AiSettings => self.app.ui_ai_settings(ui),
        }
    }

    fn closeable(&mut self, tab: &mut Self::Tab) -> bool {
        *tab != EditorTab::Viewport
    }
}

impl eframe::App for LuroEditorApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0001, 0.05);
        self.last_frame = now;
        self.last_dt = dt;
        let ms = dt * 1000.0;
        self.fps_smooth = self.fps_smooth * 0.90 + (1.0 / dt) * 0.10;
        self.frame_ms_smooth = self.frame_ms_smooth * 0.90 + ms * 0.10;
        self.frame_history_ms.push_back(ms);
        if self.frame_history_ms.len() > 110 {
            self.frame_history_ms.pop_front();
        }

        if self.session.play_state == EditorPlayState::Editing && self.motion_preview_playing {
            if let Some((_, time)) = self.world.player_motion.preview.as_mut() {
                *time += dt * self.motion_preview_rate;
            } else {
                self.world.player_motion.seconds += dt;
            }
        }
        if self.anim_playing {
            self.anim_crossfade.advance(&self.skinned_rig, dt, self.anim_speed);
            self.anim_time = self.anim_crossfade.current_time;
        }
        if self.voice_job.as_ref().is_some_and(|j|j.is_finished()) {
            let result=self.voice_job.take().unwrap().join();
            match result {
                Ok(Ok(done)) if self.world.cinematic_track.as_ref().is_some_and(|t|t.score==done.score && t.actors==done.actors && t.keyframes==done.keyframes) => {
                    self.world.cinematic_track.as_mut().unwrap().takes=done.takes;
                    self.toast("Voces sincronizadas · Ctrl+S para guardar");
                }
                Ok(Ok(_))=>self.toast("La secuencia cambió. Vuelve a generar las voces."),
                Ok(Err(e))=>self.toast(e),
                Err(_)=>self.toast("Error al generar las voces"),
            }
        }
        if self.movie_job.as_ref().is_some_and(|j|j.is_finished()) {
            let job = self.movie_job.take().unwrap();
            self.video.status = match job.join() {
                Ok(Ok(message)) => message,
                Ok(Err(message)) => format!("Video · {message}"),
                Err(_) => "Error al renderizar el video".into(),
            };
            self.toast(self.video.status.clone());
        }
        if self.cinematic_playing {
            if ctx.input(|i| i.key_pressed(egui::Key::Space)) {
                self.cinematic_playing = false;
                self.world.cinematic_cursor = None;
                self.cinematic_subtitle = None;
            } else if let Some(track) = &self.world.cinematic_track {
                self.cinematic_time = luro_render::soundstage::sync(&mut self.audio,track,self.cinematic_time,dt).min(track.duration());
                self.world.cinematic_cursor = Some(self.cinematic_time);
                if let Some(sample) = track.sample(self.cinematic_time) {
                    self.camera.position = Vec3::from_array(sample.camera_pos);
                    self.camera.target = Vec3::from_array(sample.camera_target);
                    self.camera.fov_degrees = sample.fov_degrees;
                    if let Some(w) = sample.weather {
                        self.world.environment.weather = w;
                    }
                    self.cinematic_subtitle = if sample.subtitle.is_empty() {
                        None
                    } else {
                        Some(sample.subtitle)
                    };
                    if sample.finished {
                        self.cinematic_playing = false;
                        if self.session.play_state != EditorPlayState::Editing { self.world.cinematic_cursor = None; }
                        self.cinematic_subtitle = None;
                    }
                } else {
                    self.cinematic_playing = false;
                }
            } else {
                self.cinematic_playing = false;
            }
        }

        if !self.cinematic_playing {self.audio.stop_movie();}
        // Global Command Palette toggle (`Ctrl+K`) & Save (`Ctrl+S`) even while editing
        let mut toggle_palette = false;
        let mut want_save_shortcut = false;
        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(egui::Key::K) {
                toggle_palette = true;
            }
            if i.modifiers.ctrl && i.key_pressed(egui::Key::S) {
                want_save_shortcut = true;
            }
        });
        if toggle_palette {
            self.command_palette_open = !self.command_palette_open;
            self.command_palette_query.clear();
        }
        if want_save_shortcut {
            self.save_current_scene();
        }

        // Poll external MCP Live-Link commands (`127.0.0.1:7799`) from Antigravity / Claude / ChatGPT
        self.live_link.update_status(live_link::EditorLiveStatus {
            scene_name: self.world.scene_name.clone(),
            scene_path: self.scene_path.clone(),
            entity_count: self.world.entity_count(),
            play_mode: self.session.play_state != EditorPlayState::Editing,
        });
        for cmd in self.live_link.drain_commands() {
            match cmd {
                live_link::LiveLinkCommand::ReloadScene { path, label } => {
                    if self.session.play_state == EditorPlayState::Editing {
                        if let Ok(doc) = SceneDocument::load_from_file(&path) {
                            let current = std::fs::canonicalize(&self.scene_path);
                            let incoming = std::fs::canonicalize(&path);
                            let same_scene = self.world.mode == doc.mode
                                && matches!((current, incoming), (Ok(a), Ok(b)) if a == b);
                            if same_scene {
                                self.sync_terrain_document();
                                let before = self.world.to_scene_document();
                                let camera = self.camera.clone();
                                let mut session = std::mem::take(&mut self.session);
                                // Keep the editor's project-relative asset keys stable.
                                let mut doc = doc;
                                doc.asset_root = before.asset_root.clone().or(doc.asset_root);
                                self.load_scene_doc(doc, &label);
                                self.camera = camera;
                                session.record_live_reload(before, &self.world, label.clone());
                                self.session = session;
                                self.toast(format!("MCP · {label}   Ctrl+Z para deshacer"));
                            } else {
                                self.scene_path = path.clone();
                                self.load_scene_doc(doc, &label);
                                self.toast(format!("MCP · Proyecto abierto · {label}"));
                            }
                        }
                    }
                }
            }
        }

        if !ctx.wants_keyboard_input() && !self.command_palette_open && self.session.play_state == EditorPlayState::Editing {
            let mut want_dup = false;
            let mut want_del = false;
            let mut want_focus = false;
            ctx.input(|i| {
                if i.modifiers.ctrl && (i.key_pressed(egui::Key::Z) || i.key_pressed(egui::Key::Y)) {
                    let old = self.world.terrain_data.clone();
                    if i.key_pressed(egui::Key::Z) {
                        self.session.undo_stack.undo(&mut self.world);
                    } else {
                        self.session.undo_stack.redo(&mut self.world);
                    }
                    if old != self.world.terrain_data {
                        self.terrain = EditableTerrain::from_data(self.world.terrain_data.as_ref(), 48);
                        self.terrain_dirty = true;
                    }
                }
                if i.modifiers.ctrl && i.key_pressed(egui::Key::D) {
                    want_dup = true;
                }
                if i.key_pressed(egui::Key::Delete) {
                    want_del = true;
                }
                if i.key_pressed(egui::Key::F) && !i.modifiers.ctrl {
                    want_focus = true;
                }
                if !i.pointer.secondary_down() && self.free_drag.is_none() {
                    if i.key_pressed(egui::Key::W) {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Translate;
                    }
                    if i.key_pressed(egui::Key::E) {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Rotate;
                    }
                    if i.key_pressed(egui::Key::R) {
                        self.sculpt_mode = false;
                        self.session.gizmo_mode = GizmoMode::Scale;
                    }
                    // Camera Bookmarks hotkeys: Ctrl+1..4 to save, 1..4 to smooth glide
                    for (idx, key) in [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4]
                        .iter()
                        .enumerate()
                    {
                        if i.key_pressed(*key) {
                            if i.modifiers.ctrl {
                                self.camera_bookmarks[idx] = Some((self.camera.position, self.camera.target));
                            } else if let Some(bm) = self.camera_bookmarks[idx] {
                                self.camera_glide_target = Some(bm);
                                self.turntable_mode = false;
                            }
                        }
                    }
                }
            });
            if want_dup {
                self.duplicate_selected();
            }
            if want_del {
                self.delete_selected_entities();
            }
            if want_focus {
                self.focus_selected_entity();
            }

            // Live Day-Night Cycle in Edit Mode + Turntable 360° + Camera Bookmark Smooth Glide
            if self.world.environment.cycle_speed > 0.001 {
                self.world.environment.time_of_day =
                    (self.world.environment.time_of_day + dt * self.world.environment.cycle_speed * 0.4) % 24.0;
                let tod = self.world.environment.time_of_day;
                apply_day_night_lighting(&mut self.world, tod);
            }
            if self.turntable_mode && self.world.mode == SceneMode::D3 {
                self.camera.orbit(dt * 0.48, 0.0);
            }
            if let Some((goal_pos, goal_target)) = self.camera_glide_target {
                let s = 1.0 - (-dt * 7.5).exp();
                self.camera.position = self.camera.position.lerp(goal_pos, s);
                self.camera.target = self.camera.target.lerp(goal_target, s);
                if (self.camera.position - goal_pos).length() < 0.05 {
                    self.camera.position = goal_pos;
                    self.camera.target = goal_target;
                    self.camera_glide_target = None;
                }
            }
            // Periodic silent background Autosave every 60s in Edit Mode
            self.autosave_timer += dt;
            if self.autosave_timer >= 60.0 {
                self.autosave_timer = 0.0;
                let _ = std::fs::create_dir_all(".luro");
                let _ = self.world.to_scene_document().save_to_file(".luro/autosave.lscene");
            }
        }

        // ESC toggles Pause Menu cleanly while in Play Mode!
        if self.session.play_state != EditorPlayState::Editing
            && !ctx.wants_keyboard_input()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.session.play_state = match self.session.play_state {
                EditorPlayState::Playing => EditorPlayState::Paused,
                EditorPlayState::Paused => EditorPlayState::Playing,
                EditorPlayState::Editing => EditorPlayState::Editing,
            };
        }

        self.tick_live_ai(dt);

        if self.session.play_state == EditorPlayState::Playing {
            self.sync_keyboard_input(ctx);
            self.step_play_mode(dt);
        }

        self.draw_top_bar(ctx);

        // Render full free-docking workspace with custom Unreal-5-class `DockStyle`!
        let mut dock_state = std::mem::replace(&mut self.dock_state, DockState::new(vec![]));
        let render_state = frame.wgpu_render_state();
        let mut viewer = LuroTabViewer { app: self, render_state };
        DockArea::new(&mut dock_state)
            .style(luro_dock_style(ctx))
            .show(ctx, &mut viewer);
        self.dock_state = dock_state;

        self.draw_command_palette(ctx);

        self.draw_project_hub_modal(ctx);

        // OS Native File Drag & Drop (.glb / .gltf / .lprefab / .lscene directly from Windows Explorer!)
        let (has_hovered_os_files, dropped_paths): (bool, Vec<PathBuf>) = ctx.input(|i| {
            let hovered = !i.raw.hovered_files.is_empty();
            let dropped = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect();
            (hovered, dropped)
        });
        if has_hovered_os_files {
            let screen = ctx.screen_rect();
            let fg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("luro_os_drop_overlay"),
            ));
            fg.rect_filled(screen, 0.0, egui::Color32::from_rgba_unmultiplied(10, 18, 30, 165));
            let box_rect = egui::Rect::from_center_size(screen.center(), egui::vec2(460.0, 92.0));
            fg.rect_filled(box_rect, 12.0, egui::Color32::from_rgb(16, 26, 42));
            fg.rect_stroke(box_rect, 12.0, egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)));
            fg.text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Suelta aquí para importar a Luro Engine\n(.glb / .gltf | .hdr Skybox | .lmat | .lprefab | .lscene)",
                egui::FontId::proportional(14.5),
                egui::Color32::WHITE,
            );
        }
        for path in dropped_paths {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("ImportedAsset").to_string();
            match ext.as_str() {
                "glb" | "gltf" => {
                    let uri = path.to_string_lossy().replace('\\', "/");
                    self.spawn_asset(&stem, &uri, [1.0, 1.0, 1.0, 1.0], 0.0, false, None);
                    self.toast(format!("Modelo 3D importado desde Windows: {stem}.{ext}"));
                }
                "hdr" => {
                    self.pending_hdri_file = Some(path);
                }
                "lmat" => {
                    self.apply_material_lmat_to_selected(&path);
                }
                "lprefab" => {
                    let pos = Vec3::new(self.camera.target.x, 0.0, self.camera.target.z);
                    self.instantiate_prefab_from_path(&path, pos);
                }
                "lscene" => {
                    if let Ok(doc) = SceneDocument::load_from_file(&path) {
                        self.scene_path = path.to_string_lossy().to_string();
                        self.load_scene_doc(doc, &stem);
                        self.toast(format!("Escena cargada desde Windows: {stem}.lscene"));
                    }
                }
                _ => {
                    self.toast(format!("Formato no soportado para drop directo: .{ext} (usa .glb, .hdr, .lmat, .lprefab o .lscene)"));
                }
            }
        }

        // Floating Drag & Drop visual cursor indicator for Content Browser assets / prefabs
        if let Some(payload) = &self.dragging_asset {
            let label = match payload {
                DragAssetPayload::Builtin { name, .. } => format!("Soltar '{name}'"),
                DragAssetPayload::PrefabFile { name, .. } => format!("Soltar Prefab '{name}.lprefab'"),
                DragAssetPayload::GltfFile { name, .. } => format!("Soltar Modelo '{name}'"),
            };
            if let Some(pos) = ctx.pointer_hover_pos() {
                let fg = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("luro_drag_preview"),
                ));
                let pill = egui::Rect::from_min_size(pos + egui::vec2(14.0, 12.0), egui::vec2(215.0, 26.0));
                fg.rect_filled(pill, 6.0, egui::Color32::from_rgba_unmultiplied(14, 116, 144, 238));
                fg.rect_stroke(pill, 6.0, egui::Stroke::new(1.2_f32, egui::Color32::WHITE));
                fg.text(
                    pill.center(),
                    egui::Align2::CENTER_CENTER,
                    label,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
            }
            if !ctx.input(|i| i.pointer.primary_down()) {
                self.dragging_asset = None;
            }
        }
        if self.dragging_hierarchy_entity.is_some() && !ctx.input(|i| i.pointer.primary_down()) {
            self.dragging_hierarchy_entity = None;
        }

        ctx.request_repaint();
    }
}


fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Luro Engine Pro — Unreal-Class Free-Docking Editor")
            .with_inner_size([1520.0, 940.0])
            .with_min_inner_size([1024.0, 640.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Luro Engine Pro",
        options,
        Box::new(|cc| Ok(Box::new(LuroEditorApp::new(cc)))),
    )
}
